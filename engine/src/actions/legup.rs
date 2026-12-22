//! Little John's leg-up (item 10). See notes/actions.md for base and rider transitions.
//! Toggle — [bin] FUN_004e0d80 0x494920 0x4990cd
//! Mount and dismount — 0x490f10 0x494e7b FUN_0049ff70 FUN_004eff80 0x498141 FUN_00479920 0x4980d9 0x498067
//!   0x498367 FUN_004f5e50
//! Jump permissions — FUN_0049dbc0 0x496c4a 0x6774c8 0x51b870 FUN_0051e800
//! Walking — 0x4966ea FUN_00468f40 FUN_005b86b0 FUN_00464530 FUN_005861c0
//! Carrying bodies — 0x494f99 0x4988da FUN_0049d560 FUN_0049bb20
//! Route to jump — [data] 0x4d797e 0x5829d7 0x49bf1e 0x46b0c4 0x4962fb
//! Interruptions — 0x496270 0x49e760..0x49ea95 0x49519b 0x498faa FUN_0049e8f0
//! Landing space — 0x498429..0x498600 0x498760..0x498860 0x464242 0x5b8050 FUN_00462920 FUN_005bb520

use super::*;
use crate::nav::{Caps, LinkKind, PathPoint, Vec2};
use crate::save::codec::{Bin, BinReader, BinWriter, record, tagged};

/// [data]
pub const ITEM_LEGUP: u32 = 10;
/// 0x490f10 [bin]
pub const SKILL_JUMP: u32 = 0x16;

/// [bin + data]
pub mod anims {
    /// Cup the hands (order 180, 8 ticks).
    pub const STANCE_UP: u16 = 180;
    pub const STANCE_DOWN: u16 = 181;
    pub const STANCE_IDLE: u16 = 182;
    /// Driven while the rider steps on (128); 20 ticks like 128.
    pub const BASE_MOUNT: u16 = 183;
    pub const BASE_HOLD: u16 = 199;
    /// Driven while the rider gets off (129), or order 200; 20 ticks.
    pub const BASE_GET_OFF: u16 = 200;
    pub const BASE_RECOVER: u16 = 249;
    pub const RIDER_MOUNT: u16 = 128;
    pub const RIDER_GET_OFF: u16 = 129;
    pub const RIDER_ON_HANDS: u16 = 130;
    pub const RIDER_LAUNCH: u16 = 131;
    pub const RIDER_HOP: u16 = 132;
}

/// FUN_0049ff70 [bin]
pub const HEADROOM_TOP: f32 = 90.0;
pub const HEADROOM_BOTTOM: f32 = 50.0;
/// 0x490f10 [bin]
pub const MOUNT_REACH: f32 = 8.0;
/// 0x49c927 0x6774c8 [bin]
pub const MOUNT_EXEC_REACH: f32 = 40.0;
/// 0x6774c8 [bin]
pub const HANDS_HEIGHT: f32 = 40.0;
/// Vertical fall speed of order 301 (`0x498fd2`, `[0x677438] = 10.0f`: 40 px in 4 ticks) [bin].
pub const FALL_OFF_SPEED: f32 = 10.0;
/// Jump-up threshold from the hands (`FUN_0049dbc0`, posture 0x10: 100 instead of 60) [bin].
pub const BIG_STEP_FROM_HANDS: i32 = 100;
/// Already standing at the jump take-off point (within the walk-area inset): launch without walking.
const AT_TAKEOFF_REACH: f32 = 12.0;
/// FUN_004f5e50 [bin]
pub const GET_OFF_PASSES: usize = 50;
/// 0x6787f8 [bin]
const GET_OFF_SLACK: f32 = -0.1;
/// 0x67749c [bin]
const GET_OFF_CLEAR: f32 = 1.0;

/// FUN_004f5e50 [bin] FUN_004ed070 FUN_0060ad50 FUN_004ed370 FUN_0060a990 FUN_004e99e0 [inf: stored normal
/// orientation] [inf: the original's stored normal always gives a side]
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

/// FUN_004e99e0 [inf: shared edge = open seam]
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

/// `FUN_004f5e50` on the walls of one layer: moves a feet box out of the walls, to the side of `from`.
pub struct PushOut {
    walls: Vec<(Vec2, Vec2)>,
    from: Vec2,
}

impl PushOut {
    /// Walls farther than this from `from` are left out **[eng]**.
    const REACH: f32 = 400.0;

    pub fn new(nav: &crate::nav::NavMesh, layer: u16, from: Vec2) -> PushOut {
        let near = |a: Vec2, b: Vec2| {
            a.0.min(b.0) < from.0 + Self::REACH
                && a.0.max(b.0) > from.0 - Self::REACH
                && a.1.min(b.1) < from.1 + Self::REACH
                && a.1.max(b.1) > from.1 - Self::REACH
        };
        let edges: Vec<(usize, (Vec2, Vec2))> = nav
            .areas
            .iter()
            .enumerate()
            .filter(|(_, a)| a.layer == layer)
            .flat_map(|(ai, a)| std::iter::once(&a.outline).chain(a.holes.iter()).map(move |p| (ai, p)))
            .flat_map(|(ai, poly)| (0..poly.len()).map(move |i| (ai, (poly[i], poly[(i + 1) % poly.len()]))))
            .filter(|&(_, (a, b))| near(a, b))
            .collect();
        PushOut { walls: solid_walls(&edges), from }
    }

    /// Where the box of half size `half` around `at` comes to rest; `None`: no room.
    pub fn spot(&self, at: Vec2, half: Vec2) -> Option<Vec2> {
        get_off_spot(&self.walls, (at.0 - half.0, at.1 - half.1), (at.0 + half.0, at.1 + half.1), self.from)
    }
}

fn cross(o: Vec2, a: Vec2, b: Vec2) -> f32 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

fn segs_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let on = |p: Vec2, q: Vec2, r: Vec2, v: f32| v == 0.0 && r.0 >= p.0.min(q.0) && r.0 <= p.0.max(q.0) && r.1 >= p.1.min(q.1) && r.1 <= p.1.max(q.1);
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

fn seg_meets_box(a: Vec2, b: Vec2, lo: Vec2, hi: Vec2) -> bool {
    let inside = |p: Vec2| p.0 >= lo.0 && p.0 <= hi.0 && p.1 >= lo.1 && p.1 <= hi.1;
    if inside(a) || inside(b) {
        return true;
    }
    let c = [lo, (hi.0, lo.1), hi, (lo.0, hi.1)];
    (0..4).any(|i| segs_cross(a, b, c[i], c[(i + 1) % 4]))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goal {
    pub area: usize,
    pub pos: (f32, f32),
    pub run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BasePhase {
    Raise,
    Ready,
    Mount,
    Hold,
    Release,
    Lower,
    Recover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiderPhase {
    Approach,
    Mount,
    OnHands,
    GetOff,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LegUp {
    Base {
        phase: BasePhase,
        rider: Option<usize>,
        since: u64,
        quit: bool,
        after: Option<Goal>,
    },
    Rider {
        phase: RiderPhase,
        base: usize,
        since: u64,
        after: Option<Goal>,
    },
}

record!(Goal { area, pos, run });
tagged!(BasePhase, "leg-up base phase" { 0 => Raise, 1 => Ready, 2 => Mount, 3 => Hold, 4 => Release, 5 => Lower, 6 => Recover });
tagged!(RiderPhase, "leg-up rider phase" { 0 => Approach, 1 => Mount, 2 => OnHands, 3 => GetOff });
tagged!(LegUp, "leg-up" {
    0 => Base { phase, rider, since, quit, after },
    1 => Rider { phase, base, since, after },
});

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Scene {
    pub fn legup_of(&self, i: usize) -> Option<LegUp> {
        self.sprites.get(i)?.motion.as_deref()?.climb.legup
    }

    fn set_legup(&mut self, i: usize, v: Option<LegUp>) {
        if let Some(m) = self.sprites.get_mut(i).and_then(|s| s.motion.as_deref_mut()) {
            m.climb.legup = v;
        }
    }

    pub fn in_legup_stance(&self, h: usize) -> bool {
        matches!(self.legup_of(h), Some(LegUp::Base { .. }))
    }

    pub fn legup_transitioning(&self, h: usize) -> bool {
        match self.legup_of(h) {
            None => false,
            Some(LegUp::Base { phase, .. }) => !matches!(phase, BasePhase::Ready | BasePhase::Hold),
            Some(LegUp::Rider { phase, .. }) => phase != RiderPhase::OnHands,
        }
    }

    pub fn on_legup_hands(&self, h: usize) -> bool {
        matches!(self.legup_of(h), Some(LegUp::Rider { phase: RiderPhase::OnHands, .. }))
    }

    pub(super) fn hero_has_anim(&self, h: usize, anim: u16) -> bool {
        self.sprites.get(h).is_some_and(|s| AnimTable::new(s.object()).has(anim))
    }

    fn has_skill(&self, h: usize, skill: u32) -> bool {
        self.actions.heroes.get(&h).and_then(|x| x.stats.as_ref()).is_some_and(|st| st.skills.contains(&skill))
    }

    pub fn can_legup(&self, h: usize) -> Result<(), &'static str> {
        let hero = self.standing_hero(h)?;
        if !hero.stats.as_ref().is_some_and(|st| st.slots.contains(&ITEM_LEGUP)) {
            return Err("no leg-up");
        }
        hero.free_hands()?;
        if !self.hero_has_anim(h, anims::STANCE_UP) {
            return Err("no leg-up anim");
        }
        match self.legup_of(h) {
            None | Some(LegUp::Base { phase: BasePhase::Ready | BasePhase::Hold, .. }) => Ok(()),
            Some(LegUp::Base { .. }) => Err("busy"),
            Some(LegUp::Rider { .. }) => Err("on the hands"),
        }
    }

    /// FUN_004e0d80
    pub fn order_legup(&mut self, h: usize) -> Result<(), &'static str> {
        self.can_legup(h)?;
        let now = self.actions.now;
        match self.legup_of(h) {
            None => {
                if self.stand_up_first(h, Order::LegUp) {
                    return Ok(());
                }
                self.begin_self_item(h)?;
                let dir = sprite_dir(&self.sprites[h]);
                self.play(h, anims::STANCE_UP, dir, true);
                self.set_legup(h, Some(LegUp::Base { phase: BasePhase::Raise, rider: None, since: now, quit: false, after: None }));
            }
            Some(LegUp::Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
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

    /// 0x490f10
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

    pub fn order_legup_mount(&mut self, r: usize, base: usize) -> Result<(), &'static str> {
        if self.legup_rider_for(&[r], base) != Some(r) {
            return Err("cannot climb onto the hands");
        }
        self.cancel_actions(&[r]);
        let now = self.actions.now;
        let (bp, barea) = {
            let m = self.sprites[base].motion.as_deref().ok_or("no motion")?;
            (m.pos, m.area.ok_or("no walk area")?)
        };
        let near = self.sprites[r].motion.as_deref().is_some_and(|m| dist(m.pos, bp) <= MOUNT_REACH + 0.5);
        if !near && self.order_move_into(&[r], barea, bp, false) == 0 {
            return Err("no path");
        }
        // 0x490f61..0x490f73: he sneaks there if he is crouched. Only 0x5f requires standing and
        // lowering the shield (0x496147, 0x475a48), once the rider reaches the base.
        self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::Approach, base, since: now, after: None }));
        if let Some(LegUp::Base { phase, quit, after, since, .. }) = self.legup_of(base) {
            self.set_legup(base, Some(LegUp::Base { phase, rider: Some(r), since, quit, after }));
        }
        Ok(())
    }

    /// FUN_0049ff70 FUN_004eff80 [bin]
    pub fn legup_headroom(&self, base: usize) -> bool {
        let p = self.ai.point3(self, base);
        !self.ai.prisms.iter().any(|q| q.blocks_vertical(p[0], p[1], p[2] + HEADROOM_TOP, p[2] + HEADROOM_BOTTOM))
    }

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
        self.stop_base_walk(base);
        let bdir = sprite_dir(&self.sprites[base]);
        self.play(r, anims::RIDER_GET_OFF, (bdir + 8) & 15, true);
        self.play(base, anims::BASE_GET_OFF, bdir, true);
        self.set_legup(r, Some(LegUp::Rider { phase: RiderPhase::GetOff, base, since: now, after }));
        self.set_legup(base, Some(LegUp::Base { phase: BasePhase::Release, rider: Some(r), since: now, quit, after: base_after }));
    }

    /// 0x498429..0x498600 0x498760..0x498860 FUN_00462920 FUN_005bb520 0x464242 [bin]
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
            let target = (bp.0 + offset.0, bp.1 + offset.1);
            let spot = PushOut::new(nav, layer, bp).spot(target, nav.size)?;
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

    /// FUN_0049e760 0x49e8e8 FUN_0049e8f0 [bin]
    pub(crate) fn legup_in_hit_posture(&self, h: usize) -> bool {
        match self.legup_of(h) {
            Some(LegUp::Base { phase, .. }) => phase != BasePhase::Raise,
            Some(LegUp::Rider { phase, .. }) => phase != RiderPhase::Approach,
            None => false,
        }
    }

    /// Returns true if `h` itself was in a leg-up hit posture and should fall flat instead of a standing hit
    /// flinch.
    /// FUN_0049e8f0 0x49519b 0x498faa [bin]
    pub(crate) fn legup_on_hit(&mut self, h: usize, floor_self: bool) -> bool {
        use LegUp::*;
        let Some(st) = self.legup_of(h) else { return false };
        match st {
            Base { phase: BasePhase::Raise, .. } => {
                self.legup_break(h);
                false
            }
            Rider { phase: RiderPhase::Approach, .. } => {
                self.legup_break(h);
                false
            }
            Base { phase, rider, .. } => {
                let attached = rider.filter(|&r| {
                    matches!(phase, BasePhase::Mount | BasePhase::Hold | BasePhase::Release)
                        && matches!(self.legup_of(r), Some(Rider { base, phase: rp, .. })
                            if base == h && rp != RiderPhase::Approach)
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
            Rider { base, .. } => {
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
                if matches!(self.legup_of(base), Some(Base { rider: Some(x), .. }) if x == h) {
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

    /// 0x498faa [bin]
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

    /// `advance_hero` waits until `legup_of(h)` becomes `None`.
    /// 0x496270 [bin]
    pub(crate) fn legup_exit_before_action(&mut self, h: usize) {
        use LegUp::*;
        match self.legup_of(h) {
            None => {}
            Some(Rider { phase: RiderPhase::Approach, .. }) => self.legup_break(h),
            Some(Rider { phase: RiderPhase::OnHands, base, .. }) => {
                let base_after = match self.legup_of(base) {
                    Some(Base { after, .. }) => after,
                    _ => None,
                };
                self.rider_get_off(h, base, None, false, base_after);
            }
            Some(Rider { phase, base, since, .. }) => {
                self.set_legup(h, Some(Rider { phase, base, since, after: None }));
            }
            Some(Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                    self.legup_idle(r);
                }
                self.base_lower(h, None);
            }
            Some(Base { phase: BasePhase::Hold, rider: Some(r), .. }) => {
                self.rider_get_off(r, h, None, true, None);
            }
            Some(Base { phase, rider, since, .. }) => {
                self.set_legup(h, Some(Base { phase, rider, since, quit: true, after: None }));
            }
        }
    }

    fn legup_break(&mut self, h: usize) {
        use LegUp::*;
        match self.legup_of(h) {
            Some(Base { rider, .. }) => {
                self.set_legup(h, None);
                self.legup_idle(h);
                if let Some(r) = rider
                    && matches!(self.legup_of(r), Some(Rider { base, .. }) if base == h)
                {
                    self.set_legup(r, None);
                    self.legup_idle(r);
                }
            }
            Some(Rider { base, phase, .. }) => {
                self.set_legup(h, None);
                self.legup_idle(h);
                if let Some(Base { rider: Some(x), phase: bphase, since, quit, after }) = self.legup_of(base)
                    && x == h
                {
                    if phase == RiderPhase::Approach {
                        self.set_legup(base, Some(Base { phase: bphase, rider: None, since, quit, after }));
                    } else {
                        self.set_legup(base, None);
                        self.legup_idle(base);
                    }
                }
            }
            None => {}
        }
    }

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

    pub(crate) fn legup_intercept_move(&mut self, i: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        use LegUp::*;
        let g = Some(Goal { area, pos: goal, run });
        match self.legup_of(i) {
            None => false,
            Some(Rider { phase: RiderPhase::Approach, .. }) => {
                self.legup_break(i);
                false
            }
            Some(Rider { phase: RiderPhase::OnHands, base, .. }) => {
                if self.legup_launch(i, base, area, goal, run) {
                    return true;
                }
                let base_after = match self.legup_of(base) {
                    Some(Base { after, .. }) => after,
                    _ => None,
                };
                self.rider_get_off(i, base, g, false, base_after);
                true
            }
            Some(Rider { phase, base, since, .. }) => {
                self.set_legup(i, Some(Rider { phase, base, since, after: g }));
                if phase == RiderPhase::Mount
                    && let Some(Base { phase, rider, since, quit, .. }) = self.legup_of(base)
                {
                    self.set_legup(base, Some(Base { phase, rider, since, quit, after: None }));
                }
                true
            }
            Some(Base { phase: BasePhase::Ready, rider, .. }) => {
                if let Some(r) = rider {
                    self.set_legup(r, None);
                    self.order_stop(&[r]);
                }
                self.base_lower(i, g);
                true
            }
            Some(Base { phase: BasePhase::Hold, rider: Some(r), .. }) => {
                if let Some(Rider { phase: RiderPhase::OnHands, base, since, after: Some(_) }) = self.legup_of(r)
                    && base == i
                {
                    self.set_legup(r, Some(Rider { phase: RiderPhase::OnHands, base, since, after: None }));
                }
                // FUN_00468f40 [bin]
                if !self.legup_walk(i, r, area, goal, run) {
                    self.rider_get_off(r, i, None, true, g);
                }
                true
            }
            Some(Base { phase, rider, since, .. }) => {
                self.set_legup(i, Some(Base { phase, rider, since, quit: true, after: g }));
                true
            }
        }
    }

    /// 0x46b0c4 [bin]
    fn link_ok_with_rider(kind: LinkKind) -> bool {
        matches!(kind, LinkKind::Door | LinkKind::Lift { kind: 1 })
    }

    /// 0x4d797e 0x5829d7 0x49bf1e [bin]
    fn legup_launch(&mut self, r: usize, base: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        let Some((path, k, walk)) = self.find_legup_jump(r, area, goal) else { return false };
        let direct = path[..k].iter().all(|p| p.link.is_none()) && walk <= AT_TAKEOFF_REACH;
        if direct {
            return self.launch_from_hands(r, base, &path, k, run);
        }
        // 0x4d797e 0x49bf1e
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

    fn legup_launch_now(&mut self, r: usize, base: usize, g: Goal) -> bool {
        let Some((path, k, walk)) = self.find_legup_jump(r, g.area, g.pos) else { return false };
        if !path[..k].iter().all(|p| p.link.is_none()) || walk > MOUNT_EXEC_REACH {
            return false;
        }
        self.launch_from_hands(r, base, &path, k, g.run)
    }

    /// FUN_0049dbc0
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
        let mut launch = vec![PathPoint { pos, area: fa, layer, link: Some(li) }];
        launch.extend_from_slice(&path[k + 1..]);
        // 0x496c4a 0x496df6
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

    pub(super) fn anim_len(&self, i: usize) -> u64 {
        let s = &self.sprites[i];
        s.object().groups.get(s.group).map_or(0, crate::anim::group_ticks)
    }

    /// One tick of every leg-up (called after `step_actions`).
    pub(crate) fn step_legup(&mut self, tick: u64) {
        use LegUp::*;
        self.step_carriers();
        let mut who: Vec<usize> = self.actions.heroes.keys().copied().filter(|&h| self.legup_of(h).is_some()).collect();
        who.sort_unstable();
        for h in who {
            let Some(st) = self.legup_of(h) else { continue };
            if self.sprites[h].hidden {
                self.legup_break(h);
                continue;
            }
            if let Base { phase: BasePhase::Hold, rider: Some(r), .. } = st
                && !self.hero_down(h)
                && !self.hero_netted(h)
                && !self.step_base_walk(h, r)
            {
                continue;
            }
            let own = match st {
                Base { phase, .. } => Some(match phase {
                    BasePhase::Raise => anims::STANCE_UP,
                    BasePhase::Ready => anims::STANCE_IDLE,
                    BasePhase::Mount => anims::BASE_MOUNT,
                    BasePhase::Hold => anims::BASE_HOLD,
                    BasePhase::Release => anims::BASE_GET_OFF,
                    BasePhase::Lower => anims::STANCE_DOWN,
                    BasePhase::Recover => anims::BASE_RECOVER,
                }),
                Rider { phase, .. } => match phase {
                    RiderPhase::Approach => None,
                    RiderPhase::Mount => Some(anims::RIDER_MOUNT),
                    RiderPhase::OnHands => Some(anims::RIDER_ON_HANDS),
                    RiderPhase::GetOff => Some(anims::RIDER_GET_OFF),
                },
            };
            let walking = matches!(st, Base { phase: BasePhase::Hold, .. })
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
                Base { phase, rider, since, quit, after } => {
                    let done = tick.saturating_sub(since) >= self.anim_len(h);
                    match phase {
                        // Order 199 turns him, the rider opposite (0x498067..0x4980af).
                        BasePhase::Hold => {
                            if let Some(wanted) = self.actions.legup_turns.get(&h).copied() {
                                let dir = sprite_dir(&self.sprites[h]);
                                let next = crate::orders::step_turn(dir, wanted);
                                self.face_dir(h, next);
                                if let Some(r) = rider {
                                    self.face_dir(r, (next + 8) & 15);
                                }
                                if next == wanted || walking {
                                    self.actions.legup_turns.remove(&h);
                                }
                            }
                            if after.is_some() && !walking {
                                self.legup_reach_link(h, rider, after);
                            }
                        }
                        BasePhase::Raise if done && quit => self.base_lower(h, after),
                        BasePhase::Raise if done => {
                            let dir = sprite_dir(&self.sprites[h]);
                            self.play(h, anims::STANCE_IDLE, dir, false);
                            self.set_legup(h, Some(Base { phase: BasePhase::Ready, rider, since: tick, quit, after }));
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
                Rider { phase, base, since, after } => {
                    let base_ok = matches!(self.legup_of(base), Some(Base { rider: Some(x), .. }) if x == h);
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
                            let ready = matches!(self.legup_of(base), Some(Base { phase: BasePhase::Ready, .. }));
                            if self.actions.heroes.get(&h).is_some_and(|x| x.busy()) {
                                continue;
                            }
                            let d = dist(rp, bp);
                            let in_reach = d <= MOUNT_REACH + 0.5 || (!moving && d <= MOUNT_EXEC_REACH);
                            if in_reach && ready && !self.legup_headroom(base) {
                                // 0x494e7b [bin]
                                self.set_legup(h, None);
                                self.order_stop(&[h]);
                                self.legup_idle(h);
                                self.base_lower(base, None);
                            } else if in_reach && ready {
                                self.order_stop(&[h]);
                                if self.sprites[h].motion.as_deref().is_some_and(|m| m.is_moving()) {
                                    continue; // finishing a crossing
                                }
                                if self.shield_raised(h) {
                                    self.drop_shield(h);
                                    self.play(h, super::shield::SHIELD_LOWER, sprite_dir(&self.sprites[h]), true);
                                    self.set_legup(h, Some(Rider { phase, base, since: tick, after }));
                                    continue;
                                }
                                if self.sprites[h].anim == super::shield::SHIELD_LOWER && !done {
                                    continue;
                                }
                                // Element 0x1b (0x49105e): he turns to Little John, then stands up.
                                let rdir = sprite_dir(&self.sprites[h]);
                                let toward = if d >= 1.0 { dir_from_vector(bp.0 - rp.0, bp.1 - rp.1) } else { rdir };
                                if rdir != toward {
                                    self.hero_idle(h);
                                    self.face_dir(h, crate::orders::step_turn(rdir, toward));
                                    continue;
                                }
                                if self.crouched(h) {
                                    if self.sprites[h].anim != ids::STAND_UP {
                                        self.play(h, ids::STAND_UP, rdir, true);
                                        self.set_legup(h, Some(Rider { phase, base, since: tick, after }));
                                        continue;
                                    }
                                    if !done {
                                        continue;
                                    }
                                    if let Some(m) = self.sprites[h].motion.as_deref_mut() {
                                        m.crouched = false;
                                    }
                                }
                                // 0x498181..0x4981cb: Little John is to face where the rider came from.
                                self.actions.legup_turns.insert(base, (toward + 8) & 15);
                                self.place_on(h, base);
                                let bdir = sprite_dir(&self.sprites[base]);
                                self.play(h, anims::RIDER_MOUNT, toward, true);
                                self.play(base, anims::BASE_MOUNT, bdir, true);
                                self.set_legup(h, Some(Rider { phase: RiderPhase::Mount, base, since: tick, after }));
                                if let Some(Base { quit, after, .. }) = self.legup_of(base) {
                                    self.set_legup(base, Some(Base {
                                        phase: BasePhase::Mount, rider: Some(h), since: tick, quit, after,
                                    }));
                                }
                            } else if !moving {
                                self.legup_break(h);
                            }
                        }
                        RiderPhase::Mount if !done => {
                            // 0x4982a0..0x4982bf
                            let wanted = (sprite_dir(&self.sprites[base]) + 8) & 15;
                            self.face_dir(h, crate::orders::step_turn(sprite_dir(&self.sprites[h]), wanted));
                        }
                        RiderPhase::Mount => {
                            let bdir = sprite_dir(&self.sprites[base]);
                            self.play(h, anims::RIDER_ON_HANDS, (bdir + 8) & 15, false);
                            self.play(base, anims::BASE_HOLD, bdir, false);
                            self.set_legup(h, Some(Rider { phase: RiderPhase::OnHands, base, since: tick, after: None }));
                            if let Some(Base { quit, after, .. }) = self.legup_of(base) {
                                self.set_legup(base, Some(Base {
                                    phase: BasePhase::Hold, rider: Some(h), since: tick, quit, after,
                                }));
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
                                self.set_legup(h, Some(Rider { phase: RiderPhase::OnHands, base, since, after: None }));
                                if !self.legup_launch_now(h, base, g) {
                                    let base_after = match self.legup_of(base) {
                                        Some(Base { after, .. }) => after,
                                        _ => None,
                                    };
                                    self.rider_get_off(h, base, Some(g), false, base_after);
                                }
                            }
                        }
                        RiderPhase::GetOff if done => {
                            self.rider_off(h, base);
                            let (quit, bafter) = match self.legup_of(base) {
                                Some(Base { quit, after, .. }) => (quit, after),
                                _ => (true, None),
                            };
                            if quit || bafter.is_some() {
                                self.base_lower(base, bafter);
                            } else {
                                let bdir = sprite_dir(&self.sprites[base]);
                                self.play(base, anims::STANCE_IDLE, bdir, false);
                                self.set_legup(base, Some(Base {
                                    phase: BasePhase::Ready, rider: None, since: tick, quit: false, after: None,
                                }));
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

/// FUN_0049d560 [bin]
pub const SKILL_CARRY: u32 = 25;
/// FUN_004574b0 [bin]
pub const SKILL_CARRY_HANG: u32 = 26;
/// [bin]
pub const CARRY_BODY_TURN: u8 = 12;

/// [bin]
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

/// One tick of a mover walking with a fixed gait `anim` instead of walk / run / sneak: the move order swapped
/// by `FUN_00468f40` (posture 0xb → 187, 0xf → 201) [bin].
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
    let wanted = m.avoid.heading.unwrap_or_else(|| dir_from_vector(target.0 - m.pos.0, target.1 - m.pos.1));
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
    /// [bin]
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

    pub(crate) fn take_body_anim(&self, h: usize) -> u16 {
        self.carry_anims(h).map_or(ids::TAKE_BODY, |c| c.take)
    }

    pub(crate) fn leave_body_anim(&self, h: usize) -> u16 {
        self.carry_anims(h).map_or(ids::LEAVE_BODY, |c| c.put_down)
    }

    pub(crate) fn carried_body(&self, h: usize, dir: u8) -> (u16, u16, u16, u8) {
        match self.carry_anims(h) {
            Some(c) => (c.body_lift, c.body_hold, c.body_drop, (dir + CARRY_BODY_TURN) & 15),
            None => (ids::BODY_LIFTED, ids::BODY_CARRIED, ids::BODY_DROPPED, dir & 15),
        }
    }

    /// [bin]
    pub(crate) fn carry_effect_at_start(&self, h: usize, anim: u16) -> bool {
        self.carry_anims(h).is_some_and(|c| anim == c.take || anim == c.put_down)
    }

    pub(crate) fn carrier_idle(&self, h: usize) -> Option<u16> {
        self.actions.heroes.get(&h)?.carrying?;
        self.carry_anims(h).map(|c| c.hold)
    }

    /// FUN_00468f40 [bin]
    pub fn gait_overrides(&self) -> BTreeMap<usize, u16> {
        let mut out = BTreeMap::new();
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

    /// Plain doors and stairs are allowed (`0x46b0c4`); building doors, ladders, climbing walls and jumps are
    /// refused (`false`) so the rider gets off first.
    /// FUN_00468f40 [bin]
    pub(crate) fn legup_walk(&mut self, base: usize, r: usize, area: usize, goal: (f32, f32), run: bool) -> bool {
        if !self.on_legup_hands(r) || !self.hero_has_anim(base, ids::LEGUP_WALK) {
            return false;
        }
        let Some((path, whole)) = self.legup_route(base, area, goal) else { return false };
        let after = (!whole).then_some(Goal { area, pos: goal, run });
        let s = &mut self.sprites[base];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let m = s.motion.as_deref_mut().unwrap();
        if !m.follow(path, run, obj, &table) {
            return false;
        }
        if let Some(LegUp::Base { phase, rider, since, quit, .. }) = self.legup_of(base) {
            self.set_legup(base, Some(LegUp::Base { phase, rider, since, quit, after }));
        }
        true
    }

    /// The part of his route Little John can walk with a rider, and whether it is all of it. The posture is checked
    /// when each part of a route starts (`0x46b045`, `0x4962fb`) [bin], so he carries the rider to the foot of the
    /// ladder, wall or jump that needs his hands. `None` when he stands there already.
    fn legup_route(&self, base: usize, area: usize, goal: (f32, f32)) -> Option<(Vec<PathPoint>, bool)> {
        let nav = self.nav.as_ref()?;
        let m = self.sprites[base].motion.as_deref().filter(|m| m.climb.transit.is_none())?;
        let caps = self.actions.heroes.get(&base).and_then(|h| h.stats.as_ref()).map_or(Caps::ALL, |st| Caps::from_skills(&st.skills));
        let mut path = nav.find_path_caps(m.area?, m.pos, area, goal, caps)?;
        let Some(k) = path.iter().position(|p| p.link.is_some_and(|li| !Self::link_ok_with_rider(nav.links[li].kind))) else {
            return Some((path, true));
        };
        if path[..k].iter().all(|p| p.link.is_none()) && dist(path[k].pos, m.pos) <= MOUNT_REACH {
            return None;
        }
        path.truncate(k + 1);
        path[k].link = None;
        Some((path, false))
    }

    /// Little John stopped with a goal beyond a ladder or jump: at its foot the rider gets off and he goes on alone;
    /// anywhere else he was halted.
    fn legup_reach_link(&mut self, base: usize, rider: Option<usize>, after: Option<Goal>) {
        let (Some(r), Some(g)) = (rider, after) else { return };
        if self.legup_route(base, g.area, g.pos).is_none() {
            self.rider_get_off(r, base, None, true, after);
        } else if let Some(LegUp::Base { phase, rider, since, quit, .. }) = self.legup_of(base) {
            self.set_legup(base, Some(LegUp::Base { phase, rider, since, quit, after: None }));
        }
    }

    fn stop_base_walk(&mut self, base: usize) {
        if self.sprites[base].motion.as_deref().is_some_and(|m| m.is_moving() && m.climb.transit.is_none()) {
            self.order_stop(&[base]);
        }
    }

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
            // FUN_005861c0 FUN_0049e8a0 FUN_0049e8f0 [bin]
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
