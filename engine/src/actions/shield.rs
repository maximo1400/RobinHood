//! "Protect with the shield" (Will Scarlet item 7, MerryManA item 6; `notes/actions.md` §7).
//!
//! Decoded from Game.exe [bin]:
//! * The map click handler for items 6 / 7 (`FUN_004e0fb0`) queues element `0x6a` on the hero with
//!   the clicked point (param `0x1a`) and a protected character (param `0x1c`, `+0x4d94`, picked by
//!   `FUN_004c7e10(…, 0xc, …)` = a player character). With a protégé it first queues the escort
//!   element `0x15` (`FUN_00588530(1, 0x15, pc, 10, protégé, 50.0, 0)`).
//! * PC accept 0x494920 case `0x6a`: stores the point at `+0x5d4` (facing point), links the protégé
//!   (`FUN_004a0cc0`: bearer `+0x5e0` = protégé, protégé `+0x5e4` = bearer), then — unless the
//!   posture `+0x144` is already 0xc / 0xe — queues order 0xaa = 170 (raise). Already shielded with
//!   a protégé: escort element 0x15 (mode 6; distance 50 without a point, flag 0x20000 with one).
//! * Human accept `FUN_00472070`: element 0x6a → order 170 unless posture 0xc; 0xb0 → order 171 and
//!   posture 0xc; 0x6b → order 173 (lower); 0x6c → order 172 (a projectile hit the shield).
//! * PC dispatcher 0x496510: case 170 (0x499ac5) turns toward the facing point
//!   (`dir_from_vector` with the 0.5736 squash, `FUN_0049b3f0`) and plays 170; case 173 (0x499c8d)
//!   plays 173, then unlinks the protégé and clears the point (`FUN_004a0cc0(0)`) and goes back to
//!   posture 0; case 305 (0x499cc3) is the move while shielded: posture 0xe while walking, 0xc when
//!   arrived. Its anim comes from `FUN_0049f6c0`: the bearer keeps facing the point (or, without
//!   one, away from the protégé: `self − protégé`), and the angle `atan2(M × F, M · F)` between
//!   the walk `M` and that facing `F` picks 174 (< 45° or ≥ 315°), 176 (< 135°, a walk to his
//!   left on screen), 175 (< 225°) or 177 (to his right) [bin].
//! * Speed while escorting (`FUN_0046dae0` at `0x46de1d`, posture 0xe): ×1.0 under 25 px, ×1.5
//!   under 100 px, else ×2.0 of the distance to the protégé (`+0x150`), stored in the mover's
//!   `+0x98` [bin].
//! * Blocking (`FUN_004b82e0`, each projectile flight step): unless the projectile is already spent
//!   (vfunc +0x8c; arrows `+0x161`), `FUN_004b8890` walks every human in posture 0xc / 0xd / 0xe and
//!   tests the flight segment against its shape (`+0x294`, `FUN_004f0230`) and the facing
//!   (`dot(facing, velocity) < 0`: the projectile comes at the front half). On a block the
//!   projectile's vfunc +0x84 runs (arrow `FUN_004a6a70`: it sticks, `FUN_004a6b80(bearer, 1)`;
//!   apples, stones, purses, nets and nests: no-op), the impact sound plays (`FUN_004b8860`), and
//!   the bearer gets element 0x6c (order 172) unless 172 is already current. Melee never posts
//!   0x6c: the shield does not stop sword blows or punches.
//! * Anyone standing behind the bearer is covered the same way: the test is on the flight path,
//!   not on the target. A PC's projectile also never hits a shielding PC (`FUN_004b7b30`).
//! * How it ends: the action button again while shielded posts element 0x6b (`0x4de976`), and any
//!   other order lowers the shield first (`0x4128cd`: posture 0xc..0xe → element 0x6b queued
//!   before the order).
//!
//! * Taking cover (element 0x6d → order **319**, PC accept `0x4959d2`, dispatcher case 0x40
//!   `0x499e57`) [bin]: accepted only when the bearer (element source) is in posture 0xc / 0xd / 0xe
//!   and covers nobody yet (`+0x5e0 == 0`), else refused (vfunc `+0xc(6, 1)`). Unless the PC's
//!   `+0x3c` is 0xa, order 0xd (crouch down) is queued first **[inf: `+0x3c` read as the posture]**.
//!   On its first tick 319 links the PC as the bearer's protégé (`FUN_004a0cc0`); then, when he is
//!   more than **25 px** from the bearer and the bearer is reachable (`FUN_004f9260`), it queues a
//!   walk to him (element 0x15, mode 0x10, distance 0, flag 0x400) and element 0x6d again. No escort
//!   is posted to the bearer: he keeps his stance (his facing without a point turns away from the
//!   protégé, `FUN_0049f6c0`). [`Scene::order_take_cover`].
//! * Soldier shields: the block test covers every human in posture 0xc / 0xd / 0xe, soldiers
//!   included (anims 170–173: Soldier A00–A05, Blip00, Trainer, MerryManBow / MerryManStaff). Their
//!   AI raises the shield from the attack substates 0xb7 PROTECTING-WITH-SHIELD / 0xb8
//!   ADVANCING-WITH-SHIELD / 0xbb PHALANX (`FUN_00424d50` case 0xb3 `0x42b5ea`: element 0x6a facing
//!   the target's position `+0x1a`, timer 20; `0x42e750`: element 0xb0 hold, posture 0xc, then
//!   substate 0xb7), with archers in 0xb9 RUNNING-BEHIND-SHIELD-BEARER (`0x431469`). The engine
//!   models the bearer side ([`Scene::npc_raise_shield`], [`Scene::npc_lower_shield`], the block
//!   test, order 319 for NPCs); the AI substates that decide when live in `crate::ai::phalanx`.
//!
//! Engine model: the state lives in [`Shields`] (saved with the action state). The bearer faces the
//! clicked point, or away from the clicked teammate whom he then escorts; clicking the bearer
//! himself lowers the shield. The block check runs on every flight step of every projectile
//! ([`Scene::shield_flight_step`]): an arrow sticks in the shield, other missiles fly on (vfunc
//! `+0x84` is a no-op for them) but still make the bearer play 172. The shape `+0x294` is a thin
//! wall in front of the bearer ([`Scene::shield_wall`]) [bin]; its height band is not modelled (the
//! engine's flight test is 2D) **[eng]**.

use super::*;
use crate::orders::Mover;
use std::collections::BTreeMap;

/// Outcome of one flight step against the raised shields ([`Scene::shield_flight_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlightBlock {
    None,
    /// An arrow stuck in a shield.
    Stuck,
    /// A thrown missile struck a shield and flies on.
    Deflected,
}

/// MerryManA's shield item (`FUN_004e0fb0` handles HUD modes 6 and 7) [bin + data].
pub const ITEM_SHIELD_A: u32 = 6;
/// Will Scarlet's shield item [bin + data].
pub const ITEM_SHIELD: u32 = 7;
/// Raise the shield: order 0xaa (element 0x6a), 4 frames [bin + data].
pub const SHIELD_RAISE: u16 = 170;
/// Shield held (order 0xab, element 0xb0; one frame) [bin + data].
pub const SHIELD_HOLD: u16 = 171;
/// A projectile struck the shield (order 0xac, element 0x6c; sfx 203) [bin + data].
pub const SHIELD_BLOCK: u16 = 172;
/// Lower the shield (order 0xad, element 0x6b) [bin + data].
pub const SHIELD_LOWER: u16 = 173;
/// Shield walk forward / backward / left / right (`FUN_0049f6c0` returns 0xae, 0xaf, 0xb0, 0xb1)
/// [bin]: 176 walks to the bearer's left, 177 to his right ([`walk_anim`]).
pub const SHIELD_WALK_FWD: u16 = 174;
pub const SHIELD_WALK_BACK: u16 = 175;
pub const SHIELD_WALK_SIDE: u16 = 176;
pub const SHIELD_WALK_SIDE2: u16 = 177;
/// Escort distance to the protégé (`FUN_00588530(…, 50.0f, 0)`) [bin].
pub const ESCORT_DIST: f32 = 50.0;
/// With a facing point the bearer stands between the protégé and the point (flag 0x20000, distance
/// 0 in Game.exe); this offset from the protégé is **[inf]**.
pub const COVER_DIST: f32 = 30.0;
/// The bearer's blocking shape `+0x294` is an oriented box built by `FUN_005a4680(origin, dir, size)`
/// [bin]: centred [`SHIELD_WALL_AHEAD`] in front of `origin` along the facing, `size.x` wide across
/// it, `size.y` = [`SHIELD_WALL_DEPTH`] deep along it, `size.z` high. PCs (`0x49fcd0`): origin
/// = feet + [`SHIELD_ORIGIN_PC`] × facing; Will's shield (item 7, `FUN_0049d4f0(7)`) 40 × 5 × 50 from
/// z + 10, otherwise (MerryManA, item 6) 30 × 5 × 40 from z + 20. Soldiers (`0x4a5a50`): origin = feet
/// + [`SHIELD_ORIGIN_NPC`] × facing, width / height = fighting-profile u16 `+0x1a` / `+0x18`
/// ([`SwordProfile::extra`] `[3]` / `[2]`), from z + 10 (height ≥ 40) or z + 50 − height.
pub const SHIELD_WALL_AHEAD: f32 = 20.0;
pub const SHIELD_WALL_DEPTH: f32 = 5.0;
pub const SHIELD_ORIGIN_PC: f32 = 10.0;
pub const SHIELD_ORIGIN_NPC: f32 = 20.0;
/// PC shield widths (`0x49fcd0`): Will (item 7) and MerryManA (item 6) [bin].
pub const SHIELD_WIDTH_WILL: f32 = 40.0;
pub const SHIELD_WIDTH_A: f32 = 30.0;
/// Order 319 walks to the bearer only when more than this far from him (case 0x40, `25.0 <`) [bin].
pub const COVER_REACH: f32 = 25.0;
/// Order 319's walk (case 0x40 → element 0x15 `FUN_00588530(1, 0x15, p, 0x10, bearer, 0, 0x400)`,
/// run by `FUN_00467a50` → `FUN_0046bea0(bearer, 0x10)`) [bin]: the follow distance `+0x160` is
/// raised to 4.0 and, with flag 0x400, the destination is the free spot nearest the **bearer's own
/// feet** that fits the protégé's footprint (`FUN_004f5e50(box, bearer +0x24, layer)`). There is no
/// "behind" offset: the protégé ends up against the bearer on the side he came from. The engine has
/// no footprint search, so it stops this far from the bearer on the approach side **[eng]**.
pub const COVER_GAP: f32 = 20.0;
/// Arrival distance of the cover walk (`FUN_00467a50`: `+0x160 = max(+0x8c, 4.0)`) [bin].
pub const COVER_ARRIVE: f32 = 4.0;

/// One raised shield.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldState {
    /// Facing when there is neither a point nor a protégé.
    pub dir: u8,
    /// Point faced (`+0x5d4`).
    pub point: Option<(f32, f32)>,
    /// Character covered (`+0x5e0`).
    pub protege: Option<usize>,
    /// End of a block reaction (172) being played (for a soldier also the end of the raise 170).
    pub block_until: u64,
    /// The protégé came by himself (order 319): the bearer does not escort him.
    pub cover: bool,
}

/// Raised shields by bearer sprite.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shields {
    pub raised: BTreeMap<usize, ShieldState>,
}

impl Shields {
    pub fn serialize(&self, w: &mut crate::save::codec::BinWriter) {
        let v: Vec<_> = self.raised.iter().collect();
        w.vec(&v, |w, (k, s)| {
            w.usize(**k);
            w.u8(s.dir);
            w.opt(s.point.as_ref(), |w, &p| w.f32_pair(p));
            w.opt(s.protege.as_ref(), |w, &p| w.usize(p));
            w.u64(s.block_until);
            w.bool(s.cover);
        });
    }

    pub fn restore(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        let v = r.vec(|r| {
            Ok((
                r.usize()?,
                ShieldState {
                    dir: r.u8()? & 15,
                    point: r.opt(|r| r.f32_pair())?,
                    protege: r.opt(|r| r.usize())?,
                    block_until: r.u64()?,
                    cover: r.bool()?,
                },
            ))
        })?;
        self.raised = v.into_iter().collect();
        Ok(())
    }
}

/// Shield-walk anim for walking along screen vector `walk` while facing along `face`
/// (`FUN_0049f6c0(target)`) [bin]: `M = target − feet`, `F` = facing point − position (or self −
/// protégé), `a = FUN_005fca90(M, F, 1.0)` = `atan2(M × F, M · F)` with `M × F = M.x·F.y − M.y·F.x`
/// (no ground squash: the scale argument is 1.0), taken into [0, 2π): `< π/4` or `≥ 7π/4` → 174,
/// `< 3π/4` → 176, `< 5π/4` → 175, else 177. On screen (y down) 176 is a walk to the bearer's left
/// (anticlockwise of his facing), 177 to his right.
pub fn walk_anim(face: (f32, f32), walk: (f32, f32)) -> u16 {
    use std::f32::consts::PI;
    let cross = walk.0 * face.1 - walk.1 * face.0;
    let dot = walk.0 * face.0 + walk.1 * face.1;
    let mut a = if cross == 0.0 {
        if dot <= 0.0 { PI } else { 0.0 }
    } else {
        cross.atan2(dot)
    };
    if a < 0.0 {
        a += 2.0 * PI;
    }
    if a < PI / 4.0 || a >= 7.0 * PI / 4.0 {
        SHIELD_WALK_FWD
    } else if a < 3.0 * PI / 4.0 {
        SHIELD_WALK_SIDE
    } else if a < 5.0 * PI / 4.0 {
        SHIELD_WALK_BACK
    } else {
        SHIELD_WALK_SIDE2
    }
}

/// Speed factor of an escorting shield bearer (posture 0xe) `dist` px from his protégé
/// (`FUN_0046dae0`, the follow element: `|protégé − self|`, written to the mover's `+0x98`) [bin].
pub fn walk_speed(dist: f32) -> f32 {
    if dist < 25.0 {
        1.0
    } else if dist < 100.0 {
        1.5
    } else {
        2.0
    }
}

/// A bearer walking with the shield up this tick: facing dir, facing vector, speed factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShieldWalk {
    pub dir: u8,
    pub face: (f32, f32),
    pub speed: f32,
}

/// Ground-scale unit vector of facing `dir` (0 = up, clockwise).
fn facing_vec(dir: u8) -> (f32, f32) {
    let a = dir as f32 * std::f32::consts::TAU / 16.0;
    (a.sin(), -a.cos())
}

/// One tick of a shield-walking mover facing `face` (case 305 of 0x496510). Doors, ladders and
/// jumps are crossed with the plain [`Mover::step`].
pub fn step_mover(m: &mut Mover, obj: &crate::formats::rhs::RhsObject, table: &AnimTable, w: ShieldWalk) {
    if m.climb.transit.is_some()
        || m.climb.at_link.is_some()
        || m.climb.shaft.is_some()
        || !table.has(SHIELD_WALK_FWD)
        || !m.is_moving()
    {
        m.step(obj, table);
        return;
    }
    m.ticks += 1;
    m.climb.vis_change = None;
    let target = m.path[m.next].pos;
    let anim = walk_anim(w.face, (target.0 - m.pos.0, target.1 - m.pos.1));
    let anim = if table.has(anim) { anim } else { SHIELD_WALK_FWD };
    m.dir = w.dir & 15;
    if anim != m.anim {
        m.set_anim(anim, obj, table);
    }
    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
    let Some(step) = m.frame_step(obj, false) else { return };
    if step == 0.0 {
        return;
    }
    m.advance(step * w.speed);
    if !m.is_moving() {
        m.path.clear();
        m.next = 0;
        m.go_idle(obj, table);
    }
}

impl Scene {
    /// Hero `h` holds his shield up (posture 0xc / 0xe).
    pub fn shield_raised(&self, h: usize) -> bool {
        self.actions.shields.raised.contains_key(&h)
    }

    /// Protégé of shield bearer `h`.
    pub fn shield_protege(&self, h: usize) -> Option<usize> {
        self.actions.shields.raised.get(&h).and_then(|s| s.protege)
    }

    /// Facing a raised shield is held at (`FUN_0049f6c0`).
    pub fn shield_dir(&self, h: usize) -> Option<u8> {
        self.shield_facing(h).map(|(d, _)| d)
    }

    /// Facing dir and screen vector of a raised shield (`FUN_0049f6c0`): toward the point, else away
    /// from the protégé (`self − protégé`), else the kept dir.
    fn shield_facing(&self, h: usize) -> Option<(u8, (f32, f32))> {
        let s = self.actions.shields.raised.get(&h)?;
        let me = self.feet_of(h);
        let toward = |b: (f32, f32), a: (f32, f32)| {
            let v = (b.0 - a.0, b.1 - a.1);
            (v.0.abs() + v.1.abs() >= 1.0).then(|| (dir_from_vector(v.0, v.1), v))
        };
        if let Some(p) = s.point
            && let Some(f) = toward(p, me)
        {
            return Some(f);
        }
        if let Some(p) = s.protege
            && let Some(f) = toward(me, self.feet_of(p))
        {
            return Some(f);
        }
        Some((s.dir, crate::anim::dir_vector(s.dir)))
    }

    /// Shield walks of the bearers walking this tick (for the mover step in `Scene::step`). The
    /// speed factor applies to a bearer escorting a protégé (`FUN_0046dae0`, [`walk_speed`] of the
    /// distance between them); a plain move with the shield up keeps ×1 **[inf: `+0x98` default]**.
    pub fn shield_walkers(&self) -> HashMap<usize, ShieldWalk> {
        self.actions
            .shields
            .raised
            .iter()
            .filter(|&(&h, _)| !self.actions.heroes.get(&h).is_some_and(|x| x.busy()))
            .filter_map(|(&h, s)| {
                let (dir, face) = self.shield_facing(h)?;
                let speed = s.protege.map_or(1.0, |p| {
                    let (a, b) = (self.feet_of(h), self.feet_of(p));
                    walk_speed((a.0 - b.0).hypot(a.1 - b.1))
                });
                Some((h, ShieldWalk { dir, face, speed }))
            })
            .collect()
    }

    /// Whether hero `h` could raise (or lower) the shield.
    pub(super) fn can_shield(&self, h: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.down() {
            return Err("hero is down");
        }
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        if !hero
            .stats
            .as_ref()
            .is_some_and(|s| s.has_item(ITEM_SHIELD) || s.has_item(ITEM_SHIELD_A))
        {
            return Err("no such item");
        }
        if !AnimTable::new(self.sprites[h].object()).has(SHIELD_RAISE) {
            return Err("no such item");
        }
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        Ok(())
    }

    /// Armed shield fired at map point `at` (`FUN_004e0fb0`): on the bearer himself it lowers a
    /// raised shield; on another hero it covers him (escort); elsewhere the shield faces `at`.
    pub(super) fn order_shield_at(&mut self, h: usize, at: (f32, f32)) -> Result<(), &'static str> {
        self.can_shield(h)?;
        let tick = self.actions.now;
        match crate::game::pick_hero(self, at, tick) {
            Some(v) if v == h => self.order_shield(h, None, None),
            Some(v) if !self.hero_down(v) => self.order_shield(h, None, Some(v)),
            _ => self.order_shield(h, Some(at), None),
        }
    }

    /// Shield order: no point and no protégé toggles (raise facing ahead / lower); otherwise raise
    /// (or re-aim a raised shield) toward `point`, or cover `protege`.
    pub fn order_shield(
        &mut self,
        h: usize,
        point: Option<(f32, f32)>,
        protege: Option<usize>,
    ) -> Result<(), &'static str> {
        self.can_shield(h)?;
        if protege == Some(h) {
            return Err("cannot cover oneself");
        }
        if let Some(p) = protege
            && !self.actions.heroes.contains_key(&p)
        {
            return Err("not a teammate");
        }
        if point.is_none() && protege.is_none() {
            if self.shield_raised(h) {
                self.lower_shield(h);
                return Ok(());
            }
        }
        let dir = sprite_dir(&self.sprites[h]);
        if self.shield_raised(h) {
            // Element 0x6a on a raised shield: new point / protégé, no raise (0x494920).
            self.cancel_actions(&[h]);
            self.order_stop(&[h]);
            self.unlink_protege(h);
            let s = self.actions.shields.raised.get_mut(&h).unwrap();
            s.point = point;
            s.protege = protege;
            s.cover = false;
            return Ok(());
        }
        let mut steps = VecDeque::new();
        if self.crouched(h) {
            steps.push_back(Step::Play {
                anim: ids::STAND_UP,
                face: None,
                effect: Effect::None,
            });
            steps.push_back(Step::SetCrouched(false));
        }
        steps.push_back(Step::Play {
            anim: SHIELD_RAISE,
            face: None,
            effect: Effect::None,
        });
        // Case 170 (0x499ac5) turns toward the point before raising; with a protégé the bearer
        // faces away from him (`FUN_0049f6c0`).
        let face = point.map(|p| (p, self.feet_of(h))).or_else(|| protege.map(|v| (self.feet_of(h), self.feet_of(v))));
        let face = face
            .filter(|(b, a)| (b.0 - a.0).abs() + (b.1 - a.1).abs() >= 1.0)
            .map_or(dir, |(b, a)| dir_from_vector(b.0 - a.0, b.1 - a.1));
        self.order_stop(&[h]);
        if let Some(m) = self.sprites[h].motion.as_deref_mut() {
            m.dir = face;
        }
        self.start_steps(h, steps);
        self.actions.shields.raised.insert(
            h,
            ShieldState {
                dir: face,
                point,
                protege,
                block_until: 0,
                cover: false,
            },
        );
        Ok(())
    }

    /// Lower hero `h`'s shield (order 173; case 0x499c8d unlinks the protégé).
    pub fn lower_shield(&mut self, h: usize) {
        if self.actions.shields.raised.remove(&h).is_none() {
            return;
        }
        self.start_steps(
            h,
            VecDeque::from([Step::Play {
                anim: SHIELD_LOWER,
                face: None,
                effect: Effect::None,
            }]),
        );
    }

    /// Put hero `h`'s shield away without the lowering anim: another pose (a walk, an item anim, a
    /// crouch) takes the stance over **[inf]**.
    pub(crate) fn drop_shield(&mut self, h: usize) {
        self.actions.shields.raised.remove(&h);
    }

    fn unlink_protege(&mut self, h: usize) {
        if let Some(s) = self.actions.shields.raised.get_mut(&h) {
            s.protege = None;
        }
    }

    /// Any order other than the shield's own lowers a raised shield first (`0x4128cd` queues
    /// element 0x6b ahead of it) [bin].
    pub(super) fn shield_before_steps(&mut self, h: usize, steps: &mut VecDeque<Step>) {
        if self.actions.shields.raised.remove(&h).is_none() {
            return;
        }
        if AnimTable::new(self.sprites[h].object()).has(SHIELD_LOWER) {
            steps.push_front(Step::Play {
                anim: SHIELD_LOWER,
                face: None,
                effect: Effect::None,
            });
        }
    }

    /// Idle anim of a hero with his shield up (posture 0xc → 171).
    pub(super) fn shield_idle(&self, h: usize) -> Option<u16> {
        (self.shield_raised(h) && AnimTable::new(self.sprites[h].object()).has(SHIELD_HOLD)).then_some(SHIELD_HOLD)
    }

    /// First shield bearer, other than `shooter`, whose front a projectile flying `from` → `to`
    /// strikes (`FUN_004b8890`).
    pub fn shield_block(&self, from: (f32, f32), to: (f32, f32), shooter: usize) -> Option<usize> {
        let v = (to.0 - from.0, (to.1 - from.1) * Y_STRETCH);
        let mut best: Option<(f32, usize)> = None;
        for &b in self.actions.shields.raised.keys() {
            if b == shooter || self.is_down(b) || self.sprites.get(b).is_none_or(|s| s.hidden) {
                continue;
            }
            let Some(dir) = self.shield_dir(b) else { continue };
            let f = facing_vec(dir);
            if f.0 * v.0 + f.1 * v.1 >= 0.0 {
                continue;
            }
            let Some((c, half_w)) = self.shield_wall(b, f) else { continue };
            // Segment vs. oriented box in ground space (axes: facing `f`, across `(-f.1, f.0)`).
            let rel = ((from.0 - c.0), (from.1 - c.1) * Y_STRETCH);
            let (a0, a1) = (rel.0 * f.0 + rel.1 * f.1, v.0 * f.0 + v.1 * f.1);
            let (b0, b1) = (-rel.0 * f.1 + rel.1 * f.0, -v.0 * f.1 + v.1 * f.0);
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for (p0, d, h) in [(a0, a1, SHIELD_WALL_DEPTH * 0.5), (b0, b1, half_w)] {
                if d.abs() < 1e-6 {
                    if p0.abs() > h {
                        lo = 1.0;
                        hi = 0.0;
                    }
                } else {
                    let (t0, t1) = ((-h - p0) / d, (h - p0) / d);
                    lo = lo.max(t0.min(t1));
                    hi = hi.min(t0.max(t1));
                }
            }
            if lo <= hi && best.is_none_or(|(bt, _)| lo < bt) {
                best = Some((lo, b));
            }
        }
        best.map(|(_, b)| b)
    }

    /// Ground-space centre and half width of bearer `b`'s shield wall facing `f` (unit ground
    /// vector) — see [`SHIELD_WALL_AHEAD`] [bin]. `None` for a zero-width shield.
    pub fn shield_wall(&self, b: usize, f: (f32, f32)) -> Option<((f32, f32), f32)> {
        let (origin, width) = match self.actions.heroes.get(&b) {
            Some(h) => {
                let will = h.stats.as_ref().is_some_and(|s| s.has_item(ITEM_SHIELD));
                (SHIELD_ORIGIN_PC, if will { SHIELD_WIDTH_WILL } else { SHIELD_WIDTH_A })
            }
            // No fighting profile (synthetic test actors): Will's width **[eng]**.
            None => (SHIELD_ORIGIN_NPC, self.sword_of(b).map_or(SHIELD_WIDTH_WILL, |p| p.extra[3] as f32)),
        };
        if width <= 0.0 {
            return None;
        }
        let p = self.feet_of(b);
        let ahead = origin + SHIELD_WALL_AHEAD;
        Some(((p.0 + f.0 * ahead, p.1 + f.1 * ahead / Y_STRETCH), width * 0.5))
    }

    /// A projectile struck bearer `b`'s shield: order 172 unless it is current (element 0x6c).
    pub(super) fn shield_struck(&mut self, b: usize) {
        let now = self.actions.now;
        let Some(s) = self.actions.shields.raised.get(&b) else { return };
        if s.block_until > now
            || self.actions.heroes.get(&b).is_some_and(|x| x.busy())
            || self.actions.npcs.get(&b).is_some_and(|n| n.running.is_some())
            || self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving())
        {
            return;
        }
        let Some(dir) = self.shield_dir(b) else { return };
        if !AnimTable::new(self.sprites[b].object()).has(SHIELD_BLOCK) {
            return;
        }
        let len = self.play(b, SHIELD_BLOCK, dir, true);
        self.actions.shields.raised.get_mut(&b).unwrap().block_until = now + len.max(1);
    }

    /// Per tick: drop shields of downed heroes, hold the stance facing the point / away from the
    /// protégé, and escort the protégé (element 0x15).
    pub(super) fn step_shields(&mut self, tick: u64) {
        let bearers: Vec<usize> = self.actions.shields.raised.keys().copied().collect();
        for b in bearers {
            // A bearer in a leg-up (stance or rider) has his own poses: the shield is put away.
            let npc = !self.actions.heroes.contains_key(&b);
            let gone = (npc && !self.actions.npcs.contains_key(&b))
                || self.is_down(b)
                || self.hero_netted(b)
                || self.legup_of(b).is_some();
            if gone {
                self.actions.shields.raised.remove(&b);
                continue;
            }
            if let Some(p) = self.shield_protege(b)
                && (!(self.actions.heroes.contains_key(&p) || self.actions.npcs.contains_key(&p)) || self.is_down(p)
                    || (self.sprites[p].hidden && !self.inside_building(p)))
            {
                self.unlink_protege(b);
            }
            if self.actions.heroes.get(&b).is_some_and(|x| x.busy()) {
                continue;
            }
            let st = self.actions.shields.raised[&b];
            if npc {
                // A soldier's own stance: 171 once the raise / block is over, unless the AI plays
                // something else (a walk, a strike).
                let a = self.sprites[b].anim;
                let idle = [anim::ids::IDLE_REST, anim::ids::STAND, SHIELD_RAISE, SHIELD_BLOCK].contains(&a);
                let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
                if st.block_until <= tick && idle && !moving && let Some(dir) = self.shield_dir(b) {
                    self.play(b, SHIELD_HOLD, dir, true);
                }
                continue;
            }
            let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
            if let Some(p) = st.protege
                && !st.cover
            {
                self.escort(b, p, st.point, moving, tick);
            }
            let moving = self.sprites[b].motion.as_deref().is_some_and(|m| m.is_moving());
            if moving || st.block_until > tick {
                continue;
            }
            let Some(dir) = self.shield_dir(b) else { continue };
            if self.shield_idle(b).is_none() {
                continue;
            }
            let s = &self.sprites[b];
            if s.anim != SHIELD_HOLD || sprite_dir(s) != dir {
                self.play(b, SHIELD_HOLD, dir, true);
            }
        }
    }

    /// Flight step of projectile `i` at `tick` (`FUN_004b82e0`): the segment flown since the last
    /// tick meets a raised shield's front (`FUN_004b8890`) [bin]. An arrow sticks in it
    /// (`FUN_004a6a70` → `FUN_004a6b80(bearer, 1)`) → [`FlightBlock::Stuck`]; other missiles fly on
    /// (their vfunc `+0x84` is a no-op) → [`FlightBlock::Deflected`]: `FUN_004b82e0` returns
    /// before the hit tests of that step, the next step may hit the bearer [bin]. Either way the impact sound plays
    /// (`FUN_004b8860`) and the bearer gets element 0x6c (172) unless 172 is current. A spent arrow
    /// (vfunc `+0x8c`, `+0x161`) is never tested.
    pub(super) fn shield_flight_step(&mut self, i: usize, tick: u64) -> FlightBlock {
        let p = self.actions.projectiles[i];
        if p.landed.is_some() || self.actions.shields.raised.is_empty() {
            return FlightBlock::None;
        }
        let prev = Self::arrow_at(&p, tick.saturating_sub(1).max(p.start));
        let cur = Self::arrow_at(&p, tick.max(p.start));
        // Shields are tested in feet coordinates: a flight is brought to the level it ends on [eng].
        let lift = match p.flight {
            Some(_) if self.actions.npcs.contains_key(&p.target) || self.actions.heroes.contains_key(&p.target) => self.foot3(p.target).2,
            Some(_) => p.to.2,
            None => 0.0,
        };
        let (prev, cur) = ((prev.0, prev.1 - lift), (cur.0, cur.1 - lift));
        let Some(b) = self.shield_block(prev, cur, p.shooter) else {
            return FlightBlock::None;
        };
        let at = self.feet_of(b);
        if p.kind != Missile::Arrow {
            self.shield_struck(b);
            return FlightBlock::Deflected;
        }
        self.actions.push(ActionEvent::ArrowLanded { tick, pos: at, hit: None });
        let q = &mut self.actions.projectiles[i];
        (q.to.0, q.to.1) = at;
        q.landed = Some(tick);
        if q.flight.take().is_some() {
            q.to.2 = 30.0;
            q.ticks = 1;
        }
        let q = *q;
        self.place_arrow(&q, tick);
        self.shield_struck(b);
        FlightBlock::Stuck
    }

    /// Soldier `n` raises his shield facing `point` (element 0x6a → human accept `FUN_00472070` →
    /// order 170, then 171 / posture 0xc) [bin]. Called by the AI shield substates (`crate::ai::phalanx`).
    pub fn npc_raise_shield(&mut self, n: usize, point: (f32, f32)) -> Result<(), &'static str> {
        if !self.actions.npcs.contains_key(&n) || self.is_down(n) {
            return Err("not a standing soldier");
        }
        if !AnimTable::new(self.sprites[n].object()).has(SHIELD_RAISE) {
            return Err("no shield");
        }
        let me = self.feet_of(n);
        let dir = if (point.0 - me.0).abs() + (point.1 - me.1).abs() >= 1.0 {
            dir_from_vector(point.0 - me.0, point.1 - me.1)
        } else {
            sprite_dir(&self.sprites[n])
        };
        if let Some(s) = self.actions.shields.raised.get_mut(&n) {
            s.point = Some(point);
            return Ok(());
        }
        let len = self.play(n, SHIELD_RAISE, dir, true);
        let until = self.actions.now + len.max(1);
        self.actions.shields.raised.insert(n, ShieldState { dir, point: Some(point), protege: None, block_until: until, cover: false });
        Ok(())
    }

    /// Soldier `n` lowers his shield (element 0x6b → order 173) [bin].
    pub fn npc_lower_shield(&mut self, n: usize) {
        if self.actions.npcs.contains_key(&n) && self.actions.shields.raised.remove(&n).is_some() && !self.is_down(n) {
            let dir = sprite_dir(&self.sprites[n]);
            self.play(n, SHIELD_LOWER, dir, true);
        }
    }

    /// Whether `p` may take cover behind bearer `b` (PC accept 0x6d, `0x4959d2`): `b` holds a raised
    /// shield and covers nobody else [bin].
    pub fn can_take_cover(&self, p: usize, b: usize) -> Result<(), &'static str> {
        if p == b {
            return Err("cannot cover oneself");
        }
        let s = self.actions.shields.raised.get(&b).ok_or("no shield raised")?;
        if s.protege.is_some_and(|x| x != p) {
            return Err("already covering someone");
        }
        if self.is_down(p) || self.is_down(b) {
            return Err("down");
        }
        if let Some(x) = self.actions.heroes.get(&p) {
            if x.netted.is_some() {
                return Err("trapped in a net");
            }
            if x.carrying.is_some() {
                return Err("carrying a body");
            }
        } else if !self.actions.npcs.contains_key(&p) {
            return Err("not a character");
        }
        Ok(())
    }

    /// Order 319: `p` crouches **[inf]**, registers as bearer `b`'s protégé at once (first tick of
    /// case 0x40, `FUN_004a0cc0`) and, when more than [`COVER_REACH`] away, walks up against him on
    /// the side he approaches from ([`COVER_GAP`], [`COVER_ARRIVE`]) [bin]. The bearer keeps his
    /// stance (no escort) [bin].
    pub fn order_take_cover(&mut self, p: usize, b: usize) -> Result<(), &'static str> {
        self.can_take_cover(p, b)?;
        // Leave any other bearer `p` was sheltering behind.
        for s in self.actions.shields.raised.values_mut() {
            if s.protege == Some(p) {
                s.protege = None;
                s.cover = false;
            }
        }
        let s = self.actions.shields.raised.get_mut(&b).unwrap();
        s.protege = Some(p);
        s.cover = true;
        if !self.actions.heroes.contains_key(&p) {
            return Ok(());
        }
        let bp = self.feet_of(b);
        // Approach side (ground metric); a protégé standing on the bearer falls back to his back.
        let pp = self.feet_of(p);
        let away = (pp.0 - bp.0, (pp.1 - bp.1) * Y_STRETCH);
        let face = self.shield_facing(b).map_or((0.0, 0.0), |(_, f)| f);
        let back = (-face.0, -face.1);
        let dir = [away, back].into_iter().find(|d| d.0.hypot(d.1) >= 1.0);
        let spot = dir.map_or(bp, |d| {
            let l = d.0.hypot(d.1);
            (bp.0 + d.0 / l * COVER_GAP, bp.1 + d.1 / l * COVER_GAP / Y_STRETCH)
        });
        let mut steps = VecDeque::new();
        if !self.crouched(p) && AnimTable::new(self.sprites[p].object()).has(ids::CROUCH_DOWN) {
            steps.push_back(Step::Play { anim: ids::CROUCH_DOWN, face: None, effect: Effect::None });
            steps.push_back(Step::SetCrouched(true));
        }
        if ground_dist(self.feet_of(p), bp) > COVER_REACH {
            steps.push_back(Step::ApproachPoint { at: (spot.0.round() as i32, spot.1.round() as i32), reach: COVER_ARRIVE });
        }
        self.cancel_actions(&[p]);
        self.order_stop(&[p]);
        if !steps.is_empty() {
            self.start_steps(p, steps);
        }
        Ok(())
    }

    /// Keep bearer `b` by protégé `p`: between him and the facing point, else within
    /// [`ESCORT_DIST`] on the side he stands.
    fn escort(&mut self, b: usize, p: usize, point: Option<(f32, f32)>, moving: bool, tick: u64) {
        let (me, pp) = (self.feet_of(b), self.feet_of(p));
        let unit = |a: (f32, f32), z: (f32, f32)| {
            let g = (z.0 - a.0, (z.1 - a.1) * Y_STRETCH);
            let l = g.0.hypot(g.1);
            (l >= 1.0).then(|| (g.0 / l, g.1 / l / Y_STRETCH))
        };
        let spot = match point {
            Some(pt) => unit(pp, pt).map(|u| (pp.0 + u.0 * COVER_DIST, pp.1 + u.1 * COVER_DIST)),
            None if ground_dist(me, pp) > ESCORT_DIST + 10.0 => {
                unit(pp, me).map(|u| (pp.0 + u.0 * ESCORT_DIST, pp.1 + u.1 * ESCORT_DIST))
            }
            None => None,
        };
        let Some(spot) = spot else { return };
        if ground_dist(me, spot) <= 10.0 {
            return;
        }
        let goal = self.sprites[b].motion.as_deref().and_then(|m| m.path.last()).map(|q| q.pos);
        let stale = goal.is_none_or(|g| ground_dist(g, spot) > 24.0);
        if (!moving || (stale && tick % 8 == 0)) && stale {
            self.order_move(&[b], spot, false);
        }
    }
}

#[cfg(test)]
mod tests {
    //! Shield tests on the shipped data (skipped when `game/` is missing).
    use super::super::tests::{MISSION, hero, place_near, run};
    use super::*;
    use crate::gamedata::test_game_data;

    fn scene() -> Option<Scene> {
        let gd = test_game_data()?;
        let mut s = Scene::load(&gd, MISSION).unwrap();
        s.ai.enabled = false;
        Some(s)
    }

    /// An enemy soldier that can shoot (anims 85 / 93 / 86), standing on a walk area.
    fn archer(s: &Scene) -> Option<usize> {
        let mut v: Vec<usize> = s
            .actions
            .npcs
            .keys()
            .copied()
            .filter(|&i| {
                let sp = &s.sprites[i];
                let t = AnimTable::new(sp.object());
                !sp.hidden
                    && !s.actions.npcs[&i].is_civilian
                    && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                    && [ids::BOW_DRAW, ids::BOW_SHOOT, ids::BOW_PUT_AWAY].iter().all(|&a| t.has(a))
            })
            .collect();
        v.sort_unstable();
        v.first().copied()
    }

    fn feet_dir(s: &Scene, from: usize, to: (f32, f32)) -> u8 {
        let a = s.feet_of(from);
        dir_from_vector(to.0 - a.0, to.1 - a.1)
    }

    #[test]
    fn will_slot_raises_and_lowers_the_shield() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        assert!(
            (0..3).any(|k| s.slot_order(w, k) == Some(Order::Shield)),
            "Will's item 7 maps to the shield order"
        );
        assert!(s.can_order(w, Order::Shield, usize::MAX).is_ok());
        let r = hero(&s, "RobinHood");
        assert_eq!(s.can_order(r, Order::Shield, usize::MAX), Err("no such item"));
        let p = s.feet_of(w);
        let point = (p.0 + 200.0, p.1);
        s.order_at(w, Order::Shield, point).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(s.shield_raised(w));
        assert!(seen[0].contains(&SHIELD_RAISE), "anims {:?}", seen[0]);
        assert_eq!(s.sprites[w].anim, SHIELD_HOLD, "anims {:?}", seen[0]);
        assert_eq!(sprite_dir(&s.sprites[w]), feet_dir(&s, w, point), "faces the clicked point");
        // Clicking the bearer lowers it (element 0x6b → 173).
        s.order_action(w, Order::Shield, w).unwrap();
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(!s.shield_raised(w));
        assert!(seen[0].contains(&SHIELD_LOWER), "anims {:?}", seen[0]);
        assert_ne!(s.sprites[w].anim, SHIELD_HOLD);
    }

    #[test]
    fn another_order_lowers_the_shield_first() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 - 100.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 40, &[w], &mut seen);
        assert!(s.shield_raised(w));
        s.order_crouch(w, true).unwrap();
        run(&mut s, &mut t, 60, &[w], &mut seen);
        assert!(!s.shield_raised(w));
        let lower = seen[0].iter().position(|&a| a == SHIELD_LOWER).expect("lowered");
        let crouch = seen[0].iter().position(|&a| a == ids::CROUCH_DOWN).expect("crouched");
        assert!(lower < crouch, "anims {:?}", seen[0]);
    }

    /// An arrow at the front of the shield sticks in it (172 played, no damage); from behind it
    /// hits; a teammate behind the bearer is covered.
    #[test]
    fn shield_blocks_arrows_from_the_front_only() {
        let Some(mut s) = scene() else { return };
        let a = archer(&s).expect("an archer in H02");
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        place_near(&mut s, w, a, 160.0);
        let health = s.actions.heroes[&w].health;
        s.order_shield(w, Some(s.feet_of(a)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![], vec![]]);
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, w), "archer shoots");
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert!(seen[1].contains(&ids::BOW_SHOOT), "archer anims {:?}", seen[1]);
        assert_eq!(s.actions.heroes[&w].health, health, "blocked from the front");
        assert!(seen[0].contains(&SHIELD_BLOCK), "will anims {:?}", seen[0]);
        assert!(s.shield_raised(w));

        // Robin right behind Will (on the far side from the archer) is covered too.
        place_near(&mut s, r, a, 190.0);
        let rh = s.actions.heroes[&r].health;
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, r));
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert_eq!(s.actions.heroes[&r].health, rh, "covered behind the shield");

        // Facing away, the arrow hits.
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        run(&mut s, &mut t, 30, &[w, a], &mut seen);
        assert!(s.npc_shoot(a, w));
        run(&mut s, &mut t, 150, &[w, a], &mut seen);
        assert!(s.actions.heroes[&w].health < health, "hit from behind");
    }

    #[test]
    fn block_check_geometry() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 100.0, p.1)), None).unwrap();
        // From the right (the front) through Will: blocked; passing 40 px away: not.
        assert_eq!(s.shield_block((p.0 + 200.0, p.1), (p.0 - 50.0, p.1), usize::MAX), Some(w));
        assert_eq!(s.shield_block((p.0 + 200.0, p.1 + 40.0), (p.0 - 50.0, p.1 + 40.0), usize::MAX), None);
        // From the left (behind): not blocked.
        assert_eq!(s.shield_block((p.0 - 200.0, p.1), (p.0 + 50.0, p.1), usize::MAX), None);
        // The bearer's own projectiles are never stopped.
        assert_eq!(s.shield_block((p.0 + 200.0, p.1), (p.0 - 50.0, p.1), w), None);
    }

    #[test]
    fn walking_with_the_shield_keeps_facing() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let p = s.feet_of(w);
        let point = (p.0 + 400.0, p.1);
        s.order_shield(w, Some(point), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        let face = sprite_dir(&s.sprites[w]);
        // Walk away from the point: backward shield walk (175), still facing the point.
        let n = s.order_move(&[w], (p.0 - 80.0, p.1), false);
        assert!(n > 0, "Will can walk there");
        let mut walked = false;
        for _ in 0..200 {
            run(&mut s, &mut t, 1, &[w], &mut seen);
            if s.sprites[w].motion.as_deref().is_some_and(|m| m.is_moving()) {
                walked = true;
                let d = sprite_dir(&s.sprites[w]) as i32;
                assert!((d - face as i32).rem_euclid(16) <= 1 || (face as i32 - d).rem_euclid(16) <= 1);
            }
        }
        assert!(walked);
        assert!(s.shield_raised(w));
        assert!(
            seen[0].iter().any(|a| (SHIELD_WALK_FWD..=SHIELD_WALK_SIDE2).contains(a)),
            "anims {:?}",
            seen[0]
        );
        assert!(!seen[0].contains(&crate::anim::ids::WALK), "anims {:?}", seen[0]);
        assert_eq!(s.sprites[w].anim, SHIELD_HOLD);
    }

    /// `FUN_0049f6c0`: the quadrant of `atan2(M × F, M · F)` (y down on screen). Facing east, a walk
    /// north (to his left) is 176 and a walk south (to his right) is 177.
    #[test]
    fn shield_walk_side_follows_the_decoded_angle() {
        let east = (1.0, 0.0);
        assert_eq!(walk_anim(east, (5.0, 0.0)), SHIELD_WALK_FWD);
        assert_eq!(walk_anim(east, (-5.0, 0.0)), SHIELD_WALK_BACK);
        assert_eq!(walk_anim(east, (0.0, -5.0)), SHIELD_WALK_SIDE);
        assert_eq!(walk_anim(east, (0.0, 5.0)), SHIELD_WALK_SIDE2);
        // Boundaries: exactly 45° is already 176; exactly 315° is 174 again.
        assert_eq!(walk_anim(east, (1.0, -1.0)), SHIELD_WALK_SIDE);
        assert_eq!(walk_anim(east, (1.0, 1.0)), SHIELD_WALK_FWD);
        // No ground squash: (2, -1) is 26.6° off the facing, forward.
        assert_eq!(walk_anim(east, (2.0, -1.0)), SHIELD_WALK_FWD);
        // Speed by the distance to the protégé (`FUN_0046dae0`).
        assert_eq!(walk_speed(24.9), 1.0);
        assert_eq!(walk_speed(25.0), 1.5);
        assert_eq!(walk_speed(99.9), 1.5);
        assert_eq!(walk_speed(100.0), 2.0);
    }

    #[test]
    fn shield_stops_escorting_a_removed_teammate() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        s.order_shield(w, None, Some(r)).unwrap();
        s.step(1);
        assert_eq!(s.shield_protege(w), Some(r));
        s.sprites[r].hidden = true;
        s.script_absent.insert(r);
        s.step(2);
        assert_eq!(s.shield_protege(w), None);
        assert!(s.shield_raised(w));
    }

    #[test]
    fn protege_is_escorted_and_shield_state_round_trips() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        s.order_shield(w, None, Some(r)).unwrap();
        assert_eq!(s.shield_protege(w), Some(r));
        let mut out = crate::save::codec::BinWriter::default();
        s.actions.shields.serialize(&mut out);
        let bytes = out.into_bytes();
        let mut back = Shields::default();
        back.restore(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
        assert_eq!(back, s.actions.shields);
        // Robin walks off: Will follows him (element 0x15, 50 px).
        let rp = s.feet_of(r);
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        assert!(s.order_move(&[r], (rp.0 + 250.0, rp.1), false) > 0);
        let before = ground_dist(s.feet_of(w), s.feet_of(r));
        run(&mut s, &mut t, 400, &[w], &mut seen);
        let after = ground_dist(s.feet_of(w), s.feet_of(r));
        assert!(after <= ESCORT_DIST + 25.0 || after < before, "before {before} after {after}");
        assert!(s.shield_raised(w));
    }

    /// A projectile flying from `from` to `to` over `ticks` ticks, shot by `shooter` at no one.
    fn fly(s: &mut Scene, kind: Missile, shooter: usize, from: (f32, f32), to: (f32, f32), ticks: u64) {
        let p = Projectile {
            kind,
            sprite: usize::MAX,
            shooter,
            target: usize::MAX,
            from: (from.0, from.1, 40.0),
            to: (to.0, to.1, 30.0),
            start: s.actions.now,
            ticks,
            peak: 0.001,
            flight: None,
            landed: None,
            beggar_ignored: false,
            origin: ((from.0, from.1), 0),
        };
        s.actions.projectiles.push(p);
    }

    /// `FUN_004b82e0` tests every flight step: the arrow sticks in the shield when it reaches it,
    /// half way through its flight, not when it lands.
    #[test]
    fn arrow_sticks_in_the_shield_mid_flight() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        s.drain_action_events();
        fly(&mut s, Missile::Arrow, r, (p.0 + 300.0, p.1), (p.0 - 300.0, p.1), 40);
        let start = s.actions.now;
        let mut stuck = None;
        for _ in 0..40 {
            run(&mut s, &mut t, 1, &[w], &mut seen);
            if let Some(q) = s.actions.projectiles.iter().find(|q| q.kind == Missile::Arrow && q.start == start) {
                if q.landed.is_some() && stuck.is_none() {
                    stuck = Some((s.actions.now - start, (q.to.0, q.to.1)));
                }
            }
        }
        let (dt, at) = stuck.expect("the arrow stuck");
        assert!((18..=22).contains(&dt), "stuck after {dt} of 40 ticks (half way)");
        assert_eq!(at, s.feet_of(w));
        assert!(seen[0].contains(&SHIELD_BLOCK), "{:?}", seen[0]);
        let ev = s.drain_action_events();
        assert!(ev.iter().any(|e| matches!(e, ActionEvent::ArrowLanded { hit: None, .. })));
    }

    /// Other missiles fly on (vfunc `+0x84` is a no-op) but the bearer still plays 172.
    #[test]
    fn thrown_missiles_fly_past_the_shield() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        let p = s.feet_of(w);
        s.order_shield(w, Some((p.0 + 200.0, p.1)), None).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[w], &mut seen);
        fly(&mut s, Missile::Apple, r, (p.0 + 100.0, p.1), (p.0 - 100.0, p.1), 20);
        run(&mut s, &mut t, 12, &[w], &mut seen);
        assert!(seen[0].contains(&SHIELD_BLOCK), "{:?}", seen[0]);
        assert!(s.actions.projectiles.iter().any(|q| q.kind == Missile::Apple), "still flying");
    }

    /// The block test covers every human in posture 0xc / 0xd / 0xe: a soldier's raised shield
    /// stops a hero's arrow too.
    #[test]
    fn soldier_shield_blocks_arrows() {
        let Some(mut s) = scene() else { return };
        s.ai.prisms.clear(); // no walls in the way
        s.ai.area_prism.clear();
        let r = hero(&s, "RobinHood");
        let mut v: Vec<usize> = s.actions.npcs.keys().copied().filter(|&i| AnimTable::new(s.sprites[i].object()).has(SHIELD_RAISE) && !s.sprites[i].hidden).collect();
        v.sort_unstable();
        let &g = v.first().expect("a shield soldier in H02");
        let p = s.feet_of(g);
        s.npc_raise_shield(g, (p.0 + 100.0, p.1)).unwrap();
        assert!(s.shield_raised(g));
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        assert!(seen[0].contains(&SHIELD_RAISE), "{:?}", seen[0]);
        assert_eq!(s.sprites[g].anim, SHIELD_HOLD, "{:?}", seen[0]);
        fly(&mut s, Missile::Arrow, r, (p.0 + 200.0, p.1), (p.0 - 50.0, p.1), 20);
        run(&mut s, &mut t, 25, &[g], &mut seen);
        let q = s.actions.projectiles.iter().find(|q| q.kind == Missile::Arrow && q.target == usize::MAX).unwrap();
        assert_eq!((q.to.0, q.to.1), s.feet_of(g), "stuck in the soldier's shield");
        s.npc_lower_shield(g);
        assert!(!s.shield_raised(g));
        assert_eq!(s.sprites[g].anim, SHIELD_LOWER);
    }

    /// `FUN_004b82e0`: an apple does not hit a soldier in the step it strikes his shield (no `EVENT-APPLE` mark); the same throw without the shield does.
    #[test]
    fn missile_landing_on_the_bearer_in_the_blocking_step_misses_him() {
        let Some(mut s) = scene() else { return };
        s.ai.prisms.clear(); // no walls in the way
        s.ai.area_prism.clear();
        let r = hero(&s, "RobinHood");
        let mut v: Vec<usize> = s.actions.npcs.keys().copied().filter(|&i| AnimTable::new(s.sprites[i].object()).has(SHIELD_RAISE) && !s.sprites[i].hidden).collect();
        v.sort_unstable();
        let &g = v.first().expect("a shield soldier in H02");
        let p = s.feet_of(g);
        let throw = |s: &mut Scene| {
            let w = s.foot3(g);
            let path = s.missile_path(Missile::Apple, (w.0 + 100.0, w.1, w.2 + 25.0), (w.0, w.1, w.2 + 45.0), (0.0, 0.0));
            s.launch_flight(r, Missile::Apple, g, path);
        };
        s.npc_raise_shield(g, (p.0 + 100.0, p.1)).unwrap();
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        throw(&mut s);
        seen[0].clear();
        for _ in 0..30 {
            run(&mut s, &mut t, 1, &[g], &mut seen);
            if seen[0].contains(&SHIELD_BLOCK) {
                break;
            }
        }
        assert!(seen[0].contains(&SHIELD_BLOCK), "the shield took it: {:?}", seen[0]);
        assert!(s.actions.npcs[&g].apple_until <= s.actions.now, "not hit in the step that strikes the shield");
        s.actions.projectiles.clear();
        s.npc_lower_shield(g);
        run(&mut s, &mut t, 20, &[g], &mut seen);
        throw(&mut s);
        run(&mut s, &mut t, 30, &[g], &mut seen);
        assert!(s.actions.npcs[&g].apple_until > s.actions.now, "hit without the shield");
    }

    /// Order 319: Robin crouches and gets behind Will's raised shield; Will keeps his stance (no
    /// escort) and the link is saved.
    #[test]
    fn take_cover_behind_a_shield() {
        let Some(mut s) = scene() else { return };
        let w = hero(&s, "WillScarlet");
        let r = hero(&s, "RobinHood");
        let wp = s.feet_of(w);
        s.order_shield(w, Some((wp.0 + 200.0, wp.1)), None).unwrap();
        assert_eq!(s.order_take_cover(r, r), Err("cannot cover oneself"));
        assert_eq!(s.order_take_cover(w, r), Err("no shield raised"));
        let (mut t, mut seen) = (1, vec![vec![]]);
        run(&mut s, &mut t, 30, &[r], &mut seen);
        place_near(&mut s, r, w, -90.0);
        s.order_take_cover(r, w).unwrap();
        assert_eq!(s.shield_protege(w), Some(r), "linked at once (first tick of 319)");
        run(&mut s, &mut t, 300, &[r], &mut seen);
        assert!(seen[0].contains(&ids::CROUCH_DOWN), "{:?}", seen[0]);
        assert!(s.crouched(r));
        let rp = s.feet_of(r);
        assert!(ground_dist(rp, s.feet_of(w)) <= COVER_REACH, "behind Will: {rp:?}");
        assert!(rp.0 < s.feet_of(w).0, "on the back side");
        assert_eq!(s.feet_of(w), wp, "the bearer did not move");
        // Somebody else cannot shelter behind the same shield.
        let j = hero(&s, "LittleJohn");
        assert_eq!(s.can_take_cover(j, w), Err("already covering someone"));
        let mut out = crate::save::codec::BinWriter::default();
        s.actions.shields.serialize(&mut out);
        let bytes = out.into_bytes();
        let mut back = Shields::default();
        back.restore(&mut crate::save::codec::BinReader::new(&bytes)).unwrap();
        assert_eq!(back, s.actions.shields);
        assert!(back.raised[&w].cover);
    }
}
