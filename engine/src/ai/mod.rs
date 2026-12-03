//! Guard and civilian AI: RAIL patrols, perception (sight cone, line of sight, hearing, suspicion
//! meter) and alert states (`notes/ai.md` lists the Game.exe addresses and what is inferred).
//!
//! The AI owns the movement of mission NPCs (OILE civilians, BORG soldiers, TOTO PCs). Each one
//! gets an [`orders::Mover`] (the patrol stand-in `Sprite::walk` is dropped), so scripted moves of
//! NPCs also go through the pathfinder (`ScriptRuntime::delegate_moves`). Scripts take an NPC over
//! with `LockAI` / `Freeze` / scripted moves: the runtime marks it with [`Ai::set_locked`] and the AI
//! leaves it alone (substate `SCRIPT-DRIVEN`) until it is released, then sends it back to its route.
//!
//! States follow the game's `(main, substate)` pairs (`FUN_0041c130` names): main 1 DEFAULT,
//! 2 WONDERING, 3 SEEKING, 4 ATTACKING; substates in [`sub`].

pub mod overlay;
pub mod perception;
pub mod rail;

use crate::anim::{AnimTable, dir_from_vector};
use crate::formats::actors::ActorKind;
use crate::nav::{NavMesh, Vec2};
use crate::orders::Mover;
use crate::scene::{Scene, SpriteKind};
use perception::{EYE_STANDING, HALF_ANGLE, Materials, Prism, TARGET_HEIGHT, View, Y_STRETCH};
use rail::{Cmd, Cursor, Program, RailPoint};
use std::collections::{HashMap, VecDeque};

/// Substate codes (names from the state-name table, `FUN_0041c130`).
pub mod sub {
    pub const GOTOROUTE: u8 = 0x09;
    pub const ONPOST: u8 = 0x0b;
    pub const ONPOST_LOOKING_SIDEWARDS: u8 = 0x0c;
    pub const ENROUTE: u8 = 0x0d;
    pub const SCRIPT_DRIVEN: u8 = 0x0e;
    pub const LOOKING_SHADOW: u8 = 0x19;
    pub const WONDERING_WATCHING: u8 = 0x1d;
    pub const WONDERING_LOOKING_1: u8 = 0x1e;
    pub const WONDERING_LOOKING_2: u8 = 0x20;
    pub const WONDERING_LOOKING_3: u8 = 0x22;
    pub const CIVILIAN_ADMIRING_HERO: u8 = 0x3b;
    pub const SEEKPOINT: u8 = 0x49;
    pub const SEEKPOINT_WATCHING: u8 = 0x4a;
    pub const SEEKING_COMBAT_ALERT: u8 = 0x8c;
    pub const SEEKING_COMBAT_ALERT_REACTIONTIME: u8 = 0x8d;
    pub const ATTACKING_REACTIONTIME_TURNING: u8 = 0x98;
    pub const ATTACKING_REACTIONTIME: u8 = 0x99;
    pub const RUNNING_TO_ENEMY: u8 = 0x9b;
    pub const SWORDFIGHT: u8 = 0xa0;
    pub const SEEKING_HEARDSTEPS_PRE_REACTIONTIME: u8 = 0xf8;

    /// Short name for the overlay.
    pub fn name(s: u8) -> &'static str {
        match s {
            GOTOROUTE => "GOTOROUTE",
            ONPOST => "ONPOST",
            ONPOST_LOOKING_SIDEWARDS => "ONPOST-LOOKING",
            ENROUTE => "ENROUTE",
            SCRIPT_DRIVEN => "SCRIPT-DRIVEN",
            LOOKING_SHADOW => "LOOKING-SHADOW",
            WONDERING_WATCHING => "WONDERING-WATCHING",
            WONDERING_LOOKING_1 | WONDERING_LOOKING_2 | WONDERING_LOOKING_3 => "WONDERING-LOOKING",
            CIVILIAN_ADMIRING_HERO => "ADMIRING-HERO",
            SEEKPOINT => "SEEKPOINT",
            SEEKPOINT_WATCHING => "SEEKPOINT-WATCHING",
            SEEKING_COMBAT_ALERT => "COMBAT-ALERT",
            SEEKING_COMBAT_ALERT_REACTIONTIME => "COMBAT-ALERT-RT",
            ATTACKING_REACTIONTIME_TURNING => "REACTIONTIME-TURNING",
            ATTACKING_REACTIONTIME => "REACTIONTIME",
            RUNNING_TO_ENEMY => "RUNNING-TO-ENEMY",
            SWORDFIGHT => "SWORDFIGHT",
            SEEKING_HEARDSTEPS_PRE_REACTIONTIME => "HEARDSTEPS",
            _ => "?",
        }
    }
}

/// Main states (`vfunc+0x10(main, sub)`).
pub mod main_state {
    pub const DEFAULT: u8 = 1;
    pub const WONDERING: u8 = 2;
    pub const SEEKING: u8 = 3;
    pub const ATTACKING: u8 = 4;
}
use main_state::*;

/// Suspicion meter thresholds (`FUN_00488f60`): crossing 100 = `EVENT-SEES-SHADOW`, 1000 = `EVENT-VIEW`.
pub const METER_SHADOW: f32 = 100.0;
pub const METER_VIEW: f32 = 1000.0;
/// Range of the view cone by lighting (`FUN_004c1ab0`: 400, fog/night 300).
pub const RANGE_DAY: f32 = 400.0;
pub const RANGE_DARK: f32 = 300.0;
/// Tracking a target: half angle × 0.7, range × 1.4 (view modes 6/7, `FUN_00486fa0`).
pub const TRACK_ANGLE: f32 = 0.7;
pub const TRACK_RANGE: f32 = 1.4;
/// Head turn of `LookLeft` / `LookRight` (view modes 2 / 3): ∓0.785 rad.
pub const LOOK_SIDE: f32 = 0.785;
/// Radius of a call for help **[inf: `FUN_00439cb0(pos, 100)` call seen; the radius used here is 300]**.
pub const CALL_RADIUS: f32 = 300.0;
/// Distance at which a chasing guard has reached the hero **[inf]** (combat starts there).
pub const CONTACT: f32 = 40.0;

/// What the AI reports to the rest of the engine; cleared at the start of every [`Ai::step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AiEvent {
    /// An NPC arrived at a RAIL waypoint that has a script (`ReachPoint` handler).
    ReachPoint { sprite: usize, path: usize, wp: usize },
    /// The suspicion meter of `npc` reached `EVENT-VIEW` for `hero`.
    Detected { npc: usize, hero: usize },
    /// `npc` calls for help at map point `pos` (squad and nearby soldiers react).
    Alert { npc: usize, pos: Vec2 },
    /// A chasing guard got within [`CONTACT`] of the hero: combat hook.
    ReachedHero { npc: usize, hero: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Enemy soldier: perceives heroes, alerts, chases.
    Guard,
    /// Allied soldier or extra PC: patrols only.
    Friendly,
    /// Civilian: patrols, notices heroes (admires them) without hostility.
    Civilian,
}

/// One AI-driven character.
#[derive(Debug, Clone)]
pub struct Npc {
    /// Index into `Scene::sprites` and `Scene::actors`.
    pub sprite: usize,
    pub actor: usize,
    pub role: Role,
    /// Friends that react to this NPC's calls (BORG `squad`, as NPC indices).
    pub squad: Vec<usize>,
    pub path: Option<usize>,
    pub path2: Option<usize>,
    pub cursor: Cursor,
    pub main: u8,
    pub sub: u8,
    /// Tick at which the current timed substate / wait ends.
    pub until: u64,
    /// Waypoint commands still to run, and how far the cursor moves when they are done (1, or 2 after `Skip`, 0 after `Goto`).
    pub prog: VecDeque<Cmd>,
    pub advance: u8,
    /// Stands guard (`Post`, or no path): home position and facing.
    pub posted: bool,
    pub home: (Vec2, u8),
    pub running: bool,
    /// Head angle relative to the body (radians, + = clockwise).
    pub head: f32,
    pub tracking: bool,
    /// Suspicion meter (`EVENT-VIEW` at 1000) and the last visibility score (0..1, overlay).
    pub meter: f32,
    pub score: f32,
    pub idle_ticks: u32,
    pub target: Option<usize>,
    pub last_seen: Vec2,
    pub lost: u32,
    pub heard: bool,
    pub goal: Option<Vec2>,
    pub next_repath: u64,
    pub locked: bool,
    pub fails: u32,
    pub contact: bool,
}

/// All AI state of a scene.
#[derive(Debug, Clone)]
pub struct Ai {
    pub enabled: bool,
    /// Perception on (sight, hearing, meters); off = patrols only.
    pub perception: bool,
    pub npcs: Vec<Npc>,
    pub rails: Vec<Vec<RailPoint>>,
    pub prisms: Vec<Prism>,
    /// Walk area → WOAW projection obstacle the characters on it stand on (`sight_area`).
    pub area_prism: HashMap<usize, usize>,
    pub materials: Materials,
    pub range: f32,
    pub forest: bool,
    pub events: Vec<AiEvent>,
    rng: u32,
    sprite_npc: HashMap<usize, usize>,
}

impl Default for Ai {
    fn default() -> Ai {
        Ai {
            enabled: false,
            perception: false,
            npcs: Vec::new(),
            rails: Vec::new(),
            prisms: Vec::new(),
            area_prism: HashMap::new(),
            materials: Materials::default(),
            range: RANGE_DAY,
            forest: false,
            events: Vec::new(),
            rng: 1,
            sprite_npc: HashMap::new(),
        }
    }
}

/// Visibility factor `V` of a hero for enemies (profile `+0x92` forest / `+0x90` town).
pub fn hero_visibility(label: &str, forest: bool) -> f32 {
    let l = label.to_ascii_lowercase();
    let (f, t) = if l.starts_with("will") {
        (200.0, 200.0)
    } else if l.starts_with("friar") || l.starts_with("tuck") || l.starts_with("lady") || l.starts_with("marian") {
        (50.0, 100.0)
    } else if l.starts_with("robin") {
        (100.0, 80.0)
    } else {
        (100.0, 100.0)
    };
    if forest { f } else { t }
}

impl Ai {
    /// Take over the NPCs of a freshly loaded scene (`rhm` = the mission file for RAIL programs).
    pub fn attach(scene: &mut Scene, rhm: &[u8]) -> Ai {
        let mut ai = Ai {
            enabled: true,
            perception: true,
            rails: rail::read_rails(rhm).unwrap_or_default(),
            prisms: scene.level.obstacles.iter().map(Prism::new).collect(),
            materials: Materials::new(&scene.level),
            range: if scene.mission.mode & 6 != 0 { RANGE_DARK } else { RANGE_DAY },
            forest: scene.level.forest,
            rng: scene.mission_name.bytes().fold(0x1234_5678u32, |h, b| h.rotate_left(5) ^ b as u32) | 1,
            ..Ai::default()
        };
        ai.area_prism = area_prisms(scene, &ai.prisms);
        // Bind actors to sprites like `script::world::World::from_scene` (BOYZ chunk order, same position).
        let mut used = vec![false; scene.sprites.len()];
        let mut borg_npc: HashMap<usize, usize> = HashMap::new();
        let order: Vec<ActorKind> = scene
            .mission
            .actor_chunks
            .iter()
            .filter_map(|c| match c.tag.as_str() {
                "OILE" => Some(ActorKind::Civilian),
                "TOTO" => Some(ActorKind::Pc),
                "BORG" => Some(ActorKind::Soldier),
                _ => None,
            })
            .collect();
        for k in order {
            for (ai_i, a) in scene.actors.iter().enumerate().filter(|(_, a)| a.kind == k) {
                let pos = (a.x as i32, a.y as i32);
                let Some(si) = (0..scene.sprites.len())
                    .find(|&i| !used[i] && scene.sprites[i].kind == SpriteKind::Actor && scene.sprites[i].pos == pos)
                else {
                    continue;
                };
                used[si] = true;
                let role = match a.kind {
                    ActorKind::Soldier if !a.ally => Role::Guard,
                    ActorKind::Civilian => Role::Civilian,
                    _ => Role::Friendly,
                };
                let valid = |p: Option<u16>| p.map(|p| p as usize).filter(|&p| ai.rails.get(p).is_some_and(|r| !r.is_empty()));
                if a.kind == ActorKind::Soldier {
                    borg_npc.insert(a.index, ai.npcs.len());
                }
                ai.npcs.push(Npc {
                    sprite: si,
                    actor: ai_i,
                    role,
                    squad: Vec::new(),
                    path: valid(a.path),
                    path2: valid(a.path2),
                    cursor: Cursor::new(0),
                    main: DEFAULT,
                    sub: sub::ONPOST,
                    until: 0,
                    prog: VecDeque::new(),
                    advance: 1,
                    posted: false,
                    home: ((a.x as f32, a.y as f32), a.facing),
                    running: false,
                    head: 0.0,
                    tracking: false,
                    meter: 0.0,
                    score: 0.0,
                    idle_ticks: 0,
                    target: None,
                    last_seen: (0.0, 0.0),
                    lost: 0,
                    heard: false,
                    goal: None,
                    next_repath: 0,
                    locked: false,
                    fails: 0,
                    contact: false,
                });
            }
        }
        for n in &mut ai.npcs {
            n.squad = scene.actors[n.actor].squad.iter().filter_map(|b| borg_npc.get(&(*b as usize)).copied()).collect();
        }
        for (i, n) in ai.npcs.iter_mut().enumerate() {
            ai.sprite_npc.insert(n.sprite, i);
            let a = &scene.actors[n.actor];
            let s = &mut scene.sprites[n.sprite];
            let p = (a.x as f32, a.y as f32);
            let area = scene.nav.as_ref().and_then(|nv| nv.area_of(p, a.area as i32, a.layer).or_else(|| nv.resolve(p, Some(a.layer), 32).map(|r| r.0)));
            let layer = area.and_then(|ar| scene.nav.as_ref().map(|nv| nv.areas[ar].layer)).unwrap_or(a.layer);
            let obj = &s.rhs.objects[s.object];
            let anim = crate::scene::initial_anim(obj, a.action).unwrap_or(s.anim);
            let table = AnimTable::new(obj);
            let group = table.group(obj, anim, a.facing).unwrap_or(s.group);
            s.walk = None;
            s.anim = anim;
            s.group = group;
            s.motion = Some(Box::new(Mover::new(p, area, layer, a.facing, anim, group)));
            match n.path {
                Some(path) => {
                    let pts = &ai.rails[path];
                    let near = (0..pts.len())
                        .min_by(|&i, &j| dist(pts[i].pos, p).total_cmp(&dist(pts[j].pos, p)))
                        .unwrap_or(0);
                    n.cursor = Cursor::new(near);
                    n.sub = sub::GOTOROUTE;
                }
                None => n.posted = true,
            }
        }
        ai
    }

    /// NPC index of a sprite.
    pub fn npc_of(&self, sprite: usize) -> Option<usize> {
        self.sprite_npc.get(&sprite).copied()
    }

    /// Scripts hold this sprite (`LockAI`, `Freeze`, scripted moves/positions, removed, dead …).
    pub fn set_locked(&mut self, sprite: usize, locked: bool) {
        if let Some(&i) = self.sprite_npc.get(&sprite) {
            self.npcs[i].locked = locked;
        }
    }

    fn roll(&mut self) -> u8 {
        // `rand() % 100 + 1` (`FUN_00419c50`); an LCG stands in for the CRT rand.
        self.rng = self.rng.wrapping_mul(214_013).wrapping_add(2_531_011);
        ((self.rng >> 16) % 100 + 1) as u8
    }

    /// 3D point of a sprite's feet (`FUN_0055f290`: lifted onto its projection obstacle).
    pub fn point3(&self, scene: &Scene, si: usize) -> [f32; 3] {
        let s = &scene.sprites[si];
        let (pos, area) = match s.motion.as_deref() {
            Some(m) => (m.pos, m.area),
            None => ((s.pos.0 as f32, s.pos.1 as f32), None),
        };
        match area.and_then(|a| self.area_prism.get(&a)) {
            Some(&p) => self.prisms[p].lift(pos),
            None => [pos.0, pos.1, 0.0],
        }
    }

    /// The current view of NPC `i`.
    pub fn view(&self, scene: &Scene, i: usize) -> View {
        let n = &self.npcs[i];
        let f = self.point3(scene, n.sprite);
        let dir = scene.sprites[n.sprite].motion.as_deref().map_or(0, |m| m.dir);
        let (half, range) = if n.tracking { (HALF_ANGLE * TRACK_ANGLE, self.range * TRACK_RANGE) } else { (HALF_ANGLE, self.range) };
        View {
            eye: [f[0], f[1], f[2] + EYE_STANDING],
            angle: dir as f32 * std::f32::consts::TAU / 16.0 + n.head,
            half_angle: half,
            range,
        }
    }

    /// Visibility score (0..1) of hero sprite `h` for NPC `i` (`FUN_00489680` geometry + `FUN_00489d00`).
    pub fn visibility(&self, scene: &Scene, i: usize, h: usize) -> f32 {
        let v = self.view(scene, i);
        let t = self.point3(scene, h);
        match v.sees_point(&self.prisms, [t[0], t[1], t[2] + TARGET_HEIGHT]) {
            Some(d) => perception::distance_score(d, v.range),
            None => 0.0,
        }
    }

    /// One 40 ms tick, before the movers step (`tick` = the clock after this step).
    pub fn step(&mut self, scene: &mut Scene, tick: u64) {
        self.events.clear();
        if !self.enabled || scene.nav.is_none() {
            return;
        }
        let heroes: Vec<usize> =
            (0..scene.sprites.len()).filter(|&i| scene.sprites[i].kind == SpriteKind::Hero && !scene.sprites[i].hidden).collect();
        for i in 0..self.npcs.len() {
            let si = self.npcs[i].sprite;
            if scene.sprites[si].hidden {
                continue;
            }
            if self.npcs[i].locked {
                if self.npcs[i].sub != sub::SCRIPT_DRIVEN {
                    let n = &mut self.npcs[i];
                    (n.sub, n.main, n.prog, n.goal, n.tracking, n.head) = (sub::SCRIPT_DRIVEN, DEFAULT, VecDeque::new(), None, false, 0.0);
                }
                continue;
            }
            if self.npcs[i].sub == sub::SCRIPT_DRIVEN {
                self.resume(scene, i);
            }
            if self.perception && self.npcs[i].role != Role::Friendly {
                self.perceive(scene, i, &heroes, tick);
            }
            self.behave(scene, i, tick);
        }
    }

    // ------------------------------------------------------------------ perception

    fn perceive(&mut self, scene: &mut Scene, i: usize, heroes: &[usize], tick: u64) {
        let role = self.npcs[i].role;
        let period = if role == Role::Guard { 2 } else { 16 };
        if (tick + i as u64).is_multiple_of(period) {
            let mut input = 0.0;
            let mut best: Option<(f32, usize)> = None;
            for &h in heroes {
                let score = self.visibility(scene, i, h);
                if score <= 0.0 {
                    continue;
                }
                let hs = &scene.sprites[h];
                let mv = hs.motion.as_deref();
                let mult = match mv {
                    Some(m) if m.is_moving() && m.running => 20.0,
                    Some(m) if m.is_moving() => 3.0,
                    _ => 1.0,
                };
                let vis = hero_visibility(&hs.label, self.forest);
                let value = if role == Role::Guard { (vis * 2.0 * score * mult / 100.0).floor() } else { (16.0 * score * mult * vis / 100.0).floor() };
                input += value;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, h));
                }
            }
            let n = &mut self.npcs[i];
            n.score = best.map_or(0.0, |b| b.0);
            if let Some((_, h)) = best {
                let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
                // Seeking / attacking soldiers react at once (`FUN_00488f60`: state > 2).
                if role == Role::Guard && n.main >= SEEKING {
                    n.last_seen = hp;
                    n.lost = 0;
                    if n.main == SEEKING || n.target.is_none() {
                        self.on_view(scene, i, h, tick);
                    }
                    return;
                }
                let before = n.meter;
                n.meter += input;
                n.idle_ticks = 0;
                if n.meter >= METER_VIEW {
                    n.meter = 0.0;
                    self.on_view(scene, i, h, tick);
                } else if role == Role::Guard && before < METER_SHADOW && n.meter >= METER_SHADOW {
                    self.on_shadow(scene, i, hp, tick);
                }
            }
        }
        // Decay: 1 per 20 ticks without input.
        let n = &mut self.npcs[i];
        n.idle_ticks += 1;
        if n.idle_ticks >= 20 {
            n.idle_ticks = 0;
            n.meter = (n.meter - 1.0).max(0.0);
        }
        // Hearing (guards only, every 3 ticks, `FUN_0048cec0`).
        if role == Role::Guard && tick.is_multiple_of(3) && self.npcs[i].main != ATTACKING {
            let me = self.point3(scene, self.npcs[i].sprite);
            let mut heard = None;
            for &h in heroes {
                let Some(m) = scene.sprites[h].motion.as_deref() else { continue };
                let p = self.point3(scene, h);
                let r = perception::walk_noise(m.is_moving(), m.running, self.materials.at((p[0], p[1])));
                if perception::hear(me, p, r, 0.0) > 0.0 {
                    heard = Some(m.pos);
                }
            }
            let rising = heard.is_some() && !self.npcs[i].heard;
            self.npcs[i].heard = heard.is_some();
            if rising && self.npcs[i].main == DEFAULT {
                self.on_hear(scene, i, heard.unwrap(), tick);
            }
        }
    }

    fn on_shadow(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        if self.npcs[i].main != DEFAULT {
            return;
        }
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.set(i, DEFAULT, sub::LOOKING_SHADOW, tick + 10);
    }

    fn on_hear(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.npcs[i].last_seen = at;
        self.set(i, SEEKING, sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME, tick + 60);
    }

    fn on_view(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
        self.events.push(AiEvent::Detected { npc: i, hero: h });
        let me = self.pos(scene, i);
        if self.npcs[i].role == Role::Civilian {
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            self.set(i, WONDERING, sub::CIVILIAN_ADMIRING_HERO, tick + 50);
            return;
        }
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.tracking, n.head, n.contact) = (Some(h), hp, 0, true, 0.0, false);
        self.halt(scene, i);
        self.face_point(scene, i, hp);
        if dist(me, hp) < 50.0 {
            self.set(i, ATTACKING, sub::ATTACKING_REACTIONTIME, tick + 5);
        } else {
            self.set(i, ATTACKING, sub::ATTACKING_REACTIONTIME_TURNING, tick + 20);
        }
        self.call_help(scene, i, hp, tick);
    }

    /// Squad and enemy soldiers within [`CALL_RADIUS`] run to `at` (`EVENT-CALL-COMBAT-ALERT`).
    fn call_help(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.events.push(AiEvent::Alert { npc: i, pos: at });
        let me = self.pos(scene, i);
        for j in 0..self.npcs.len() {
            let o = &self.npcs[j];
            if j == i || o.role != Role::Guard || o.locked || o.main >= SEEKING || scene.sprites[o.sprite].hidden {
                continue;
            }
            if self.npcs[i].squad.contains(&j) || dist(self.pos(scene, j), me) <= CALL_RADIUS {
                self.halt(scene, j);
                self.face_point(scene, j, at);
                self.npcs[j].last_seen = at;
                self.set(j, SEEKING, sub::SEEKING_COMBAT_ALERT_REACTIONTIME, tick + 10);
            }
        }
    }

    // ------------------------------------------------------------------ behaviour

    fn set(&mut self, i: usize, main: u8, s: u8, until: u64) {
        let n = &mut self.npcs[i];
        (n.main, n.sub, n.until) = (main, s, until);
    }

    fn behave(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let n = &self.npcs[i];
        let timed_out = tick >= n.until;
        let arrived = !self.moving(scene, i);
        match n.sub {
            sub::GOTOROUTE | sub::ENROUTE => {
                if n.goal.is_none() {
                    self.head_to_waypoint(scene, i);
                } else if arrived {
                    self.npcs[i].goal = None;
                    self.at_waypoint(scene, i, tick);
                }
            }
            sub::ONPOST | sub::ONPOST_LOOKING_SIDEWARDS => {
                if timed_out {
                    self.npcs[i].head = 0.0;
                    if self.npcs[i].prog.is_empty() && self.npcs[i].posted {
                        self.npcs[i].sub = sub::ONPOST;
                    } else {
                        self.run_program(scene, i, tick);
                    }
                }
            }
            sub::LOOKING_SHADOW | sub::CIVILIAN_ADMIRING_HERO | sub::WONDERING_WATCHING => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
            sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME | sub::SEEKING_COMBAT_ALERT_REACTIONTIME => {
                if timed_out {
                    let (at, run) = (self.npcs[i].last_seen, n.sub == sub::SEEKING_COMBAT_ALERT_REACTIONTIME);
                    let s = if run { sub::SEEKING_COMBAT_ALERT } else { sub::SEEKPOINT };
                    self.set(i, SEEKING, s, u64::MAX);
                    if !self.go(scene, i, at, run) {
                        self.search(i, tick);
                    }
                }
            }
            sub::SEEKPOINT | sub::SEEKING_COMBAT_ALERT => {
                if arrived {
                    self.search(i, tick);
                }
            }
            sub::SEEKPOINT_WATCHING | sub::WONDERING_LOOKING_1 | sub::WONDERING_LOOKING_2 | sub::WONDERING_LOOKING_3 => {
                if timed_out {
                    let next = match n.sub {
                        sub::SEEKPOINT_WATCHING => Some((sub::WONDERING_LOOKING_1, -LOOK_SIDE)),
                        sub::WONDERING_LOOKING_1 => Some((sub::WONDERING_LOOKING_2, LOOK_SIDE)),
                        sub::WONDERING_LOOKING_2 => Some((sub::WONDERING_LOOKING_3, 0.0)),
                        _ => None,
                    };
                    match next {
                        Some((s, head)) => {
                            self.npcs[i].head = head;
                            self.set(i, SEEKING, s, tick + 25);
                        }
                        None => {
                            let n = &mut self.npcs[i];
                            (n.head, n.tracking, n.target) = (0.0, false, None);
                            self.resume(scene, i);
                        }
                    }
                }
            }
            sub::ATTACKING_REACTIONTIME | sub::ATTACKING_REACTIONTIME_TURNING => {
                if timed_out {
                    self.set(i, ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX);
                    self.npcs[i].next_repath = 0;
                }
            }
            sub::RUNNING_TO_ENEMY | sub::SWORDFIGHT => self.chase(scene, i, tick),
            _ => {
                if timed_out {
                    self.resume(scene, i);
                }
            }
        }
    }

    fn chase(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(h) = self.npcs[i].target else {
            self.resume(scene, i);
            return;
        };
        let hp = scene.sprites[h].motion.as_deref().map_or((0.0, 0.0), |m| m.pos);
        let me = self.pos(scene, i);
        if !scene.sprites[h].hidden && self.visibility(scene, i, h) > 0.0 {
            let n = &mut self.npcs[i];
            (n.last_seen, n.lost) = (hp, 0);
        } else {
            self.npcs[i].lost += 1;
        }
        if self.npcs[i].lost >= 75 || scene.sprites[h].hidden {
            // Lost: search where the hero was last seen.
            let at = self.npcs[i].last_seen;
            let n = &mut self.npcs[i];
            (n.target, n.contact) = (None, false);
            self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
            if !self.go(scene, i, at, true) {
                self.search(i, tick);
            }
            return;
        }
        let d = dist(me, hp);
        if d <= CONTACT {
            if !self.npcs[i].contact {
                self.npcs[i].contact = true;
                self.events.push(AiEvent::ReachedHero { npc: i, hero: h });
            }
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            self.npcs[i].sub = sub::SWORDFIGHT;
            return;
        }
        if self.npcs[i].sub == sub::SWORDFIGHT && d < 60.0 {
            self.face_point(scene, i, hp);
            return;
        }
        self.npcs[i].contact = false;
        self.npcs[i].sub = sub::RUNNING_TO_ENEMY;
        if tick >= self.npcs[i].next_repath || !self.moving(scene, i) {
            self.npcs[i].next_repath = tick + 10;
            let target = self.npcs[i].last_seen;
            self.go(scene, i, target, true);
        }
    }

    fn search(&mut self, i: usize, tick: u64) {
        self.npcs[i].head = 0.0;
        self.set(i, SEEKING, sub::SEEKPOINT_WATCHING, tick + 25);
    }

    /// Back to the patrol route (or the post).
    fn resume(&mut self, scene: &mut Scene, i: usize) {
        let n = &mut self.npcs[i];
        (n.main, n.head, n.tracking, n.target, n.goal, n.until) = (DEFAULT, 0.0, false, None, None, 0);
        n.prog.clear();
        if n.posted || n.path.is_none() {
            let (home, dir) = n.home;
            n.sub = sub::GOTOROUTE;
            n.posted = true;
            if dist(self.pos(scene, i), home) > 4.0 && self.go(scene, i, home, false) {
                return;
            }
            self.halt(scene, i);
            self.face(scene, i, dir);
            self.npcs[i].sub = sub::ONPOST;
            self.npcs[i].until = u64::MAX;
        } else {
            n.sub = sub::GOTOROUTE;
        }
    }

    fn head_to_waypoint(&mut self, scene: &mut Scene, i: usize) {
        let n = &self.npcs[i];
        if n.posted {
            self.resume(scene, i);
            return;
        }
        let Some(path) = n.path else { return };
        let Some(wp) = self.rails[path].get(n.cursor.index) else { return };
        let (pos, run) = (wp.pos, n.running);
        if self.go(scene, i, pos, run) {
            self.npcs[i].fails = 0;
            return;
        }
        // Unreachable waypoint: handle it as reached where we stand (the game posts
        // EVENT-COULDNT-REACHPOINT); after a full round of failures stand guard.
        let here = self.pos(scene, i);
        let n = &mut self.npcs[i];
        n.fails += 1;
        if n.fails as usize > self.rails[path].len() * 2 {
            n.posted = true;
            n.home.0 = here;
            return;
        }
        self.npcs[i].goal = Some(pos);
    }

    fn at_waypoint(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(path) = self.npcs[i].path else { return };
        let idx = self.npcs[i].cursor.index;
        let forward = self.npcs[i].cursor.forward;
        let len = self.rails[path].len();
        if let Program::Script(_) = self.rails[path][idx].program {
            self.events.push(AiEvent::ReachPoint { sprite: self.npcs[i].sprite, path, wp: idx });
        }
        let roll = self.roll();
        let mut cmds: VecDeque<Cmd> = self.rails[path][idx].pick(forward, roll).map(|c| c.iter().copied().collect()).unwrap_or_default();
        if len == 1 {
            // A one-point path is a post: the program is re-run with a wait of 100 (`FUN_00410de0`).
            cmds.push_back(Cmd::Wait(100));
        }
        let n = &mut self.npcs[i];
        n.prog = cmds;
        n.advance = 1;
        n.sub = sub::ENROUTE;
        self.run_program(scene, i, tick);
    }

    /// Run waypoint commands until one waits (`FUN_00410010`); when they are done move on.
    fn run_program(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        while let Some(c) = self.npcs[i].prog.pop_front() {
            let here = self.pos(scene, i);
            let n = &mut self.npcs[i];
            match c {
                Cmd::Reverse => n.cursor.forward = !n.cursor.forward,
                Cmd::Skip => {
                    n.advance = 2;
                    break;
                }
                Cmd::Goto(w) => {
                    n.cursor.goto(w as usize);
                    n.advance = 0;
                    break;
                }
                Cmd::Face(d) => self.face(scene, i, d as u8),
                Cmd::Wait(t) | Cmd::Bend(t) => {
                    self.set(i, DEFAULT, sub::ONPOST, tick + t as u64);
                    return;
                }
                Cmd::CheckFor(..) | Cmd::CheckForSync(..) => {
                    // **[inf]** looks at another NPC's post: a short pause.
                    self.set(i, DEFAULT, sub::ONPOST, tick + 25);
                    return;
                }
                Cmd::LookLeft | Cmd::LookRight => {
                    n.head = if c == Cmd::LookLeft { -LOOK_SIDE } else { LOOK_SIDE };
                    self.set(i, DEFAULT, sub::ONPOST_LOOKING_SIDEWARDS, tick + 25);
                    return;
                }
                Cmd::Post => {
                    n.posted = true;
                    let dir = scene.sprites[n.sprite].motion.as_deref().map_or(0, |m| m.dir);
                    n.home = (here, dir);
                    self.set(i, DEFAULT, sub::ONPOST, u64::MAX);
                    n_clear(&mut self.npcs[i]);
                    return;
                }
                Cmd::SetPath(p) => {
                    if self.rails.get(p as usize).is_some_and(|r| !r.is_empty()) {
                        let me = self.pos(scene, i);
                        let pts = &self.rails[p as usize];
                        let near = (0..pts.len()).min_by(|&a, &b| dist(pts[a].pos, me).total_cmp(&dist(pts[b].pos, me))).unwrap_or(0);
                        let n = &mut self.npcs[i];
                        (n.path, n.cursor, n.advance) = (Some(p as usize), Cursor::new(near), 0);
                        n.prog.clear();
                        break;
                    }
                }
                Cmd::Run => n.running = true,
                Cmd::Walk => n.running = false,
                Cmd::PatrolStop | Cmd::PatrolDirection(_) | Cmd::PatrolStart => {}
                Cmd::End(_) => {
                    n.prog.clear();
                    break;
                }
            }
        }
        let n = &mut self.npcs[i];
        if n.posted {
            return;
        }
        let Some(path) = n.path else { return };
        let len = self.rails[path].len();
        for _ in 0..n.advance {
            n.cursor.advance(len);
        }
        if n.cursor.index >= len {
            n.cursor = Cursor::new(0);
        }
        n.prog.clear();
        (n.main, n.sub, n.goal) = (DEFAULT, sub::ENROUTE, None);
    }

    // ------------------------------------------------------------------ movement helpers

    fn pos(&self, scene: &Scene, i: usize) -> Vec2 {
        let s = &scene.sprites[self.npcs[i].sprite];
        s.motion.as_deref().map_or((s.pos.0 as f32, s.pos.1 as f32), |m| m.pos)
    }

    fn moving(&self, scene: &Scene, i: usize) -> bool {
        scene.sprites[self.npcs[i].sprite].motion.as_deref().is_some_and(|m| m.is_moving())
    }

    /// Path to `to` and start walking/running. False if no path.
    fn go(&mut self, scene: &mut Scene, i: usize, to: Vec2, run: bool) -> bool {
        let si = self.npcs[i].sprite;
        let Some(nav) = scene.nav.as_ref() else { return false };
        let Some(m) = scene.sprites[si].motion.as_deref() else { return false };
        let Some(path) = plan(nav, m, to) else { return false };
        let s = &mut scene.sprites[si];
        let rhs = s.rhs.clone();
        let obj = &rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let m = s.motion.as_deref_mut().unwrap();
        self.npcs[i].goal = Some(to);
        if !m.follow(path, run, obj, &table) {
            // Already there.
            return true;
        }
        s.anim = m.anim;
        s.anim_hold = false;
        true
    }

    /// Stop where the NPC stands.
    fn halt(&mut self, scene: &mut Scene, i: usize) {
        let s = &mut scene.sprites[self.npcs[i].sprite];
        let rhs = s.rhs.clone();
        let obj = &rhs.objects[s.object];
        let table = AnimTable::new(obj);
        if let Some(m) = s.motion.as_deref_mut()
            && m.is_moving()
        {
            m.stop(obj, &table);
            sync(s);
        }
        self.npcs[i].goal = None;
    }

    /// Turn to facing `dir` at once **[inf: the game turns over a few ticks, `FUN_00412f70`]**.
    fn face(&mut self, scene: &mut Scene, i: usize, dir: u8) {
        let s = &mut scene.sprites[self.npcs[i].sprite];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        if let Some(m) = s.motion.as_deref_mut() {
            m.dir = dir & 15;
            if let Some(g) = table.group(obj, m.anim, m.dir) {
                m.group = g;
                s.group = g;
            }
        }
    }

    fn face_point(&mut self, scene: &mut Scene, i: usize, p: Vec2) {
        let me = self.pos(scene, i);
        if dist(me, p) > 1.0 {
            self.face(scene, i, dir_from_vector(p.0 - me.0, p.1 - me.1));
        }
    }
}

fn n_clear(n: &mut Npc) {
    n.prog.clear();
    n.goal = None;
}

fn plan(nav: &NavMesh, m: &Mover, to: Vec2) -> Option<Vec<crate::nav::PathPoint>> {
    let fa = m.area.or_else(|| nav.resolve(m.pos, Some(m.layer), 32).map(|r| r.0))?;
    let (ta, tp) = nav.resolve(to, Some(m.layer), 48)?;
    nav.find_path(fa, m.pos, ta, tp)
}

/// Copy mover state into the sprite fields (as `scene::sync_motion`).
fn sync(s: &mut crate::scene::Sprite) {
    let Some(m) = s.motion.as_deref() else { return };
    let a = s.rhs.objects[s.object].anchor;
    s.pos = m.feet();
    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32);
    s.sort_y = s.pos.1;
    s.group = m.group;
    s.anim = m.anim;
    if !m.is_moving() {
        s.anim_start = m.anim_start;
    }
}

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.0 - b.0).powi(2) + ((a.1 - b.1) * Y_STRETCH).powi(2)).sqrt()
}

/// Walk area → projection obstacle. Heroes carry it (`SCOT c`); for the other areas **[inf]**:
/// areas on a layer above 0 stand on the tallest obstacle whose top face covers their centre.
fn area_prisms(scene: &Scene, prisms: &[Prism]) -> HashMap<usize, usize> {
    let mut out = HashMap::new();
    let Some(nav) = scene.nav.as_ref() else { return out };
    for h in &scene.mission.heroes {
        if h.c >= 0
            && (h.c as usize) < prisms.len()
            && let Some(a) = nav.area_of((h.x as f32, h.y as f32), h.area as i16 as i32, h.layer)
        {
            out.insert(a, h.c as usize);
        }
    }
    for (ai, a) in nav.areas.iter().enumerate() {
        if a.layer == 0 || out.contains_key(&ai) || a.outline.is_empty() {
            continue;
        }
        let n = a.outline.len() as f32;
        let c = a.outline.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
        let best = prisms
            .iter()
            .enumerate()
            .filter(|(_, p)| p.zmax > 8.0 && perception::point_in_poly(c, &p.top_screen()))
            .max_by(|x, y| x.1.zmax.total_cmp(&y.1.zmax));
        if let Some((pi, _)) = best {
            out.insert(ai, pi);
        }
    }
    out
}

#[cfg(test)]
mod tests;
