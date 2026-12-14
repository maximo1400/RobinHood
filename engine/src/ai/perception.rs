//! NPC perception: sight cone, line of sight through WOAW sight obstacles, visibility score,
//! hearing. See `notes/ai.md` for the Game.exe addresses and what is confirmed or inferred.
//!
//! 3D convention (`FUN_0055f290`): a point has ground coordinates (X, Y) and height Z; it is drawn
//! at screen (X, Y − Z). Distances are measured with Y stretched by 1/0.5736 (`1.7434468`, undoing
//! the isometric compression), so they are ground pixels.

use crate::formats::level::{Level, SightObstacle, WOAW_PROJECTION, WOAW_SIGHT};
use crate::formats::reader::Reader;

/// `1 / sin 35°`: ground distance of one screen pixel in y (constant in `FUN_00489eb0` etc.).
pub const Y_STRETCH: f32 = 1.743_446_8;
/// Distance (squared) under which the cone is replaced by the front half plane (`3600.0`).
pub const NEAR2: f32 = 3600.0;
/// Distance (squared) under which a visible target scores 1 without LOS (`400.0`, `FUN_00489680`).
pub const TOUCH2: f32 = 400.0;
/// Sight cone half angle in radians (`+0x674` = 0.5, ×0.7 while tracking a target).
pub const HALF_ANGLE: f32 = 0.5;
/// Eye height of a standing character (`FUN_00478c20`: z + 45; riders + 60, crouched + 25,
/// on Little John's hands + 85).
pub const EYE_STANDING: f32 = 45.0;
pub const EYE_RIDER: f32 = 60.0;
pub const EYE_HANDS: f32 = 85.0;
/// Height of the point looked at on a target: human vfunc `+0x30` = `0x478960` (all human vtables
/// `0x6779d0` / PC `0x677dfc` / soldier `0x677ff4` / civilian `0x677824`), postures
/// `1,4,5,6,9,0xb,0xe,0xf,0x15,0x17,0x18` → z + 45 (riders + 60) [bin].
pub const TARGET_HEIGHT: f32 = 45.0;
/// Crouched target point (`0x478960`: postures `7,8,10,0x14,0x16` → z + 25) [bin]. Lying postures
/// (`3,0xc,0xd,0x11,0x12`) use z + 2 and posture 0x10 (on Little John's hands) z + 85 [bin].
pub const TARGET_CROUCHED: f32 = 25.0;
/// Looked-at point of somebody lying on the ground (dead, knocked out, tied, under a net) [bin].
pub const TARGET_LYING: f32 = 2.0;
/// Eye height of somebody lying on the ground (`FUN_00478c20`) [bin].
pub const EYE_LYING: f32 = 5.0;
/// Visibility multiplier when crouched (`FUN_00489680`: target posture 10 -> x0.5) **[C]**.
pub const CROUCH_VIS_MULT: f32 = 0.5;
/// Visibility multiplier when standing in sword stance (`FUN_00489680`: sub-posture `+0x144` in
/// `{7, 10, 11}` -> ×1.5; `notes/actions.md:210` decodes `7..11` as sword stance) **[C]**.
pub const SWORD_VIS_MULT: f32 = 1.5;
/// Visibility multiplier when standing in bow stance (`FUN_00489680`: `+0x144` in `{4, 5, 6}` -> ×2) **[C]**.
pub const BOW_VIS_MULT: f32 = 2.0;
/// Visibility multiplier when walking (`FUN_00489680`: `+0x144` in `{2, 8, 0xe}` -> ×3) **[C]**.
pub const WALK_VIS_MULT: f32 = 3.0;
/// Visibility multiplier when running (`FUN_00489680`: `+0x144` in `{3, 9}` -> ×20) **[C]**.
pub const RUN_VIS_MULT: f32 = 20.0;

/// Target posture / movement visibility multiplier from `FUN_00489680` **[C]**:
/// - `sprite+0x8c == 10` (crouched): `×0.5` and return (no movement factor);
/// - else `human+0x144` sub-posture:
///   - `{3, 9}` (running, unarmed or sword stance): `×20.0`;
///   - `{2, 8, 0xe}` (walking, unarmed / sword / shield): `×3.0`;
///   - `{4, 5, 6}` (bow stance): `×2.0`;
///   - `{7, 10, 11}` (sword stance stationary / fighting): `×1.5`;
///   - else (idle): `×1.0`.
///
/// Mapping engine animations + `in_melee` to `{7, 10, 11}` (since the engine does not keep a raw
/// `human+0x144` byte) is **[inf]**.
pub fn movement_vis_mult(
    crouched: bool,
    moving: bool,
    running: bool,
    anim: u16,
    in_melee: bool,
) -> f32 {
    if crouched {
        return CROUCH_VIS_MULT;
    }
    if moving {
        return if running { RUN_VIS_MULT } else { WALK_VIS_MULT };
    }
    use crate::actions::sword::HitPosture;
    match HitPosture::from_anim(anim, false) {
        HitPosture::Bow => BOW_VIS_MULT,
        HitPosture::Sword => SWORD_VIS_MULT,
        // Orders 52 (draw sword), 53 (sheathe sword), 54 (sword stance idle) or active melee lock.
        _ if in_melee || matches!(anim, 52..=54) => SWORD_VIS_MULT,
        _ => 1.0,
    }
}

/// Plane z = p·x + q·y + r.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Plane {
    pub p: f32,
    pub q: f32,
    pub r: f32,
}

impl Plane {
    pub fn at(&self, x: f32, y: f32) -> f32 {
        self.p * x + self.q * y + self.r
    }

    /// Plane through the first three points (`FUN_005a3810` → `FUN_005df860`: a WOAW obstacle's
    /// top and bottom planes are built from its points 0, 1, 2) [bin]; `None` when they are
    /// collinear on the ground.
    pub fn three(pts: &[(f32, f32, f32)]) -> Option<Plane> {
        let [p0, p1, p2] = [pts.first()?, pts.get(1)?, pts.get(2)?].map(|p| (p.0 as f64, p.1 as f64, p.2 as f64));
        let (u, v) = ((p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2), (p2.0 - p0.0, p2.1 - p0.1, p2.2 - p0.2));
        let n = (u.1 * v.2 - u.2 * v.1, u.2 * v.0 - u.0 * v.2, u.0 * v.1 - u.1 * v.0);
        if n.2.abs() < 1e-9 {
            return None;
        }
        let (p, q) = (-n.0 / n.2, -n.1 / n.2);
        Some(Plane { p: p as f32, q: q as f32, r: (p0.2 - p * p0.0 - q * p0.1) as f32 })
    }

    /// Least-squares plane through `pts` (x, y, z); flat at the mean height if degenerate.
    pub fn fit(pts: &[(f32, f32, f32)]) -> Plane {
        let n = pts.len() as f64;
        if n == 0.0 {
            return Plane::default();
        }
        let (mx, my, mz) = pts.iter().fold((0.0, 0.0, 0.0), |a, p| (a.0 + p.0 as f64 / n, a.1 + p.1 as f64 / n, a.2 + p.2 as f64 / n));
        let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for p in pts {
            let (x, y, z) = (p.0 as f64 - mx, p.1 as f64 - my, p.2 as f64 - mz);
            sxx += x * x;
            sxy += x * y;
            syy += y * y;
            sxz += x * z;
            syz += y * z;
        }
        let det = sxx * syy - sxy * sxy;
        if det.abs() < 1e-6 {
            return Plane { p: 0.0, q: 0.0, r: mz as f32 };
        }
        let p = (sxz * syy - syz * sxy) / det;
        let q = (syz * sxx - sxz * sxy) / det;
        Plane { p: p as f32, q: q as f32, r: (mz - p * mx - q * my) as f32 }
    }
}

/// A WOAW sight obstacle as a prism: ground polygon, bottom and top planes.
#[derive(Debug, Clone)]
pub struct Prism {
    pub ground: Vec<(f32, f32)>,
    pub bottom: Plane,
    pub top: Plane,
    pub bbox: (f32, f32, f32, f32),
    pub zmax: f32,
    /// `+0x158`: every bottom height is 0 (`< 0.1` on load), so `FUN_004f0230` tests the top
    /// plane only [bin].
    pub flat: bool,
    /// WOAW flag word (`SightObstacle::flags`, `FUN_005a3810`): `FUN_004eff80(…, 2)` (sight)
    /// gathers only [`WOAW_SIGHT`] obstacles, `FUN_004eff80(…, 1)` (leg-up headroom) only
    /// [`WOAW_PROJECTION`] ones (`FUN_004ee770`: `flags & mode == mode`) [bin].
    pub flags: u32,
    /// Screen outline of the top face (ground y − top height).
    pub screen: Vec<(f32, f32)>,
}

impl Prism {
    pub fn new(o: &SightObstacle) -> Prism {
        let ground: Vec<(f32, f32)> = o.points.iter().map(|p| (p[0], p[1])).collect();
        let bottoms: Vec<(f32, f32, f32)> = o.points.iter().map(|p| (p[0], p[1], if p[2] < 0.1 { 0.0 } else { p[2] })).collect();
        let tops: Vec<(f32, f32, f32)> = o.points.iter().map(|p| (p[0], p[1], p[3])).collect();
        let bottom = Plane::three(&bottoms).unwrap_or_else(|| Plane::fit(&bottoms));
        let top = Plane::three(&tops).unwrap_or_else(|| Plane::fit(&tops));
        let bbox = ground.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
        let zmax = o.points.iter().map(|p| p[3]).fold(0.0, f32::max);
        let flat = bottoms.iter().all(|p| p.2 == 0.0);
        let screen = ground.iter().map(|&(x, y)| (x, y - top.at(x, y))).collect();
        Prism { ground, bottom, top, bbox, zmax, flat, flags: o.flags, screen }
    }

    /// Blocks sight lines (`FUN_004eff80(…, 2)` gathers it) [bin].
    pub fn blocks_sight(&self) -> bool {
        self.flags & WOAW_SIGHT != 0
    }

    /// Ground 3D point of a character standing on this prism at screen `s` (`FUN_0055f290`).
    pub fn lift(&self, s: (f32, f32)) -> [f32; 3] {
        let t = self.top;
        let z = if (1.0 - t.q).abs() < 1e-3 { t.at(s.0, s.1) } else { (t.p * s.0 + t.q * s.1 + t.r) / (1.0 - t.q) };
        [s.0, s.1 + z, z]
    }

    /// Distance of a 3D point to the top plane, in ground units (`FUN_005df5f0`).
    pub fn height_above_top(&self, p: [f32; 3]) -> f32 {
        let t = self.top;
        (p[2] - t.at(p[0], p[1])) / (1.0 + t.p * t.p + (t.q / Y_STRETCH).powi(2)).sqrt()
    }

    /// `FUN_00608400` + `FUN_0060c660`: the ground point lies in the bounding box and the footprint.
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.bbox.0 && x <= self.bbox.2 && y >= self.bbox.1 && y <= self.bbox.3 && point_in_poly((x, y), &self.ground)
    }

    /// `FUN_004f0230` on a vertical segment (ground point `(x, y)`, heights `z0` and `z1`): no
    /// footprint edge can be crossed, so the prism blocks only when `(x, y)` lies in its footprint
    /// and the segment crosses its bottom or its top plane (one end strictly beyond it, the other
    /// not). A segment wholly between the planes is not blocked. Only projection obstacles are
    /// gathered by the leg-up query `FUN_004eff80(…, 1)`, and a flat-bottomed prism (`+0x158`) has
    /// no bottom plane to cross [bin].
    pub fn blocks_vertical(&self, x: f32, y: f32, z0: f32, z1: f32) -> bool {
        if self.flags & WOAW_PROJECTION == 0 || !self.contains(x, y) {
            return false;
        }
        let (b, t) = (self.bottom.at(x, y), self.top.at(x, y));
        (!self.flat && ((z0 < b) != (z1 < b))) || ((z0 > t) != (z1 > t))
    }

    /// Does the 3D segment a→b pass through the prism? `FUN_004f0230` for one obstacle [bin]:
    ///
    /// 1. Ends both above the top plane, or both below the bottom plane: not blocked.
    /// 2. Every footprint edge the ground segment crosses (`FUN_0060a990`, inclusive sign tests):
    ///    with both ends between the planes it blocks at once; otherwise at the single crossing
    ///    point (`FUN_0060ada0`) the segment height must lie between the planes (inclusive).
    /// 3. A segment crossing the top (or bottom) plane blocks when that crossing point lies in the
    ///    footprint (`FUN_00608400` box + `FUN_0060c660` point-in-polygon).
    ///
    /// There is no chord tolerance, and the footprint need not be convex. A segment wholly inside
    /// the footprint and between the planes crosses nothing and is not blocked.
    pub fn blocks(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let (lo_x, hi_x) = (a[0].min(b[0]), a[0].max(b[0]));
        let (lo_y, hi_y) = (a[1].min(b[1]), a[1].max(b[1]));
        if hi_x < self.bbox.0 || lo_x > self.bbox.2 || hi_y < self.bbox.1 || lo_y > self.bbox.3 || a[2].min(b[2]) > self.zmax {
            return false;
        }
        let n = self.ground.len();
        if n < 3 {
            return false;
        }
        let ta = a[2] - self.top.at(a[0], a[1]);
        let tb = b[2] - self.top.at(b[0], b[1]);
        let (ua, ub) = if self.flat { (1.0, 1.0) } else { (a[2] - self.bottom.at(a[0], a[1]), b[2] - self.bottom.at(b[0], b[1])) };
        let (above_a, above_b, below_a, below_b) = (ta > 0.0, tb > 0.0, ua < 0.0, ub < 0.0);
        if (above_a && above_b) || (below_a && below_b) {
            return false;
        }
        let in_slab = !(above_a || above_b || below_a || below_b);
        let (a2, b2) = ((a[0], a[1]), (b[0], b[1]));
        let d = (b[0] - a[0], b[1] - a[1]);
        // Edges from the last vertex round to the first (`FUN_005c8e40(count − 1)` then 0..count).
        let mut prev = self.ground[n - 1];
        for &cur in &self.ground {
            if let Some(t) = segments_cross(a2, b2, prev, cur) {
                if in_slab {
                    return true;
                }
                if let Some(t) = t {
                    let (x, y, z) = (a[0] + d.0 * t, a[1] + d.1 * t, a[2] + (b[2] - a[2]) * t);
                    if z <= self.top.at(x, y) && (self.flat || self.bottom.at(x, y) <= z) {
                        return true;
                    }
                }
            }
            prev = cur;
        }
        let through = |fa: f32, fb: f32| {
            let t = fa / (fa - fb);
            self.contains(a[0] + d.0 * t, a[1] + d.1 * t)
        };
        (above_a != above_b && through(ta, tb)) || (!self.flat && below_a != below_b && through(ua, ub))
    }

    /// Earliest fraction `t ∈ [0, 1]` along 3D segment `a -> b` where it hits this prism (for
    /// sight-cone clipping, matching [`Self::blocks`]).
    pub fn first_hit(&self, a: [f32; 3], b: [f32; 3]) -> Option<f32> {
        let (lo_x, hi_x) = (a[0].min(b[0]), a[0].max(b[0]));
        let (lo_y, hi_y) = (a[1].min(b[1]), a[1].max(b[1]));
        if hi_x < self.bbox.0 || lo_x > self.bbox.2 || hi_y < self.bbox.1 || lo_y > self.bbox.3 || a[2].min(b[2]) > self.zmax {
            return None;
        }
        let n = self.ground.len();
        if n < 3 {
            return None;
        }
        let ta = a[2] - self.top.at(a[0], a[1]);
        let tb = b[2] - self.top.at(b[0], b[1]);
        let (ua, ub) = if self.flat { (1.0, 1.0) } else { (a[2] - self.bottom.at(a[0], a[1]), b[2] - self.bottom.at(b[0], b[1])) };
        let (above_a, above_b, below_a, below_b) = (ta > 0.0, tb > 0.0, ua < 0.0, ub < 0.0);
        if (above_a && above_b) || (below_a && below_b) {
            return None;
        }
        let in_slab = !(above_a || above_b || below_a || below_b);
        let (a2, b2) = ((a[0], a[1]), (b[0], b[1]));
        let d = (b[0] - a[0], b[1] - a[1]);
        let mut best: Option<f32> = None;
        let mut record = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            best = Some(best.map_or(t, |cur| cur.min(t)));
        };
        let mut prev = self.ground[n - 1];
        for &cur in &self.ground {
            if let Some(Some(t)) = segments_cross(a2, b2, prev, cur) {
                if in_slab {
                    record(t);
                } else {
                    let (x, y, z) = (a[0] + d.0 * t, a[1] + d.1 * t, a[2] + (b[2] - a[2]) * t);
                    if z <= self.top.at(x, y) && (self.flat || self.bottom.at(x, y) <= z) {
                        record(t);
                    }
                }
            }
            prev = cur;
        }
        if above_a != above_b {
            let t = ta / (ta - tb);
            if self.contains(a[0] + d.0 * t, a[1] + d.1 * t) {
                record(t);
            }
        }
        if !self.flat && below_a != below_b {
            let t = ua / (ua - ub);
            if self.contains(a[0] + d.0 * t, a[1] + d.1 * t) {
                record(t);
            }
        }
        best
    }
}

/// `FUN_0060a990` + `FUN_0060ada0`: do ground segments a→b and p→q touch (bounding boxes overlap
/// and each segment's ends lie on opposite sides of, or on, the other's line)? `Some(Some(t))`
/// gives the single crossing point at a + t·(b − a); `Some(None)` is a parallel (collinear)
/// touch, which has no single crossing point (`FUN_0063b9a0` ≠ 1) [bin].
fn segments_cross(a: (f32, f32), b: (f32, f32), p: (f32, f32), q: (f32, f32)) -> Option<Option<f32>> {
    if a.0.max(b.0) < p.0.min(q.0) || p.0.max(q.0) < a.0.min(b.0) || a.1.max(b.1) < p.1.min(q.1) || p.1.max(q.1) < a.1.min(b.1) {
        return None;
    }
    let cross = |o: (f32, f32), u: (f32, f32), v: (f32, f32)| (u.0 - o.0) * (v.1 - o.1) - (u.1 - o.1) * (v.0 - o.0);
    let straddles = |c0: f32, c1: f32| (c0 >= 0.0 && c1 <= 0.0) || (c0 <= 0.0 && c1 >= 0.0);
    if !straddles(cross(p, q, a), cross(p, q, b)) || !straddles(cross(a, b, p), cross(a, b, q)) {
        return None;
    }
    let (d, e) = ((b.0 - a.0, b.1 - a.1), (q.0 - p.0, q.1 - p.1));
    let den = d.0 * e.1 - d.1 * e.0;
    if den == 0.0 {
        return Some(None);
    }
    Some(Some((((p.0 - a.0) * e.1 - (p.1 - a.1) * e.0) / den).clamp(0.0, 1.0)))
}

/// Ground material zones (`.rhp` TEXT, `u16 n × {u8 material, poly}`).
#[derive(Debug, Clone, Default)]
pub struct Materials {
    zones: Vec<(u8, Vec<(f32, f32)>)>,
}

impl Materials {
    pub fn new(level: &Level) -> Materials {
        let Some(c) = level.raw_chunk("TEXT") else { return Materials::default() };
        let mut r = Reader::new(&c.data);
        let zones = r
            .list(|r| {
                let m = r.u8()?;
                let poly = crate::formats::level::read_poly(r)?;
                Ok((m, poly.iter().map(|&(x, y)| (x as f32, y as f32)).collect()))
            })
            .unwrap_or_default();
        Materials { zones }
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, material: u8, zone: Vec<(f32, f32)>) {
        self.zones.push((material, zone));
    }

    /// Material of the first zone under `p` that `keep(index, material)` accepts (0 if none).
    pub fn find(&self, p: (f32, f32), keep: impl Fn(usize, u8) -> bool) -> u8 {
        let hit = self.zones.iter().enumerate().find(|(k, (m, poly))| keep(*k, *m) && point_in_poly(p, poly));
        hit.map_or(0, |(_, z)| z.0)
    }

    /// Material under a map point (0 if none).
    pub fn at(&self, p: (f32, f32)) -> u8 {
        self.zones.iter().find(|(_, poly)| point_in_poly(p, poly)).map_or(0, |z| z.0)
    }
}

pub fn point_in_poly(p: (f32, f32), poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    inside
}

/// Squared Euclidean distance from `p` to the boundary edges of `poly` (`f32::MAX` if empty).
pub fn dist_sq_to_poly(p: (f32, f32), poly: &[(f32, f32)]) -> f32 {
    let n = poly.len();
    if n == 0 {
        return f32::MAX;
    }
    let mut best = f32::MAX;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 1e-9 {
            0.0
        } else {
            (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0)
        };
        let (qx, qy) = (a.0 + t * dx, a.1 + t * dy);
        let d2 = (p.0 - qx) * (p.0 - qx) + (p.1 - qy) * (p.1 - qy);
        if d2 < best {
            best = d2;
        }
    }
    best
}

/// Walk noise radius of a player character (`FUN_0047ef70`, PC `+0x1e4`) by movement and ground
/// material (`sprite+0xfc`, the SCOT/actor "light" field).
pub fn walk_noise(moving: bool, running: bool, material: u8) -> f32 {
    if !moving {
        return 15.0; // idle actions 0, 1, 3, 0xe
    }
    if running {
        match material {
            0 => 70.0,
            1 | 3 | 6 => 150.0,
            2 | 7 => 75.0,
            4 => 50.0,
            5 => 400.0,
            _ => 0.0,
        }
    } else {
        match material {
            0 | 2 | 7 => 20.0,
            1 | 3 | 6 => 40.0,
            4 => 10.0,
            5 => 200.0,
            _ => 0.0,
        }
    }
}

/// 3D world point of a noise stored as map `(x, y)` and height `z` (`FUN_0048cec0`
/// `0x48ceec..0x48cf2b`: `(x, y + z, z)`) [bin].
pub fn noise_point3(pos: (f32, f32), z: f32) -> [f32; 3] {
    [pos.0, pos.1 + z, z]
}

/// Hearing strength (`FUN_0048cec0`): radius − 3D distance − deafness; heard if > 0.
pub fn hear(listener: [f32; 3], source: [f32; 3], radius: f32, deafness: f32) -> f32 {
    radius - dist3(listener, source) - deafness
}

/// Ground distance with y stretched (`FUN_005df550` + `* 1.7434468`).
/// Marian's listen reach test (`FUN_004a05f0`): `dx² + (1.7434·dy)² + dz² < range²` [bin].
pub fn within_listen(a: [f32; 3], b: [f32; 3], range: f32) -> bool {
    let d = [b[0] - a[0], (b[1] - a[1]) * Y_STRETCH, b[2] - a[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < range * range
}

/// Stuteley disguised as a beggar (posture 0x14, `crate::actions::disguise`) does not feed the
/// sight meter of `observer` unless that observer saw him change (byte `+0x7e4` set by
/// `FUN_00488f60` while order 0xf6 / 0xf7 plays in view) **[inf: the exemption itself]**.
pub fn disguise_hides(scene: &crate::scene::Scene, observer: usize, hero: usize) -> bool {
    scene.is_disguised(hero) && !scene.disguise_witnessed(observer, hero)
}

/// `FUN_00488f60`: an observer that sees `hero` (value > 0) while the disguise anim 246 / 247 plays
/// remembers it saw him change [bin].
pub fn note_disguise_change(scene: &mut crate::scene::Scene, observer: usize, hero: usize) {
    if scene.disguise_changing(hero) {
        scene.note_disguise_witness(observer, hero);
    }
}

pub fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [b[0] - a[0], (b[1] - a[1]) * Y_STRETCH, b[2] - a[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// Visibility by distance fraction of the view range (`FUN_00489d00`): 1 within 60 px, then
/// 1 − f/6 (f < 0.3), 0.95 − 1.75 (f − 0.3) (f < 0.7), 0.25 − (f − 0.7)/3, never below 0.
pub fn distance_score(dist: f32, range: f32) -> f32 {
    if dist * dist <= NEAR2 {
        return 1.0;
    }
    let f = dist / range.max(1.0);
    let v = if f < 0.3 {
        1.0 - f * 0.166_666_7
    } else if f < 0.7 {
        0.95 - (f - 0.3) * 1.75
    } else {
        0.25 - (f - 0.7) * 0.333_333_3
    };
    v.max(0.0)
}

/// Reach of a view of range `range` on the target's plane (`FUN_0048db80`, `0x48dbf6..0x48dd21`):
/// `sqrt(range² − h²)` with `h` the eye's height above that plane, 0 when the plane is out of
/// reach [bin].
pub fn plane_reach(range: f32, eye_height: f32) -> f32 {
    (range * range - eye_height * eye_height).max(0.0).sqrt()
}

/// How much a lamp at distance `d` (map pixels) lights a probe point (`0x48e050..0x48e2ca`): 1
/// under 10 px, `1.05 − 0.005·d` up to 110 px, 0.5 (no light) beyond [bin].
pub fn lamp_light(d: f32) -> f32 {
    if d < 10.0 {
        1.0
    } else if d <= 110.0 {
        1.05 - 0.005 * d
    } else {
        0.5
    }
}

/// The three map points `FUN_0048db80` samples for light, halfway along the view: straight ahead
/// (`+0x69c`, whose y is not compressed) and along both cone edges (`+0x6a4`, `+0x6ac`). `plane_z`
/// gives the height of the target's plane under a ground point [bin].
pub fn light_probes(view: &View, reach: f32, plane_z: impl Fn(f32, f32) -> f32) -> [(f32, f32); 3] {
    let half = reach * 0.5;
    let f = view.forward();
    let edge = |a: f32| (a.sin(), -a.cos() / Y_STRETCH);
    [f, edge(view.angle - view.half_angle), edge(view.angle + view.half_angle)].map(|(dx, dy)| {
        let (x, y) = (view.eye[0] + dx * half, view.eye[1] + dy * half);
        (x, y - plane_z(x, y))
    })
}

/// Sight reach at night or in fog (`FUN_0048db80`, modes 4 and 2) [bin]: the reach grows from
/// `reach` towards `day_range` with the best light the lamps (`DARK` polygon centres, already
/// filtered by line of sight in `visible`) throw on one of the three `probes`.
///
/// So a guard sees further when *his cone covers a lamp*, wherever the hero stands in that cone.
pub fn lit_effective_range(
    probes: &[(f32, f32); 3],
    lamps: impl IntoIterator<Item = (f32, f32)>,
    mut visible: impl FnMut((f32, f32)) -> bool,
    reach: f32,
    day_range: f32,
) -> f32 {
    let mut light = 0.5f32;
    for c in lamps {
        if (c.0 - probes[0].0).abs() > 400.0 || (c.1 - probes[0].1).abs() > 400.0 {
            continue;
        }
        let f = probes.iter().map(|p| lamp_light((p.0 - c.0).hypot(p.1 - c.1))).fold(0.5, f32::max);
        if f > light && visible(c) {
            light = f;
        }
    }
    let t = 2.0 * light.clamp(0.5, 1.0) - 1.0;
    (1.0 - t) * reach + t * day_range
}

/// Lamps of a `layer` lit in `mode`: the mean of each `DARK` polygon's vertices (`+0x5c`,
/// `FUN_0057ef70`) [bin].
pub fn lamps(level: &Level, mode: u32, layer: u16) -> impl Iterator<Item = (f32, f32)> + '_ {
    level.dark_zones.iter().filter(move |z| z.layer == layer && z.modes & mode != 0 && !z.poly.is_empty()).map(|z| {
        let n = z.poly.len() as f32;
        let s = z.poly.iter().fold((0.0f32, 0.0f32), |a, &(x, y)| (a.0 + x as f32, a.1 + y as f32));
        (s.0 / n, s.1 / n)
    })
}

/// Line of sight between two 3D points through enabled prisms (`FUN_004eff80(…, 2)` /
/// `FUN_004f0230`). `FUN_004eff80` also caches results in a 2000-slot table keyed by a hash of the
/// coordinates (`0x4effed`), which can return a stale answer on a collision; not modelled [eng].
pub fn line_of_sight_if<F>(prisms: &[Prism], enabled: F, extra: &[Prism], a: [f32; 3], b: [f32; 3]) -> bool
where
    F: Fn(usize) -> bool,
{
    // Points on opposite sides of z = 0 never see each other.
    if (a[2] > 0.0 && b[2] < 0.0) || (a[2] < 0.0 && b[2] > 0.0) {
        return false;
    }
    // Static obstacles: sight flag and the `+8` enabled byte (`FUN_004ee770`); moving carts are
    // added by `FUN_004eea50` whatever their flags [bin].
    !prisms.iter().enumerate().any(|(k, p)| p.blocks_sight() && enabled(k) && p.blocks(a, b)) && !extra.iter().any(|p| p.blocks(a, b))
}

/// Line of sight between two 3D points through all prisms (`FUN_004eff80` / `FUN_004f0230`).
pub fn line_of_sight(prisms: &[Prism], a: [f32; 3], b: [f32; 3]) -> bool {
    line_of_sight_if(prisms, |_| true, &[], a, b)
}

/// The view of one NPC at one moment.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub eye: [f32; 3],
    /// Ground-space direction of the head (angle, radians clockwise from "up").
    pub angle: f32,
    pub half_angle: f32,
    /// Effective range `+0x6cc`.
    pub range: f32,
}

impl View {
    /// Ground unit vector of the head direction (y in stretched ground units).
    pub fn forward(&self) -> (f32, f32) {
        (self.angle.sin(), -self.angle.cos())
    }

    /// Geometric part of `FUN_00489680` / `FUN_00489eb0` for a target point: `Some(dist)` if the
    /// target is inside the view (cone, or front half plane within 60 px) and in range.
    pub fn sees_point(&self, prisms: &[Prism], target: [f32; 3]) -> Option<f32> {
        self.sees_point_if(prisms, |_| true, &[], target)
    }

    /// Same as [`Self::sees_point`], filtering prisms by `enabled` and also checking `extra` prisms.
    pub fn sees_point_if<F>(&self, prisms: &[Prism], enabled: F, extra: &[Prism], target: [f32; 3]) -> Option<f32>
    where
        F: Fn(usize) -> bool,
    {
        let d = [target[0] - self.eye[0], (target[1] - self.eye[1]) * Y_STRETCH, target[2] - self.eye[2]];
        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        if d2 > self.range * self.range {
            return None;
        }
        let f = self.forward();
        let front = f.0 * d[0] + f.1 * d[1];
        if d2 < TOUCH2 {
            return (front >= 0.0 || d2 <= NEAR2).then_some(d2.sqrt());
        }
        if d2 <= NEAR2 {
            if front < 0.0 {
                return None;
            }
        } else {
            let g = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            if front / g < self.half_angle.cos() {
                return None;
            }
        }
        line_of_sight_if(prisms, enabled, extra, self.eye, target).then_some(d2.sqrt())
    }

    /// `FUN_00489680` (`0x489872..0x489962`) + `FUN_00489eb0` [bin]: compares the **2D** ground
    /// squared distance `dx² + (dy·Y_STRETCH)²` against both `self.range²` and the plane-projected
    /// `reach²` from `FUN_0048db80` (avoiding double-subtracting vertical height), while using 3D
    /// distance for `TOUCH2` (20 px), `NEAR2` (60 px cone fallback) and the returned score distance.
    pub fn sees_point_reach_if<F>(
        &self,
        prisms: &[Prism],
        enabled: F,
        extra: &[Prism],
        target: [f32; 3],
        reach: f32,
    ) -> Option<f32>
    where
        F: Fn(usize) -> bool,
    {
        let d = [target[0] - self.eye[0], (target[1] - self.eye[1]) * Y_STRETCH, target[2] - self.eye[2]];
        let d2_2d = d[0] * d[0] + d[1] * d[1];
        let max_r = self.range.max(reach);
        if d2_2d > max_r * max_r {
            return None;
        }
        let f = self.forward();
        let front = f.0 * d[0] + f.1 * d[1];
        if front < 0.0 && d2_2d > NEAR2 {
            return None;
        }
        let d2_3d = d2_2d + d[2] * d[2];
        if d2_3d < TOUCH2 {
            return Some(d2_3d.sqrt());
        }
        if reach <= 0.0 || d2_2d > reach * reach {
            return None;
        }
        if d2_3d <= NEAR2 {
            if front < 0.0 {
                return None;
            }
        } else {
            let g = d2_2d.sqrt().max(1e-6);
            if front / g < self.half_angle.cos() {
                return None;
            }
        }
        line_of_sight_if(prisms, enabled, extra, self.eye, target).then_some(d2_3d.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Prism {
        let o = SightObstacle {
            area: None,
            points: vec![[100.0, 100.0, 0.0, 80.0], [200.0, 100.0, 0.0, 80.0], [200.0, 110.0, 0.0, 80.0], [100.0, 110.0, 0.0, 80.0]],
            min: [100.0, 100.0, 0.0],
            max: [200.0, 110.0, 80.0],
            areas: vec![],
            flags: crate::formats::level::WOAW_SIGHT,
        };
        Prism::new(&o)
    }

    #[test]
    fn wall_blocks_low_lines_only() {
        let w = wall();
        assert!(w.blocks([150.0, 50.0, 45.0], [150.0, 160.0, 30.0]));
        assert!(!w.blocks([150.0, 50.0, 145.0], [150.0, 160.0, 130.0]), "line above the wall");
        assert!(!w.blocks([250.0, 50.0, 45.0], [250.0, 160.0, 30.0]), "line beside the wall");
        // Standing on top of the wall at screen (150, 25) → 3D (150, 105, 80).
        assert_eq!(w.lift((150.0, 25.0)), [150.0, 105.0, 80.0]);
    }

    #[test]
    fn distance_score_matches_game_curve() {
        assert_eq!(distance_score(50.0, 400.0), 1.0);
        assert!((distance_score(400.0 * 0.5, 400.0) - (0.95 - 0.2 * 1.75)).abs() < 1e-5);
        assert!(distance_score(400.0, 400.0) > 0.14);
        assert_eq!(distance_score(1000.0, 400.0), 0.0);
    }

    #[test]
    fn cone() {
        let v = View { eye: [0.0, 0.0, 45.0], angle: 0.0, half_angle: HALF_ANGLE, range: 400.0 };
        // In front (up = −y), 200 ground px away: 200 / Y_STRETCH screen px.
        assert!(v.sees_point(&[], [0.0, -200.0 / Y_STRETCH, 30.0]).is_some());
        assert!(v.sees_point(&[], [0.0, 200.0 / Y_STRETCH, 30.0]).is_none(), "behind");
        assert!(v.sees_point(&[], [150.0, -10.0, 30.0]).is_none(), "outside the cone");
        assert!(v.sees_point(&[], [0.0, -500.0 / Y_STRETCH, 30.0]).is_none(), "out of range");
        assert!(v.sees_point(&[], [40.0, -5.0, 30.0]).is_some(), "near: front half plane");
    }

    #[test]
    fn movement_vis_mult_covers_all_groups() {
        use crate::actions::ids;
        assert_eq!(movement_vis_mult(true, false, false, ids::CROUCH_IDLE, false), CROUCH_VIS_MULT);
        assert_eq!(movement_vis_mult(true, true, true, ids::CROUCH_WALK, true), CROUCH_VIS_MULT);
        assert_eq!(movement_vis_mult(false, true, true, crate::anim::ids::RUN, false), RUN_VIS_MULT);
        assert_eq!(movement_vis_mult(false, true, false, crate::anim::ids::WALK, false), WALK_VIS_MULT);
        assert_eq!(movement_vis_mult(false, false, false, ids::BOW_SHOOT, false), BOW_VIS_MULT);
        assert_eq!(movement_vis_mult(false, false, false, ids::SWORD_STRIKE_FIRST, false), SWORD_VIS_MULT);
        assert_eq!(movement_vis_mult(false, false, false, 54, false), SWORD_VIS_MULT);
        assert_eq!(movement_vis_mult(false, false, false, crate::anim::ids::STAND, true), SWORD_VIS_MULT);
        assert_eq!(movement_vis_mult(false, false, false, crate::anim::ids::STAND, false), 1.0);
    }

    #[test]
    fn wall_guard_hears_same_level_noise_and_measures_vertical_drop() {
        // Guard on top of a wall (height 100) at screen (150, 25) -> 3D [150, 125, 100].
        let guard = [150.0, 125.0, 100.0];
        // Cry (radius 70) 30 px away on the same wall (screen (180, 25), z = 100) -> dist 30, heard.
        let same_wall = noise_point3((180.0, 25.0), 100.0);
        assert!((hear(guard, same_wall, 70.0, 0.0) - 40.0).abs() < 1e-4);
        // Cry on the ground directly below the wall (screen (150, 125), z = 0) -> dist 100, unheard.
        let ground_below = noise_point3((150.0, 125.0), 0.0);
        assert!(hear(guard, ground_below, 70.0, 0.0) < 0.0);
        // Whistle (radius 400) on the ground directly below -> dist 100, heard at strength 300.
        assert!((hear(guard, ground_below, 400.0, 0.0) - 300.0).abs() < 1e-4);
    }
}
