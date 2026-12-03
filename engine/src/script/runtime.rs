//! `ScriptRuntime`: runs a mission's `.scb` against the scene, one 40 ms game tick at a time.
//!
//! Per tick (order modelled on `FUN_004c6ef0`, the mission update):
//! 1. sequences advance, scripted moves and the camera step;
//! 2. zone enter/exit events (`EnterZone`/`ExitZone`, `FUN_0057fcc0`/`FUN_0057fdb0`);
//! 3. every 25 ticks: `StartUp.Hourglass(seconds)` and the objects' `Hourglass()`; every 3rd second
//!    (or when #29 asked for it) `StartUp.CheckVictoryCondition(seconds)` → 1 victory, 2 defeat;
//! 4. queued `ProcessMessage` calls (scripts' `SendMessage` is deferred to here, see notes).

use super::host::{EngineHost, Outcome, UiEvent};
use super::player::{Player, arrive, step_movement};
use super::world::{AnimMode, World, handle, tag};
use crate::anim::{self, AnimTable};
use crate::gamedata::GameData;
use crate::scene::Scene;
use anyhow::{Context, Result};
use rhvm::{EventHandler, MissionVm, Script, Value};
use std::collections::{BTreeSet, HashMap};

/// Instructions one handler may execute before it is aborted.
pub const HANDLER_BUDGET: usize = 2_000_000;
/// Messages processed per tick at most (guards against message ping-pong).
const MAX_MESSAGES_PER_TICK: usize = 4096;

pub struct ScriptRuntime {
    pub vm: MissionVm,
    pub host: EngineHost,
    pub player: Player,
    /// Game ticks run so far.
    pub tick: u64,
    /// VM errors (handler aborted), most recent last.
    pub errors: Vec<String>,
    /// Close popups automatically after this many ticks (headless runs); `None` = wait for the player.
    pub popup_auto_close: Option<u64>,
    /// Handler calls made (for statistics).
    pub handler_calls: u64,
    startup: Option<usize>,
    /// Script class bound to each entity.
    entity_class: Vec<Option<usize>>,
    /// (location index, class) of script sectors with a class.
    zones: Vec<(usize, usize)>,
    occupancy: Vec<BTreeSet<usize>>,
    /// Script class of RAIL waypoints with a script name (`<path>__<wp>___<id>`): (path, waypoint) → class.
    waypoints: HashMap<(usize, usize), usize>,
    popup_shown: Option<(u64, u64)>,
    started: bool,
}

impl ScriptRuntime {
    /// Loads `DATA/Levels/<mission>.scb` for `scene`; `Ok(None)` if the mission has no script.
    pub fn load(gd: &GameData, scene: &Scene) -> Result<Option<ScriptRuntime>> {
        let Some(path) = gd.find(&["DATA", "Levels", &format!("{}.scb", scene.mission_name)]) else {
            return Ok(None);
        };
        let data = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let script = Script::from_bytes(&data).with_context(|| format!("parsing {}", path.display()))?;
        Ok(Some(ScriptRuntime::new(script, scene)))
    }

    pub fn new(script: Script, scene: &Scene) -> ScriptRuntime {
        let world = World::from_scene(scene);
        let vm = MissionVm::new(script);
        let startup = vm.startup_index();
        let mut entity_class = vec![None; world.entities.len()];
        let mut zones = Vec::new();
        for (ci, cls) in vm.script.classes.iter().enumerate() {
            if Some(ci) == startup {
                continue;
            }
            if let Some(e) = world.entity_by_name(&cls.name) {
                entity_class[e] = Some(ci);
            } else if let Some(l) = world.locations.iter().position(|l| l.name() == Some(cls.name.as_str())) {
                zones.push((l, ci));
            }
        }
        let occupancy = vec![BTreeSet::new(); zones.len()];
        let mut waypoints = HashMap::new();
        for (pi, path) in scene.mission.paths.iter().enumerate() {
            for (wi, wp) in path.iter().enumerate() {
                if let Some(ci) = wp.script.as_deref().and_then(|n| vm.script.class_index(n)) {
                    waypoints.insert((pi, wi), ci);
                }
            }
        }
        ScriptRuntime {
            vm,
            host: EngineHost::new(world),
            player: Player::default(),
            tick: 0,
            errors: Vec::new(),
            popup_auto_close: None,
            handler_calls: 0,
            startup,
            entity_class,
            zones,
            occupancy,
            waypoints,
            popup_shown: None,
            started: false,
        }
    }

    /// Classes bound to no entity or zone (besides StartUp): e.g. FLIM elements and bonuses, which
    /// carry no script name in the data.
    pub fn unbound_classes(&self) -> Vec<&str> {
        let bound: BTreeSet<usize> =
            self.entity_class.iter().flatten().chain(self.waypoints.values()).copied().chain(self.zones.iter().map(|z| z.1)).collect();
        (0..self.vm.script.classes.len())
            .filter(|c| Some(*c) != self.startup && !bound.contains(c))
            .map(|c| self.vm.script.classes[c].name.as_str())
            .collect()
    }

    /// An actor reached waypoint `wp` of RAIL path `path`: runs that waypoint's `ReachPoint(actor)`
    /// if it has a script (for the patrol / AI code; `FUN_004105e7` / `FUN_004ac036` call sites).
    pub fn reach_point(&mut self, path: usize, wp: usize, actor: usize) -> Option<Value> {
        let ci = *self.waypoints.get(&(path, wp))?;
        let r = self.call(ci, "ReachPoint", &[handle(tag::ACTOR, actor) as i32], Some(actor));
        self.process_messages();
        r
    }

    /// Calls `handler` on class `ci` with `args` (padded/truncated to the function's parameters).
    pub fn call(&mut self, ci: usize, handler: &str, args: &[i32], context: Option<usize>) -> Option<Value> {
        let n = self.vm.script.classes.get(ci)?.func(handler)?.nparams();
        let argv: Vec<Value> = (0..n).map(|k| Value::from_i32(args.get(k).copied().unwrap_or(0))).collect();
        self.host.context = context;
        self.handler_calls += 1;
        match self.vm.call_handler(ci, handler, &argv, &mut self.host, HANDLER_BUDGET) {
            Ok(r) => Some(r.return_value.unwrap_or(Value::ZERO)),
            Err(e) => {
                self.errors.push(format!("tick {}: {e}", self.tick));
                None
            }
        }
    }

    fn call_startup(&mut self, handler: EventHandler, args: &[i32]) -> Option<Value> {
        let s = self.startup?;
        self.call(s, handler.as_str(), args, None)
    }

    /// Mission startup: `StartUp.Initialize`, every object's `Initialize`, `StartUp.PostInitialize`.
    pub fn start(&mut self, scene: &Scene) {
        if self.started {
            return;
        }
        self.started = true;
        self.call_startup(EventHandler::Initialize, &[0]);
        for ci in 0..self.vm.script.classes.len() {
            if Some(ci) != self.startup {
                let ctx = self.entity_class.iter().position(|c| *c == Some(ci));
                self.call(ci, "Initialize", &[], ctx);
            }
        }
        self.call_startup(EventHandler::PostInitialize, &[]);
        self.process_messages();
        self.launch_sequences();
        // Initial zone contents do not fire events [I]: occupancy starts from the startup state.
        for z in 0..self.zones.len() {
            self.occupancy[z] = self.zone_contents(z);
        }
        let _ = scene;
    }

    fn launch_sequences(&mut self) {
        for s in std::mem::take(&mut self.host.new_sequences) {
            self.player.launch(s);
        }
    }

    fn zone_contents(&self, z: usize) -> BTreeSet<usize> {
        let loc = &self.host.world.locations[self.zones[z].0];
        self.host
            .world
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind.is_character() && e.present() && loc.contains(e.pos))
            .map(|(i, _)| i)
            .collect()
    }

    fn update_zones(&mut self) {
        for z in 0..self.zones.len() {
            let now = self.zone_contents(z);
            let ci = self.zones[z].1;
            let entered: Vec<usize> = now.difference(&self.occupancy[z]).copied().collect();
            let left: Vec<usize> = self.occupancy[z].difference(&now).copied().collect();
            self.occupancy[z] = now;
            for e in left {
                self.call(ci, "ExitZone", &[handle(tag::ACTOR, e) as i32], Some(e));
            }
            for e in entered {
                self.call(ci, "EnterZone", &[handle(tag::ACTOR, e) as i32], Some(e));
            }
        }
    }

    fn process_messages(&mut self) {
        let mut n = 0;
        while let Some(m) = self.host.messages.pop_front() {
            n += 1;
            if n > MAX_MESSAGES_PER_TICK {
                self.errors.push(format!("tick {}: message flood, {} dropped", self.tick, self.host.messages.len() + 1));
                self.host.messages.clear();
                break;
            }
            let ci = match m.target {
                None => self.startup,
                Some(e) => self.entity_class.get(e).copied().flatten(),
            };
            match ci {
                Some(ci) => {
                    self.call(ci, "ProcessMessage", &[m.msg, m.a1, m.a2], m.target);
                }
                None => self.host.diag(format!("message {} to actor {:?} without script class", m.msg, m.target)),
            }
            if std::mem::take(&mut self.host.debrief_requested) {
                self.call_startup(EventHandler::Debrief, &[]);
            }
        }
    }

    /// One game tick (40 ms): read hero/patrol positions from `scene`, run the scripts, write
    /// the scripted state back. Call it once per scene tick, with the scene clock equal to
    /// [`Self::tick`] (both start at 0).
    pub fn tick(&mut self, scene: &mut Scene) {
        if !self.started {
            self.start(scene);
        }
        self.host.tick = self.tick;
        self.sync_from_scene(scene);
        self.sync_ai(scene);
        self.launch_sequences();
        self.player.tick(&mut self.host, scene);
        step_movement(&mut self.host);
        self.update_zones();
        if self.tick.is_multiple_of(anim::TICKS_PER_SECOND) {
            let sec = (self.tick / anim::TICKS_PER_SECOND) as i32;
            self.call_startup(EventHandler::Hourglass, &[sec]);
            for ci in 0..self.vm.script.classes.len() {
                if Some(ci) == self.startup || self.vm.script.classes[ci].func("Hourglass").is_none() {
                    continue;
                }
                let ent = self.entity_class.iter().position(|c| *c == Some(ci));
                if ent.is_none_or(|e| self.host.world.entities[e].active) {
                    self.call(ci, "Hourglass", &[], ent);
                }
            }
            if sec % 3 == 0 || std::mem::take(&mut self.host.end_check_requested) {
                let r = self.call_startup(EventHandler::CheckVictoryCondition, &[sec]);
                match r.map(|v| v.as_i32()) {
                    Some(1) => self.host.outcome = self.host.outcome.or(Some(Outcome::Victory)),
                    Some(2) => self.host.outcome = self.host.outcome.or(Some(Outcome::Defeat)),
                    _ => {}
                }
            }
        }
        if std::mem::take(&mut self.host.debrief_requested) {
            self.call_startup(EventHandler::Debrief, &[]);
        }
        self.process_messages();
        self.launch_sequences();
        self.auto_close_popup();
        self.delegate_moves(scene);
        self.apply(scene);
        self.tick += 1;
    }

    /// Guard/civilian AI (`crate::ai`): scripts that hold an NPC lock its AI, and NPCs that reached
    /// a scripted RAIL waypoint run its `ReachPoint`.
    fn sync_ai(&mut self, scene: &mut Scene) {
        for e in &self.host.world.entities {
            if let Some(s) = e.sprite {
                let held = e.ai_locked || e.scripted || e.moving.is_some() || !e.present() || e.dead || e.ko || e.tied;
                scene.ai.set_locked(s, held);
            }
        }
        // Alert level / AI state natives (#121–#126) read what the AI is doing.
        for e in &mut self.host.world.entities {
            if let Some((alert, state)) = e.sprite.and_then(|s| scene.ai.script_state(s)) {
                (e.alert, e.ai_state) = (alert, state);
            }
        }
        let reached: Vec<(usize, usize, usize)> = scene
            .ai
            .events
            .iter()
            .filter_map(|ev| match *ev {
                crate::ai::AiEvent::ReachPoint { sprite, path, wp } => Some((sprite, path, wp)),
                _ => None,
            })
            .collect();
        for (sprite, path, wp) in reached {
            if let Some(e) = self.host.world.entities.iter().position(|e| e.sprite == Some(sprite)) {
                self.reach_point(path, wp, e);
            }
        }
    }

    /// Positions the scene owns: heroes moved by the player (`Sprite::motion`), patrol walkers and
    /// delegated scripted moves. Finished delegated moves arrive here.
    fn sync_from_scene(&mut self, scene: &Scene) {
        let mut msgs = Vec::new();
        for e in &mut self.host.world.entities {
            let Some(sp) = e.sprite.and_then(|s| scene.sprites.get(s)) else { continue };
            if let Some(m) = sp.motion.as_deref() {
                let delegated = e.moving.is_some_and(|m| m.delegated);
                if delegated || m.is_moving() || !e.scripted {
                    e.pos = m.pos;
                    e.dir = m.dir;
                }
                if delegated && !m.is_moving() {
                    arrive(e, &mut msgs);
                }
            } else if !e.scripted && let Some(w) = sp.walk_state(self.tick) {
                e.pos = (w.pos.0 as f32, w.pos.1 as f32);
                e.dir = w.dir;
            }
        }
        self.host.messages.extend(msgs);
    }

    /// Scripted moves of heroes go through the scene's pathfinding (`Scene::order_move`).
    fn delegate_moves(&mut self, scene: &mut Scene) {
        for e in &mut self.host.world.entities {
            let Some(m) = e.moving.filter(|m| !m.delegated) else { continue };
            let Some(si) = e.sprite.filter(|&s| scene.sprites.get(s).is_some_and(|sp| sp.motion.is_some())) else {
                continue;
            };
            if let Some(mv) = scene.sprites[si].motion.as_deref_mut() {
                // The mover starts from where the script world has the hero.
                if mv.feet() != e.ipos() {
                    (mv.pos, mv.area) = (e.pos, None);
                }
            }
            if scene.order_move(&[si], m.target, m.speed > super::host::WALK_SPEED) > 0
                && let Some(m) = e.moving.as_mut()
            {
                m.delegated = true;
            }
        }
    }

    fn auto_close_popup(&mut self) {
        let front = self.host.popups.front().map(|p| p.0);
        match (front, self.popup_shown) {
            (Some(s), Some((shown, at))) if s == shown => {
                if self.popup_auto_close.is_some_and(|d| self.tick >= at + d) {
                    self.host.close_popup();
                    self.popup_shown = None;
                }
            }
            (Some(s), _) => self.popup_shown = Some((s, self.tick)),
            (None, _) => self.popup_shown = None,
        }
    }

    /// Close the popup on screen (player input).
    pub fn close_popup(&mut self) -> Option<i32> {
        self.popup_shown = None;
        self.host.close_popup()
    }

    /// Text id of the popup on screen.
    pub fn popup(&self) -> Option<i32> {
        self.host.popups.front().map(|p| p.1)
    }

    pub fn take_ui_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.host.ui_events)
    }

    /// Where scripts put the camera (map pixels), if they did.
    pub fn camera_focus(&self) -> Option<(f32, f32)> {
        self.host.camera.pos
    }

    pub fn outcome(&self) -> Option<Outcome> {
        self.host.outcome
    }

    /// Push entity state (visibility, scripted position/facing/animation) into the scene sprites.
    pub fn apply(&self, scene: &mut Scene) {
        for e in &self.host.world.entities {
            let Some(sp) = e.sprite.and_then(|i| scene.sprites.get_mut(i)) else { continue };
            sp.hidden = !e.present() || e.invisible;
            if !e.scripted || e.moving.is_some_and(|m| m.delegated) {
                continue;
            }
            sp.walk = None;
            if let Some(mv) = sp.motion.as_deref_mut()
                && !mv.is_moving()
            {
                if mv.feet() != e.ipos() {
                    (mv.pos, mv.area) = (e.pos, None);
                }
                mv.dir = e.dir;
            }
            let (x, y) = e.ipos();
            let obj = &sp.rhs.objects[sp.object];
            let table = AnimTable::new(obj);
            let (mut id, mut start, mut hold) = (sp.anim, sp.anim_start, false);
            if let Some(a) = e.anim {
                (id, start, hold) = (a.id, a.start, a.mode == AnimMode::Freeze);
                if a.mode == AnimMode::Once {
                    let len = table.group(obj, a.id, e.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g]));
                    if self.tick >= a.start + len {
                        id = crate::scene::initial_anim(obj, anim::ids::STAND as u32).unwrap_or(a.id);
                        start = a.start + len;
                    }
                }
            } else if e.moving.is_none() && !table.has(id) {
                id = crate::scene::initial_anim(obj, anim::ids::STAND as u32).unwrap_or(id);
            }
            if let Some(g) = table.group(obj, id, e.dir) {
                sp.anim = id;
                sp.group = g;
            }
            sp.anim_start = start;
            sp.anim_hold = hold;
            sp.pos = (x, y);
            if matches!(sp.kind, crate::scene::SpriteKind::Hero | crate::scene::SpriteKind::Actor) {
                sp.origin = (x - obj.anchor.0 as i32, y - obj.anchor.1 as i32);
                sp.sort_y = y;
            }
        }
        // Patches: the patch state toggles its animation sprite.
        for p in &self.host.world.patches {
            if let Some(sp) = p.entity.and_then(|e| self.host.world.entities[e].sprite).and_then(|i| scene.sprites.get_mut(i))
                && !p.active
            {
                sp.hidden = true;
            }
        }
    }
}
