//! Hero actions and combat (workstream Q): crouch/sneak, knock out (punch), bow and arrow, tie up,
//! carry and drop bodies, NPC health / knocked-out / dead states. See `notes/actions.md` for the
//! Game.exe addresses; numbers marked **[inf]** there are stand-ins.
//!
//! Confirmed from Game.exe:
//! * An action is an animation id (`table[id] + facing`); its effect happens at the group's key frame
//!   ([`key_tick`], `FUN_005b7720`).
//! * Punch = 123 (`FUN_00475bd0` case 0x2e): at the key frame a KO hit (`FUN_00586210`) of 150 if the
//!   attacker holds item 3 (Little John), else 80; non-player attackers 40.
//! * Bow: 85 draw, 93 shoot (94 crouched; arrow spawned at the key frame by `FUN_0047bb60`), 86 put away.
//! * Take a body = 101 (`RecordTakeCorpse` 0x574a70), leave it = 102 (`RecordLeaveCorpse` 0x574db0).
//! * Hit reactions (`FUN_004748f0` / `FUN_00474ad0`): standing hit 40, death 41, knocked down 44, get
//!   up 49. Knock-out lasts 300 ticks (script `SetPosture(17)` → vtable +0xdc(300)).
//! * Crouch: 13 down, 14 idle, 16 sneak walk, 18 stand up (keyset1 keys C / S).
//!
//! Hooks for the AI ([`Scene::on_npc_hit`], [`Scene::drain_action_events`], [`Scene::npc_state`]):
//! every hit, knock-out, death and noisy action is queued as an [`ActionEvent`].

pub mod ids;
pub mod stats;
#[cfg(test)]
mod tests;

use crate::anim::{self, AnimTable, dir_from_vector};
use crate::formats::actors::ActorKind;
use crate::formats::rhs::{Rhs, RhsGroup};
use crate::gamedata::GameData;
use crate::scene::{Scene, Sprite, SpriteKind};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use stats::{PcStats, Stats};

/// Ground distance of one screen pixel in y (`1 / ISO_Y`, as in the game's distance checks).
pub const Y_STRETCH: f32 = 1.0 / anim::ISO_Y;
/// Knock-out duration in ticks (12 s; script `SetPosture(17)` passes 300).
pub const KO_TICKS: u64 = 300;
/// Punch reach, ground pixels **[inf]**.
pub const PUNCH_REACH: f32 = 30.0;
/// Reach for tying up / lifting a body **[inf]**.
pub const BODY_REACH: f32 = 30.0;
/// Longest bow shot, ground pixels **[inf]**.
pub const SHOOT_RANGE: f32 = 520.0;
/// Arrow ground speed, pixels per tick **[inf]**.
pub const ARROW_SPEED: f32 = 24.0;
/// Arrow health damage **[inf: value 0x1c posted by the hit callback `FUN_004a6450`]**.
pub const ARROW_DAMAGE: u16 = 28;
/// A shot hits if the target's feet are this close to the aim point on arrival **[inf]**.
pub const ARROW_HIT_RADIUS: f32 = 22.0;
/// Bow item number in the profile action slots **[inf: Robin, Marian and the bow merry men have 1]**.
pub const ITEM_BOW: u32 = 1;
/// Strong punch item (`FUN_0049d4f0(3)` in the punch case).
pub const ITEM_STRONG_PUNCH: u32 = 3;
/// KO damage of a punch: with item 3, without it, and by a non-player character (`FUN_00475bd0` 0x2e).
pub const PUNCH_KO_STRONG: u16 = 150;
pub const PUNCH_KO: u16 = 80;
pub const PUNCH_KO_NPC: u16 = 40;
/// Health of civilians and of soldiers whose profile is unknown **[inf]**.
pub const DEFAULT_HEALTH: u16 = 50;
/// Arrows in the pool of projectile sprites.
const ARROW_POOL: usize = 8;
/// Ticks a missed arrow stays stuck in the ground **[inf]**.
const ARROW_STUCK_TICKS: u64 = 50;

/// Health (and knock-out) damage delivered to a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hit {
    pub health: u16,
    pub ko: u16,
}

/// What an NPC is doing as far as combat goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcState {
    Active,
    /// Knocked out until the tick given (300 ticks after the last KO hit).
    KnockedOut { until: u64 },
    Dead,
}

/// Why a noise was made; the AI turns these into hearing checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseKind {
    Punch,
    Bowstring,
    ArrowImpact,
    BodyDrop,
}

impl NoiseKind {
    /// Hearing radius in ground pixels **[inf: the emitter `FUN_005c2ec0` kinds 2/4/0xd are not mapped]**.
    pub fn radius(self) -> f32 {
        match self {
            NoiseKind::Punch => 150.0,
            NoiseKind::Bowstring => 60.0,
            NoiseKind::ArrowImpact => 100.0,
            NoiseKind::BodyDrop => 80.0,
        }
    }
}

/// Something that happened; drained by [`Scene::drain_action_events`]. Sprite indices throughout.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionEvent {
    Hit { tick: u64, target: usize, source: Option<usize>, hit: Hit },
    KnockedOut { tick: u64, target: usize, until: u64 },
    Died { tick: u64, target: usize },
    WokeUp { tick: u64, target: usize },
    Tied { tick: u64, target: usize, by: usize },
    PickedUp { tick: u64, target: usize, by: usize },
    Dropped { tick: u64, target: usize, by: usize },
    Noise { tick: u64, pos: (f32, f32), kind: NoiseKind, radius: f32, source: usize },
    ArrowShot { tick: u64, by: usize, target: usize },
    ArrowLanded { tick: u64, pos: (f32, f32), hit: Option<usize> },
    Crouched { tick: u64, hero: usize, crouched: bool },
    /// A queued action was dropped (target gone, unreachable, or the player gave another order).
    Cancelled { tick: u64, hero: usize },
}

/// Hero orders that take a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Punch,
    Shoot,
    Tie,
    Carry,
}

/// Combat state of a non-player character.
#[derive(Debug, Clone)]
pub struct Npc {
    pub health: i32,
    pub max_health: u16,
    /// Accumulated knock-out points; the NPC drops when they reach its health **[inf]**.
    pub ko: i32,
    pub state: NpcState,
    pub tied: bool,
    pub carried_by: Option<usize>,
    pub dir: u8,
    /// Feet at the previous step and the per-tick motion since (arrow lead).
    last: Option<(f32, f32)>,
    vel: (f32, f32),
    /// Back to standing once a hit reaction (40) has played.
    recover_at: Option<u64>,
}

impl Npc {
    /// Lying on the ground (knocked out, dead, or tied).
    pub fn down(&self) -> bool {
        self.state != NpcState::Active || self.tied
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    None,
    Punch(usize),
    Shoot(usize),
    Lift(usize),
    Drop,
    Tie(usize),
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// Walk until within `reach` ground pixels of sprite `target`.
    Approach { target: usize, reach: f32 },
    /// Play `anim` once facing `face` (a sprite), firing `effect` at its key frame.
    Play { anim: u16, face: Option<usize>, effect: Effect },
    SetCrouched(bool),
}

#[derive(Debug, Clone, Copy)]
struct Running {
    anim: u16,
    start: u64,
    key: Option<u64>,
    len: u64,
    effect: Effect,
    fired: bool,
}

#[derive(Debug, Clone, Copy)]
struct Approaching {
    goal: (f32, f32),
    aimed_at: (i32, i32),
    tries: u8,
}

/// Per-hero action state.
#[derive(Debug, Clone, Default)]
pub struct Hero {
    pub stats: Option<PcStats>,
    pub ammo: [u16; 3],
    pub carrying: Option<usize>,
    steps: VecDeque<Step>,
    running: Option<Running>,
    approaching: Option<Approaching>,
}

impl Hero {
    /// Action (animation id) hero is playing, if any.
    pub fn action(&self) -> Option<u16> {
        self.running.map(|r| r.anim)
    }
    pub fn busy(&self) -> bool {
        !self.steps.is_empty() || self.running.is_some()
    }
    pub fn arrows(&self) -> u16 {
        self.stats.as_ref().and_then(|s| s.slots.iter().position(|&x| x == ITEM_BOW)).map_or(0, |i| self.ammo[i])
    }
}

#[derive(Debug, Clone, Copy)]
struct Projectile {
    sprite: usize,
    shooter: usize,
    target: usize,
    from: (f32, f32, f32),
    to: (f32, f32, f32),
    start: u64,
    ticks: u64,
    peak: f32,
    landed: Option<u64>,
}

/// Action and combat state of a scene (`Scene::actions`).
#[derive(Debug, Clone, Default)]
pub struct Actions {
    pub heroes: HashMap<usize, Hero>,
    pub npcs: HashMap<usize, Npc>,
    events: Vec<ActionEvent>,
    projectiles: Vec<Projectile>,
    /// Hidden arrow sprites appended to `Scene::sprites` at load (the renderer sizes its tables then).
    arrow_sprites: Vec<usize>,
    /// Clock of the last `step_actions`.
    pub now: u64,
}

/// Tick (since the start of `g`) of its key frame, as `FUN_005b7720` triggers it: frame `unk`, tick 0;
/// `unk` 0 → (1, 0) if frame 0 lasts one tick else (0, 1); `unk` ≥ n−1 with n > 2 → the last tick of
/// frame n−2. One-frame groups shorter than two ticks have none.
pub fn key_tick(g: &RhsGroup) -> Option<u64> {
    let n = g.frames.len();
    if n == 0 || (n == 1 && g.frames[0].duration < 2) {
        return None;
    }
    let unk = g.unk as usize;
    let (f, c) = if unk == 0 {
        if g.frames[0].duration == 0 { (1, 0) } else { (0, 1) }
    } else if unk >= n - 1 && n > 2 {
        (n - 2, g.frames[n - 2].duration as u64)
    } else {
        (unk.min(n - 1), 0)
    };
    Some(g.frames[..f.min(n)].iter().map(anim::frame_ticks).sum::<u64>() + c)
}

/// Ground distance (y stretched back to ground scale).
pub fn ground_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot((a.1 - b.1) * Y_STRETCH)
}

/// Character `.rhs` stem of a hero sprite (label `"<stem> (<start name>)"`).
fn hero_stem(s: &Sprite) -> &str {
    s.label.split(" (").next().unwrap_or(&s.label)
}

/// Facing of a sprite: its mover's, else the index of its group among the groups of its animation.
fn sprite_dir(s: &Sprite) -> u8 {
    if let Some(m) = s.motion.as_deref() {
        return m.dir;
    }
    let gs = &s.object().groups;
    let first = (0..=s.group.min(gs.len().saturating_sub(1))).rev().take_while(|&i| gs[i].anim_id == s.anim).last().unwrap_or(s.group);
    ((s.group - first) & 15) as u8
}

impl Actions {
    fn push(&mut self, e: ActionEvent) {
        self.events.push(e);
    }
    fn noise(&mut self, pos: (f32, f32), kind: NoiseKind, source: usize) {
        let tick = self.now;
        self.push(ActionEvent::Noise { tick, pos, kind, radius: kind.radius(), source });
    }
}

/// Set up action state for a freshly loaded scene: NPC health from profile.cpf, hero slots and ammo,
/// and a pool of hidden arrow sprites. Called at the end of `Scene::load`.
pub fn attach(scene: &mut Scene, gd: &GameData) {
    let stats = gd
        .read(&["DATA", "Configuration", "profile.cpf"])
        .and_then(|d| Stats::parse(&d))
        .unwrap_or_else(|e| {
            scene.warnings.push(format!("action stats not read: {e:#}"));
            Stats::default()
        });
    let mut a = Actions::default();
    for (i, s) in scene.sprites.iter().enumerate() {
        match s.kind {
            SpriteKind::Hero if s.motion.is_some() => {
                let st = stats.pc(hero_stem(s)).cloned();
                let ammo = st.as_ref().map_or([0; 3], |p| p.ammo);
                a.heroes.insert(i, Hero { stats: st, ammo, ..Hero::default() });
            }
            SpriteKind::Actor => {
                let actor = scene
                    .actors
                    .iter()
                    .find(|x| x.kind != ActorKind::Hero && x.kind != ActorKind::Target && (x.x as i32, x.y as i32) == s.pos);
                let health = match actor {
                    Some(x) if x.kind == ActorKind::Soldier => {
                        x.rhs.as_deref().and_then(|r| stats.soldier(r)).unwrap_or(DEFAULT_HEALTH)
                    }
                    Some(x) if x.kind == ActorKind::Pc => {
                        x.rhs.as_deref().and_then(|r| stats.pc(r)).map_or(DEFAULT_HEALTH, |p| p.health)
                    }
                    _ => DEFAULT_HEALTH,
                };
                let npc = Npc {
                    health: health as i32,
                    max_health: health,
                    ko: 0,
                    state: NpcState::Active,
                    tied: false,
                    carried_by: None,
                    dir: sprite_dir(s),
                    last: None,
                    vel: (0.0, 0.0),
                    recover_at: None,
                };
                a.npcs.insert(i, npc);
            }
            _ => {}
        }
    }
    let arrow = gd.character_path("ACCESSORIES_Arrow").and_then(|p| std::fs::read(p).ok()).and_then(|d| Rhs::parse(&d).ok());
    if let Some(rhs) = arrow.map(Rc::new)
        && let Some(template) = scene.sprites.iter().find(|s| s.kind == SpriteKind::Actor || s.kind == SpriteKind::Hero).cloned()
        && let Some(gi) = AnimTable::new(&rhs.objects[0]).group(&rhs.objects[0], ids::ARROW, 0)
    {
        for _ in 0..ARROW_POOL {
            a.arrow_sprites.push(scene.sprites.len());
            scene.sprites.push(Sprite {
                kind: SpriteKind::Target,
                label: "arrow".into(),
                rhs: rhs.clone(),
                object: 0,
                group: gi,
                anim: ids::ARROW,
                // Last in depth order while unused, so `sprites` stays sorted after load.
                sort_y: i32::MAX,
                walk: None,
                hidden: true,
                anim_hold: false,
                motion: None,
                ..template.clone()
            });
        }
    } else {
        scene.warnings.push("ACCESSORIES_Arrow.rhs not loaded: arrows are not drawn".into());
    }
    scene.actions = a;
}

impl Scene {
    /// Feet of sprite `i` at the current action clock (walkers: their patrol position).
    pub fn feet_of(&self, i: usize) -> (f32, f32) {
        let s = &self.sprites[i];
        if let Some(m) = s.motion.as_deref() {
            return m.pos;
        }
        let p = s.walk_state(self.actions.now).map_or(s.pos, |w| w.pos);
        (p.0 as f32, p.1 as f32)
    }

    /// Combat state of NPC sprite `i` (`None` for heroes, props and unknown indices).
    pub fn npc_state(&self, i: usize) -> Option<NpcState> {
        self.actions.npcs.get(&i).map(|n| n.state)
    }

    /// True if NPC `i` cannot act: knocked out, dead, tied or carried.
    pub fn npc_disabled(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.down() || n.carried_by.is_some())
    }

    /// Take the queued action events (oldest first).
    pub fn drain_action_events(&mut self) -> Vec<ActionEvent> {
        std::mem::take(&mut self.actions.events)
    }

    /// NPC (or body) under map point `p`, frontmost first; bodies get a wide, low box.
    pub fn npc_at(&self, p: (f32, f32), tick: u64) -> Option<usize> {
        let mut best: Option<(i32, usize)> = None;
        for (&i, n) in &self.actions.npcs {
            let s = &self.sprites[i];
            if s.hidden || n.carried_by.is_some() {
                continue;
            }
            let feet = s.walk_state(tick).map_or(s.pos, |w| w.pos);
            let (dx, dy) = (p.0 - feet.0 as f32, p.1 - feet.1 as f32);
            let inside = if n.down() { dx.abs() <= 30.0 && (-30.0..=12.0).contains(&dy) } else { dx.abs() <= 14.0 && (-72.0..=8.0).contains(&dy) };
            if inside && best.is_none_or(|b| feet.1 > b.0 || (feet.1 == b.0 && i < b.1)) {
                best = Some((feet.1, i));
            }
        }
        best.map(|b| b.1)
    }

    /// Whether hero `h` could carry out `order` on `target` now (ignores distance).
    pub fn can_order(&self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        let n = self.actions.npcs.get(&target).ok_or("not a character")?;
        if n.carried_by.is_some() {
            return Err("being carried");
        }
        let hs = &self.sprites[h];
        let ht = AnimTable::new(hs.object());
        let tt = AnimTable::new(self.sprites[target].object());
        match order {
            Order::Punch => {
                if n.down() {
                    return Err("already down");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                ht.has(ids::PUNCH).then_some(()).ok_or("cannot punch")
            }
            Order::Shoot => {
                if n.state == NpcState::Dead {
                    return Err("already dead");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                if !ht.has(ids::BOW_SHOOT) || !hero.stats.as_ref().is_some_and(|s| s.has_item(ITEM_BOW)) {
                    return Err("no bow");
                }
                if hero.arrows() == 0 {
                    return Err("no arrows");
                }
                Ok(())
            }
            Order::Tie => {
                if !matches!(n.state, NpcState::KnockedOut { .. }) {
                    return Err("not knocked out");
                }
                if n.tied {
                    return Err("already tied");
                }
                if hero.carrying.is_some() {
                    return Err("carrying a body");
                }
                (ht.has(ids::TAKE_BODY) && ht.has(ids::LEAVE_BODY)).then_some(()).ok_or("cannot tie")
            }
            Order::Carry => {
                if !n.down() {
                    return Err("not down");
                }
                if hero.carrying.is_some() {
                    return Err("already carrying");
                }
                if !(ht.has(ids::TAKE_BODY) && ht.has(ids::LEAVE_BODY)) {
                    return Err("cannot carry");
                }
                tt.has(ids::BODY_CARRIED).then_some(()).ok_or("cannot be carried")
            }
        }
    }

    /// Queue `order` on `target` for hero `h` (walks there first). Replaces what `h` was doing.
    pub fn order_action(&mut self, h: usize, order: Order, target: usize) -> Result<(), &'static str> {
        self.can_order(h, order, target)?;
        let crouched = self.crouched(h);
        let mut steps = VecDeque::new();
        let stand = |steps: &mut VecDeque<Step>| {
            if crouched {
                steps.push_back(Step::Play { anim: ids::STAND_UP, face: None, effect: Effect::None });
                steps.push_back(Step::SetCrouched(false));
            }
        };
        match order {
            Order::Punch => {
                stand(&mut steps);
                steps.push_back(Step::Approach { target, reach: PUNCH_REACH });
                steps.push_back(Step::Play { anim: ids::PUNCH, face: Some(target), effect: Effect::Punch(target) });
            }
            Order::Shoot => {
                let t = AnimTable::new(self.sprites[h].object());
                if crouched && t.has(ids::BOW_SHOOT_CROUCHED) {
                    steps.push_back(Step::Play { anim: ids::BOW_SHOOT_CROUCHED, face: Some(target), effect: Effect::Shoot(target) });
                } else {
                    stand(&mut steps);
                    steps.push_back(Step::Play { anim: ids::BOW_DRAW, face: Some(target), effect: Effect::None });
                    steps.push_back(Step::Play { anim: ids::BOW_SHOOT, face: Some(target), effect: Effect::Shoot(target) });
                    steps.push_back(Step::Play { anim: ids::BOW_PUT_AWAY, face: Some(target), effect: Effect::None });
                }
            }
            Order::Tie => {
                stand(&mut steps);
                steps.push_back(Step::Approach { target, reach: BODY_REACH });
                steps.push_back(Step::Play { anim: ids::TAKE_BODY, face: Some(target), effect: Effect::None });
                steps.push_back(Step::Play { anim: ids::LEAVE_BODY, face: Some(target), effect: Effect::Tie(target) });
            }
            Order::Carry => {
                stand(&mut steps);
                steps.push_back(Step::Approach { target, reach: BODY_REACH });
                steps.push_back(Step::Play { anim: ids::TAKE_BODY, face: Some(target), effect: Effect::Lift(target) });
            }
        }
        self.start_steps(h, steps);
        Ok(())
    }

    /// Right-click context action on `target`: punch a standing enemy, pick up a body
    /// (`tie` = tie up a knocked-out one instead) **[inf: mapping of the original cursor modes]**.
    pub fn order_context(&mut self, h: usize, target: usize, tie: bool) -> Result<Order, &'static str> {
        let down = self.actions.npcs.get(&target).ok_or("not a character")?.down();
        let order = match (down, tie) {
            (false, _) => Order::Punch,
            (true, true) => Order::Tie,
            (true, false) => Order::Carry,
        };
        self.order_action(h, order, target).map(|_| order)
    }

    /// Order behind action slot `slot` (0..2, keys G/H/J) of hero `h`, for the slots implemented so
    /// far: the bow (item 1) and Little John's knock-out (item 3).
    pub fn slot_order(&self, h: usize, slot: usize) -> Option<Order> {
        let st = self.actions.heroes.get(&h)?.stats.as_ref()?;
        match *st.slots.get(slot)? {
            ITEM_BOW => Some(Order::Shoot),
            ITEM_STRONG_PUNCH => Some(Order::Punch),
            _ => None,
        }
    }

    /// Drop whatever heroes `who` were doing (a carried body stays carried).
    pub fn cancel_actions(&mut self, who: &[usize]) {
        for &h in who {
            if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
                self.cancel(h);
                self.hero_idle(h);
            }
        }
    }

    /// Put down the carried body where hero `h` stands.
    pub fn order_drop(&mut self, h: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.carrying.is_none() {
            return Err("not carrying");
        }
        self.start_steps(h, VecDeque::from([Step::Play { anim: ids::LEAVE_BODY, face: None, effect: Effect::Drop }]));
        Ok(())
    }

    pub fn crouched(&self, h: usize) -> bool {
        self.sprites.get(h).and_then(|s| s.motion.as_deref()).is_some_and(|m| m.crouched)
    }

    /// Crouch (C) or get up (S). While walking the hero just switches gait.
    pub fn order_crouch(&mut self, h: usize, crouch: bool) -> Result<(), &'static str> {
        if !self.actions.heroes.contains_key(&h) {
            return Err("not a hero");
        }
        if self.crouched(h) == crouch {
            return Ok(());
        }
        let s = &self.sprites[h];
        let t = AnimTable::new(s.object());
        if !(t.has(ids::CROUCH_DOWN) && t.has(ids::CROUCH_IDLE) && t.has(ids::STAND_UP)) {
            return Err("cannot crouch");
        }
        if self.actions.heroes[&h].carrying.is_some() && crouch {
            return Err("carrying a body");
        }
        let moving = s.motion.as_deref().is_some_and(|m| m.is_moving());
        if moving {
            let now = self.actions.now;
            let s = &mut self.sprites[h];
            let obj = &s.rhs.objects[s.object];
            let m = s.motion.as_deref_mut().unwrap();
            m.crouched = crouch;
            let gait = if crouch { ids::CROUCH_WALK } else if m.running { anim::ids::RUN } else { anim::ids::WALK };
            m.anim = gait;
            m.group = t.group(obj, gait, m.dir).unwrap_or(m.group);
            m.frame = 0;
            m.frame_tick = u16::MAX;
            s.anim = gait;
            s.group = m.group;
            self.actions.push(ActionEvent::Crouched { tick: now, hero: h, crouched: crouch });
            return Ok(());
        }
        let anim = if crouch { ids::CROUCH_DOWN } else { ids::STAND_UP };
        self.start_steps(h, VecDeque::from([Step::Play { anim, face: None, effect: Effect::None }, Step::SetCrouched(crouch)]));
        Ok(())
    }

    /// Damage NPC `target` (hook for the AI and for every hero attack). Returns its new state.
    pub fn on_npc_hit(&mut self, target: usize, source: Option<usize>, hit: Hit) -> Option<NpcState> {
        let now = self.actions.now;
        let n = self.actions.npcs.get(&target)?;
        if n.state == NpcState::Dead {
            return Some(NpcState::Dead);
        }
        self.freeze(target);
        let n = self.actions.npcs.get_mut(&target)?;
        let was_down = n.down();
        n.health -= hit.health as i32;
        n.ko += hit.ko as i32;
        let mut events = vec![ActionEvent::Hit { tick: now, target, source, hit }];
        let mut play = None;
        if n.health <= 0 {
            n.state = NpcState::Dead;
            n.recover_at = None;
            events.push(ActionEvent::Died { tick: now, target });
            if !was_down {
                play = Some((ids::HIT_DEAD, true));
            }
        } else if hit.ko > 0 && (was_down || n.ko >= n.health) {
            let until = now + KO_TICKS;
            n.state = NpcState::KnockedOut { until };
            n.recover_at = None;
            events.push(ActionEvent::KnockedOut { tick: now, target, until });
            if !was_down {
                play = Some((ids::FALL_KO, true));
            }
        } else if !was_down && (hit.health > 0 || hit.ko > 0) {
            play = Some((ids::HIT, true));
        }
        let state = n.state;
        if let Some((anim, hold)) = play {
            let dir = n.dir;
            let len = self.play(target, anim, dir, hold);
            if anim == ids::HIT
                && let Some(n) = self.actions.npcs.get_mut(&target)
            {
                n.recover_at = Some(now + len.max(1));
            }
        }
        self.actions.events.extend(events);
        Some(state)
    }

    /// Stop a patrolling NPC where it is now (it is then placed by `pos`/`origin`).
    fn freeze(&mut self, i: usize) {
        let now = self.actions.now;
        // The AI leaves a locked NPC alone (unlocked again when it is back on its feet).
        self.ai.set_locked(i, true);
        let s = &mut self.sprites[i];
        if let Some(m) = s.motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
            let p = m.feet();
            let a = s.rhs.objects[s.object].anchor;
            s.pos = p;
            s.origin = (p.0 - a.0 as i32, p.1 - a.1 as i32);
            s.sort_y = p.1;
        }
        if s.walk.is_none() {
            return;
        }
        if let Some(w) = s.walk_state(now) {
            let a = s.object().anchor;
            s.pos = w.pos;
            s.origin = (w.pos.0 - a.0 as i32, w.pos.1 - a.1 as i32);
            s.sort_y = w.pos.1;
            s.group = w.group;
            if let Some(n) = self.actions.npcs.get_mut(&i) {
                n.dir = w.dir;
            }
        }
        s.walk = None;
        s.anim = anim::ids::STAND;
    }

    /// Play `anim` on sprite `i` facing `dir` from the current clock; returns its length in ticks.
    fn play(&mut self, i: usize, anim: u16, dir: u8, hold: bool) -> u64 {
        let now = self.actions.now;
        let s = &mut self.sprites[i];
        let obj = &s.rhs.objects[s.object];
        let t = AnimTable::new(obj);
        let Some(g) = t.group(obj, anim, dir) else { return 0 };
        let len = anim::group_ticks(&obj.groups[g]);
        s.anim = anim;
        s.group = g;
        s.anim_start = now;
        s.anim_hold = hold;
        if let Some(m) = s.motion.as_deref_mut() {
            m.anim = anim;
            m.group = g;
            m.dir = dir & 15;
            m.anim_start = now;
            m.frame = 0;
            m.frame_tick = u16::MAX;
        }
        if let Some(n) = self.actions.npcs.get_mut(&i) {
            n.dir = dir & 15;
        }
        len
    }

    /// Idle loop of hero `h` (crouched 14, else 0 / 3).
    fn hero_idle(&mut self, h: usize) {
        let s = &self.sprites[h];
        let t = AnimTable::new(s.object());
        let crouched = self.crouched(h);
        let idle = if crouched && t.has(ids::CROUCH_IDLE) {
            ids::CROUCH_IDLE
        } else {
            [anim::ids::IDLE_REST, anim::ids::STAND].into_iter().find(|&a| t.has(a)).unwrap_or(s.anim)
        };
        let dir = sprite_dir(s);
        self.play(h, idle, dir, false);
    }

    fn start_steps(&mut self, h: usize, steps: VecDeque<Step>) {
        if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
            let tick = self.actions.now;
            self.actions.push(ActionEvent::Cancelled { tick, hero: h });
        }
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            hero.steps = steps;
            hero.running = None;
            hero.approaching = None;
        }
        self.order_stop(&[h]);
        self.advance_hero(h);
    }

    fn cancel(&mut self, h: usize) {
        let tick = self.actions.now;
        let Some(hero) = self.actions.heroes.get_mut(&h) else { return };
        hero.steps.clear();
        hero.running = None;
        hero.approaching = None;
        self.actions.push(ActionEvent::Cancelled { tick, hero: h });
    }

    /// Run hero `h`'s queue as far as it goes this tick.
    fn advance_hero(&mut self, h: usize) {
        let now = self.actions.now;
        for _ in 0..8 {
            let Some(hero) = self.actions.heroes.get(&h) else { return };
            let moving = self.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving());
            // An animation is playing: fire its key frame, finish it.
            if let Some(mut r) = hero.running {
                if moving {
                    // The player sent the hero elsewhere.
                    self.cancel(h);
                    return;
                }
                let t = now.saturating_sub(r.start);
                if !r.fired && r.key.is_some_and(|k| t >= k) {
                    r.fired = true;
                    self.actions.heroes.get_mut(&h).unwrap().running = Some(r);
                    self.fire(h, r.effect);
                }
                if t < r.len {
                    return;
                }
                if !r.fired {
                    self.fire(h, r.effect);
                }
                let hero = self.actions.heroes.get_mut(&h).unwrap();
                hero.running = None;
                if hero.steps.is_empty() {
                    self.hero_idle(h);
                    return;
                }
                continue;
            }
            let Some(step) = hero.steps.front().copied() else { return };
            match step {
                Step::SetCrouched(c) => {
                    if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                        m.crouched = c;
                    }
                    self.actions.push(ActionEvent::Crouched { tick: now, hero: h, crouched: c });
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.steps.pop_front();
                    if hero.steps.is_empty() {
                        self.hero_idle(h);
                        return;
                    }
                }
                Step::Approach { target, reach } => {
                    if !self.approach(h, target, reach, moving) {
                        return;
                    }
                    self.order_stop(&[h]);
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.approaching = None;
                    hero.steps.pop_front();
                }
                Step::Play { anim, face, effect } => {
                    if moving {
                        self.cancel(h);
                        return;
                    }
                    if let Effect::Punch(t) | Effect::Shoot(t) | Effect::Tie(t) | Effect::Lift(t) = effect
                        && self.can_still(h, effect, t).is_err()
                    {
                        self.cancel(h);
                        return;
                    }
                    let dir = match face {
                        Some(t) => {
                            let (a, b) = (self.feet_of(h), self.feet_of(t));
                            if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 { sprite_dir(&self.sprites[h]) } else { dir_from_vector(b.0 - a.0, b.1 - a.1) }
                        }
                        None => sprite_dir(&self.sprites[h]),
                    };
                    let len = self.play(h, anim, dir, true);
                    let s = &self.sprites[h];
                    let key = key_tick(&s.object().groups[s.group]);
                    let hero = self.actions.heroes.get_mut(&h).unwrap();
                    hero.steps.pop_front();
                    hero.running = Some(Running { anim, start: now, key, len, effect, fired: false });
                    if len == 0 {
                        continue;
                    }
                    return;
                }
            }
        }
    }

    /// Re-check an effect's precondition when its animation starts.
    fn can_still(&self, h: usize, effect: Effect, t: usize) -> Result<(), &'static str> {
        match effect {
            Effect::Punch(_) => self.can_order(h, Order::Punch, t),
            Effect::Shoot(_) => self.can_order(h, Order::Shoot, t),
            Effect::Tie(_) => Ok(()),
            Effect::Lift(_) => self.can_order(h, Order::Carry, t),
            _ => Ok(()),
        }
    }

    /// Walk toward `target`; true once within `reach`.
    fn approach(&mut self, h: usize, target: usize, reach: f32, moving: bool) -> bool {
        let (hp, tp) = (self.feet_of(h), self.feet_of(target));
        let d = ground_dist(hp, tp);
        if d <= reach {
            return true;
        }
        let tpi = (tp.0.round() as i32, tp.1.round() as i32);
        let state = self.actions.heroes.get(&h).and_then(|x| x.approaching);
        let path_goal = self.sprites[h].motion.as_deref().and_then(|m| m.path.last()).map(|p| p.pos);
        if let Some(a) = state {
            if moving && path_goal.is_some_and(|g| (g.0 - a.goal.0).abs() + (g.1 - a.goal.1).abs() > 0.5) {
                self.cancel(h); // re-ordered by the player
                return false;
            }
            let target_moved = (a.aimed_at.0 - tpi.0).abs() + (a.aimed_at.1 - tpi.1).abs() > 12;
            if moving && !target_moved {
                return false;
            }
            if !moving && a.tries >= 3 {
                self.cancel(h);
                return false;
            }
        }
        // Stand-off point: `reach` × 0.6 from the target toward the hero (in ground space).
        let (dx, dy) = ((hp.0 - tp.0) / d, (hp.1 - tp.1) * Y_STRETCH / d);
        let r = reach * 0.6;
        let goal = (tp.0 + dx * r, tp.1 + dy * r / Y_STRETCH);
        let running = self.sprites[h].motion.as_deref().is_some_and(|m| m.running);
        let tries = state.map_or(0, |a| a.tries) + 1;
        if self.order_move(&[h], goal, running) == 0 && self.order_move(&[h], tp, running) == 0 {
            self.cancel(h);
            return false;
        }
        let goal = self.sprites[h].motion.as_deref().and_then(|m| m.path.last()).map_or(goal, |p| p.pos);
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            hero.approaching = Some(Approaching { goal, aimed_at: tpi, tries });
        }
        false
    }

    fn fire(&mut self, h: usize, effect: Effect) {
        let now = self.actions.now;
        match effect {
            Effect::None => {}
            Effect::Punch(t) => {
                let in_reach = ground_dist(self.feet_of(h), self.feet_of(t)) <= PUNCH_REACH * 1.5;
                if in_reach && self.npc_state(t) == Some(NpcState::Active) {
                    let strong = self.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|s| s.has_item(ITEM_STRONG_PUNCH));
                    let ko = if strong { PUNCH_KO_STRONG } else { PUNCH_KO };
                    self.on_npc_hit(t, Some(h), Hit { health: 0, ko });
                    let p = self.feet_of(t);
                    self.actions.noise(p, NoiseKind::Punch, h);
                }
            }
            Effect::Shoot(t) => self.shoot(h, t),
            Effect::Lift(t) => {
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.carried_by = Some(h);
                    if let NpcState::KnockedOut { until } = n.state {
                        n.state = NpcState::KnockedOut { until: until.max(now) };
                    }
                }
                if let Some(x) = self.actions.heroes.get_mut(&h) {
                    x.carrying = Some(t);
                }
                let dir = sprite_dir(&self.sprites[h]);
                self.play(t, ids::BODY_LIFTED, dir, true);
                self.follow_carrier(t, h);
                self.actions.push(ActionEvent::PickedUp { tick: now, target: t, by: h });
            }
            Effect::Drop => {
                let Some(t) = self.actions.heroes.get_mut(&h).and_then(|x| x.carrying.take()) else { return };
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.carried_by = None;
                }
                let dir = sprite_dir(&self.sprites[h]);
                self.follow_carrier(t, h);
                self.play(t, ids::BODY_DROPPED, dir, true);
                let p = self.feet_of(t);
                self.actions.noise(p, NoiseKind::BodyDrop, h);
                self.actions.push(ActionEvent::Dropped { tick: now, target: t, by: h });
            }
            Effect::Tie(t) => {
                if let Some(n) = self.actions.npcs.get_mut(&t) {
                    n.tied = true;
                }
                self.actions.push(ActionEvent::Tied { tick: now, target: t, by: h });
            }
        }
    }

    /// Place carried body `t` on its carrier `h` (same feet, drawn just in front).
    fn follow_carrier(&mut self, t: usize, h: usize) {
        let p = self.sprites[h].pos;
        let hm = self.sprites[h].motion.as_deref().map(|m| (m.pos, m.area, m.layer));
        let s = &mut self.sprites[t];
        if let (Some(m), Some((pos, area, layer))) = (s.motion.as_deref_mut(), hm) {
            (m.pos, m.area, m.layer) = (pos, area, layer);
        }
        let a = s.object().anchor;
        s.pos = p;
        s.origin = (p.0 - a.0 as i32, p.1 - a.1 as i32);
        s.sort_y = p.1 + 1;
    }

    fn shoot(&mut self, h: usize, t: usize) {
        let now = self.actions.now;
        let Some(hero) = self.actions.heroes.get_mut(&h) else { return };
        let Some(slot) = hero.stats.as_ref().and_then(|s| s.slots.iter().position(|&x| x == ITEM_BOW)) else { return };
        if hero.ammo[slot] == 0 {
            return;
        }
        hero.ammo[slot] -= 1;
        let from = self.feet_of(h);
        // Lead the target: where a patrolling target will be when the arrow arrives.
        let at = self.feet_of(t);
        let vel = self.actions.npcs.get(&t).map_or((0.0, 0.0), |n| n.vel);
        let mut to = at;
        for _ in 0..3 {
            let ticks = (ground_dist(from, to) / ARROW_SPEED).ceil().max(1.0) as u64;
            let s = &self.sprites[t];
            to = match s.walk_state(now + ticks) {
                Some(w) if s.motion.is_none() => (w.pos.0 as f32, w.pos.1 as f32),
                _ => (at.0 + vel.0 * ticks as f32, at.1 + vel.1 * ticks as f32),
            };
        }
        let d = ground_dist(from, to);
        let ticks = (d / ARROW_SPEED).ceil().max(1.0) as u64;
        let sprite = match self.actions.arrow_sprites.iter().copied().find(|&i| self.sprites[i].hidden) {
            Some(i) => Some(i),
            None => {
                // Reuse the oldest arrow.
                let old = self.actions.projectiles.iter().enumerate().min_by_key(|(_, p)| p.start).map(|(k, p)| (k, p.sprite));
                old.map(|(k, i)| {
                    self.actions.projectiles.remove(k);
                    i
                })
            }
        };
        self.actions.noise(from, NoiseKind::Bowstring, h);
        self.actions.push(ActionEvent::ArrowShot { tick: now, by: h, target: t });
        let p = Projectile {
            sprite: sprite.unwrap_or(usize::MAX),
            shooter: h,
            target: t,
            from: (from.0, from.1, 40.0),
            to: (to.0, to.1, 30.0),
            start: now,
            ticks,
            peak: (d * 0.06).min(40.0),
            landed: None,
        };
        self.actions.projectiles.push(p);
        self.place_arrow(&p, now);
    }

    /// Ground position and height of a flying arrow.
    fn arrow_at(p: &Projectile, now: u64) -> (f32, f32, f32) {
        let f = (now.saturating_sub(p.start) as f32 / p.ticks as f32).min(1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * f;
        (lerp(p.from.0, p.to.0), lerp(p.from.1, p.to.1), lerp(p.from.2, p.to.2) + 4.0 * p.peak * f * (1.0 - f))
    }

    fn place_arrow(&mut self, p: &Projectile, now: u64) {
        let Some(s) = self.sprites.get_mut(p.sprite) else { return };
        let (x, y, z) = Self::arrow_at(p, now);
        let (x2, y2, z2) = Self::arrow_at(p, now + 1);
        let dir = dir_from_vector(p.to.0 - p.from.0, p.to.1 - p.from.1);
        // Pitch frame: 9 frames, 4 = level **[inf: frame order from the sprite sheet]**.
        let slope = (z2 - z) / ground_dist((x, y), (x2, y2)).max(0.1);
        let pitch = if p.landed.is_some() { 6 } else { (4.0 - slope.atan() / std::f32::consts::FRAC_PI_2 * 8.0).round().clamp(0.0, 8.0) as usize };
        let obj = &s.rhs.objects[s.object];
        let t = AnimTable::new(obj);
        let Some(g) = t.group(obj, ids::ARROW, dir) else { return };
        let grp = &obj.groups[g];
        let k = pitch.min(grp.frames.len().saturating_sub(1));
        let offset: u64 = grp.frames[..k].iter().map(anim::frame_ticks).sum();
        let a = obj.anchor;
        let pos = (x.round() as i32, (y - z).round() as i32);
        s.group = g;
        s.pos = pos;
        s.origin = (pos.0 - a.0 as i32, pos.1 - a.1 as i32);
        s.sort_y = y.round() as i32 + 1;
        s.anim_start = now.saturating_sub(offset);
        s.anim_hold = false;
        s.hidden = false;
    }

    /// Advance actions, arrows, carried bodies and NPC timers; called at the end of `Scene::step`.
    pub fn step_actions(&mut self, tick: u64) {
        self.actions.now = tick;
        let mut npcs: Vec<usize> = self.actions.npcs.keys().copied().collect();
        npcs.sort_unstable();
        for &i in &npcs {
            let p = self.feet_of(i);
            let n = self.actions.npcs.get_mut(&i).unwrap();
            n.vel = n.last.map_or((0.0, 0.0), |l| (p.0 - l.0, p.1 - l.1));
            n.last = Some(p);
        }
        let mut heroes: Vec<usize> = self.actions.heroes.keys().copied().collect();
        heroes.sort_unstable();
        for &h in &heroes {
            self.advance_hero(h);
        }
        // Carried bodies ride on their carrier: 118 (lifted) then 119 (carried).
        for &h in &heroes {
            let Some(t) = self.actions.heroes[&h].carrying else { continue };
            self.follow_carrier(t, h);
            let s = &self.sprites[t];
            if s.anim == ids::BODY_LIFTED && tick.saturating_sub(s.anim_start) >= anim::group_ticks(s.group()) {
                let dir = sprite_dir(&self.sprites[h]);
                self.play(t, ids::BODY_CARRIED, dir, true);
            } else if s.anim == ids::BODY_CARRIED {
                let dir = sprite_dir(&self.sprites[h]);
                if sprite_dir(s) != dir {
                    let start = s.anim_start;
                    self.play(t, ids::BODY_CARRIED, dir, true);
                    self.sprites[t].anim_start = start;
                }
            }
        }
        // Arrows.
        let mut i = 0;
        while i < self.actions.projectiles.len() {
            let p = self.actions.projectiles[i];
            if let Some(at) = p.landed {
                if tick >= at + ARROW_STUCK_TICKS {
                    if let Some(s) = self.sprites.get_mut(p.sprite) {
                        s.hidden = true;
                    }
                    self.actions.projectiles.remove(i);
                    continue;
                }
                i += 1;
                continue;
            }
            if tick < p.start + p.ticks {
                self.place_arrow(&p, tick);
                i += 1;
                continue;
            }
            let aim = (p.to.0, p.to.1);
            let s = &self.sprites[p.target];
            let hit = !s.hidden && ground_dist(self.feet_of(p.target), aim) <= ARROW_HIT_RADIUS;
            self.actions.push(ActionEvent::ArrowLanded { tick, pos: aim, hit: hit.then_some(p.target) });
            if hit {
                self.on_npc_hit(p.target, Some(p.shooter), Hit { health: ARROW_DAMAGE, ko: 0 });
                if let Some(s) = self.sprites.get_mut(p.sprite) {
                    s.hidden = true;
                }
                self.actions.projectiles.remove(i);
            } else {
                self.actions.noise(aim, NoiseKind::ArrowImpact, p.shooter);
                self.actions.projectiles[i].landed = Some(tick);
                let p = self.actions.projectiles[i];
                self.place_arrow(&p, tick);
                i += 1;
            }
        }
        // NPC timers: hit reactions end, knocked-out characters get up.
        for i in npcs {
            let n = &self.actions.npcs[&i];
            if let Some(at) = n.recover_at
                && tick >= at
            {
                let dir = n.dir;
                self.actions.npcs.get_mut(&i).unwrap().recover_at = None;
                self.play(i, anim::ids::STAND, dir, false);
                if !self.actions.npcs[&i].down() {
                    self.ai.set_locked(i, false);
                }
                continue;
            }
            let n = &self.actions.npcs[&i];
            if let NpcState::KnockedOut { until } = n.state
                && tick >= until
                && !n.tied
                && n.carried_by.is_none()
            {
                let dir = n.dir;
                let n = self.actions.npcs.get_mut(&i).unwrap();
                n.state = NpcState::Active;
                n.ko = 0;
                let len = self.play(i, ids::GET_UP, dir, true);
                self.actions.npcs.get_mut(&i).unwrap().recover_at = Some(tick + len.max(1));
                self.actions.push(ActionEvent::WokeUp { tick, target: i });
            }
        }
    }
}
