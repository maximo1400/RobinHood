//! `ScriptRuntime`: runs a mission's `.scb` against the scene, one 40 ms game tick at a time.
//!
//! Per tick (order modelled on `FUN_004c6ef0`, the mission update):
//! 1. sequences advance, scripted moves and the camera step;
//! 2. zone enter/exit events (`EnterZone`/`ExitZone`, `FUN_0057fcc0`/`FUN_0057fdb0`);
//! 3. every 25 ticks: `StartUp.Hourglass(seconds)` and the objects' `Hourglass()`; every 3rd second
//!    (or when #29 asked for it) `StartUp.CheckVictoryCondition(seconds)` → 1 victory, 2 defeat;
//! 4. queued `ProcessMessage` calls (scripts' `SendMessage` is deferred to here, see notes);
//! 5. world-object requests of the natives ([`WorldOp`]) are applied to `Scene::world`, the AI and
//!    the action stimuli; scrolls the heroes picked up run their `IsTaken(hero)` first (step 1).
//!
//! The scene step itself goes through [`ScriptRuntime::step_scene`] so that the AI can run the
//! NPCs' `FilterAIEvent` handlers synchronously (`crate::ai::filter`).

use super::host::{EngineHost, Outcome, SoundEvent, UiEvent, WorldOp};
use crate::ai::filter::EventFilter;
use super::player::{Player, arrive, step_movement};
use super::world::{AnimMode, AnimState, EntityKind, World, handle, tag};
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

/// Live mission statistics counters mirroring `RHMissionStat` (`0x54cf60..0x54e45b`) **[bin]**.
#[derive(Debug, Clone, Default)]
pub struct MissionCounters {
    /// Initial gold in `ZORG` money coffers (`RHMissionStat +0x08`).
    pub money_in_coffers: u32,
    /// Initial gold carried by civilians & soldiers (`RHMissionStat +0x0c`).
    pub money_on_characters: u32,
    /// Total hostile enemy soldiers at mission load (`RHMissionStat +0x14`).
    pub total_enemies: u32,
    /// Hostile enemy soldiers killed during the mission (`+50` score each, `0x4a5a3d`).
    pub enemies_killed: u32,
    /// Player characters killed during the mission (`RHMissionStat +0x1c`, `0x493cc6`).
    pub merry_men_lost: u32,
    /// Allied soldiers killed during the mission (`RHMissionStat +0x20`, `0x4a2577`).
    pub allied_soldiers_lost: u32,
    /// Score from money coffers (`(amount * 10) / 100`, `0x497a68`).
    pub coffer_score: i32,
    /// Score from royal treasure / relic pickups (`+1000` each, `0x497ae6`).
    pub relic_score: i32,
    /// Score from enemy kills (`+50` each, `0x4a5a3d`).
    pub kill_score: i32,
    /// Score from hero experience level-ups (`+100` each, `0x49fcbb`).
    pub xp_score: i32,
    seen_dead_enemies: BTreeSet<usize>,
    seen_dead_allies: BTreeSet<usize>,
    seen_dead_heroes: BTreeSet<usize>,
}

impl MissionCounters {
    /// Compute initial level totals from `scene` at mission load (`0x4c1da3`, `0x4c1e89`, `0x4c2876`).
    pub fn from_scene(scene: &Scene) -> Self {
        let mut money_in_coffers = 0u32;
        for b in &scene.mission.bonuses {
            if let Some(crate::world::BonusEffect::AddMoney(amount)) =
                crate::world::bonus_effect(b.kind, b.value)
                && amount > 0
            {
                money_in_coffers = money_in_coffers.saturating_add(amount as u32);
            }
        }
        let mut money_on_characters = 0u32;
        let mut total_enemies = 0u32;
        for a in &scene.actors {
            match a.kind {
                crate::formats::actors::ActorKind::Civilian => {
                    money_on_characters = money_on_characters.saturating_add(u32::from(a.wealth));
                }
                crate::formats::actors::ActorKind::Soldier => {
                    money_on_characters = money_on_characters.saturating_add(u32::from(a.wealth));
                    if !a.ally {
                        total_enemies += 1;
                    }
                }
                _ => {}
            }
        }
        Self {
            money_in_coffers,
            money_on_characters,
            total_enemies,
            ..Default::default()
        }
    }
}

pub struct ScriptRuntime {
    pub vm: MissionVm,
    pub host: EngineHost,
    pub player: Player,
    /// Game ticks run so far.
    pub tick: u64,
    /// Live mission statistics counters (`RHMissionStat`).
    pub counters: MissionCounters,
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
    /// Entities hidden inside a building (`climb.inside`), refreshed from the scene every tick: they
    /// are in no script sector, so a building interior drawn over a zone (H07's tower behind
    /// `DIalogMarianne`) does not fire `EnterZone` **[inf: Game.exe puts the actor at the door's
    /// inner point `+0x18`, off every walk area (`FUN_00469300`); the sector test `FUN_0057fcc0`
    /// was not traced for it]**.
    in_building: BTreeSet<usize>,
    /// Script class of RAIL waypoints with a script name (`<path>__<wp>___<id>`): (path, waypoint) → class.
    pub(crate) waypoints: HashMap<(usize, usize), usize>,
    popup_shown: Option<(u64, u64)>,
    started: bool,
    /// Last action id seen per entity for `ActionChange` (`None` = not sampled yet).
    actions: Vec<Option<u16>>,
    /// Entities whose script class defines `FilterAIEvent` (the `actor +0x100` gate).
    pub(crate) filter_entities: Vec<usize>,
    /// `StartUp.Finalize` already ran (`FUN_00404480`).
    finalized: bool,
}

/// The script half of `FilterAIEvent` while the scene steps: the VM and the host are moved into
/// it for the step ([`ScriptRuntime::step_scene`]) so the AI can call the handler synchronously,
/// as `FUN_004032a0` does from the event entry `0x410620` [bin].
struct ScriptFilter {
    vm: MissionVm,
    host: EngineHost,
    entity_class: Vec<Option<usize>>,
    tick: u64,
    calls: u64,
    errors: Vec<String>,
}

impl EventFilter for ScriptFilter {
    /// `FilterAIEvent(P0 = source actor or 0, P1 = code)` with the NPC as context actor; a missing
    /// handler or a VM error lets the event through.
    fn filter(&mut self, npc: usize, src: Option<usize>, code: i32) -> bool {
        let Some(e) = self.host.world.entity_of_sprite(npc) else { return true };
        let Some(ci) = self.entity_class.get(e).copied().flatten() else { return true };
        let Some(n) = self.vm.script.classes[ci].func("FilterAIEvent").map(|f| f.nparams()) else { return true };
        let p0 = src.and_then(|s| self.host.world.entity_of_sprite(s)).map_or(0, |x| handle(tag::ACTOR, x) as i32);
        let args = [p0, code];
        let argv: Vec<Value> = (0..n).map(|k| Value::from_i32(args.get(k).copied().unwrap_or(0))).collect();
        let saved = self.host.context.replace(e);
        self.calls += 1;
        let r = self.vm.call_handler(ci, "FilterAIEvent", &argv, &mut self.host, HANDLER_BUDGET);
        self.host.context = saved;
        match r {
            Ok(r) => r.return_value.is_none_or(|v| v.as_i32() != 0),
            Err(err) => {
                self.errors.push(format!("tick {}: FilterAIEvent: {err}", self.tick));
                true
            }
        }
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

/// Step `scene` by one tick (`t` = the clock after the step), through `script`'s
/// [`ScriptRuntime::step_scene`] when a script runs.
pub fn step_scene(scene: &mut Scene, script: Option<&mut ScriptRuntime>, t: u64) {
    match script {
        Some(rt) => rt.step_scene(scene, t),
        None => scene.step(t),
    }
}


impl ScriptRuntime {
    /// Loads `DATA/Levels/<mission>.scb` for `scene`; `Ok(None)` if the mission has no script.
    pub fn load(gd: &GameData, scene: &Scene) -> Result<Option<ScriptRuntime>> {
        let Some(path) = gd.find(&["DATA", "Levels", &format!("{}.scb", scene.mission_name)]) else {
            return Ok(None);
        };
        let data = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let script = Script::from_bytes(&data).with_context(|| format!("parsing {}", path.display()))?;
        let mut rt = ScriptRuntime::new(script, scene);
        if let Ok(d) = gd.read(&["DATA", "Configuration", "profile.cpf"])
            && let Ok(stats) = crate::actions::stats::Stats::parse(&d)
        {
            rt.populate_pc_tables(&stats);
        }
        Ok(Some(rt))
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
        let mut host = EngineHost::new(world);
        for ei in 0..host.world.entities.len() {
            if let Some(s) = host.world.entities[ei].sprite
                && let Some(h) = scene.actions.heroes.get(&s)
            {
                if let Some(st) = h.stats.as_ref() {
                    host.set_pc_table(ei, st.slots, st.skills);
                }
                // Property 0 = PC arrow ammo (`GetProperty(_, 0)` at `0x571ff4`, used by H07
                // archery contest `iNumberOfArrowAtTheBeginning`).
                host.world.entities[ei].properties.insert(0, h.arrows() as i32);
            }
        }
        let counters = MissionCounters::from_scene(scene);
        let filter_entities = (0..entity_class.len())
            .filter(|&e| entity_class[e].is_some_and(|ci| vm.script.classes[ci].func("FilterAIEvent").is_some()))
            .collect();
        ScriptRuntime {
            vm,
            host,
            player: Player::default(),
            tick: 0,
            counters,
            errors: Vec::new(),
            popup_auto_close: None,
            handler_calls: 0,
            startup,
            entity_class,
            zones,
            occupancy,
            in_building: BTreeSet::new(),
            waypoints,
            popup_shown: None,
            started: false,
            actions: Vec::new(),
            filter_entities,
            finalized: false,
        }
    }

    /// One scene step with the NPCs' `FilterAIEvent` handlers available to the AI
    /// (`crate::ai::filter`). Use it instead of `Scene::step` whenever a script runs.
    pub fn step_scene(&mut self, scene: &mut Scene, t: u64) {
        self.sync_filtered(scene);
        scene.ai.reveals = true;
        if !self.started || scene.ai.filtered.is_empty() {
            scene.step(t);
            return;
        }
        let placeholder = MissionVm {
            script: Script { version: 0.0, size: 0, classes: Vec::new(), object_ids: HashMap::new() },
            instances: Vec::new(),
            g_vars: Vec::new(),
            max_call_depth: 0,
        };
        let agent = ScriptFilter {
            vm: std::mem::replace(&mut self.vm, placeholder),
            host: std::mem::replace(&mut self.host, EngineHost::new(World::default())),
            entity_class: std::mem::take(&mut self.entity_class),
            tick: self.tick,
            calls: 0,
            errors: Vec::new(),
        };
        scene.ai.filter.0 = Some(Box::new(agent));
        scene.step(t);
        let back = scene.ai.filter.0.take().expect("the script filter stays installed during the step");
        let back = back.into_any().downcast::<ScriptFilter>().expect("the script filter");
        let ScriptFilter { vm, host, entity_class, calls, errors, .. } = *back;
        (self.vm, self.host, self.entity_class) = (vm, host, entity_class);
        self.handler_calls += calls;
        self.errors.extend(errors);
    }

    /// `StartUp.Finalize(arg)` (`FUN_00404480`), once per mission. Game.exe calls it from the end
    /// tally (`FUN_004c6ef0`): `Finalize(0)` on a won mission (`+0x4a52`, `0x4c7036`) and
    /// `Finalize(1)` on a lost one (`+0x4a54`, `0x4c70c5`; `FUN_004e3260` sets it when the victory
    /// flag `+0x4a50` is clear), both only while scripts run (`DAT_006c0691`) [bin]. Most Emb/Tac
    /// scripts set their debrief end state there (`SetMissionEndState(1)`). The engine calls it on a
    /// script defeat (below) and from `GameFlow::finish_mission` for every end **[eng]**.
    pub fn finalize(&mut self, arg: i32) {
        if std::mem::replace(&mut self.finalized, true) {
            return;
        }
        self.call_startup(EventHandler::Finalize, &[arg]);
    }

    /// Whether [`Self::finalize`] ran.
    pub fn finalized(&self) -> bool {
        self.finalized
    }

    /// Fill PC action/skill tables from `profile.cpf` for any PC entity missing `Hero::stats`
    /// (for example `TOTO` extra PCs).
    fn populate_pc_tables(&mut self, stats: &crate::actions::stats::Stats) {
        let pcs = self.host.world.pcs.clone();
        for ei in pcs {
            if self.host.has_pc_table(ei) {
                continue;
            }
            if let Some(st) = self.host.world.entities[ei].profile.as_deref().and_then(|p| stats.pc(p)) {
                self.host.set_pc_table(ei, st.slots, st.skills);
            }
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
            .filter(|&(i, e)| e.kind.is_character() && e.present() && !self.in_building.contains(&i) && loc.contains(e.pos))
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
        self.sync_actions(scene);
        self.sync_from_scene(scene);
        self.sync_ai(scene);
        self.action_changes();
        self.spy_unblips(scene);
        self.update_hero_sight_unblips(scene);
        self.scrolls_taken(scene);
        self.bonuses_taken(scene);
        self.targets_activated(scene);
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
                    // `0x4c7215..0x4c7243`: result 1 while `+0x4a50 == 0` → `FUN_004e3220`; the
                    // victory flag is `host.outcome == Some(Victory)` and `GameFlow::mission_end`
                    // picks `show` from the mission type.
                    Some(1) => self.host.outcome = self.host.outcome.or(Some(Outcome::Victory)),
                    // Result 2 after the flag: `FUN_004e3260` still sees `+0x4a50` → won (`+0x4a52`).
                    Some(2) if self.host.outcome == Some(Outcome::Victory) => self.host.victory.end = true,
                    Some(2) if self.host.outcome.is_none() => {
                        // Script defeat → `+0x4a53` → `FUN_004e3260` → `+0x4a54` → `Finalize(1)`.
                        self.host.outcome = Some(Outcome::Defeat);
                        self.finalize(1);
                    }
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
        self.apply_world_ops(scene);
        self.apply_ai_state_writes(scene);
        self.drop_carried_scrolls(scene);
        self.sync_beggars(scene);
        self.step_spars(scene);
        self.apply(scene);
        self.sync_reserve(scene);
        self.release_idle_npcs(scene);
        self.sync_money_to_scene(scene);
        self.update_counters(scene);
        self.tick += 1;
    }

    /// Sherwood reserve piles (`RHSectorProduction`): once `InitializeProductionZones` (`#199`/`#200`)
    /// has named the spawn points, lay out each item sector's stock (`0x580b70`) and the collected
    /// relics (`0x580e80`); then keep the
    /// leaving recount (`0x580430`) in the HQ link for `Campaign::absorb` **[bin]**.
    fn sync_reserve(&mut self, scene: &mut Scene) {
        if !self.host.hq.in_hq {
            return;
        }
        let bonuses = &mut scene.world.bonuses;
        if !bonuses.reserve_spawned() && !self.host.production.is_empty() {
            let w = &self.host.world;
            let piles: Vec<crate::world::bonuses::ReservePile> = self
                .host
                .production
                .iter()
                .filter_map(|(&sec, (_, _, pts))| {
                    let kind = crate::campaign::ProductionKind::from_index(usize::try_from(sec).ok()?)?;
                    let bonus_kind = crate::world::bonuses::reserve_bonus_kind(kind.item_id()?)?;
                    let stock = *self.host.hq.reserve.get(kind as usize)?;
                    let points = pts
                        .iter()
                        .filter_map(|&h| {
                            let l = w.locations.get(crate::script::world::unhandle(h, crate::script::world::tag::LOCATION)?)?;
                            Some((l.pos, l.layer))
                        })
                        .collect();
                    Some(crate::world::bonuses::ReservePile { kind: bonus_kind, stock, points })
                })
                .collect();
            bonuses.spawn_reserve(&piles, &mut scene.sprites);
            // Sector 12 lays the collected relics on its own points (`0x580e80`) **[bin]**.
            let trophy_points: Vec<((f32, f32), u16)> = self
                .host
                .production
                .get(&(crate::campaign::ProductionKind::Trophies as i32))
                .map(|(_, _, pts)| {
                    pts.iter()
                        .filter_map(|&h| {
                            let l = w.locations.get(crate::script::world::unhandle(h, crate::script::world::tag::LOCATION)?)?;
                            Some((l.pos, l.layer))
                        })
                        .collect()
                })
                .unwrap_or_default();
            bonuses.spawn_trophies(&self.host.hq.relics, &trophy_points, &mut scene.sprites);
        }
        if bonuses.reserve_spawned() {
            let left = bonuses.reserve_left();
            let per_sector = crate::campaign::ProductionKind::ALL
                .iter()
                .filter(|k| k.is_item())
                .map(|k| k.item_id().and_then(crate::world::bonuses::reserve_bonus_kind).map_or(0, |b| left[usize::from(b)]))
                .collect();
            self.host.hq.reserve_left = Some(per_sector);
        }
    }

    /// Update live `RHMissionStat` counters from current entity deaths and hero level-ups
    /// (`0x493cc6`, `0x4a2577`, `0x4a5a3d`, `0x49fcbb`) **[bin]**.
    pub fn update_counters(&mut self, scene: &Scene) {
        for (ei, e) in self.host.world.entities.iter().enumerate() {
            match e.kind {
                EntityKind::Soldier if !e.ally => {
                    let dead = e.dead
                        || e.sprite
                            .and_then(|s| scene.actions.npcs.get(&s))
                            .is_some_and(|n| n.state == crate::actions::NpcState::Dead || n.health <= 0);
                    if dead && self.counters.seen_dead_enemies.insert(ei) {
                        self.counters.enemies_killed += 1;
                        self.counters.kill_score += crate::ui::stats::SCORE_ENEMY_KILLED;
                    }
                }
                EntityKind::Soldier => {
                    let dead = e.dead
                        || e.sprite
                            .and_then(|s| scene.actions.npcs.get(&s))
                            .is_some_and(|n| n.state == crate::actions::NpcState::Dead || n.health <= 0);
                    if dead && self.counters.seen_dead_allies.insert(ei) {
                        self.counters.allied_soldiers_lost += 1;
                    }
                }
                k if k.is_pc() => {
                    let dead = e.dead
                        || e.sprite
                            .and_then(|s| scene.actions.heroes.get(&s))
                            .is_some_and(|h| {
                                h.state == Some(crate::actions::NpcState::Dead) || h.health <= 0
                            });
                    if dead && self.counters.seen_dead_heroes.insert(ei) {
                        self.counters.merry_men_lost += 1;
                    }
                }
                _ => {}
            }
        }
        // `0x49fcbb`: only a PC's in-mission experience gain that changes its level scores
        // (`0x49fc80`); `#242 SetExperiences` writes the levels directly (`0x51d540`) and scores
        // nothing [bin].
        self.counters.xp_score =
            i32::try_from(scene.actions.level_ups).unwrap_or(i32::MAX / 2) * crate::ui::stats::SCORE_LEVEL_UP_BONUS;
    }

    /// Build the end-of-mission [`crate::ui::stats::MissionStats`] snapshot (`RHMissionStat` +
    /// `FUN_004e3260`) **[bin]**. Call before `GameFlow::absorb_script` drains `host.purse` / `host.hq`.
    pub fn collect_mission_stats(
        &mut self,
        scene: &Scene,
        outcome: Outcome,
        is_ambush: bool,
        victory_recruits: u32,
    ) -> crate::ui::stats::MissionStats {
        self.update_counters(scene);
        let mut total_enemies = 0u32;
        let mut lives_spared = 0u32;
        let mut enemies_killed = 0u32;
        let mut enemies_neutralized = 0u32;
        for e in &self.host.world.entities {
            if e.kind == EntityKind::Soldier && !e.ally {
                total_enemies += 1;
                let npc = e.sprite.and_then(|s| scene.actions.npcs.get(&s));
                let dead = e.dead
                    || npc.is_some_and(|n| n.state == crate::actions::NpcState::Dead || n.health <= 0);
                if dead {
                    enemies_killed += 1;
                } else {
                    lives_spared += 1;
                    let ko = e.ko
                        || npc.is_some_and(|n| {
                            matches!(n.state, crate::actions::NpcState::KnockedOut { .. })
                        });
                    let tied = e.tied || npc.is_some_and(|n| n.tied);
                    if ko || tied {
                        enemies_neutralized += 1;
                    }
                }
            }
        }
        if total_enemies == 0 {
            total_enemies = self.counters.total_enemies;
            lives_spared = total_enemies.saturating_sub(self.counters.enemies_killed);
            enemies_killed = self.counters.enemies_killed;
        }

        // Exact score formula (`0x450b60` + `0x4e3260`) [bin].
        let mut mission_score = self.counters.kill_score
            + self.counters.coffer_score
            + self.counters.relic_score
            + self.counters.xp_score;
        if outcome == Outcome::Victory {
            mission_score +=
                enemies_neutralized as i32 * crate::ui::stats::SCORE_ENEMY_NEUTRALIZED;
            if !is_ambush {
                mission_score += crate::ui::stats::SCORE_MISSION_WIN_BONUS;
            }
        }

        // Named PCs recruited via #232 `AddPCToGang`, excluding any who died (`0x493ce3`).
        let dead_profiles: BTreeSet<u32> = self
            .host
            .world
            .entities
            .iter()
            .filter(|e| e.kind.is_pc() && e.dead)
            .filter_map(|e| e.profile.as_deref().and_then(crate::campaign::pc_index))
            .collect();
        let mut joined_profiles = Vec::new();
        for &p in &self.host.hq.gang_added {
            if !dead_profiles.contains(&p) && !joined_profiles.contains(&p) {
                joined_profiles.push(p);
            }
        }

        crate::ui::stats::MissionStats {
            outcome,
            money_raised: self.host.purse,
            money_in_coffers: self.counters.money_in_coffers,
            money_on_characters: self.counters.money_on_characters,
            lives_spared,
            total_enemies,
            enemies_killed,
            enemies_neutralized,
            new_men_recruited: if outcome == Outcome::Victory { victory_recruits } else { 0 },
            merry_men_lost: self.counters.merry_men_lost,
            allied_soldiers_lost: self.counters.allied_soldiers_lost,
            mission_score,
            duration_secs: (self.tick / anim::TICKS_PER_SECOND) as u32,
            joined_profiles,
            campaign_total_score: None,
            campaign_spared_pct: None,
            campaign_total_duration_secs: None,
        }
    }

    /// Scrolls a hero picked up this tick (`ScrollEvent::Collected` from `Scene::world.scrolls`):
    /// runs the scroll class's `IsTaken(hero)` (`FUN_004ba4e0`, pickup sound 0xc0). A non-zero return
    /// takes the scroll off the map; zero leaves it to be taken again. Scrolls without a script
    /// class keep the world module's default (Game.exe: nothing happens, the scroll stays).
    fn scrolls_taken(&mut self, scene: &mut Scene) {
        for ev in scene.drain_scroll_events() {
            let crate::world::ScrollEvent::Collected { scroll, hero, .. } = ev;
            let Some(se) = self.host.world.slot_entity(EntityKind::Scroll, scroll) else { continue };
            let pos = self.host.world.entities[se].pos;
            self.host.sound_events.push(SoundEvent::Effect { id: 0xc0, pos: Some(pos) });
            let Some(ci) = self.entity_class[se] else { continue };
            let he = self.host.world.entity_of_sprite(hero);
            let arg = he.map_or(0, |h| handle(tag::ACTOR, h) as i32);
            let taken = self.call(ci, "IsTaken", &[arg], he).is_some_and(|v| v.as_i32() != 0);
            scene.world.scrolls.set_taken(scroll, taken, &mut scene.sprites);
        }
    }

    /// Bonus items a hero picked up this tick (`BonusEvent::Collected` from `Scene::world.bonuses`):
    /// marks the ZORG bonus entity picked up so `#235 IsBonusItemPickedUp` sees it, and credits
    /// `BONUS_GoldBagsRansom` (`AddMoney`) to the script/campaign purse (`FUN_00450b60(1, amount)`).
    fn bonuses_taken(&mut self, scene: &mut Scene) {
        for ev in scene.drain_bonus_events() {
            let crate::world::BonusEvent::Collected { bonus, kind, value, .. } = ev;
            match crate::world::bonus_effect(kind, value) {
                Some(crate::world::BonusEffect::AddMoney(amount)) => {
                    self.host.purse += amount;
                    // Dropped coins (thrown purses, beggar alms) only return gold already counted:
                    // crediting them would farm unbounded score from purse throws **[inf]**.
                    if !scene.world.bonuses.is_dynamic(bonus) {
                        self.counters.coffer_score += crate::ui::stats::coffer_score(amount);
                    }
                }
                Some(crate::world::BonusEffect::Relic(_)) => {
                    self.counters.relic_score += crate::ui::stats::SCORE_RELIC_BONUS;
                }
                _ => {}
            }
            let Some(be) = self.host.world.slot_entity(EntityKind::Bonus, bonus) else { continue };
            self.host.mark_bonus_picked_up(be);
        }
    }

    /// `BOOM` targets hit or interacted with this tick (`TargetEvent` from `Scene::world.targets`):
    /// dispatches the target class's `ActivatedBy*` handler (`RHElementTarget::HandleEvent`,
    /// `0x4bc1d0..0x4bc374`, `0x4bae60`) with the acting hero handle as argument and context.
    fn targets_activated(&mut self, scene: &mut Scene) {
        for ev in scene.world.targets.drain_events() {
            let (target, hero, handler, fallback) = match ev {
                crate::world::TargetEvent::Arrow { target, hero } => {
                    (target, hero, "ActivatedByArrow", None)
                }
                crate::world::TargetEvent::Stone { target, hero } => {
                    (target, hero, "ActivatedByStone", None)
                }
                crate::world::TargetEvent::Apple { target, hero } => {
                    (target, hero, "ActivatedByApple", None)
                }
                crate::world::TargetEvent::Heal { target, hero } => {
                    (target, hero, "ActivatedByHeal", None)
                }
                crate::world::TargetEvent::Listen { target, hero } => {
                    (target, hero, "ActivatedByListenable", None)
                }
                crate::world::TargetEvent::Interact { target, hero, kind } => {
                    scene.play_hero_action(hero, kind.hero_action());
                    let fb = (kind == crate::world::TargetInteractKind::Search)
                        .then_some("ActivatedBySearch");
                    (target, hero, kind.script_handler(), fb)
                }
            };
            let Some(te) = self.host.world.slot_entity(EntityKind::Target, target) else {
                continue;
            };
            // `#263 LinkTargetToPatch`: activating a BOOM target activates its linked patches/elements
            // even when the target itself defines no script handler.
            let linked: Vec<usize> = self.host.linked_target_patches(te).to_vec();
            for le in linked {
                if let Some(en) = self.host.world.entities.get_mut(le) {
                    match en.kind {
                        EntityKind::Patch => {
                            let slot = en.slot;
                            en.active = true;
                            scene.set_patch_active(slot, true, self.tick);
                        }
                        EntityKind::Element => {
                            en.active = true;
                        }
                        _ => {}
                    }
                }
            }
            let Some(ci) = self.entity_class[te] else {
                continue;
            };
            let he = self.host.world.entity_of_sprite(hero);
            let arg = he.map_or(0, |h| handle(tag::ACTOR, h) as i32);
            let chosen = if self.vm.script.classes[ci].func(handler).is_some() {
                handler
            } else if let Some(fb) = fallback.filter(|f| self.vm.script.classes[ci].func(f).is_some()) {
                fb
            } else {
                continue;
            };
            self.call(ci, chosen, &[arg], he);
        }
    }

    /// Apply the natives' world-object requests to the scene.
    fn apply_world_ops(&mut self, scene: &mut Scene) {
        for op in std::mem::take(&mut self.host.world_ops) {
            match op {
                WorldOp::Patch { patch, active: true } => {
                    scene.activate_patch(patch, self.tick);
                }
                WorldOp::Patch { patch, active: false } => {
                    scene.set_patch_active(patch, false, self.tick);
                }
                WorldOp::PatchAnim { patch, active } => {
                    scene.set_patch_anim_active(patch, active);
                }
                WorldOp::PatchFlagC { patch, value } => {
                    scene.set_patch_flag_c(patch, value);
                }
                WorldOp::Door { gate, open } => {
                    scene.set_gate_open(gate, open);
                }
                WorldOp::ScrollStatus { scroll, status } => {
                    scene.world.scrolls.set_status(scroll, status, &mut scene.sprites);
                }
                WorldOp::Noise { pos, area, layer, radius } => {
                    // Heard by the AI on the next scene step (`Ai::stimuli`); no source sprite.
                    // `MakeNoise(loc, 0 | 1)`: `FUN_0048ce80` lifts `(pos, area, layer)` to get `z`,
                    // noise type 0xb (400) / 0xc (500) [bin].
                    use crate::actions::{Noise, noise_type as nt};
                    let ty = if radius > 400.0 { nt::SCRIPT_500 } else { nt::SCRIPT_400 };
                    let z = scene.height_at(pos, area, layer);
                    scene.actions.stimuli.noises.push(Noise { pos, z, radius, source: usize::MAX, game_type: ty });
                }
                WorldOp::Stare { entity, at, ticks } => {
                    if let Some(s) = self.host.world.entities[entity].sprite {
                        let mut ai = std::mem::take(&mut scene.ai);
                        ai.stare_at(scene, s, at, ticks, self.tick);
                        scene.ai = ai;
                    }
                }
                WorldOp::AlertPath { entity } => {
                    if let Some(s) = self.host.world.entities[entity].sprite {
                        let mut ai = std::mem::take(&mut scene.ai);
                        ai.switch_to_alert_path(scene, s);
                        scene.ai = ai;
                    }
                }
            }
        }
        // `DeclareAsCombatTrainer` (#214, `FUN_00579160`): soldier `+0x496 = 1` (the human
        // invulnerability byte, `Scene::on_npc_hit`) and `+0xa39 = 1` (no sword-stance steps, `ai`).
        for e in self.host.world.entities.iter().filter(|e| e.combat_trainer) {
            if let Some(s) = e.sprite {
                scene.actions.invulnerable.insert(s);
            }
        }
        for (gate, slot, value) in self.host.take_gate_flag_ops() {
            scene
                .world
                .patches
                .set_gate_flag(gate, slot, value, scene.nav.as_mut());
        }
        for target in self.host.take_target_take_ops() {
            scene.world.targets.toggle_take_target(target);
        }
        scene.repulsive_points = self
            .host
            .repulsive_points()
            .values()
            .map(|rp| (rp.pos, rp.radius, rp.strength, rp.kind))
            .collect();
    }

    /// `SetAIState` (#125) requests of this tick's handlers (and of the filters run during the
    /// scene step), applied to the AI after the handlers and before the next mirror refresh in
    /// [`Self::sync_ai`] (review B4).
    fn apply_ai_state_writes(&mut self, scene: &mut Scene) {
        for (e, state) in std::mem::take(&mut self.host.ai_state_writes) {
            let Some(s) = self.host.world.entities.get(e).and_then(|en| en.sprite) else { continue };
            let mut ai = std::mem::take(&mut scene.ai);
            if !ai.script_set_state(scene, s, state, self.tick) {
                self.host.diag(format!("SetAIState({e}, {state}): no AI"));
            }
            scene.ai = ai;
        }
    }

    /// Scrolls carried by NPCs (`AttachScrollToNPC`) are hidden; when the carrier goes down
    /// (dead / knocked out / tied, or removed) the scroll drops where it stands **[I]**.
    fn drop_carried_scrolls(&mut self, scene: &mut Scene) {
        let w = &mut self.host.world;
        for i in 0..w.entities.len() {
            let Some(se) = w.entities[i].carried_scroll else { continue };
            let carrier = &w.entities[i];
            let down = carrier.hs() || !carrier.present();
            let pos = carrier.pos;
            let slot = w.entities[se].slot;
            w.entities[se].pos = pos;
            scene.world.scrolls.place(slot, pos, down, &mut scene.sprites);
            if down {
                w.entities[i].carried_scroll = None;
            }
        }
    }

    /// Beggars (`crate::world::beggars`): tell the scene which NPCs hold a scroll
    /// (`AttachScrollToNPC`, `+0x500`) and mirror the scroll statuses a sale revealed into
    /// `GetScrollStatus` (#193).
    fn sync_beggars(&mut self, scene: &mut Scene) {
        let w = &mut self.host.world;
        for (scroll, status) in std::mem::take(&mut scene.world.beggars.script_sync) {
            if let Some(e) = w.slot_entity(EntityKind::Scroll, scroll) {
                w.entities[e].scroll_status = status as i32;
            }
        }
        // A hero took the scroll an NPC was holding (element `0xaf`): detach it (`+0x500 = 0`).
        for npc in std::mem::take(&mut scene.world.beggars.detached) {
            if let Some(e) = w.entity_of_sprite(npc) {
                w.entities[e].carried_scroll = None;
            }
        }
        let (mut holding, mut carried, mut held) = (Vec::new(), Vec::new(), Vec::new());
        for e in &w.entities {
            if let Some(se) = e.carried_scroll {
                carried.push(w.entities[se].slot);
                holding.extend(e.sprite);
                held.extend(e.sprite.map(|s| (s, w.entities[se].slot)));
            }
        }
        scene.world.beggars.holding = holding;
        scene.world.beggars.carried_scrolls = carried;
        scene.world.beggars.held = held;
    }

    /// Sound requests of the scripts since the last call (for `crate::audio`).
    pub fn take_sound_events(&mut self) -> Vec<SoundEvent> {
        std::mem::take(&mut self.host.sound_events)
    }

    /// Sync hero thefts and combat/KO/dead/tied states from `Scene::actions` into `EngineHost`.
    fn sync_actions(&mut self, scene: &mut Scene) {
        for (sprite, amount) in std::mem::take(&mut scene.actions.stolen) {
            if let Some(e) = self.host.world.entities.iter_mut().find(|e| e.sprite == Some(sprite)) {
                let taken = std::mem::take(&mut e.money);
                let delta = if taken > 0 { taken } else { amount };
                self.host.purse += delta;
                if delta != amount {
                    scene.actions.purse = scene.actions.purse.saturating_add(delta - amount);
                }
            } else {
                self.host.purse += amount;
            }
        }
        // Apply scene-side NPC money changes (beggar alms `-10`, soldier coin pickup `+10`)
        // before `sync_money_to_scene` pushes `e.money` back.
        for (sprite, delta) in std::mem::take(&mut scene.actions.npc_money_deltas) {
            if let Some(e) = self.host.world.entities.iter_mut().find(|e| e.sprite == Some(sprite)) {
                e.money = e.money.saturating_add(delta).max(0);
            }
        }
        let mut felled = Vec::new();
        for (ei, e) in self.host.world.entities.iter_mut().enumerate() {
            let Some(s) = e.sprite else { continue };
            if let Some(n) = scene.actions.npcs.get(&s) {
                match n.state {
                    crate::actions::NpcState::Dead => {
                        if !e.dead && !e.ko {
                            felled.push(ei);
                        }
                        e.dead = true;
                        e.ko = false;
                    }
                    crate::actions::NpcState::KnockedOut { .. } => {
                        if !e.ko {
                            felled.push(ei);
                        }
                        e.ko = true;
                    }
                    crate::actions::NpcState::Active => {
                        e.ko = false;
                        if e.scripted && (scene.npc_floored(s) || n.netted.is_some()) {
                            felled.push(ei);
                        }
                    }
                }
                e.tied = n.tied;
                // Properties 2 (life) and 3 (concussion) read the character (`FUN_00571fb0`).
                e.properties.insert(2, n.health);
                e.properties.insert(3, i32::from(n.ko_meter));
            } else if let Some(h) = scene.actions.heroes.get(&s) {
                e.properties.insert(2, h.health);
                e.properties.insert(3, i32::from(h.ko_meter));
                match h.state {
                    Some(crate::actions::NpcState::Dead) => {
                        e.dead = true;
                        e.ko = false;
                    }
                    Some(crate::actions::NpcState::KnockedOut { .. }) => {
                        e.ko = true;
                    }
                    Some(crate::actions::NpcState::Active) => {
                        e.ko = false;
                    }
                    None => {}
                }
                // Keep PC arrow count synced to script property 0 (`0x571ff4`).
                e.properties.insert(0, h.arrows() as i32);
            }
        }
        // A blow replaces whatever the script had the character doing: without this the body stood
        // up again for the rest of the sequence (S02's officer 109 and his waypoint gestures).
        for ei in felled {
            self.interrupt(ei);
        }
        let mut actions_to_sync = Vec::new();
        for (ei, e) in self.host.world.entities.iter_mut().enumerate() {
            let Some(s) = e.sprite else { continue };
            let Some(sp) = scene.sprites.get(s) else { continue };
            let crouched = scene.crouched(s);
            let mv_state = if let Some(m) = sp.motion.as_deref() {
                if m.is_moving() {
                    if crouched {
                        if m.running { 9 } else { 8 }
                    } else if m.running {
                        3
                    } else {
                        2
                    }
                } else if crouched {
                    10
                } else {
                    1
                }
            } else if let Some(m) = e.moving {
                let run = m.speed > super::host::WALK_SPEED;
                if crouched {
                    if run { 9 } else { 8 }
                } else if run {
                    3
                } else {
                    2
                }
            } else if crouched {
                10
            } else {
                1
            };
            if sp.motion.is_some() || e.moving.is_some() {
                e.action_state = mv_state;
            }
            let cur_act = if e.kind.is_pc() {
                scene
                    .actions
                    .heroes
                    .get(&s)
                    .and_then(|h| h.action())
                    .map(i32::from)
                    .or_else(|| e.anim.map(|a| a.id as i32))
                    .or_else(|| sp.motion.as_deref().filter(|m| m.is_moving()).map(|_| sp.anim as i32))
                    .unwrap_or(0)
            } else if let Some(a) = e.anim {
                a.id as i32
            } else if e.combat_trainer && e.moving.is_none() && !sp.motion.as_deref().is_some_and(|m| m.is_moving()) {
                // `sherwood.scb` `MakeRandomSwordTraining` starts a bout only while
                // `GetAction(trainer) == 54` (the sword stance); the trainer waits in it
                // **[inf: how Game.exe puts it there was not traced]**.
                i32::from(SPAR_STANCE)
            } else if sp.motion.as_deref().is_some_and(|m| m.is_moving()) {
                sp.anim as i32
            } else if sp.anim != crate::anim::ids::STAND {
                sp.anim as i32
            } else {
                0
            };
            actions_to_sync.push((ei, cur_act));
        }
        for (ei, act) in actions_to_sync {
            self.host.set_current_action(ei, act);
        }
    }

    /// Push script `e.money` back to `Scene::actions.npcs` so `SetProperty(_, 1, _)` /
    /// `ConfiscateMoney` stay visible to hero stealing, and push script PC arrow property 0 back
    /// to `Scene::actions.heroes`.
    fn sync_money_to_scene(&mut self, scene: &mut Scene) {
        let confiscated = std::mem::take(&mut self.host.confiscated_purse);
        if confiscated != 0 {
            scene.actions.purse = scene.actions.purse.saturating_add(confiscated);
        }
        // `SetProperty(_, 2 | 3, v)`: life / concussion of the character (`FUN_00572300`) [bin]. The
        // life is set as given (the Sheriff's duel life 250 is above his profile maximum) [inf].
        for (ei, k, v) in std::mem::take(&mut self.host.vital_writes) {
            let Some(s) = self.host.world.entities.get(ei).and_then(|e| e.sprite) else { continue };
            let ko = u16::try_from(v.clamp(0, 300)).unwrap_or(0);
            if let Some(n) = scene.actions.npcs.get_mut(&s) {
                if matches!(n.state, crate::actions::NpcState::Dead) {
                    continue;
                }
                if k == 2 {
                    n.health = v.max(1);
                } else {
                    n.ko_meter = ko;
                }
            } else if let Some(h) = scene.actions.heroes.get_mut(&s) {
                if matches!(h.state, Some(crate::actions::NpcState::Dead)) {
                    continue;
                }
                if k == 2 {
                    h.health = v.max(1);
                } else {
                    h.ko_meter = ko;
                }
            }
        }
        for e in &self.host.world.entities {
            if let Some(s) = e.sprite {
                if let Some(n) = scene.actions.npcs.get_mut(&s) {
                    n.money = e.money;
                }
                if let Some(h) = scene.actions.heroes.get_mut(&s)
                    && let Some(&v) = e.properties.get(&0)
                    && let Some(slot) = h
                        .stats
                        .as_ref()
                        .and_then(|st| st.slots.iter().position(|&id| id == 1))
                {
                    h.ammo[slot] = v.max(0) as u16;
                }
            }
        }
    }

    /// `ActionChange(new, previous)` (`FUN_00403190` ← `FUN_00464230` `0x4644f4`) [bin]: when a
    /// character's current element changes its action id (element `+0x24`; `0x11b` = 283 without
    /// one) and differs from the last one reported (`+0x10c`), the character's class runs
    /// `ActionChange` with P0 = new action, P1 = previous action, context = the character. An action
    /// id is the `.rhs` anim id (`notes/animation.md` §2), so the engine samples the sprite's
    /// action once per tick [inf: one report per tick; Game.exe reports at every element switch].
    /// Only classes with an `ActionChange` handler are sampled (the `+0x100` gate) [inf].
    /// Shipped uses: H07 Sheriff duel (flees at <= 150 health, msg 6), H07 Robin (first shot,
    /// bush), `hidden_pc*` bush exits (P0 = 137) in the Emb/Tac missions, H01 archers.
    fn action_changes(&mut self) {
        let n = self.host.world.entities.len();
        if self.actions.len() < n {
            self.actions.resize(n, None);
        }
        for e in 0..n {
            let Some(ci) = self.entity_class[e] else { continue };
            if self.vm.script.classes[ci].func("ActionChange").is_none() {
                continue;
            }
            let en = &self.host.world.entities[e];
            if en.sprite.is_none() || !en.present() {
                // Forget the last report while absent, so a re-activated character does not fire
                // `ActionChange(now, stale)` against an action from before it left (review R36 L1).
                self.actions[e] = None;
                continue;
            }
            // A standing character reports 0, as `GetAction` (#101) does: `sherwood.scb` tests
            // `GetAction(pc) != 0`, which would always hold if idle were 283 (`0x11b`, only
            // without any element, `0x578060`) **[inf]**.
            let now = self.host.current_action(e).and_then(|a| u16::try_from(a).ok()).unwrap_or(0);
            match self.actions[e].replace(now) {
                Some(prev) if prev != now => {
                    self.call(ci, "ActionChange", &[i32::from(now), i32::from(prev)], Some(e));
                }
                _ => {}
            }
        }
    }

    /// Guard/civilian AI (`crate::ai`): scripts that hold an NPC lock its AI, and NPCs that reached
    /// a scripted RAIL waypoint run its `ReachPoint`.
    /// Sprites of the NPCs with a `FilterAIEvent` handler, for the AI.
    fn sync_filtered(&self, scene: &mut Scene) {
        scene.ai.filtered = self.filter_entities.iter().filter_map(|&e| self.host.world.entities[e].sprite).collect();
    }

    fn sync_ai(&mut self, scene: &mut Scene) {
        self.sync_filtered(scene);
        for s in scene.ai.take_script_breaks() {
            if let Some(e) = self.host.world.entities.iter().position(|e| e.sprite == Some(s) && !e.ai_locked) {
                self.interrupt(e);
            }
        }
        for e in &self.host.world.entities {
            if let Some(s) = e.sprite {
                let able = e.present() && !e.dead && !e.ko && !e.tied;
                let held = e.ai_locked || e.scripted || e.moving.is_some() || !able;
                scene.ai.set_locked(s, held);
                let watch = match (held && able, e.ai_locked) {
                    (false, _) => None,
                    (true, true) if e.ai_lock_queues => Some(crate::ai::ScriptWatch::Queue),
                    (true, true) => Some(crate::ai::ScriptWatch::Drop),
                    // Walking in under a script: he reacts on arrival [eng: he may still be off the map].
                    (true, false) if e.moving.is_some() => Some(crate::ai::ScriptWatch::Walk),
                    (true, false) => Some(crate::ai::ScriptWatch::React),
                };
                scene.ai.set_script_watch(s, watch);
                scene.ai.set_invisible(s, e.invisible);
                if let Some(p) = e.path.map(usize::from).filter(|&p| scene.ai.patrol_path(s) != Some(p)) {
                    let mut ai = std::mem::take(&mut scene.ai);
                    ai.set_patrol_path(scene, s, p);
                    scene.ai = ai;
                }
            }
        }
        for (chief, man) in std::mem::take(&mut self.host.squad_changes) {
            let sprite = |e: usize| self.host.world.entities[e].sprite;
            let Some(c) = sprite(chief) else { continue };
            let mut ai = std::mem::take(&mut scene.ai);
            match man.map(sprite) {
                Some(Some(m)) => ai.add_subordinate(scene, c, m),
                Some(None) => {}
                None => ai.remove_subordinates(scene, c),
            }
            scene.ai = ai;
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

    /// Marian's listen (`0x496510` case 0x39, `crate::actions::disguise`): blipped civilians and
    /// soldiers within 750 iso px of her (`FUN_004a05f0`, no line of sight) are unblipped (vfunc
    /// +0x34) [bin].
    fn spy_unblips(&mut self, scene: &mut Scene) {
        for h in scene.take_spy_reveals() {
            let hp = scene.ai.point3(scene, h);
            for e in &mut self.host.world.entities {
                if !e.blipped || !e.present() || !matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian) {
                    continue;
                }
                let Some(si) = e.sprite else { continue };
                if crate::ai::perception::within_listen(hp, scene.ai.point3(scene, si), crate::actions::disguise::LISTEN_RANGE) {
                    e.blipped = false;
                }
            }
        }
    }

    /// Reveal blipped NPCs in line of sight of an active hero (`FUN_00487df5..0x487f06` ->
    /// `FUN_004a0a30`) [obs]. Evaluated every 16 ticks per NPC (`(actor_id + tick) % 16 == 0`);
    /// allied soldiers unblip at once (`vfunc +0x130 == 0` at `0x487e52`).
    fn update_hero_sight_unblips(&mut self, scene: &Scene) {
        if scene.level.forest {
            return;
        }
        let tick = self.tick as usize;
        let any_due = self.host.world.entities.iter().enumerate().any(|(ei, e)| {
            e.blipped
                && e.present()
                && matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian)
                && (ei + tick).is_multiple_of(16)
        });
        if !any_due {
            return;
        }
        let base_range: f32 = if scene.mission.mode & 6 != 0 { 300.0 } else { 400.0 };
        let cart_prisms: Vec<crate::ai::perception::Prism> = scene
            .world
            .carts
            .sight_obstacles()
            .iter()
            .map(crate::ai::perception::Prism::new)
            .collect();
        let difficulty = match scene.difficulty() {
            0 => 1.3,
            2 => 0.7,
            _ => 1.0,
        };
        let pc_eyes: Vec<([f32; 3], f32)> = self
            .host
            .world
            .pcs
            .iter()
            .filter_map(|&pi| {
                let pc = self.host.world.entities.get(pi)?;
                if !pc.present() || pc.dead || pc.ko {
                    return None;
                }
                let si = pc.sprite?;
                let sp = scene.sprites.get(si)?;
                // `0x487eba`: hidden heroes (including inside a closed building) do not reveal [bin].
                if sp.hidden || sp.motion.as_deref().is_some_and(|m| m.climb.inside) {
                    return None;
                }
                // `FUN_004a0a30`: 1.5x normally, 1.95x in lookout posture 0x10; x1.3 on Easy, x0.7 on
                // Hard [bin].
                let mult = if pc.posture == 0x10 { 1.95 } else { 1.5 };
                Some((scene.ai.eye_point(scene, si), mult * difficulty))
            })
            .collect();
        for (ei, e) in self.host.world.entities.iter_mut().enumerate() {
            if !e.blipped
                || !e.present()
                || !matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian)
                || !(ei + tick).is_multiple_of(16)
            {
                continue;
            }
            if e.kind == EntityKind::Soldier && e.ally {
                e.blipped = false;
                continue;
            }
            let Some(si) = e.sprite else { continue };
            // `0x487d81`: hidden NPCs (including inside a closed building) are not revealed [bin].
            if scene.sprites.get(si).is_none_or(|sp| {
                sp.hidden || sp.motion.as_deref().is_some_and(|m| m.climb.inside)
            }) {
                continue;
            }
            // `FUN_00488b80` case 0: an allied soldier who sees him reveals him as well [bin].
            if e.kind == EntityKind::Soldier && scene.ai.ally_sees(scene, si) {
                e.blipped = false;
                continue;
            }
            let target = scene.ai.eye_point(scene, si);
            let seen = pc_eyes.iter().any(|&(eye, mult)| {
                let dx = target[0] - eye[0];
                let dy = (target[1] - eye[1]) * crate::ai::perception::Y_STRETCH;
                let dz = target[2] - eye[2];
                let in_range = if dz >= 0.0 {
                    let r = base_range * mult;
                    dx * dx + dy * dy + dz * dz < r * r
                } else {
                    let r = (base_range - dz) * mult;
                    dx * dx + dy * dy < r * r
                };
                in_range
                    && crate::ai::perception::line_of_sight_if(
                        &scene.ai.prisms,
                        |k| scene.world.patches.is_obstacle_enabled(k),
                        &cart_prisms,
                        eye,
                        target,
                    )
            });
            if seen {
                e.blipped = false;
            }
        }
    }

    /// Positions the scene owns: heroes moved by the player (`Sprite::motion`), patrol walkers and
    /// delegated scripted moves. Finished delegated moves arrive here.
    fn sync_from_scene(&mut self, scene: &Scene) {
        let mut msgs = Vec::new();
        self.in_building.clear();
        let building_of = |a: Option<usize>| scene.nav.as_ref().and_then(|n| n.areas.get(a?)?.building);
        for (i, e) in self.host.world.entities.iter_mut().enumerate() {
            e.area_building = None;
            let Some(sp) = e.sprite.and_then(|s| scene.sprites.get(s)) else { continue };
            if let Some(m) = sp.motion.as_deref() {
                if m.climb.inside {
                    self.in_building.insert(i);
                }
                e.area_building = building_of(m.area);
                let delegated = e.moving.is_some_and(|m| m.delegated);
                if delegated || m.is_moving() || !e.scripted {
                    e.pos = m.pos;
                    e.dir = m.dir;
                    e.layer = m.layer;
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
        // World objects the scene owns: patch on/off (patch doors too), door state, cart positions.
        let w = &mut self.host.world;
        for (i, p) in w.patches.iter_mut().enumerate() {
            if i < scene.world.patches.patches.len() {
                p.active = scene.is_patch_active(i);
            }
        }
        for (i, g) in w.gates.iter_mut().enumerate() {
            if i < scene.world.patches.door_enabled.len() {
                g.activation = scene.is_gate_open(i);
            }
            if let Some(&flags) = scene.world.patches.door_flags.get(i) {
                g.flags = flags;
            }
        }
        for e in w.entities.iter_mut().filter(|e| e.kind == EntityKind::Cart) {
            if let Some(c) = scene.world.carts.carts.get(e.slot) {
                (e.pos, e.dir) = (c.pos, c.facing);
            }
        }
    }

    /// The player gave hero `sprite` a direct order: the sequences' steps for him are dropped
    /// ([`Player::drop_actor`]) and his scripted move / anim end where he stands, so the order is
    /// not undone by a delegated move's arrival or a later "return to duty" step.
    pub fn player_ordered(&mut self, sprite: usize) {
        let Some(e) = self.host.world.entities.iter().position(|en| en.sprite == Some(sprite)) else { return };
        if let Some(sp) = self.host.spars.remove(&e) {
            end_spar_opponent(&mut self.host, sp.opponent);
        }
        self.interrupt(e);
    }

    /// Entity `e` stops what the sequences had it doing: its steps still to come are dropped and
    /// its scripted move / anim end where it stands.
    fn interrupt(&mut self, e: usize) {
        self.player.drop_actor(&self.host, e);
        let en = &mut self.host.world.entities[e];
        en.moving = None;
        en.anim = None;
        en.scripted = false;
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

    /// NPCs the script only placed, turned or played a one-shot animation on, without `LockAI`,
    /// go back to their AI once [`Self::apply`] has pushed that state into the sprite. Game.exe
    /// has no separate "scripted" hold: an unlocked NPC is always driven by its AI **[I]**.
    /// Loop / freeze animations (sleeping, sitting, tied poses) and running moves keep the hold.
    fn release_idle_npcs(&mut self, scene: &Scene) {
        let tick = self.tick;
        for e in &mut self.host.world.entities {
            // PCs too (SCOT heroes and TOTO PCs): one the script placed (S01's untied merry men,
            // `SetActorLocation` + `Activate`) is the player's again **[I]**.
            if !matches!(e.kind, EntityKind::Soldier | EntityKind::Civilian | EntityKind::Pc | EntityKind::Hero)
                || !e.scripted
                || e.ai_locked
                || e.moving.is_some()
            {
                continue;
            }
            let idle = match e.anim {
                None => true,
                Some(a) if a.mode == AnimMode::Once => e.sprite.and_then(|s| scene.sprites.get(s)).is_some_and(|sp| {
                    let obj = sp.object();
                    let len = AnimTable::new(obj).group(obj, a.id, e.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g]));
                    tick >= a.start + len
                }),
                Some(_) => false,
            };
            if idle {
                e.release_to_ai();
                e.scripted = false;
            }
        }
    }

    /// Play the running sparring bouts ([`super::host::Spar`]): PC low strike 59 / 60, its duck
    /// 61 / 62, then a trainer strike 67..75, the idle fighter waiting in the sword stance (54).
    /// Animations only: nothing is dealt **[bin: turn order `FUN_0047dc00`; eng: timing]**.
    fn step_spars(&mut self, scene: &Scene) {
        let tick = self.tick;
        let pcs: Vec<usize> = self.host.spars.keys().copied().collect();
        for pc in pcs {
            let Some(mut sp) = self.host.spars.get(&pc).copied() else { continue };
            let ents = &self.host.world.entities;
            let fit = |e: usize| ents.get(e).is_some_and(|en| en.present() && !en.dead && !en.ko && en.moving.is_none());
            if !fit(pc) || !fit(sp.opponent) {
                self.host.spars.remove(&pc);
                end_spar_opponent(&mut self.host, sp.opponent);
                continue;
            }
            if tick < sp.until {
                continue;
            }
            let len = |host: &super::host::EngineHost, e: usize, id: u16| -> u64 {
                let en = &host.world.entities[e];
                en.sprite.and_then(|s| scene.sprites.get(s)).map_or(0, |spr| {
                    let obj = spr.object();
                    AnimTable::new(obj).group(obj, id, en.dir).map_or(0, |g| anim::group_ticks(&obj.groups[g]))
                })
            };
            for (a, b) in [(pc, sp.opponent), (sp.opponent, pc)] {
                let (pa, pb) = (self.host.world.entities[a].pos, self.host.world.entities[b].pos);
                if pa != pb {
                    self.host.world.entities[a].dir = anim::dir_from_vector(pb.0 - pa.0, pb.1 - pa.1);
                }
            }
            let (actor, id) = match sp.phase {
                0 => {
                    sp.strike = if self.host.random(2) == 0 { 59 } else { 60 };
                    (pc, sp.strike)
                }
                1 => (pc, sp.strike + 2),
                _ => {
                    let usable: Vec<u16> = (67..=75).filter(|&id| len(&self.host, sp.opponent, id) > 0).collect();
                    let pick = if usable.is_empty() { 0 } else { usable[self.host.random(usable.len() as i32) as usize] };
                    (sp.opponent, pick)
                }
            };
            sp.phase = (sp.phase + 1) % 3;
            let n = if id == 0 { 0 } else { len(&self.host, actor, id) };
            let idle = if actor == pc { sp.opponent } else { pc };
            for (e, play) in [(actor, (n > 0).then_some(id)), (idle, None)] {
                let stance = (len(&self.host, e, SPAR_STANCE) > 0).then_some(SPAR_STANCE);
                let en = &mut self.host.world.entities[e];
                en.scripted = true;
                en.anim = match play {
                    Some(id) => Some(AnimState { id, start: tick, mode: AnimMode::Once }),
                    None => stance.map(|id| AnimState { id, start: tick, mode: AnimMode::Loop }),
                };
            }
            sp.until = tick + n.max(TURN_PAUSE_TICKS);
            self.host.spars.insert(pc, sp);
        }
    }

    /// Push entity state (visibility, scripted position/facing/animation) into the scene sprites.
    pub fn apply(&self, scene: &mut Scene) {
        for e in self.host.world.entities.iter().filter(|e| e.kind == EntityKind::Cart) {
            scene.set_cart_active(e.slot, e.active && !e.removed);
        }
        for e in self.host.world.entities.iter().filter(|e| e.kind == EntityKind::Target) {
            scene.world.targets.set_active(e.slot, e.present());
            // Keep `#247 TransformHandleTargetToTakeTarget` flag toggle in sync across save/load.
            if e.take_target
                && let Some(t) = scene.world.targets.targets.get(e.slot)
                && t.flags & crate::world::TARGET_FLAG_TAKE == 0
                && t.flags & crate::world::TARGET_FLAG_SEARCH != 0
            {
                scene.world.targets.toggle_take_target(e.slot);
            }
        }
        for (ei, e) in self.host.world.entities.iter().enumerate() {
            let Some(si) = e.sprite else { continue };
            if si >= scene.sprites.len() {
                continue;
            }
            if e.kind == EntityKind::Patch {
                // `world::PatchSystem` draws present patches (on/off groups); scripts only hide them.
                // Note: `SetInvisible` (`#180`, `actor+0x23e`) is AI stealth (`0x489021`), NOT sprite hidden!
                if !e.present() {
                    scene.sprites[si].hidden = true;
                }
                continue;
            }
            let carried = self.host.carried_corpses().values().any(|&c| c == ei);
            let picked = e.kind == EntityKind::Bonus && self.host.is_bonus_picked_up(ei);
            // `SetInvisible` (`#180`, `BYTE [actor+0x23e]`) only hides the character from AI sight
            // checks (`0x489021`), never from rendering (e.g. H07_Not_MK disguises Robin Hood and
            // the competing archer with `SetInvisible(..., 1)` during the archery contest).
            // A character inside a building interior (`crate::climb`, `climb.inside`) stays hidden:
            // Game.exe gives it no visibility while its area is a building (bit 13, `FUN_00489680`).
            let inside = scene.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside);
            let absent = !e.present() || carried || picked;
            scene.sprites[si].hidden = absent || inside || scene.ai.has_left_map(si);
            if absent {
                scene.script_absent.insert(si);
            } else {
                scene.script_absent.remove(&si);
            }
            scene.set_blipped(si, e.blipped);
            let sp = &mut scene.sprites[si];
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
            id = self.host.resolve_anim(ei, id);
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
        // Present patches: `world::PatchSystem` redraws them (idempotent; restores a re-activated one).
        for (i, p) in self.host.world.patches.iter().enumerate() {
            if p.entity.is_some_and(|e| self.host.world.entities[e].present()) {
                scene.set_patch_anim_active(i, p.anim_active);
            }
        }
    }

    pub fn serialize_private_state(&self, w: &mut crate::save::codec::BinWriter) {
        w.vec(&self.occupancy, |w, set| w.btree_set(set, |w, &v| w.usize(v)));
        w.opt(self.popup_shown.as_ref(), |w, &(a, b)| {
            w.u64(a);
            w.u64(b);
        });
        w.bool(self.started);
        w.vec(&self.actions, |w, a| w.opt(a.as_ref(), |w, &v| w.u16(v)));
        w.bool(self.finalized);
        // Sparring bouts (round 44), appended last so older saves — which end here — still load
        // **[eng]**.
        w.btree_map(&self.host.spars, |w, &pc| w.usize(pc), |w, s| {
            w.usize(s.opponent);
            w.u8(s.phase);
            w.u64(s.until);
            w.u16(s.strike);
        });
    }

    pub fn restore_private_state(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        self.occupancy = r.vec(|r| r.btree_set(|r| r.usize()))?;
        self.popup_shown = r.opt(|r| Ok((r.u64()?, r.u64()?)))?;
        self.started = r.bool()?;
        self.actions = r.vec(|r| r.opt(|r| r.u16()))?;
        self.finalized = r.bool()?;
        self.host.spars = if r.remaining() > 0 {
            r.btree_map(
                |r| r.usize(),
                |r| {
                    Ok(super::host::Spar {
                        opponent: r.usize()?,
                        phase: r.u8()?,
                        until: r.u64()?,
                        strike: r.u16()?,
                    })
                },
            )?
        } else {
            Default::default()
        };
        Ok(())
    }
}

/// Sword-stance order / animation (54) of a fighter waiting for his turn (`FUN_0047dc00`) [bin].
pub(crate) const SPAR_STANCE: u16 = 54;
/// Shortest step of a sparring exchange when an animation is missing **[eng]**.
const TURN_PAUSE_TICKS: u64 = 8;

/// A bout with `opponent` ended: unless another PC still spars with him, the trainer leaves his
/// scripted stance and goes back to his AI (`release_idle_npcs`).
pub(crate) fn end_spar_opponent(host: &mut super::host::EngineHost, opponent: usize) {
    if host.spars.values().any(|s| s.opponent == opponent) {
        return;
    }
    if let Some(en) = host.world.entities.get_mut(opponent) {
        en.anim = None;
    }
}
