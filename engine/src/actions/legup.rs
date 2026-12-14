//! Little John's leg-up (item 10, string `[317]` "Give someone a leg-up"), see `notes/actions.md`.
//!
//! Decoded from Game.exe **[bin]**:
//! * The item-10 handler `FUN_004e0d80` (map click with HUD mode 10) toggles: Little John in posture
//!   0xe / 0xf is sent out of it, otherwise he gets element 0x5d, which the PC accept function
//!   0x494920 turns into **order 180**: play 180, then posture 0xe (hands cupped) and the HUD event
//!   0x16. Order 182 loops 182 in posture 0xe. Element 0x5e takes him out: 181 (posture 1, HUD event
//!   0x17); with a rider on his hands (posture 0xf, rider at `+0x5cc`) first 200, and **249** once the
//!   rider has jumped off (0x4990cd).
//! * Little John's context action `0x490f10` (another PC clicked on him): when he is in posture 0xe and
//!   the clicking PC has skill 0x16 (jump), that PC walks to within **8 px** of him (element 0x15,
//!   `8.0f`), turns to him (0x1b) and gets element 0x5f. Its accept case (0x494e7b) checks the headroom
//!   50..90 px above Little John (`FUN_0049ff70` → `FUN_004eff80`) and then gives the rider **order
//!   128**; without headroom Little John drops the stance instead (element 0x5e → 181). The
//!   headroom (`FUN_0049ff70`) is `FUN_004eff80((x, y, z + 90), (x, y, z + 50), 1)` from Little
//!   John's position: a sight prism blocks it when he stands inside its footprint and a ceiling
//!   (its bottom or top plane) lies between 50 and 90 px above him ([`Scene::legup_headroom`]).
//! * 128 (0x498141): Little John's `+0x5cc` = rider; the rider is attached to him (`FUN_00479920`),
//!   faces him, is put on his feet position, posture 0x10 (rider) / 0xf (Little John); the rider plays
//!   128 while Little John's sprite is driven frame by frame with **183**. 130 (0x4980d9): the rider
//!   idles on the hands facing Little John's direction − 8; Little John holds 199 (0x498067).
//! * 129 (0x498367, rider gets off, element 0x60): Little John is driven with **200**; at frame 3 the
//!   rider goes back to posture 1 and Little John to 0xe, the rider is put on a point found by
//!   `FUN_004f5e50` (else Little John's position) and detached.
//! * Jumping from the hands (`FUN_0049dbc0` with posture 0x10): the jump-up threshold is **100**
//!   instead of 60. Up: **131** (0x496c4a: detaches the rider, sends Little John element 0x5e → 249,
//!   faces the jump, at frame 3 the rider's height + **40**, `0x6774c8`), then 26 to 60 below the
//!   landing, 27, 18. Smaller steps: **132** instead of 31, then 32 along the arc, 33.
//! * The PPPP jump crossing test `0x51b870` lets a PC with skill 0x16 onto an end flagged `+0x39`
//!   (more than 40 above the other end, either zone flagged, `FUN_0051e800`) only from posture 0x10,
//!   i.e. from Little John's hands (`crate::nav::Link::legup`, `crate::nav::Caps::legup`).
//! * Walking with a rider (order **201**, case 0x2a `0x4966ea`): `FUN_00468f40` turns any move order
//!   of a PC in posture 0xf into 0xc9 = 201 (flag `+0x88 |= 0x10`). Each tick Little John walks with
//!   201 (`FUN_005b86b0`), the rider is kept on his position (`FUN_00464530`) facing his dir − 8 and
//!   drawn with 130, and the headroom is re-checked (`FUN_0049ff70`): without it the rider gets
//!   element 0x26 with no damage (`FUN_005861c0(1, 0x26, rider, 0, 0)`, a blow: the leg-up ends) and
//!   the walk stops. On arrival Little John is back in posture 0xf ([`Scene::legup_walk`]).
//! * Body carry (not the leg-up; [`CarryAnims`]): PC accept element 0x65 → order **185** (`0x494f99`),
//!   0x66 → **188**. Case 0x24 (185, `0x4988da`) links the body (`+0x5cc`), turns it to the carrier's
//!   dir − 4 and draws it with **118** when the carrier has skill 25 (`FUN_0049d560(0x19)`), else
//!   **120**, its frame copied from the carrier's; at the end posture 0xb. 186 (case 0x25) holds with
//!   119 / 121, 187 (case 0x26) walks with 119 / 121 (`FUN_00468f40`: posture 0xb → 0xbb), 188 (case
//!   0x27) puts down with 178 / 179, then posture 0xc on the body (`FUN_0049bb20(0xc, …)`). Only
//!   Little John (skill 25) and MerryManC (skill 26) have those anims [data]. 184 is element 0x6e.
//!
//! * Reaching a jump from the hands (`0x4d797e`, `0x5829d7`, `0x49bf1e`) **[bin]**: there is no
//!   fixed launch reach. When a rider in posture 0x10 is ordered across a PPPP jump (either by
//!   clicking a jump zone `0x8000` or via general pathfinding, which sets flag `0x800` on moves
//!   preceding the first jump), `0x49bf1e` redirects the approach walk to Little John (`+0x254`),
//!   who carries the rider (order 201) to the jump take-off before the rider launches (131 / 132).
//!   Walking with a rider (posture 0xf) is allowed across ground, plain doors and stairs
//!   (`0x46b0c4`: mask `0x3041`, bit `0x2000`), and releases first before building doors, ladders,
//!   climbing walls or jumps (`0x4962fb`).
//! * Ordering either man to another action (`0x496270`) **[bin]**: non-jump actions require posture
//!   1, so Little John drops the stance first (`0x5e`: 181, or 200 / 129 then 181 with a rider),
//!   and a rider gets off first (`0x60`: 129 / 200, leaving Little John in posture 0xe).
//! * Being hit (`0x49e760..0x49ea95`, `0x49519b`, `0x498faa`) **[bin]**: any blow (including the
//!   zero-damage low-ceiling hit) on a PC in posture 0xe, 0xf or 0x10 calls `FUN_0049e8f0` instead
//!   of the standing hit reaction: Little John falls flat with order 44 (`FALL_KO`) and sends
//!   element `0x2d` to his rider; a rider gets order `0x12d` (301: `FALL_KO` while dropping 40 px
//!   at 10 px/tick over 4 ticks onto Little John's feet) and sends element `0x2d` (order 44) to
//!   Little John. Both get up with 49 unless knocked out or dead.
//! * Get-off spot **[bin]** (`0x498429..0x498600`, `0x498760..0x498860`, `0x464242`, `FUN_004f5e50`):
//!   at the end of anim 129 / 200 (return code 3 of `0x5b8050`), the rider's footprint box is
//!   centred on Little John's anim-200 group `point` (`FUN_00462920` → `FUN_005bb520`, ~25 ground
//!   px ahead of his feet), pushed clear of walls toward Little John's feet, and applied directly
//!   to the rider's position (`+0x71 = 1`, falling back to Little John's feet); see [`get_off_spot`].

use super::*;
use crate::nav::{Caps, LinkKind, PathPoint, Vec2};
use crate::save::codec::{BinReader, BinWriter};

/// Item 10, Little John's third slot in 41 missions [data].
pub const ITEM_LEGUP: u32 = 10;
/// Skill 0x16 "jump": only these heroes may climb onto the hands (`0x490f10`) [bin].
pub const SKILL_JUMP: u32 = 0x16;

/// Little John's anims (posture 0xe / 0xf) [bin + data].
pub mod anims {
    /// Cup the hands (order 180, 8 ticks).
    pub const STANCE_UP: u16 = 180;
    /// Stand up out of the stance (order 181).
    pub const STANCE_DOWN: u16 = 181;
    /// Hands cupped, waiting (order 182, one frame).
    pub const STANCE_IDLE: u16 = 182;
    /// Driven while the rider steps on (128); 20 ticks like 128.
    pub const BASE_MOUNT: u16 = 183;
    /// Holding the rider (order 199, one frame).
    pub const BASE_HOLD: u16 = 199;
    /// Driven while the rider gets off (129), or order 200; 20 ticks.
    pub const BASE_GET_OFF: u16 = 200;
    /// Back up after the rider jumped off the hands (order 249).
    pub const BASE_RECOVER: u16 = 249;
    /// Rider: step onto the hands (Robin, RobinTown, Will, MerryManA only).
    pub const RIDER_MOUNT: u16 = 128;
    /// Rider: get off the hands.
    pub const RIDER_GET_OFF: u16 = 129;
    /// Rider: standing on the hands.
    pub const RIDER_ON_HANDS: u16 = 130;
    /// Rider: jump up from the hands (replaces 25).
    pub const RIDER_LAUNCH: u16 = 131;
    /// Rider: hop from the hands (replaces 31).
    pub const RIDER_HOP: u16 = 132;
}

/// Headroom segment above Little John's feet (`FUN_0049ff70`: z + 90 to z + 50) [bin].
pub const HEADROOM_TOP: f32 = 90.0;
pub const HEADROOM_BOTTOM: f32 = 50.0;
/// Approach distance of the rider to Little John (element 0x15 radius `8.0f`, `0x490f10`) [bin].
pub const MOUNT_REACH: f32 = 8.0;
/// Execution distance check for element 0x5f mount (`0x49c927`, `[0x6774c8] = 40.0f`) [bin].
pub const MOUNT_EXEC_REACH: f32 = 40.0;
/// Height of the hands: the rider's height grows by 40 at 131/132's end (`0x6774c8`) [bin].
pub const HANDS_HEIGHT: f32 = 40.0;
/// Vertical fall speed of order 301 (`0x498fd2`, `[0x677438] = 10.0f`: 40 px in 4 ticks) [bin].
pub const FALL_OFF_SPEED: f32 = 10.0;
/// Jump-up threshold from the hands (`FUN_0049dbc0`, posture 0x10: 100 instead of 60) [bin].
pub const BIG_STEP_FROM_HANDS: i32 = 100;
/// Already standing at the jump take-off point (within the walk-area inset): launch without walking.
const AT_TAKEOFF_REACH: f32 = 12.0;
/// Passes of the get-off push (`FUN_004f5e50`: `CMP CX, 0x32`) [bin].
pub const GET_OFF_PASSES: usize = 50;
/// A box corner within this distance behind a wall line is pushed (`0x6787f8` = −0.1f) [bin].
const GET_OFF_SLACK: f32 = -0.1;
/// Extra push past the wall line (`0x67749c` = 1.0f) [bin].
const GET_OFF_CLEAR: f32 = 1.0;

/// `FUN_004f5e50(box, pos, layer)` **[bin]**: push box `(min, max)` out of the wall edges of its layer
/// until no wall edge both meets the box (`FUN_004ed070` → `FUN_0060ad50`) or crosses the segment from
/// the box centre to `pos` (`FUN_004ed370` → `FUN_0060a990`). Each pass, for every such wall `a → b`
/// with unit normal `n` (edge object `+0x34`) and `n · (pos − a) > 0`, each of the 4 corners `c`
/// (min, max, (max.x, min.y), (min.x, max.y), in that order, the box moving as it goes) with
/// `d = n · (a − c) > −0.1` moves the box by `(d + 1) · n`. Returns the box centre when a pass finds
/// no wall, `None` after [`GET_OFF_PASSES`] passes. The walls are the walk-polygon edges with flag 2
/// (`FUN_004e99e0`, sectors with bit 1); their normal is taken here as the side `pos` is on, which is
/// the only side the original pushes toward **[inf: stored normal orientation]**.
///
/// A zero-length wall, or one whose line passes through `pos` (no side to push toward), cannot move
/// the box, so it is left out rather than keeping every pass "hit" until the pass limit
/// **[inf: the original's stored normal always gives a side]**.
pub fn get_off_spot(walls: &[(Vec2, Vec2)], mut lo: Vec2, mut hi: Vec2, pos: Vec2) -> Option<Vec2> {
    let walls: Vec<(Vec2, Vec2)> = walls
        .iter()
        .copied()
        .filter(|&(a, b)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            dx.hypot(dy) > 0.0 && (-dy * (pos.0 - a.0) + dx * (pos.1 - a.1)) != 0.0
        })
        .collect();
    for _ in 0..GET_OFF_PASSES {
        let centre = ((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0);
        let hits: Vec<(Vec2, Vec2)> = walls
            .iter()
            .copied()
            .filter(|&(a, b)| segs_cross(a, b, centre, pos) || seg_meets_box(a, b, lo, hi))
            .collect();
        if hits.is_empty() {
            return Some(centre);
        }
        for (a, b) in hits {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len <= 0.0 {
                continue;
            }
            let mut n = (-dy / len, dx / len);
            let side = n.0 * (pos.0 - a.0) + n.1 * (pos.1 - a.1);
            if side < 0.0 {
                n = (-n.0, -n.1);
            } else if side == 0.0 {
                continue;
            }
            for k in 0..4 {
                let c = match k {
                    0 => lo,
                    1 => hi,
                    2 => (hi.0, lo.1),
                    _ => (lo.0, hi.1),
                };
                let d = n.0 * (a.0 - c.0) + n.1 * (a.1 - c.1);
                if d > GET_OFF_SLACK {
                    let m = d + GET_OFF_CLEAR;
                    lo = (lo.0 + n.0 * m, lo.1 + n.1 * m);
                    hi = (hi.0 + n.0 * m, hi.1 + n.1 * m);
                }
            }
        }
    }
    None
}

/// Drop the open seams between adjacent walk areas of one layer: an edge lying along another area's
/// edge (parallel, midpoint within 0.75 px) is a shared boundary, not a wall. The original keeps
/// only polygon edges flagged as walls (flag 2, `FUN_004e99e0`) **[inf: shared edge = open seam]**.
fn solid_walls(edges: &[(usize, (Vec2, Vec2))]) -> Vec<(Vec2, Vec2)> {
    const SEAM_EPS: f32 = 0.75;
    let on_other = |ai: usize, (a, b): (Vec2, Vec2)| {
        let (ex, ey) = (b.0 - a.0, b.1 - a.1);
        let elen = ex.hypot(ey);
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        edges.iter().any(|&(bi, (c, d))| {
            if bi == ai {
                return false;
            }
            let (fx, fy) = (d.0 - c.0, d.1 - c.1);
            let flen = fx.hypot(fy);
            if elen <= 0.0 || flen <= 0.0 || (ex * fy - ey * fx).abs() > 0.02 * elen * flen {
                return false;
            }
            // Midpoint of `a b` on segment `c d`.
            let t = ((mid.0 - c.0) * fx + (mid.1 - c.1) * fy) / (flen * flen);
            if !(-0.001..=1.001).contains(&t) {
                return false;
            }
            let (px, py) = (c.0 + fx * t, c.1 + fy * t);
            (mid.0 - px).hypot(mid.1 - py) <= SEAM_EPS
        })
    };
    edges.iter().filter(|&&(ai, e)| !on_other(ai, e)).map(|&(_, e)| e).collect()
}

fn cross(o: Vec2, a: Vec2, b: Vec2) -> f32 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Segments `a b` and `c d` meet (end points included).
fn segs_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let on = |p: Vec2, q: Vec2, r: Vec2, v: f32| v == 0.0 && r.0 >= p.0.min(q.0) && r.0 <= p.0.max(q.0) && r.1 >= p.1.min(q.1) && r.1 <= p.1.max(q.1);
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

/// Segment `a b` meets box `lo..hi` (inside or crossing an edge).
fn seg_meets_box(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2) -> bool {
    let inside = |p: Vec2| p.0 >= lo.0 && p.0 <= hi.0 && p.1 >= lo.1 && p.1 <= hi.1;
    if inside(a) || inside(b) {
        return true;
    }
    let c = [lo, (hi.0, lo.1), hi, (lo.0, hi.1)];
    (0..4).any(|i| segs_cross(a, b, c[i], c[(i + 1) % 4]))
}

/// A move order kept for after the leg-up anims: walk area, point, run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goal {
    pub area: usize,
    pub pos: (f32, f32),
    pub run: bool,
}

/// Little John's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasePhase {
    /// 180, then [`BasePhase::Ready`].
    Raise,
    /// Posture 0xe: 182 looped, waiting for a rider.
    Ready,
    /// 183 while the rider steps on.
    Mount,
    /// Posture 0xf: 199 with the rider on the hands.
    Hold,
    /// 200 while the rider gets off, then back to `Ready` (or `Lower` when quitting).
    Release,
    /// 181, then standing.
    Lower,
    /// 249 after the rider jumped off, then standing.
    Recover,
}

/// The rider's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiderPhase {
    /// Walking to Little John.
    Approach,
    /// 128.
    Mount,
    /// Posture 0x10: 130 on the hands.
    OnHands,
    /// 129, then standing in front of Little John.
    GetOff,
}

/// Leg-up state of one hero ([`crate::climb::ClimbState::legup`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LegUp {
    Base {
        phase: BasePhase,
        /// Rider reserved (from the approach on) or on the hands.
        rider: Option<usize>,
        /// Tick the phase started.
        since: u64,
        /// Drop the stance after the rider got off.
        quit: bool,
        /// Walk there once out of the stance.
        after: Option<Goal>,
    },
    Rider {
        phase: RiderPhase,
        base: usize,
        since: u64,
        /// Walk there once off the hands.
        after: Option<Goal>,
    },
}

impl LegUp {
    pub fn serialize(&self, w: &mut BinWriter) {
        let goal = |w: &mut BinWriter, g: &Option<Goal>| {
            w.opt(g.as_ref(), |w, g| {
                w.usize(g.area);
                w.f32_pair(g.pos);
                w.bool(g.run);
            })
        };
        match *self {
            LegUp::Base { phase, rider, since, quit, after } => {
                w.u8(0);
                w.u8(phase as u8);
                w.opt(rider.as_ref(), |w, &r| w.usize(r));
                w.u64(since);
                w.bool(quit);
                goal(w, &after);
            }
            LegUp::Rider { phase, base, since, after } => {
                w.u8(1);
                w.u8(phase as u8);
                w.usize(base);
                w.u64(since);
                goal(w, &after);
            }
        }
    }

    pub fn restore(r: &mut BinReader<'_>) -> anyhow::Result<LegUp> {
        let goal = |r: &mut BinReader<'_>| r.opt(|r| Ok(Goal { area: r.usize()?, pos: r.f32_pair()?, run: r.bool()? }));
        Ok(match r.u8()? {
            0 => {
                let phase = match r.u8()? {
                    0 => BasePhase::Raise,
                    1 => BasePhase::Ready,
                    2 => BasePhase::Mount,
                    3 => BasePhase::Hold,
                    4 => BasePhase::Release,
                    5 => BasePhase::Lower,
                    6 => BasePhase::Recover,
                    t => anyhow::bail!("unknown leg-up base phase {t}"),
                };
                LegUp::Base { phase, rider: r.opt(|r| r.usize())?, since: r.u64()?, quit: r.bool()?, after: goal(r)? }
            }
            1 => {
                let phase = match r.u8()? {
                    0 => RiderPhase::Approach,
                    1 => RiderPhase::Mount,
                    2 => RiderPhase::OnHands,
                    3 => RiderPhase::GetOff,
                    t => anyhow::bail!("unknown leg-up rider phase {t}"),
                };
                LegUp::Rider { phase, base: r.usize()?, since: r.u64()?, after: goal(r)? }
            }
            t => anyhow::bail!("unknown leg-up tag {t}"),
        })
    }
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Scene {
    /// Leg-up state of hero `i`.
    pub fn legup_of(&self, i: usize) -> Option<LegUp> {
        self.sprites.get(i)?.motion.as_deref()?.climb.legup
    }

    fn set_legup(&mut self, i: usize, v: Option<LegUp>) {
        if let Some(m) = self.sprites.get_mut(i).and_then(|s| s.motion.as_deref_mut()) {
            m.climb.legup = v;
        }
    }

    /// Little John with his hands cupped (posture 0xe or 0xf, the stance anims included).
    pub fn in_legup_stance(&self, h: usize) -> bool {
        matches!(self.legup_of(h), Some(LegUp::Base { .. }))
    }

    /// Hero `h` is playing a leg-up change: Little John raising, lowering, taking or releasing a
    /// rider, or a rider still on his way to, climbing onto or getting off the hands. The stable
    /// poses (stance ready, holding a rider, standing on the hands) are not transitions.
    pub fn legup_transitioning(&self, h: usize) -> bool {
        match self.legup_of(h) {
            None => false,
            Some(LegUp::Base { phase, .. }) => !matches!(phase, BasePhase::Ready | BasePhase::Hold),
            Some(LegUp::Rider { phase, .. }) => phase != RiderPhase::OnHands,
        }
    }

    /// Hero `h` stands on Little John's hands (posture 0x10): [`Caps::legup`].
    pub fn on_legup_hands(&self, h: usize) -> bool {
        matches!(self.legup_of(h), Some(LegUp::Rider { phase: RiderPhase::OnHands, .. }))
    }

    fn hero_has_anim(&self, h: usize, anim: u16) -> bool {
        self.sprites.get(h).is_some_and(|s| AnimTable::new(s.object()).has(anim))
    }

    fn has_skill(&self, h: usize, skill: u32) -> bool {
        self.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.skills.contains(&skill))
    }

    /// Whether `h` may toggle the leg-up stance now (item 10 in a slot, anim 180, standing free).
    pub fn can_legup(&self, h: usize) -> Result<(), &'static str> {
        let hero = self.actions.heroes.get(&h).ok_or("not a hero")?;
        if hero.down() {
            return Err("hero is down");
        }
        if hero.netted.is_some() {
            return Err("trapped in a net");
        }
        if !hero.stats.as_ref().is_some_and(|st| st.slots.contains(&ITEM_LEGUP)) {
            return Err("no leg-up");
        }
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        if !self.hero_has_anim(h, anims::STANCE_UP) {
            return Err("no leg-up anim");
        }
        match self.legup_of(h) {
            None | Some(LegUp::Base { phase: BasePhase::Ready | BasePhase::Hold, .. }) => Ok(()),
            Some(LegUp::Base { .. }) => Err("busy"),
            Some(LegUp::Rider { .. }) => Err("on the hands"),
        }
    }

    /// Item 10 (`FUN_004e0d80`): take the stance (order 180), or leave it (181; with a rider on the
    /// hands he gets off first, 200 / 129).
    pub fn order_legup(&mut self, h: usize) -> Result<(), &'static str> {
        self.can_legup(h)?;
        let now = self.actions.now;
        match self.legup_of(h) {
            None => {
                self.cancel_actions(&[h]);
                self.order_stop(&[h]);
                if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                    if m.is_moving() {
                        return Err("crossing");
                    }
                    m.crouched = false;
                }
                // The stance anim replaces the shield pose **[inf]**.
                self.drop_shield(h);
                let dir = sprite_dir(&self.sprites[h]);
                self.play(h, anims::STANCE_UP, dir, true);
                self.set_legup(h, Some(LegUp::Base { phase: BasePhase::Raise, rider: None, since: now, quit: false, after: None }));
            }
            Some(LegUp::Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
                    // A rider still on his way: he stops.
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                }
                self.base_lower(h, None);
            }
            Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(r), after, .. }) => self.rider_get_off(r, h, None, true, after),
            _ => return Err("busy"),
        }
        Ok(())
    }

    fn base_lower(&mut self, h: usize, after: Option<Goal>) {
        let dir = sprite_dir(&self.sprites[h]);
        self.play(h, anims::STANCE_DOWN, dir, true);
        let now = self.actions.now;
        self.set_legup(h, Some(LegUp::Base { phase: BasePhase::Lower, rider: None, since: now, quit: true, after }));
    }

    /// First selected hero who would climb onto Little John `base`'s hands if `base` were clicked:
    /// `base` in posture 0xe with no rider, a hero with skill 0x16 and anim 128 (`0x490f10`).
    pub fn legup_rider_for(&self, selected: &[usize], base: usize) -> Option<usize> {
        if !matches!(self.legup_of(base), Some(LegUp::Base { phase: BasePhase::Ready, rider: None, .. })) {
            return None;
        }
        let layer = self.sprites[base].motion.as_deref()?.layer;
        selected.iter().copied().find(|&r| {
            r != base
                && self.has_skill(r, SKILL_JUMP)
                && self.hero_has_anim(r, anims::RIDER_MOUNT)
                && self.legup_of(r).is_none()
                && !self.hero_down(r)
                && !self.hero_netted(r)
                && self.actions.heroes.get(&r).is_some_and(|x| x.carrying.is_none())
                && self.sprites[r].motion.as_deref().is_some_and(|m| m.layer == layer && m.climb.transit.is_none())
        })
    }

    /// Hero `r` walks to Little John `base` and climbs onto his hands (elements 0x15, 0x1b, 0x5f →
    /// order 128).
    pub fn order_legup_mount(&mut self, r: usize, base: usize) -> Result<(), &'static str> {
        if self.legup_rider_for(&[r], base) != Some(r) {
            return Err("cannot climb onto the hands");
        }
        self.cancel_actions(&[r]);
        let now = self.actions.now;
        // A raised shield comes down first (`0x4128cd` queues element 0x6b ahead of any other
        // order) [bin]: right here when he is already at the hands (the mount waits for it, see the
        // `Approach` phase), else the walk takes the stance over **[inf]**.
        let raised = self.shield_raised(r);
        let (bp, barea) = {
            let m = self.sprites[base].motion.as_deref().ok_or("no motion")?;
            (m.pos, m.area.ok_or("no walk area")?)
        };
        if let Some(m) = self.sprites[r].motion.as_deref_mut() {
            m.crouched = false;
        }
        let near = self.sprites[r].motion.as_deref().is_some_and(|m| dist(m.pos, bp) <= MOUNT_REACH + 0.5);
        if !near && self.order_move_into(&[r], barea, bp, false) == 0 {
            return Err("no path");
        }
        if raised {
            if near {
                self.lower_shield(r);
            } else {
                self.drop_shield(r);
            }
        }
        self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::Approach, base, since: now, after: None }));
        if let Some(LegUp::Base { phase, quit, after, since, .. }) = self.legup_of(base) {
            self.set_legup(base, Some(LegUp::Base { phase, rider: Some(r), since, quit, after }));
        }
        Ok(())
    }

    /// `FUN_0049ff70`: room for a rider on Little John `base`'s hands, i.e. no sight prism plane
    /// between 50 and 90 px above his feet (`FUN_004eff80`, [`crate::ai::perception::Prism::blocks_vertical`]) [bin].
    pub fn legup_headroom(&self, base: usize) -> bool {
        let p = self.ai.point3(self, base);
        !self.ai.prisms.iter().any(|q| q.blocks_vertical(p[0], p[1], p[2] + HEADROOM_TOP, p[2] + HEADROOM_BOTTOM))
    }

    /// Put rider `r` on Little John's feet (drawn just in front of him).
    fn place_on(&mut self, r: usize, base: usize) {
        let Some(bm) = self.sprites[base].motion.as_deref() else { return };
        let (pos, area, layer) = (bm.pos, bm.area, bm.layer);
        let s = &mut self.sprites[r];
        let Some(m) = s.motion.as_deref_mut() else { return };
        m.path.clear();
        m.next = 0;
        (m.pos, m.area, m.layer) = (pos, area, layer);
        let a = s.rhs.objects[s.object].anchor;
        s.pos = m.feet();
        s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32);
        s.sort_y = s.pos.1 + 1;
    }

    fn rider_get_off(&mut self, r: usize, base: usize, after: Option<Goal>, quit: bool, base_after: Option<Goal>) {
        let now = self.actions.now;
        // Walking with him (201): Little John stops first.
        self.stop_base_walk(base);
        let bdir = sprite_dir(&self.sprites[base]);
        self.play(r, anims::RIDER_GET_OFF, (bdir + 8) & 15, true);
        self.play(base, anims::BASE_GET_OFF, bdir, true);
        self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::GetOff, base, since: now, after }));
        self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Release, rider: Some(r), since: now, quit, after: base_after }));
    }

    /// Rider `r` back on the ground: at the end of 129 / 200 (case 20/41, `0x498429..0x498600`,
    /// `0x498760..0x498860`), [`get_off_spot`] runs on his footprint box centred at Little John's
    /// anim-200 group `point` (`FUN_00462920` → `FUN_005bb520`, ~25 ground px ahead) and pushes it
    /// clear of walls toward Little John's feet; the result is placed directly (`+0x71 = 1` in
    /// `0x464242`), falling back to Little John's feet [bin].
    fn rider_off(&mut self, r: usize, base: usize) {
        let (bp, barea, layer, bdir) = match self.sprites[base].motion.as_deref() {
            Some(m) => (m.pos, m.area, m.layer, sprite_dir(&self.sprites[base])),
            None => return,
        };
        let offset = {
            let s = &self.sprites[base];
            let obj = s.object();
            let table = AnimTable::new(obj);
            table
                .group(obj, anims::BASE_GET_OFF, bdir)
                .and_then(|gi| obj.groups.get(gi))
                .map(|g| (g.point.0 as f32 - obj.anchor.0 as f32, g.point.1 as f32 - obj.anchor.1 as f32))
                .unwrap_or((0.0, 0.0))
        };
        let dest = self.nav.as_ref().and_then(|nav| {
            let edges: Vec<(usize, (Vec2, Vec2))> = nav
                .areas
                .iter()
                .enumerate()
                .filter(|(_, a)| a.layer == layer)
                .flat_map(|(ai, a)| std::iter::once(&a.outline).chain(a.holes.iter()).map(move |p| (ai, p)))
                .flat_map(|(ai, poly)| (0..poly.len()).map(move |i| (ai, (poly[i], poly[(i + 1) % poly.len()]))))
                .collect();
            let walls = solid_walls(&edges);
            let target = (bp.0 + offset.0, bp.1 + offset.1);
            let h = nav.size;
            let lo = (target.0 - h.0, target.1 - h.1);
            let hi = (target.0 + h.0, target.1 + h.1);
            let spot = get_off_spot(&walls, lo, hi, bp)?;
            nav.resolve(spot, Some(layer), 0)
                .filter(|(a, _)| nav.areas[*a].layer == layer)
                .map(|(a, _)| (Some(a), spot))
        });
        let (area, pos) = dest.unwrap_or((barea, bp));
        let s = &mut self.sprites[r];
        if let Some(m) = s.motion.as_deref_mut() {
            m.path.clear();
            m.next = 0;
            m.climb.legup = None;
            (m.pos, m.area, m.layer) = (pos, area, layer);
            let a = s.rhs.objects[s.object].anchor;
            s.pos = m.feet();
            s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32);
            s.sort_y = s.pos.1;
        }
        self.hero_idle(r);
    }

    /// Back to the idle loop if `h` still shows a leg-up anim (a blow or fall keeps its own).
    fn legup_idle(&mut self, h: usize) {
        let a = self.sprites[h].anim;
        if (anims::RIDER_MOUNT..=anims::RIDER_HOP).contains(&a)
            || (anims::STANCE_UP..=anims::BASE_MOUNT).contains(&a)
            || [anims::BASE_HOLD, anims::BASE_GET_OFF, anims::BASE_RECOVER].contains(&a)
        {
            if !self.hero_down(h) && !self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
                self.hero_idle(h);
            }
        }
    }

    /// Hero `h` is in leg-up posture 0xe, 0xf or 0x10, where `FUN_0049e760..0x49e8e8` routes every
    /// hit through `FUN_0049e8f0` (knocking both partners flat with 44 / 301) [bin].
    pub(crate) fn legup_in_hit_posture(&self, h: usize) -> bool {
        match self.legup_of(h) {
            Some(LegUp::Base { phase, .. }) => phase != BasePhase::Raise,
            Some(LegUp::Rider { phase, .. }) => phase != RiderPhase::Approach,
            None => false,
        }
    }

    /// `FUN_0049e8f0` + element `0x2d` (`0x49519b`) + order `301` (`0x498faa`) [bin]: when either
    /// hero in posture 0xe / 0xf / 0x10 takes a blow (or a low-ceiling headroom hit), detach both
    /// and floor any surviving partner with `FALL_KO` (44) → `GET_UP` (49). A rider knocked off
    /// the hands drops from `HANDS_HEIGHT` (40 px) at `FALL_OFF_SPEED` (10 px/tick).
    /// Returns true if `h` itself was in a leg-up hit posture and should fall flat instead of a
    /// standing hit flinch.
    pub(crate) fn legup_on_hit(&mut self, h: usize, floor_self: bool) -> bool {
        let Some(st) = self.legup_of(h) else { return false };
        match st {
            LegUp::Base { phase: BasePhase::Raise, .. } => {
                self.legup_break(h);
                false
            }
            LegUp::Rider { phase: RiderPhase::Approach, .. } => {
                self.legup_break(h);
                false
            }
            LegUp::Base { phase, rider, .. } => {
                let attached = rider.filter(|&r| {
                    matches!(phase, BasePhase::Mount | BasePhase::Hold | BasePhase::Release)
                        && matches!(self.legup_of(r), Some(LegUp::Rider { base, phase: rp, .. }) if base == h && rp != RiderPhase::Approach)
                });
                self.set_legup(h, None);
                if let Some(r) = attached {
                    self.place_on(r, h);
                    self.set_legup(r, None);
                    self.sprites[r].sort_y = self.sprites[r].pos.1;
                    self.legup_fall_flat(r, true);
                } else if let Some(r) = rider {
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                    self.legup_idle(r);
                }
                if floor_self {
                    self.legup_fall_flat(h, false);
                }
                true
            }
            LegUp::Rider { base, .. } => {
                self.place_on(h, base);
                self.set_legup(h, None);
                self.sprites[h].sort_y = self.sprites[h].pos.1;
                if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                    m.climb.lift = HANDS_HEIGHT;
                }
                {
                    let s = &mut self.sprites[h];
                    let a = s.rhs.objects[s.object].anchor;
                    s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - HANDS_HEIGHT.round() as i32);
                }
                if matches!(self.legup_of(base), Some(LegUp::Base { rider: Some(x), .. }) if x == h) {
                    self.stop_base_walk(base);
                    self.set_legup(base, None);
                    self.legup_fall_flat(base, false);
                }
                if floor_self {
                    self.legup_fall_flat(h, true);
                }
                true
            }
        }
    }

    /// Put hero `h` into `FALL_KO` (44) → `GET_UP` (49); with `from_hands`, drop from `HANDS_HEIGHT`
    /// (order 301 `0x498faa`) [bin].
    fn legup_fall_flat(&mut self, h: usize, from_hands: bool) {
        if self.hero_down(h) {
            if from_hands && let Some(m) = self.sprites[h].motion.as_deref_mut() {
                m.climb.lift = HANDS_HEIGHT;
                let s = &mut self.sprites[h];
                let a = s.rhs.objects[s.object].anchor;
                s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - HANDS_HEIGHT.round() as i32);
            }
            return;
        }
        let now = self.actions.now;
        if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
            self.cancel(h);
        }
        self.order_stop(&[h]);
        self.actions.exhausted.remove(&h);
        if let Some(m) = self.sprites[h].motion.as_deref_mut() {
            m.crouched = false;
            if from_hands {
                m.climb.lift = HANDS_HEIGHT;
            }
        }
        if from_hands {
            let s = &mut self.sprites[h];
            let a = s.rhs.objects[s.object].anchor;
            s.origin = (s.pos.0 - a.0 as i32, s.pos.1 - a.1 as i32 - HANDS_HEIGHT.round() as i32);
        }
        let t = AnimTable::new(self.sprites[h].object());
        let anim = if t.has(ids::FALL_KO) { ids::FALL_KO } else { ids::HIT };
        let dir = sprite_dir(&self.sprites[h]);
        let len = self.play(h, anim, dir, true);
        if let Some(hero) = self.actions.heroes.get_mut(&h) {
            hero.recover_at = Some(now + len.max(1));
            hero.flat = Some(anim);
            hero.get_up = true;
            hero.rising = None;
            hero.resume = None;
            hero.auto_counter = None;
            hero.melee_lock = None;
        }
    }

    /// Leave a leg-up cleanly before a non-move action runs (`0x496270`: posture 0xe → `0x5e` 181,
    /// posture 0xf → `0x5e` 200 / 129 then 181, posture 0x10 → `0x60` 129 / 200 leaving Little
    /// John in 0xe) [bin]. `advance_hero` waits until `legup_of(h)` becomes `None`.
    pub(crate) fn legup_exit_before_action(&mut self, h: usize) {
        match self.legup_of(h) {
            None => {}
            Some(LegUp::Rider { phase: RiderPhase::Approach, .. }) => self.legup_break(h),
            Some(LegUp::Rider { phase: RiderPhase::OnHands, base, .. }) => {
                let base_after = match self.legup_of(base) {
                    Some(LegUp::Base { after, .. }) => after,
                    _ => None,
                };
                self.rider_get_off(h, base, None, false, base_after);
            }
            Some(LegUp::Rider { phase, base, since, .. }) => {
                self.set_legup(h, Some(LegUp::Rider { phase, base, since, after: None }));
            }
            Some(LegUp::Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                    self.legup_idle(r);
                }
                self.base_lower(h, None);
            }
            Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(r), .. }) => {
                self.rider_get_off(r, h, None, true, None);
            }
            Some(LegUp::Base { phase, rider, since, .. }) => {
                self.set_legup(h, Some(LegUp::Base { phase, rider, since, quit: true, after: None }));
            }
        }
    }

    /// Drop both sides of a leg-up on the spot (removed hero, net, or direct state clear).
    fn legup_break(&mut self, h: usize) {
        match self.legup_of(h) {
            Some(LegUp::Base { rider, .. }) => {
                self.set_legup(h, None);
                self.legup_idle(h);
                if let Some(r) = rider
                    && matches!(self.legup_of(r), Some(LegUp::Rider { base, .. }) if base == h)
                {
                    self.set_legup(r, None);
                    self.legup_idle(r);
                }
            }
            Some(LegUp::Rider { base, phase, .. }) => {
                self.set_legup(h, None);
                self.legup_idle(h);
                if let Some(LegUp::Base { rider: Some(x), phase: bphase, since, quit, after }) = self.legup_of(base)
                    && x == h
                {
                    if phase == RiderPhase::Approach {
                        self.set_legup(base, Some(LegUp::Base { phase: bphase, rider: None, since, quit, after }));
                    } else {
                        self.set_legup(base, None);
                        self.legup_idle(base);
                    }
                }
            }
            None => {}
        }
    }

    /// Move orders of heroes `who` taken over by their leg-up ([`Scene::legup_intercept_move`]):
    /// how many, and the heroes left for a plain move.
    pub(crate) fn legup_take_moves(&mut self, who: &[usize], area: usize, goal: (f32, f32), run: bool) -> (usize, Vec<usize>) {
        let mut rest = Vec::with_capacity(who.len());
        let mut taken = 0;
        for &i in who {
            if !self.hero_down(i) && !self.hero_netted(i) && self.legup_intercept_move(i, area, goal, run) {
                taken += 1;
            } else {
                rest.push(i);
            }
        }
        (taken, rest)
    }

    /// A move order for hero `i` while in a leg-up (`Scene::order_move_into`). Returns true when the
    /// leg-up took the order over: Little John leaves the stance first (the rider gets off), a rider
    /// on the hands jumps from them or gets off first. A rider on his way to the hands just goes.
    pub(crate) fn legup_intercept_move(&mut self, i: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        let g = Some(Goal { area, pos: goal, run });
        match self.legup_of(i) {
            None => false,
            Some(LegUp::Rider { phase: RiderPhase::Approach, .. }) => {
                self.legup_break(i);
                false
            }
            Some(LegUp::Rider { phase: RiderPhase::OnHands, base, .. }) => {
                if self.legup_launch(i, base, area, goal, run) {
                    return true;
                }
                let base_after = match self.legup_of(base) {
                    Some(LegUp::Base { after, .. }) => after,
                    _ => None,
                };
                self.rider_get_off(i, base, g, false, base_after);
                true
            }
            Some(LegUp::Rider { phase, base, since, .. }) => {
                // Mounting or getting off: walk once off the hands.
                self.set_legup(i, Some(LegUp::Rider { phase, base, since, after: g }));
                if phase == RiderPhase::Mount
                    && let Some(LegUp::Base { phase, rider, since, quit, .. }) = self.legup_of(base)
                {
                    self.set_legup(base, Some(LegUp::Base { phase, rider, since, quit, after: None }));
                }
                true
            }
            Some(LegUp::Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                }
                self.base_lower(i, g);
                true
            }
            Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(r), .. }) => {
                // Direct move order to Little John cancels any pending jump approach of the rider.
                if let Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since, after: Some(_) }) = self.legup_of(r)
                    && base == i
                {
                    self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since, after: None }));
                }
                // Posture 0xf: the move becomes order 201 (`FUN_00468f40`) [bin].
                if !self.legup_walk(i, r, area, goal, run) {
                    self.rider_get_off(r, i, None, true, g);
                }
                true
            }
            Some(LegUp::Base { phase, rider, since, .. }) => {
                self.set_legup(i, Some(LegUp::Base { phase, rider, since, quit: true, after: g }));
                true
            }
        }
    }

    /// Link kind that Little John may cross in posture 0xf carrying a rider (`0x46b0c4`: plain
    /// door type 0 and stairs lift kind 1 return outer posture mask `0x3041`, bit `0x2000` set) [bin].
    fn link_ok_with_rider(kind: LinkKind) -> bool {
        matches!(kind, LinkKind::Door | LinkKind::Lift { kind: 1 })
    }

    /// Rider `r` on Little John's hands jumps toward `goal` (`0x4d797e`, `0x5829d7`, `0x49bf1e`)
    /// [bin]: if the planned path (with [`Caps::legup`]) reaches a non-drop PPPP jump across only
    /// links Little John can walk with a rider, Little John carries the rider (order 201) to the
    /// jump take-off (or launches immediately when already there), and the rider jumps from the
    /// hands (`ClimbState::from_hands` → 131 / 132) while Little John recovers with 249.
    fn legup_launch(&mut self, r: usize, base: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        let Some((path, k, walk)) = self.find_legup_jump(r, area, goal) else { return false };
        let direct = path[..k].iter().all(|p| p.link.is_none()) && walk <= AT_TAKEOFF_REACH;
        if direct {
            return self.launch_from_hands(r, base, &path, k, run);
        }
        // `0x4d797e` / `0x49bf1e`: redirect the walk up to the jump take-off to Little John (201).
        let takeoff = path[k];
        if !self.legup_walk(base, r, takeoff.area, takeoff.pos, run) {
            return false;
        }
        if let Some(LegUp::Rider { phase: RiderPhase::OnHands, since, .. }) = self.legup_of(r) {
            self.set_legup(
                r,
                Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since, after: Some(Goal { area, pos: goal, run }) }),
            );
        }
        true
    }

    /// Launch rider `r` immediately after Little John finished carrying him to the jump take-off.
    fn legup_launch_now(&mut self, r: usize, base: usize, g: Goal) -> bool {
        let Some((path, k, walk)) = self.find_legup_jump(r, g.area, g.pos) else { return false };
        if !path[..k].iter().all(|p| p.link.is_none()) || walk > MOUNT_EXEC_REACH {
            return false;
        }
        self.launch_from_hands(r, base, &path, k, g.run)
    }

    /// Plan a path with [`Caps::legup`] and locate the first jump link `k` whose prefix only uses
    /// links walkable in posture 0xf and which is not a deep drop (`Δh > -100`, `FUN_0049dbc0`).
    fn find_legup_jump(&self, r: usize, area: usize, goal: (f32, f32)) -> Option<(Vec<PathPoint>, usize, f32)> {
        let nav = self.nav.as_ref()?;
        let m = self.sprites[r].motion.as_deref()?;
        let (pos, fa) = (m.pos, m.area?);
        let caps = self
            .actions
            .heroes
            .get(&r)
            .and_then(|h| h.stats.as_ref())
            .map_or(Caps::ALL, |st| Caps::from_skills(&st.skills))
            .with_legup(true);
        let path = nav.find_path_caps(fa, pos, area, goal, caps)?;
        let mut k = None;
        for (idx, p) in path.iter().enumerate() {
            let Some(li) = p.link else { continue };
            let kind = nav.links[li].kind;
            if matches!(kind, LinkKind::Jump { .. }) {
                k = Some(idx);
                break;
            }
            if !Self::link_ok_with_rider(kind) {
                return None;
            }
        }
        let k = k?;
        if k + 1 >= path.len() {
            return None;
        }
        let li = path[k].link?;
        let link = &nav.links[li];
        let from_a = path[k].area == link.a.area;
        let (hf, ht) = if from_a { (link.heights.0, link.heights.1) } else { (link.heights.1, link.heights.0) };
        if (ht as i32 - hf as i32) <= -BIG_STEP_FROM_HANDS {
            return None;
        }
        let mut walk = 0.0;
        let mut at = pos;
        for p in &path[..=k] {
            walk += dist(at, p.pos);
            at = p.pos;
        }
        Some((path, k, walk))
    }

    fn launch_from_hands(&mut self, r: usize, base: usize, path: &[PathPoint], k: usize, run: bool) -> bool {
        let Some(m) = self.sprites[r].motion.as_deref() else { return false };
        let (pos, fa, layer) = (m.pos, m.area.unwrap_or(path[k].area), m.layer);
        let Some(li) = path[k].link else { return false };
        // Take off from where he stands, on the hands.
        let mut launch = vec![PathPoint { pos, area: fa, layer, link: Some(li) }];
        launch.extend_from_slice(&path[k + 1..]);
        // 131 / 132 detaches the rider and sends Little John element 0x5e → 249 (0x496c4a / 0x496df6).
        self.set_legup(r, None);
        let s = &mut self.sprites[r];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let m = s.motion.as_deref_mut().unwrap();
        m.climb.from_hands = true;
        if !m.follow(launch, run, obj, &table) {
            m.climb.from_hands = false;
            self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since: self.actions.now, after: None }));
            return false;
        }
        let now = self.actions.now;
        self.stop_base_walk(base);
        let bdir = sprite_dir(&self.sprites[base]);
        self.play(base, anims::BASE_RECOVER, bdir, true);
        let after = match self.legup_of(base) {
            Some(LegUp::Base { after, .. }) => after,
            _ => None,
        };
        self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Recover, rider: None, since: now, quit: true, after }));
        true
    }

    /// Ticks of the anim sprite `i` is playing.
    fn anim_len(&self, i: usize) -> u64 {
        let s = &self.sprites[i];
        s.object().groups.get(s.group).map_or(0, crate::anim::group_ticks)
    }

    /// One tick of every leg-up (called after `step_actions`).
    pub(crate) fn step_legup(&mut self, tick: u64) {
        self.step_carriers();
        let mut who: Vec<usize> = self.actions.heroes.keys().copied().filter(|&h| self.legup_of(h).is_some()).collect();
        who.sort_unstable();
        for h in who {
            let Some(st) = self.legup_of(h) else { continue };
            // The mission can remove either partner while they are mounting.
            if self.sprites[h].hidden {
                self.legup_break(h);
                continue;
            }
            if let LegUp::Base { phase: BasePhase::Hold, rider: Some(r), .. } = st
                && !self.hero_down(h)
                && !self.hero_netted(h)
                && !self.step_base_walk(h, r)
            {
                continue;
            }
            // Anything else playing on him (a blow 40, a fall, another order) ends the leg-up.
            let own = match st {
                LegUp::Base { phase, .. } => Some(match phase {
                    BasePhase::Raise => anims::STANCE_UP,
                    BasePhase::Ready => anims::STANCE_IDLE,
                    BasePhase::Mount => anims::BASE_MOUNT,
                    BasePhase::Hold => anims::BASE_HOLD,
                    BasePhase::Release => anims::BASE_GET_OFF,
                    BasePhase::Lower => anims::STANCE_DOWN,
                    BasePhase::Recover => anims::BASE_RECOVER,
                }),
                LegUp::Rider { phase, .. } => match phase {
                    RiderPhase::Approach => None,
                    RiderPhase::Mount => Some(anims::RIDER_MOUNT),
                    RiderPhase::OnHands => Some(anims::RIDER_ON_HANDS),
                    RiderPhase::GetOff => Some(anims::RIDER_GET_OFF),
                },
            };
            // Little John walking with the rider plays 201 (or plain door / stairs crossing anims).
            let walking = matches!(st, LegUp::Base { phase: BasePhase::Hold, .. })
                && (self.sprites[h].anim == ids::LEGUP_WALK
                    || self.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving()));
            let broken = self.hero_down(h)
                || self.hero_netted(h)
                || own.is_some_and(|a| self.sprites[h].anim != a && !walking)
                || (self.actions.heroes.get(&h).is_some_and(|x| x.running.is_some()) && own.is_some());
            if broken {
                self.legup_break(h);
                continue;
            }
            match st {
                LegUp::Base { phase, rider, since, quit, after } => {
                    let done = tick.saturating_sub(since) >= self.anim_len(h);
                    match phase {
                        // A walk ordered while raising the hands was queued by legup_intercept_move.
                        BasePhase::Raise if done && quit => self.base_lower(h, after),
                        BasePhase::Raise if done => {
                            let dir = sprite_dir(&self.sprites[h]);
                            self.play(h, anims::STANCE_IDLE, dir, false);
                            self.set_legup(h, Some(LegUp::Base { phase: BasePhase::Ready, rider, since: tick, quit, after }));
                        }
                        BasePhase::Lower | BasePhase::Recover if done => {
                            self.set_legup(h, None);
                            self.hero_idle(h);
                            if let Some(g) = after {
                                self.order_move_into(&[h], g.area, g.pos, g.run);
                            }
                        }
                        _ => {}
                    }
                }
                LegUp::Rider { phase, base, since, after } => {
                    let base_ok = matches!(self.legup_of(base), Some(LegUp::Base { rider: Some(x), .. }) if x == h);
                    if !base_ok {
                        self.legup_break(h);
                        continue;
                    }
                    let done = tick.saturating_sub(since) >= self.anim_len(h);
                    match phase {
                        RiderPhase::Approach => {
                            let (rp, moving) = match self.sprites[h].motion.as_deref() {
                                Some(m) => (m.pos, m.is_moving()),
                                None => continue,
                            };
                            let bp = self.feet_of(base);
                            let ready = matches!(self.legup_of(base), Some(LegUp::Base { phase: BasePhase::Ready, .. }));
                            if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
                                // Lowering his shield before he climbs (`order_legup_mount`).
                                continue;
                            }
                            let d = dist(rp, bp);
                            let in_reach = d <= MOUNT_REACH + 0.5 || (!moving && d <= MOUNT_EXEC_REACH);
                            if in_reach && ready && !self.legup_headroom(base) {
                                // Accept case 0x5f (0x494e7b): no headroom → element 0x5e to
                                // Little John (181), and the rider stays where he is [bin].
                                self.set_legup(h, None);
                                self.order_stop(&[h]);
                                self.legup_idle(h);
                                self.base_lower(base, None);
                            } else if in_reach && ready {
                                // Element 0x5f → order 128: onto Little John's feet, facing him.
                                self.order_stop(&[h]);
                                if self.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving()) {
                                    continue; // finishing a crossing
                                }
                                self.place_on(h, base);
                                let bdir = sprite_dir(&self.sprites[base]);
                                self.play(h, anims::RIDER_MOUNT, (bdir + 8) & 15, true);
                                self.play(base, anims::BASE_MOUNT, bdir, true);
                                self.set_legup(h, Some(LegUp::Rider { phase: RiderPhase::Mount, base, since: tick, after }));
                                if let Some(LegUp::Base { quit, after, .. }) = self.legup_of(base) {
                                    self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Mount, rider: Some(h), since: tick, quit, after }));
                                }
                            } else if !moving {
                                // Stopped short (no path, or Little John went away).
                                self.legup_break(h);
                            }
                        }
                        RiderPhase::Mount if done => {
                            let bdir = sprite_dir(&self.sprites[base]);
                            self.play(h, anims::RIDER_ON_HANDS, (bdir + 8) & 15, false);
                            self.play(base, anims::BASE_HOLD, bdir, false);
                            self.set_legup(h, Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since: tick, after: None }));
                            if let Some(LegUp::Base { quit, after, .. }) = self.legup_of(base) {
                                self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(h), since: tick, quit, after }));
                                if quit || after.is_some() {
                                    self.rider_get_off(h, base, None, true, after);
                                    continue;
                                }
                            }
                            if let Some(g) = after {
                                self.legup_intercept_move(h, g.area, g.pos, g.run);
                            } else if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
                                self.rider_get_off(h, base, None, false, None);
                            }
                        }
                        RiderPhase::OnHands => {
                            if let Some(g) = after
                                && !self.sprites[base].motion.as_deref().is_some_and(|m| m.is_moving())
                            {
                                self.set_legup(h, Some(LegUp::Rider { phase: RiderPhase::OnHands, base, since, after: None }));
                                if !self.legup_launch_now(h, base, g) {
                                    let base_after = match self.legup_of(base) {
                                        Some(LegUp::Base { after, .. }) => after,
                                        _ => None,
                                    };
                                    self.rider_get_off(h, base, Some(g), false, base_after);
                                }
                            }
                        }
                        RiderPhase::GetOff if done => {
                            self.rider_off(h, base);
                            let (quit, bafter) = match self.legup_of(base) {
                                Some(LegUp::Base { quit, after, .. }) => (quit, after),
                                _ => (true, None),
                            };
                            if quit || bafter.is_some() {
                                self.base_lower(base, bafter);
                            } else {
                                let bdir = sprite_dir(&self.sprites[base]);
                                self.play(base, anims::STANCE_IDLE, bdir, false);
                                self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Ready, rider: None, since: tick, quit: false, after: None }));
                            }
                            if let Some(g) = after {
                                self.order_move_into(&[h], g.area, g.pos, g.run);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Skill 25: carries a body on the shoulder (`FUN_0049d560(0x19)` in case 0x24) [bin]; Little John.
pub const SKILL_CARRY: u32 = 25;
/// Skill 26: carries a body hanging from the arms (counts as 25 for the mission checks,
/// `FUN_004574b0`) [bin]; MerryManC.
pub const SKILL_CARRY_HANG: u32 = 26;
/// The carried body faces the carrier's dir − 4 (cases 0x24 / 0x26 / 0x27: `(dir − 4) & 0xf`) [bin].
pub const CARRY_BODY_TURN: u8 = 12;

/// The anims of a skill-25 / 26 body carrier (orders 185–188) and of the body he carries [bin].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CarryAnims {
    pub take: u16,
    pub hold: u16,
    pub walk: u16,
    pub put_down: u16,
    pub body_lift: u16,
    pub body_hold: u16,
    pub body_drop: u16,
}

impl CarryAnims {
    /// Skill 25 draws the body with 118 / 119 / 178, otherwise 120 / 121 / 179 (case 0x24 `+0x1dc`
    /// = 0x76 / 0x78, case 0x25 0x77 / 0x79, case 0x27 0xb2 / 0xb3) [bin].
    pub fn new(shoulder: bool) -> Self {
        let (body_lift, body_hold, body_drop) = if shoulder {
            (ids::BODY_LIFTED, ids::BODY_CARRIED, ids::BODY_DROPPED)
        } else {
            (ids::BODY_TO_HANGING, ids::BODY_HANGING, ids::BODY_HANGING_DROPPED)
        };
        Self { take: ids::CARRY_LIFT, hold: ids::CARRY_HOLD, walk: ids::CARRY_WALK, put_down: ids::CARRY_PUT_DOWN, body_lift, body_hold, body_drop }
    }
}

/// One tick of a mover walking with a fixed gait `anim` instead of walk / run / sneak: the move
/// order swapped by `FUN_00468f40` (posture 0xb → 187, 0xf → 201) [bin]. Doors, ladders, lifts and
/// jumps use the plain [`Mover::step`].
pub fn step_gait(m: &mut crate::orders::Mover, obj: &crate::formats::rhs::RhsObject, table: &AnimTable, anim: u16) {
    use crate::orders::{TURN_MIN_STEP, TURN_SPEED_FACTOR, step_turn};
    if m.climb.transit.is_some() || m.climb.at_link.is_some() || m.climb.shaft.is_some() || !table.has(anim) || !m.is_moving() {
        m.step(obj, table);
        return;
    }
    m.ticks += 1;
    m.climb.vis_change = None;
    if crate::actions::bush::exit_before_move(m, obj, table) {
        return;
    }
    let target = m.path[m.next].pos;
    if m.anim != anim {
        m.set_anim(anim, obj, table);
    }
    let wanted = dir_from_vector(target.0 - m.pos.0, target.1 - m.pos.1);
    m.dir = step_turn(m.dir, wanted);
    let turning = m.dir != wanted;
    m.group = table.group(obj, m.anim, m.dir).unwrap_or(m.group);
    let Some(mut step) = m.frame_step(obj, false) else { return };
    if step == 0.0 {
        return;
    }
    if turning {
        step = (step * TURN_SPEED_FACTOR).max(TURN_MIN_STEP);
    }
    m.advance(step);
    if !m.is_moving() {
        m.path.clear();
        m.next = 0;
        m.go_idle(obj, table);
    }
}

impl Scene {
    /// Body-carry anims of hero `h`: a PC with skill 25 or 26 and anims 185–188 (Little John,
    /// MerryManC), whose element 0x65 becomes order 185 [bin]. Other carriers keep 101 / 102.
    pub fn carry_anims(&self, h: usize) -> Option<CarryAnims> {
        let st = self.actions.heroes.get(&h)?.stats.as_ref()?;
        let shoulder = st.skills.contains(&SKILL_CARRY);
        if !shoulder && !st.skills.contains(&SKILL_CARRY_HANG) {
            return None;
        }
        let t = AnimTable::new(self.sprites.get(h)?.object());
        [ids::CARRY_LIFT, ids::CARRY_HOLD, ids::CARRY_WALK, ids::CARRY_PUT_DOWN]
            .iter()
            .all(|&a| t.has(a))
            .then(|| CarryAnims::new(shoulder))
    }

    /// Take-a-body anim of hero `h` (185 or 101).
    pub(crate) fn take_body_anim(&self, h: usize) -> u16 {
        self.carry_anims(h).map_or(ids::TAKE_BODY, |c| c.take)
    }

    /// Put-down anim of hero `h` (188 or 102).
    pub(crate) fn leave_body_anim(&self, h: usize) -> u16 {
        self.carry_anims(h).map_or(ids::LEAVE_BODY, |c| c.put_down)
    }

    /// The carried body's lift / hold / drop anims and facing for carrier `h` facing `dir`.
    pub(crate) fn carried_body(&self, h: usize, dir: u8) -> (u16, u16, u16, u8) {
        match self.carry_anims(h) {
            Some(c) => (c.body_lift, c.body_hold, c.body_drop, (dir + CARRY_BODY_TURN) & 15),
            None => (ids::BODY_LIFTED, ids::BODY_CARRIED, ids::BODY_DROPPED, dir & 15),
        }
    }

    /// The body of a skill-25 / 26 carrier starts with him (case 0x24 links it on the first tick,
    /// its frame copied from his), and is put down from the first tick of 188 (case 0x27) [bin].
    pub(crate) fn carry_effect_at_start(&self, h: usize, anim: u16) -> bool {
        self.carry_anims(h).is_some_and(|c| anim == c.take || anim == c.put_down)
    }

    /// Idle anim of a hero carrying a body with 185–188: 186 (case 0x25).
    pub(crate) fn carrier_idle(&self, h: usize) -> Option<u16> {
        self.actions.heroes.get(&h)?.carrying?;
        self.carry_anims(h).map(|c| c.hold)
    }

    /// Movers walking with another gait this tick (for `Scene::step`): a skill-25 / 26 carrier walks
    /// with 187 and Little John holding a rider with 201 (`FUN_00468f40`) [bin].
    pub fn gait_overrides(&self) -> HashMap<usize, u16> {
        let mut out = HashMap::new();
        for (&h, x) in &self.actions.heroes {
            if x.carrying.is_some()
                && let Some(c) = self.carry_anims(h)
            {
                out.insert(h, c.walk);
            } else if matches!(self.legup_of(h), Some(LegUp::Base { phase: BasePhase::Hold, rider: Some(_), .. })) {
                out.insert(h, ids::LEGUP_WALK);
            }
        }
        out
    }

    /// Skill-25 / 26 carriers standing still hold 186 (case 0x25).
    fn step_carriers(&mut self) {
        let mut who: Vec<usize> = self.actions.heroes.iter().filter(|(_, x)| x.carrying.is_some() && !x.busy()).map(|(&h, _)| h).collect();
        who.sort_unstable();
        for h in who {
            let Some(c) = self.carry_anims(h) else { continue };
            if self.hero_down(h) || self.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving()) {
                continue;
            }
            if self.sprites[h].anim != c.hold {
                let dir = sprite_dir(&self.sprites[h]);
                self.play(h, c.hold, dir, false);
            }
        }
    }

    /// Order 201: Little John `base`, holding rider `r` (posture 0xf), walks to `goal` with him
    /// (`FUN_00468f40`, case 0x2a) [bin]. Plain doors and stairs are allowed (`0x46b0c4`); building
    /// doors, ladders, climbing walls and jumps are refused (`false`) so the rider gets off first.
    pub(crate) fn legup_walk(&mut self, base: usize, r: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        if !self.on_legup_hands(r) || !self.hero_has_anim(base, ids::LEGUP_WALK) {
            return false;
        }
        let Some(nav) = self.nav.as_ref() else { return false };
        let Some(m) = self.sprites[base].motion.as_deref() else { return false };
        if m.climb.transit.is_some() {
            return false;
        }
        let Some(fa) = m.area else { return false };
        let caps = self.actions.heroes.get(&base).and_then(|h| h.stats.as_ref()).map_or(Caps::ALL, |st| Caps::from_skills(&st.skills));
        let Some(path) = nav.find_path_caps(fa, m.pos, area, goal, caps) else { return false };
        if path.iter().filter_map(|p| p.link).any(|li| !Self::link_ok_with_rider(nav.links[li].kind)) {
            return false;
        }
        let s = &mut self.sprites[base];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let m = s.motion.as_deref_mut().unwrap();
        if !m.follow(path, run, obj, &table) {
            return false;
        }
        if let Some(LegUp::Base { phase, rider, since, quit, .. }) = self.legup_of(base) {
            self.set_legup(base, Some(LegUp::Base { phase, rider, since, quit, after: None }));
        }
        true
    }

    /// Stop Little John's 201 walk where he stands.
    fn stop_base_walk(&mut self, base: usize) {
        if self.sprites[base].motion.as_deref().is_some_and(|m| m.is_moving() && m.climb.transit.is_none()) {
            self.order_stop(&[base]);
        }
    }

    /// One tick of Little John `base` holding rider `r` (posture 0xf, case 0x2a while walking): the
    /// rider rides on his position facing his dir − 8, the headroom is re-checked, and 199 comes back
    /// when he stops. Returns false when the leg-up ended this tick.
    fn step_base_walk(&mut self, base: usize, r: usize) -> bool {
        if !self.on_legup_hands(r) {
            return true;
        }
        let moving = self.sprites[base].motion.as_deref().is_some_and(|m| m.is_moving());
        let anim = self.sprites[base].anim;
        let walked = moving
            || anim == ids::LEGUP_WALK
            || anim == anim::ids::IDLE_REST
            || anim == anim::ids::STAND
            || anim == crate::climb::anims::STAIRS_WALK;
        if !walked {
            return true;
        }
        if moving && !self.legup_headroom(base) {
            // Element 0x26 with no damage to the rider (`FUN_005861c0(1, 0x26, rider, 0, 0)`):
            // `FUN_0049e8a0` → `FUN_0049e8f0` floors both men (order 301 / 44) [bin].
            self.order_stop(&[base]);
            self.on_hit(r, None, Hit { health: 0, ko: 0 });
            return false;
        }
        let bdir = sprite_dir(&self.sprites[base]);
        self.place_on(r, base);
        let rdir = (bdir + 8) & 15;
        if sprite_dir(&self.sprites[r]) != rdir {
            let start = self.sprites[r].anim_start;
            self.play(r, anims::RIDER_ON_HANDS, rdir, false);
            self.sprites[r].anim_start = start;
        }
        if !moving {
            self.play(base, anims::BASE_HOLD, bdir, false);
        }
        true
    }
}

#[cfg(test)]
mod tests;
