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
//! * Not part of the leg-up: 185–188 are Little John's own way to carry a body (element 0x65 →
//!   185 take, 186 hold, 187 walk, 188 put down; the body is drawn with 118/120, 119/121, 178/179 by
//!   skill 25), 184 is element 0x6e, 201 walks with the rider on his hands (the body drawn 130).
//!
//! Engine choices **[inf]**: Little John does not walk with a rider (201): a move order makes the
//! rider get off first. A rider on the hands takes a jump only
//! when its take-off is within [`LAUNCH_REACH`] of Little John; any other move order makes him get
//! off (129) first.
//!
//! Get-off spot **[bin]** (`0x498560..0x4985b6`, `FUN_004f5e50`): the rider is put on Little John's
//! feet, then walks to the centre of his footprint box pushed clear of the walls; see
//! [`get_off_spot`].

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
/// Height of the hands: the rider's height grows by 40 at 131's key frame (`0x6774c8`) [bin].
pub const HANDS_HEIGHT: f32 = 40.0;
/// Jump-up threshold from the hands (`FUN_0049dbc0`, posture 0x10: 100 instead of 60) [bin].
pub const BIG_STEP_FROM_HANDS: i32 = 100;
/// Farthest jump take-off a rider on the hands jumps from directly **[inf]**.
pub const LAUNCH_REACH: f32 = 40.0;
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
        let bdir = sprite_dir(&self.sprites[base]);
        self.play(r, anims::RIDER_GET_OFF, (bdir + 8) & 15, true);
        self.play(base, anims::BASE_GET_OFF, bdir, true);
        self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::GetOff, base, since: now, after }));
        self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Release, rider: Some(r), since: now, quit, after: base_after }));
    }

    /// Rider `r` back on the ground: put on Little John's feet, standing and free, then (case 20/41,
    /// `0x498560..0x4985b6`) [`get_off_spot`] from his footprint box placed on Little John's feet;
    /// on success he walks to it (`+0x80`, `+0x71 = 1`), else he stays on Little John's feet [bin].
    /// Returns the walk target `(area, point)`.
    fn rider_off(&mut self, r: usize, base: usize) -> Option<(usize, Vec2)> {
        let (bp, layer) = match self.sprites[base].motion.as_deref() {
            Some(m) => (m.pos, m.layer),
            None => return None,
        };
        self.place_on(r, base);
        if let Some(m) = self.sprites[r].motion.as_deref_mut() {
            m.climb.legup = None;
        }
        self.sprites[r].sort_y = self.sprites[r].pos.1;
        self.hero_idle(r);
        let nav = self.nav.as_ref()?;
        let edges: Vec<(usize, (Vec2, Vec2))> = nav
            .areas
            .iter()
            .enumerate()
            .filter(|(_, a)| a.layer == layer)
            .flat_map(|(ai, a)| std::iter::once(&a.outline).chain(a.holes.iter()).map(move |p| (ai, p)))
            .flat_map(|(ai, poly)| (0..poly.len()).map(move |i| (ai, (poly[i], poly[(i + 1) % poly.len()]))))
            .collect();
        let walls = solid_walls(&edges);
        // Mover box `+0x94` **[inf: taken as ± the size-class-0 box]**, on Little John's anchor point
        // (`FUN_00462920` → `FUN_005bb520`: canvas origin + group point = his feet).
        let h = nav.size;
        let lo = (bp.0 - h.0, bp.1 - h.1);
        let hi = (bp.0 + h.0, bp.1 + h.1);
        let spot = get_off_spot(&walls, lo, hi, bp)?;
        nav.resolve(spot, Some(layer), 0)
            .filter(|(a, _)| nav.areas[*a].layer == layer)
            .map(|(a, _)| (a, spot))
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

    /// Drop both sides of a leg-up on the spot (a hero knocked out, hit, netted or given another
    /// action). A rider on the hands is left standing on Little John's feet position **[inf]**.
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
                self.rider_get_off(r, i, None, true, g);
                true
            }
            Some(LegUp::Base { phase, rider, since, .. }) => {
                self.set_legup(i, Some(LegUp::Base { phase, rider, since, quit: true, after: g }));
                true
            }
        }
    }

    /// Rider `r` on Little John's hands jumps toward `goal` when the planned path (with
    /// [`Caps::legup`]) starts with a PPPP jump whose take-off is within [`LAUNCH_REACH`] and which
    /// is not a drop: 131 / 132 from the hands ([`crate::climb::ClimbState::from_hands`]).
    fn legup_launch(&mut self, r: usize, base: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        let Some(nav) = self.nav.as_ref() else { return false };
        let Some(m) = self.sprites[r].motion.as_deref() else { return false };
        let (pos, layer) = (m.pos, m.layer);
        let Some(fa) = m.area else { return false };
        let caps = self.actions.heroes.get(&r).and_then(|h| h.stats.as_ref()).map_or(Caps::ALL, |st| Caps::from_skills(&st.skills)).with_legup(true);
        let Some(path) = nav.find_path_caps(fa, pos, area, goal, caps) else { return false };
        let Some(k) = path.iter().position(|p| p.link.is_some()) else { return false };
        let li = path[k].link.unwrap();
        let link = nav.links[li].clone();
        if !matches!(link.kind, LinkKind::Jump { .. }) {
            return false;
        }
        let mut walk = 0.0;
        let mut at = pos;
        for p in &path[..=k] {
            walk += dist(at, p.pos);
            at = p.pos;
        }
        if walk > LAUNCH_REACH || k + 1 >= path.len() {
            return false;
        }
        let from_a = path[k].area == link.a.area;
        let (hf, ht) = if from_a { (link.heights.0, link.heights.1) } else { (link.heights.1, link.heights.0) };
        if (ht as i32 - hf as i32) <= -60 {
            return false;
        }
        // Take off from where he stands, on the hands.
        let mut launch = vec![PathPoint { pos, area: fa, layer, link: Some(li) }];
        launch.extend_from_slice(&path[k + 1..]);
        // 131 detaches the rider and sends Little John element 0x5e → 249 (0x496c4a).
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
        let mut who: Vec<usize> = self.actions.heroes.keys().copied().filter(|&h| self.legup_of(h).is_some()).collect();
        who.sort_unstable();
        for h in who {
            let Some(st) = self.legup_of(h) else { continue };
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
            let broken = self.hero_down(h)
                || self.hero_netted(h)
                || own.is_some_and(|a| self.sprites[h].anim != a)
                || (self.actions.heroes.get(&h).is_some_and(|x| x.busy()) && own.is_some());
            if broken {
                self.legup_break(h);
                continue;
            }
            match st {
                LegUp::Base { phase, rider, since, quit, after } => {
                    let done = tick.saturating_sub(since) >= self.anim_len(h);
                    match phase {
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
                            if dist(rp, bp) <= MOUNT_REACH + 0.5 && ready && !self.legup_headroom(base) {
                                // Accept case 0x5f (0x494e7b): no headroom → element 0x5e to
                                // Little John (181), and the rider stays where he is [bin].
                                self.set_legup(h, None);
                                self.order_stop(&[h]);
                                self.legup_idle(h);
                                self.base_lower(base, None);
                            } else if dist(rp, bp) <= MOUNT_REACH + 0.5 && ready {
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
                            }
                        }
                        RiderPhase::GetOff if done => {
                            let spot = self.rider_off(h, base);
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
                            } else if let Some((a, p)) = spot
                                && ((p.0 - self.sprites[h].pos.0 as f32).abs() >= 1.0 || (p.1 - self.sprites[h].pos.1 as f32).abs() >= 1.0)
                            {
                                self.order_move_into(&[h], a, p, false);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
