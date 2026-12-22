//! NPC perception: sight cone, line of sight through WOAW sight obstacles, visibility score, hearing
//! (`notes/ai.md`).
//!
//! 3D convention (`FUN_0055f290`): a point has ground coordinates (X, Y) and height Z, drawn at screen (X, Y − Z).
//! Distances are in ground pixels: Y is stretched by [`Y_STRETCH`] to undo the isometric compression.

use crate::actions::sword::HitPosture;
use crate::formats::level::{Level, SightObstacle, WOAW_PROJECTION, WOAW_SIGHT, read_poly};
use crate::formats::reader::Reader;
use crate::scene::Scene;

type P2 = (f32, f32);
type P3 = [f32; 3];

/// `1 / sin 35°` (constant in `FUN_00489eb0`).
pub const Y_STRETCH: f32 = 1.743_446_8;
/// Squared distance within which sight uses the nine forward facing sectors.
pub const NEAR2: f32 = 3600.0;
/// Squared distance under which a target is seen without line of sight (`FUN_00489680`).
pub const TOUCH2: f32 = 400.0;
/// Half angle of the cone in radians (`+0x674`, ×0.7 while tracking a target).
pub const HALF_ANGLE: f32 = 0.5;
/// Eye heights (`FUN_00478c20`; crouched 25) [bin].
pub const EYE_STANDING: f32 = 45.0;
pub const EYE_RIDER: f32 = 60.0;
/// On Little John's hands.
pub const EYE_HANDS: f32 = 85.0;
pub const EYE_LYING: f32 = 5.0;
/// Heights of the point looked at (human vfunc `+0x30` = `0x478960`; riders 60, on hands 85) [bin].
pub const TARGET_HEIGHT: f32 = 45.0;
pub const TARGET_CROUCHED: f32 = 25.0;
pub const TARGET_LYING: f32 = 2.0;

/// Visibility multiplier of a target's posture and movement (`FUN_00489680` `0x48997b..0x489acc`, table
/// `0x489afc`) [bin]: posture 10 (crouched) → ×0.5; else `+0x144` (set by `FUN_0046bcf0`/`FUN_0046e980`):
/// `{2, 8, 0xe}` walk (incl. carry `187`, leg-up `201`, shield `305`) → ×3; `{3, 9}` run → ×20;
/// `{4, 5, 6}` bow stance (`0x475c94..0x477c76`, `0x4a41ce`) → ×2; `{7, 10, 11}` sword stance (idle/draw/strikes,
/// parries `76..=79`, finishing blow `100`: `0x476163..0x4772ef`) → ×1.5; else ×1 (idle, carry idle `186`,
/// shield hold `171`).
pub fn movement_vis_mult(crouched: bool, moving: bool, running: bool, anim: u16, in_melee: bool) -> f32 {
    if crouched {
        return 0.5;
    }
    if moving {
        return if running { 20.0 } else { 3.0 };
    }
    match HitPosture::from_anim(anim, false) {
        HitPosture::Bow => 2.0,
        HitPosture::Sword => 1.5,
        _ if in_melee || matches!(anim, 52..=54 | 76..=79 | 100) => 1.5,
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

    /// Through the first three points (`FUN_005a3810` → `FUN_005df860`) [bin]; `None` when they are collinear on
    /// the ground.
    fn three(pts: &[(f32, f32, f32)]) -> Option<Plane> {
        let [p0, p1, p2] = [pts.first()?, pts.get(1)?, pts.get(2)?].map(|p| (p.0 as f64, p.1 as f64, p.2 as f64));
        let (u, v) = ((p1.0 - p0.0, p1.1 - p0.1, p1.2 - p0.2), (p2.0 - p0.0, p2.1 - p0.1, p2.2 - p0.2));
        let n = (u.1 * v.2 - u.2 * v.1, u.2 * v.0 - u.0 * v.2, u.0 * v.1 - u.1 * v.0);
        if n.2.abs() < 1e-9 {
            return None;
        }
        let (p, q) = (-n.0 / n.2, -n.1 / n.2);
        Some(Plane { p: p as f32, q: q as f32, r: (p0.2 - p * p0.0 - q * p0.1) as f32 })
    }

    /// Least-squares plane; flat at the mean height if degenerate.
    fn fit(pts: &[(f32, f32, f32)]) -> Plane {
        let n = pts.len() as f64;
        if n == 0.0 {
            return Plane::default();
        }
        let (mx, my, mz) = pts.iter().fold((0.0, 0.0, 0.0), |a, p| {
            (a.0 + p.0 as f64 / n, a.1 + p.1 as f64 / n, a.2 + p.2 as f64 / n)
        });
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

/// A WOAW sight obstacle as a prism.
#[derive(Debug, Clone)]
pub struct Prism {
    pub ground: Vec<P2>,
    pub bottom: Plane,
    pub top: Plane,
    pub bbox: (f32, f32, f32, f32),
    pub zmax: f32,
    /// `+0x158`: every bottom height is 0, so only the top plane is tested (`FUN_004f0230`) [bin].
    pub flat: bool,
    /// `SightObstacle::flags`: sight needs [`WOAW_SIGHT`], leg-up headroom [`WOAW_PROJECTION`] (`FUN_004ee770`)
    /// [bin].
    pub flags: u32,
    /// Screen outline of the top face.
    pub screen: Vec<P2>,
    pub(crate) screen_bbox: (f32, f32, f32, f32),
}

impl Prism {
    pub fn new(o: &SightObstacle) -> Prism {
        let heights = |z: fn(&[f32; 4]) -> f32| o.points.iter().map(|p| (p[0], p[1], z(p))).collect::<Vec<_>>();
        let plane = |pts: &[(f32, f32, f32)]| Plane::three(pts).unwrap_or_else(|| Plane::fit(pts));
        let bottoms = heights(|p| if p[2] < 0.1 { 0.0 } else { p[2] });
        let top = plane(&heights(|p| p[3]));
        let ground: Vec<P2> = o.points.iter().map(|p| (p[0], p[1])).collect();
        let bounds = |points: &[P2]| points.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| {
            (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
        });
        let bbox = bounds(&ground);
        let screen: Vec<_> = ground.iter().map(|&(x, y)| (x, y - top.at(x, y))).collect();
        Prism {
            bottom: plane(&bottoms),
            top,
            bbox,
            zmax: o.points.iter().map(|p| p[3]).fold(0.0, f32::max),
            flat: bottoms.iter().all(|p| p.2 == 0.0),
            flags: o.flags,
            screen_bbox: bounds(&screen),
            screen,
            ground,
        }
    }

    pub(super) fn covers_screen(&self, p: P2) -> bool {
        let (x0, y0, x1, y1) = self.screen_bbox;
        p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1 && point_in_poly(p, &self.screen)
    }

    pub fn blocks_sight(&self) -> bool {
        self.flags & WOAW_SIGHT != 0
    }

    /// 3D point of a character standing on this prism at screen `s` (`FUN_0055f290`).
    pub fn lift(&self, s: P2) -> P3 {
        let t = self.top;
        let z = if (1.0 - t.q).abs() < 1e-3 { t.at(s.0, s.1) } else { (t.p * s.0 + t.q * s.1 + t.r) / (1.0 - t.q) };
        [s.0, s.1 + z, z]
    }

    /// Distance of a 3D point to the top plane (`FUN_005df5f0`).
    pub fn height_above_top(&self, p: P3) -> f32 {
        let t = self.top;
        (p[2] - t.at(p[0], p[1])) / (1.0 + t.p * t.p + (t.q / Y_STRETCH).powi(2)).sqrt()
    }

    /// `FUN_00608400` + `FUN_0060c660`: the ground point lies in the footprint.
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        let b = self.bbox;
        x >= b.0 && x <= b.2 && y >= b.1 && y <= b.3 && point_in_poly((x, y), &self.ground)
    }

    /// `FUN_004f0230` on a vertical segment over `(x, y)`: it must cross the top or the bottom plane inside the
    /// footprint. Projection obstacles only (`FUN_004eff80(…, 1)`) [bin].
    pub fn blocks_vertical(&self, x: f32, y: f32, z0: f32, z1: f32) -> bool {
        if self.flags & WOAW_PROJECTION == 0 || !self.contains(x, y) {
            return false;
        }
        let (b, t) = (self.bottom.at(x, y), self.top.at(x, y));
        (!self.flat && ((z0 < b) != (z1 < b))) || ((z0 > t) != (z1 > t))
    }

    /// `FUN_004f0230`: does the 3D segment a→b pass through the prism? It blocks when it crosses a footprint edge
    /// between the planes, or a plane inside the footprint. A segment wholly inside crosses nothing [bin].
    #[inline]
    pub fn blocks(&self, a: P3, b: P3) -> bool {
        let bb = self.bbox;
        if a[0].max(b[0]) < bb.0
            || a[0].min(b[0]) > bb.2
            || a[1].max(b[1]) < bb.1
            || a[1].min(b[1]) > bb.3
            || a[2].min(b[2]) > self.zmax
            || self.ground.len() < 3
        {
            return false;
        }
        self.crosses(a, b)
    }

    fn crosses(&self, a: P3, b: P3) -> bool {
        let over = |p: P3, plane: &Plane| p[2] - plane.at(p[0], p[1]);
        let (ta, tb) = (over(a, &self.top), over(b, &self.top));
        let (ua, ub) = if self.flat { (1.0, 1.0) } else { (over(a, &self.bottom), over(b, &self.bottom)) };
        let (above_a, above_b, below_a, below_b) = (ta > 0.0, tb > 0.0, ua < 0.0, ub < 0.0);
        if (above_a && above_b) || (below_a && below_b) {
            return false;
        }
        let in_slab = !(above_a || above_b || below_a || below_b);
        let at = |t: f32| (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
        let mut prev = self.ground[self.ground.len() - 1];
        for &cur in &self.ground {
            if let Some(t) = segments_cross((a[0], a[1]), (b[0], b[1]), prev, cur) {
                if in_slab {
                    return true;
                }
                if let Some(t) = t {
                    let ((x, y), z) = (at(t), a[2] + (b[2] - a[2]) * t);
                    if z <= self.top.at(x, y) && (self.flat || self.bottom.at(x, y) <= z) {
                        return true;
                    }
                }
            }
            prev = cur;
        }
        let through = |fa: f32, fb: f32| {
            let (x, y) = at(fa / (fa - fb));
            self.contains(x, y)
        };
        (above_a != above_b && through(ta, tb)) || (!self.flat && below_a != below_b && through(ua, ub))
    }
}

/// `FUN_0060a990` + `FUN_0060ada0`: do ground segments a→b and p→q touch? `Some(Some(t))` = the crossing point
/// a + t·(b − a), `Some(None)` = a collinear touch, which has none (`FUN_0063b9a0` ≠ 1) [bin].
fn segments_cross(a: P2, b: P2, p: P2, q: P2) -> Option<Option<f32>> {
    if a.0.max(b.0) < p.0.min(q.0)
        || p.0.max(q.0) < a.0.min(b.0)
        || a.1.max(b.1) < p.1.min(q.1)
        || p.1.max(q.1) < a.1.min(b.1)
    {
        return None;
    }
    let cross = |o: P2, u: P2, v: P2| (u.0 - o.0) * (v.1 - o.1) - (u.1 - o.1) * (v.0 - o.0);
    let straddles = |c0: f32, c1: f32| (c0 >= 0.0 && c1 <= 0.0) || (c0 <= 0.0 && c1 >= 0.0);
    if !straddles(cross(p, q, a), cross(p, q, b)) || !straddles(cross(a, b, p), cross(a, b, q)) {
        return None;
    }
    let (d, e) = ((b.0 - a.0, b.1 - a.1), (q.0 - p.0, q.1 - p.1));
    let den = d.0 * e.1 - d.1 * e.0;
    Some((den != 0.0).then(|| (((p.0 - a.0) * e.1 - (p.1 - a.1) * e.0) / den).clamp(0.0, 1.0)))
}

/// Ground material zones (`.rhp` TEXT, `u16 n × {u8 material, poly}`).
#[derive(Debug, Clone, Default)]
pub struct Materials {
    zones: Vec<(u8, Vec<P2>)>,
}

impl Materials {
    pub fn new(level: &Level) -> Materials {
        let Some(c) = level.raw_chunk("TEXT") else { return Materials::default() };
        let zone = |r: &mut Reader| {
            let m = r.u8()?;
            Ok((m, read_poly(r)?.iter().map(|&(x, y)| (x as f32, y as f32)).collect()))
        };
        Materials { zones: Reader::new(&c.data).list(zone).unwrap_or_default() }
    }

    #[cfg(test)]
    pub(crate) fn push(&mut self, material: u8, zone: Vec<P2>) {
        self.zones.push((material, zone));
    }

    #[cfg(test)]
    pub(crate) fn push_front(&mut self, material: u8, zone: Vec<P2>) {
        self.zones.insert(0, (material, zone));
    }

    /// Material of the first zone under `p` that `keep(index, material)` accepts (0 if none).
    pub fn find(&self, p: P2, keep: impl Fn(usize, u8) -> bool) -> u8 {
        let hit = self.zones.iter().enumerate().find(|(k, (m, poly))| keep(*k, *m) && point_in_poly(p, poly));
        hit.map_or(0, |(_, z)| z.0)
    }

    pub fn at(&self, p: P2) -> u8 {
        self.find(p, |_, _| true)
    }
}

/// The edges of a polygon, the closing one last.
fn edges(poly: &[P2]) -> impl Iterator<Item = (P2, P2)> {
    poly.iter().copied().zip(poly.iter().copied().cycle().skip(1))
}

pub fn point_in_poly(p: P2, poly: &[P2]) -> bool {
    let crosses = |(a, b): &(P2, P2)| {
        (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1)
    };
    edges(poly).filter(crosses).count() % 2 == 1
}

/// Squared distance from `p` to the outline of `poly` (`f32::MAX` if empty).
pub fn dist_sq_to_poly(p: P2, poly: &[P2]) -> f32 {
    let to_edge = |(a, b): (P2, P2)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 < 1e-9 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
        let (x, y) = (p.0 - (a.0 + t * dx), p.1 - (a.1 + t * dy));
        x * x + y * y
    };
    edges(poly).map(to_edge).fold(f32::MAX, f32::min)
}

/// Walk noise radius of a player character by ground material (`FUN_0047ef70`).
fn walk_noise(running: bool, material: u8) -> f32 {
    match (running, material) {
        (true, 0) => 70.0,
        (true, 1 | 3 | 6) => 150.0,
        (true, 2 | 7) => 75.0,
        (true, 4) => 50.0,
        (true, 5) => 400.0,
        (false, 0 | 2 | 7) => 20.0,
        (false, 1 | 3 | 6) => 40.0,
        (false, 4) => 10.0,
        (false, 5) => 200.0,
        _ => 0.0,
    }
}

/// Continuous PC noise by current order (0x47ef70, tables 0x47f26c/32c/364) [bin].
/// Sword actions use this channel even when no strike lands or separate cry is posted.
pub fn action_noise(order: u16, material: impl FnOnce() -> u8) -> f32 {
    match order {
        2 | 4..=8 | 13 | 15..=24 | 34..=39 | 49..=50 | 81..=82 | 255..=256 | 295 | 303 => walk_noise(false, material()),
        9..=12 | 51 | 83..=84 | 294 | 296..=297 | 304 => walk_noise(true, material()),
        0 | 1 | 3 | 14 | 85..=94 | 158..=160 | 292 | 293 => 15.0,
        27 | 33 | 98 => 50.0,
        30 => 80.0,
        59..=79 | 96 | 100 => 200.0,
        127 | 188 => match material() {
            0 | 2 | 7 | 10 => 50.0,
            1 | 3 | 6 => 100.0,
            4 => 30.0,
            5 => 300.0,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// Place of a noise stored as a map point and a height (`0x48ceec..0x48cf2b`) [bin].
pub fn noise_point3(pos: P2, z: f32) -> P3 {
    [pos.0, pos.1 + z, z]
}

/// Hearing strength (`FUN_0048cec0`): heard if > 0.
pub fn hear(listener: P3, source: P3, radius: f32) -> f32 {
    (radius - dist3(listener, source)).trunc() // _ftol at 0x48cfe1
}

/// Marian's listen reach test (`FUN_004a05f0`) [bin].
pub fn within_listen(a: P3, b: P3, range: f32) -> bool {
    dist3_sq(a, b) < range * range
}

pub fn dist3(a: P3, b: P3) -> f32 {
    dist3_sq(a, b).sqrt()
}

/// `FUN_005df550`.
pub(super) fn dist3_sq(a: P3, b: P3) -> f32 {
    let d = [b[0] - a[0], (b[1] - a[1]) * Y_STRETCH, b[2] - a[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// Stuteley disguised as a beggar (order `0xf2`) does not feed the sight meter of an `observer` who has not seen
/// him change (`FUN_00488f60` `0x489126..0x489184`, observer `+0x7e4`) [bin].
pub fn disguise_hides(scene: &Scene, observer: usize, hero: usize) -> bool {
    scene.is_disguised(hero) && !scene.disguise_witnessed(observer, hero)
}

/// `FUN_00488f60`: an observer who sees `hero` change remembers it [bin].
pub fn note_disguise_change(scene: &mut Scene, observer: usize, hero: usize) {
    if scene.disguise_changing(hero) {
        scene.note_disguise_witness(observer, hero);
    }
}

/// Visibility by distance (`FUN_00489d00`).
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

/// Reach of a view on a plane `eye_height` below the eye (`0x48dbf6..0x48dd21`) [bin].
pub fn plane_reach(range: f32, eye_height: f32) -> f32 {
    (range * range - eye_height * eye_height).max(0.0).sqrt()
}

/// Light of a lamp at map distance `d`; 0.5 = none (`0x48e050..0x48e2ca`) [bin].
pub fn lamp_light(d: f32) -> f32 {
    if d < 10.0 {
        1.0
    } else if d <= 110.0 {
        1.05 - 0.005 * d
    } else {
        0.5
    }
}

/// The three map points `FUN_0048db80` samples for light, halfway along the view: straight ahead (`+0x69c`, its y
/// not compressed) and along both cone edges (`+0x6a4`, `+0x6ac`). `plane_z` = height of the target's plane [bin].
pub fn light_probes(view: &View, reach: f32, plane_z: impl Fn(f32, f32) -> f32) -> [P2; 3] {
    let half = reach * 0.5;
    let edge = |a: f32| (a.sin(), -a.cos() / Y_STRETCH);
    [view.forward(), edge(view.angle - view.half_angle), edge(view.angle + view.half_angle)].map(|(dx, dy)| {
        let (x, y) = (view.eye[0] + dx * half, view.eye[1] + dy * half);
        (x, y - plane_z(x, y))
    })
}

/// Sight reach at night or in fog (`FUN_0048db80`, modes 4 and 2): it grows from `reach` towards `day_range` with
/// the best light a visible lamp throws on one of the `probes` [bin].
pub fn lit_effective_range(
    probes: &[P2; 3],
    lamps: impl IntoIterator<Item = P2>,
    mut visible: impl FnMut(P2) -> bool,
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

/// Lamps of a `layer` lit in `mode`: the mean of each `DARK` polygon's vertices (`FUN_0057ef70`) [bin].
pub fn lamps(level: &Level, mode: u32, layer: u16) -> impl Iterator<Item = P2> + '_ {
    let lit = level.dark_zones.iter().filter(move |z| z.layer == layer && z.modes & mode != 0 && !z.poly.is_empty());
    lit.map(|z| {
        let n = z.poly.len() as f32;
        let s = z.poly.iter().fold((0.0f32, 0.0f32), |a, &(x, y)| (a.0 + x as f32, a.1 + y as f32));
        (s.0 / n, s.1 / n)
    })
}

/// Line of sight between two 3D points (`FUN_004eff80(…, 2)`) through the sight prisms `enabled` (the `+8` byte,
/// `FUN_004ee770`) and all `extra` ones, the moving carts (`FUN_004eea50`) [bin]. The game's cache, which can
/// answer wrongly on a hash collision (`0x4effed`), is not modelled [eng]: its error depends on memory addresses.
pub fn line_of_sight(prisms: &[Prism], enabled: impl Fn(usize) -> bool, extra: &[Prism], a: P3, b: P3) -> bool {
    // Points on opposite sides of z = 0 never see each other.
    if (a[2] > 0.0 && b[2] < 0.0) || (a[2] < 0.0 && b[2] > 0.0) {
        return false;
    }
    !prisms.iter().enumerate().any(|(k, p)| p.blocks_sight() && enabled(k) && p.blocks(a, b))
        && !extra.iter().any(|p| p.blocks(a, b))
}

/// The view of one NPC at one moment.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub eye: P3,
    /// Body direction used instead of the head within 60 px (0x48a0a6) [bin].
    pub facing: u8,
    /// Ground direction of the head (radians clockwise from "up").
    pub angle: f32,
    pub half_angle: f32,
    /// `+0x6cc`.
    pub range: f32,
}

pub(super) struct ConeDistance {
    pub ground_sq: f32,
    pub space_sq: f32,
}

impl ConeDistance {
    pub(super) fn visible(&self, view: &View, reach: f32, clear: impl FnOnce() -> bool) -> bool {
        let max_r = view.range.max(reach);
        self.ground_sq <= max_r * max_r
            && (self.space_sq < TOUCH2 || reach > 0.0 && self.ground_sq <= reach * reach && clear())
    }
}

impl View {
    /// Ground unit vector of the head direction.
    pub fn forward(&self) -> P2 {
        (self.angle.sin(), -self.angle.cos())
    }

    /// `FUN_0048a350` for a target `dx`, `dy` on the ground away: seen within 50 px, except straight ahead; else the
    /// line of sight decides (`None`) in front of the body and within `reach` [bin].
    pub(super) fn before_or_near(&self, dx: f32, dy: f32, reach: f32) -> Option<bool> {
        let d2 = dx * dx + dy * dy;
        if d2 > self.range * self.range {
            return Some(false);
        }
        let a = f32::from(self.facing) * std::f32::consts::FRAC_PI_8;
        let f = (a.sin(), -a.cos());
        let dot = dx * f.0 + dy * f.1;
        if d2 < 2500.0 && (dx - dot * f.0).powi(2) + (dy - dot * f.1).powi(2) >= dot {
            return Some(true);
        }
        (dot < 0.0 || d2 > reach * reach).then_some(false)
    }

    /// `FUN_00489680` (`0x489872..0x489962`) + `FUN_00489eb0`: the 3D distance of a target seen. Range and reach
    /// (of `FUN_0048db80`) bound the distance on the ground, the near tests take the 3D one [bin].
    pub fn sees_point(
        &self,
        prisms: &[Prism],
        enabled: impl Fn(usize) -> bool,
        extra: &[Prism],
        target: P3,
        reach: f32,
    ) -> Option<f32> {
        let d = self.in_cone(target)?;
        d.visible(self, reach, || line_of_sight(prisms, enabled, extra, self.eye, target)).then(|| d.space_sq.sqrt())
    }

    pub(super) fn in_cone(&self, target: P3) -> Option<ConeDistance> {
        if self.range <= 0.0 {
            return None;
        }
        let d = [target[0] - self.eye[0], (target[1] - self.eye[1]) * Y_STRETCH, target[2] - self.eye[2]];
        let ground_sq = d[0] * d[0] + d[1] * d[1];
        let space_sq = ground_sq + d[2] * d[2];
        let f = self.forward();
        let front = f.0 * d[0] + f.1 * d[1];
        let in_cone = if space_sq < TOUCH2 {
            true
        } else if space_sq <= NEAR2 {
            // 0x48a099..0x48a120: nearest of 16 directions relative to the sprite.
            let dir = crate::anim::dir_from_vector(d[0], target[1] - self.eye[1]);
            matches!(dir.wrapping_sub(self.facing) & 15, 0..=4 | 12..=15)
        } else {
            !(front < 0.0 && ground_sq > NEAR2)
                && front / ground_sq.sqrt().max(1e-6) >= self.half_angle.cos()
        };
        in_cone.then_some(ConeDistance { ground_sq, space_sq })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Prism {
        let o = SightObstacle {
            area: None,
            points: [(100.0, 100.0), (200.0, 100.0), (200.0, 110.0), (100.0, 110.0)].map(|(x, y)| [x, y, 0.0, 80.0]).to_vec(),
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
        let v = View { eye: [0.0, 0.0, 45.0], facing: 0, angle: 0.0, half_angle: HALF_ANGLE, range: 400.0 };
        // Up = −y; `gy` in ground pixels.
        let sees = |x: f32, gy: f32| v.sees_point(&[], |_| true, &[], [x, gy / Y_STRETCH, 30.0], v.range).is_some();
        assert!(sees(0.0, -200.0), "in front");
        assert!(!sees(0.0, 200.0), "behind");
        assert!(!sees(150.0, -17.0), "outside the cone");
        assert!(!sees(0.0, -500.0), "out of range");
        assert!(sees(40.0, -8.0), "near: outside the usual cone");
        assert!(sees(40.0, 5.0), "sector 4 reaches a little behind");
        assert!(!sees(40.0, 10.0), "sector 5");
        let turned = View { angle: std::f32::consts::PI, ..v };
        assert!(turned.in_cone([0., -30., 45.]).is_some(), "near uses body facing");
        assert!(turned.in_cone([0., 50., 45.]).is_some(), "far uses head");
    }

    #[test]
    fn hearing_uses_the_current_order_and_whole_units() {
        assert_eq!(action_noise(16, || 1), 40., "crouch walk");
        assert_eq!(action_noise(9, || 1), 150.);
        assert_eq!(action_noise(14, || 1), 15.);
        for anim in 59..=79 {
            assert_eq!(action_noise(anim, || 4), 200.);
        }
        assert_eq!(action_noise(85, || 1), 15.);
        assert_eq!(hear([0.; 3], [199.1, 0., 0.], 200.), 0.);
        assert_eq!(hear([0.; 3], [199., 0., 0.], 200.), 1.);
    }

    #[test]
    fn movement_vis_mult_covers_all_groups() {
        use crate::actions::ids::{BOW_SHOOT, CROUCH_IDLE, CROUCH_WALK, SWORD_STRIKE_FIRST};
        use crate::anim::ids::{RUN, STAND, WALK};
        for (crouched, moving, running, anim, in_melee, mult) in [
            (true, false, false, CROUCH_IDLE, false, 0.5),
            (true, true, true, CROUCH_WALK, true, 0.5),
            (false, true, true, RUN, false, 20.0),
            (false, true, false, WALK, false, 3.0),
            (false, false, false, BOW_SHOOT, false, 2.0),
            (false, false, false, SWORD_STRIKE_FIRST, false, 1.5),
            (false, false, false, 54, false, 1.5),
            (false, false, false, 76, false, 1.5),
            (false, false, false, 77, false, 1.5),
            (false, false, false, 100, false, 1.5),
            (false, false, false, STAND, true, 1.5),
            (false, false, false, 171, false, 1.0),
            (false, false, false, 186, false, 1.0),
            (false, false, false, STAND, false, 1.0),
        ] {
            assert_eq!(movement_vis_mult(crouched, moving, running, anim, in_melee), mult, "{anim} {in_melee}");
        }
    }

    #[test]
    fn wall_guard_hears_same_level_noise_and_measures_vertical_drop() {
        // On top of a wall of height 100, at screen (150, 25).
        let guard = [150.0, 125.0, 100.0];
        let near = |pos, z, radius, strength: f32| {
            (hear(guard, noise_point3(pos, z), radius) - strength).abs() < 1e-4
        };
        assert!(near((180.0, 25.0), 100.0, 70.0, 40.0), "a cry on the same wall");
        assert!(near((150.0, 125.0), 0.0, 70.0, -30.0), "a cry right below");
        assert!(near((150.0, 125.0), 0.0, 400.0, 300.0), "a whistle right below");
    }
}
