//! NPC perception: sight cone, line of sight through WOAW sight obstacles, visibility score,
//! hearing. See `notes/ai.md` for the Game.exe addresses and what is confirmed or inferred.
//!
//! 3D convention (`FUN_0055f290`): a point has ground coordinates (X, Y) and height Z; it is drawn
//! at screen (X, Y − Z). Distances are measured with Y stretched by 1/0.5736 (`1.7434468`, undoing
//! the isometric compression), so they are ground pixels.

use crate::formats::level::{Level, SightObstacle};
use crate::formats::reader::Reader;

/// `1 / sin 35°`: ground distance of one screen pixel in y (constant in `FUN_00489eb0` etc.).
pub const Y_STRETCH: f32 = 1.743_446_8;
/// Distance (squared) under which the cone is replaced by the front half plane (`3600.0`).
pub const NEAR2: f32 = 3600.0;
/// Distance (squared) under which a visible target scores 1 without LOS (`400.0`, `FUN_00489680`).
pub const TOUCH2: f32 = 400.0;
/// Sight cone half angle in radians (`+0x674` = 0.5, ×0.7 while tracking a target).
pub const HALF_ANGLE: f32 = 0.5;
/// Eye height of a standing character (`FUN_00478c20`: z + 45; riders + 60, crouched + 25).
pub const EYE_STANDING: f32 = 45.0;
pub const EYE_RIDER: f32 = 60.0;
/// Height of the point looked at on a target **[inf: target vfunc +0x30 not traced]**.
pub const TARGET_HEIGHT: f32 = 30.0;
/// Lower target height when crouched (`FUN_00478c20` crouched eye +25 vs standing +45) **[inf]**.
pub const TARGET_CROUCHED: f32 = 18.0;
/// Visibility multiplier when crouched (`FUN_00489680`: target posture 10 -> x0.5) **[C]**.
pub const CROUCH_VIS_MULT: f32 = 0.5;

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

/// Shortest ground chord (px) through a prism footprint that blocks sight **[inf]**: an engine
/// tolerance. `FUN_004f0230` has none: a footprint edge blocks whenever the segment crosses it
/// (`FUN_0060a990`, inclusive sign tests) at a height between the prism's planes.
pub const MIN_CHORD: f32 = 4.0;

/// A WOAW sight obstacle as a prism: ground polygon, bottom and top planes.
#[derive(Debug, Clone)]
pub struct Prism {
    pub ground: Vec<(f32, f32)>,
    pub bottom: Plane,
    pub top: Plane,
    pub bbox: (f32, f32, f32, f32),
    pub zmax: f32,
}

impl Prism {
    pub fn new(o: &SightObstacle) -> Prism {
        let ground: Vec<(f32, f32)> = o.points.iter().map(|p| (p[0], p[1])).collect();
        let bottom = Plane::fit(&o.points.iter().map(|p| (p[0], p[1], if p[2] < 0.1 { 0.0 } else { p[2] })).collect::<Vec<_>>());
        let top = Plane::fit(&o.points.iter().map(|p| (p[0], p[1], p[3])).collect::<Vec<_>>());
        let bbox = ground.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, p| (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1)));
        let zmax = o.points.iter().map(|p| p[3]).fold(0.0, f32::max);
        Prism { ground, bottom, top, bbox, zmax }
    }

    /// Screen outline of the top face (ground y − top height).
    pub fn top_screen(&self) -> Vec<(f32, f32)> {
        self.ground.iter().map(|&(x, y)| (x, y - self.top.at(x, y))).collect()
    }

    /// Ground 3D point of a character standing on this prism at screen `s` (`FUN_0055f290`).
    pub fn lift(&self, s: (f32, f32)) -> [f32; 3] {
        let t = self.top;
        let z = if (1.0 - t.q).abs() < 1e-3 { t.at(s.0, s.1) } else { (t.p * s.0 + t.q * s.1 + t.r) / (1.0 - t.q) };
        [s.0, s.1 + z, z]
    }

    /// Parameter interval of segment a→b (ground projection) inside the (convex) ground polygon.
    fn clip(&self, a: (f32, f32), b: (f32, f32)) -> Option<(f32, f32)> {
        let n = self.ground.len();
        if n < 3 {
            return None;
        }
        // Orientation of the polygon.
        let area: f32 = (0..n).map(|i| {
            let (p, q) = (self.ground[i], self.ground[(i + 1) % n]);
            p.0 * q.1 - q.0 * p.1
        })
        .sum();
        let s = if area >= 0.0 { 1.0 } else { -1.0 };
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        let d = (b.0 - a.0, b.1 - a.1);
        for i in 0..n {
            let (p, q) = (self.ground[i], self.ground[(i + 1) % n]);
            // Inside: s * cross(q - p, x - p) >= 0.
            let e = (q.0 - p.0, q.1 - p.1);
            let f0 = s * (e.0 * (a.1 - p.1) - e.1 * (a.0 - p.0));
            let fd = s * (e.0 * d.1 - e.1 * d.0);
            if fd.abs() < 1e-9 {
                if f0 < 0.0 {
                    return None;
                }
            } else {
                let t = -f0 / fd;
                if fd > 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
            if t0 > t1 {
                return None;
            }
        }
        Some((t0, t1))
    }

    /// `FUN_004f0230` on a vertical segment (ground point `(x, y)`, heights `z0` and `z1`): no
    /// footprint edge can be crossed, so the prism blocks only when `(x, y)` lies in its footprint
    /// and the segment crosses its bottom or its top plane (one end strictly beyond it, the other
    /// not). A segment wholly between the planes is not blocked [bin].
    pub fn blocks_vertical(&self, x: f32, y: f32, z0: f32, z1: f32) -> bool {
        if self.clip((x, y), (x, y)).is_none() {
            return false;
        }
        let (b, t) = (self.bottom.at(x, y), self.top.at(x, y));
        ((z0 > b) != (z1 > b)) || ((z0 < t) != (z1 < t))
    }

    /// Does the 3D segment a→b pass through the prism (between bottom and top)?
    pub fn blocks(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        let (lo_x, hi_x) = (a[0].min(b[0]), a[0].max(b[0]));
        let (lo_y, hi_y) = (a[1].min(b[1]), a[1].max(b[1]));
        if hi_x < self.bbox.0 || lo_x > self.bbox.2 || hi_y < self.bbox.1 || lo_y > self.bbox.3 || a[2].min(b[2]) >= self.zmax {
            return false;
        }
        let Some((t0, t1)) = self.clip((a[0], a[1]), (b[0], b[1])) else { return false };
        // A sight line that only grazes a footprint corner does not block: H01's platform edge runs
        // 0.8 px inside a rotated wall corner (a ~3 px chord), which hid every body on that walkway
        // **[inf]** (`FUN_004f0230`'s exact edge rule is not traced).
        if (t1 - t0) * (b[0] - a[0]).hypot(b[1] - a[1]) < MIN_CHORD {
            return false;
        }
        // Along the segment z, bottom and top are linear in t: z − bottom > 0 and top − z > 0.
        let at = |t: f32| {
            let (x, y, z) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t);
            (z - self.bottom.at(x, y), self.top.at(x, y) - z)
        };
        let (u0, v0) = at(t0);
        let (u1, v1) = at(t1);
        // Interval where both are positive.
        let interval = |f0: f32, f1: f32| -> Option<(f32, f32)> {
            match (f0 > 0.0, f1 > 0.0) {
                (true, true) => Some((t0, t1)),
                (false, false) => None,
                _ => {
                    let tc = t0 + (t1 - t0) * f0 / (f0 - f1);
                    if f0 > 0.0 { Some((t0, tc)) } else { Some((tc, t1)) }
                }
            }
        };
        match (interval(u0, u1), interval(v0, v1)) {
            (Some(i), Some(j)) => i.0.max(j.0) + 1e-4 < i.1.min(j.1),
            _ => false,
        }
    }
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

/// Hearing strength (`FUN_0048cec0`): radius − ground distance − deafness; heard if > 0.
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

/// Lighting boost inside `DARK` lit zones (`FUN_0048db80`, `0x48e050..0x48e2ca`) **[C]**.
///
/// In night/fog missions (`mode & 6 != 0`), `base_range` (300 px) scales up toward `day_range` (400 px)
/// when the observed character stands inside an active `DARK` polygon (`light = 1.0`) or near its
/// centroid (`d < 10 -> 1.0`, `10..110 -> 1.05 - 0.005 * d`, `>= 110 -> 0.5`).
pub fn lit_effective_range(
    level: &Level,
    mode: u32,
    layer: u16,
    pos: (f32, f32),
    base_range: f32,
    day_range: f32,
) -> f32 {
    if mode & 6 == 0 || base_range >= day_range {
        return base_range;
    }
    let mut light = 0.5f32;
    for z in &level.dark_zones {
        if z.layer != layer || z.modes & mode == 0 || z.poly.is_empty() {
            continue;
        }
        if crate::formats::level::point_in_poly(&z.poly, pos.0, pos.1) {
            light = 1.0;
            break;
        }
        let n = z.poly.len() as f32;
        let (sx, sy) = z
            .poly
            .iter()
            .fold((0.0f32, 0.0f32), |acc, &(x, y)| (acc.0 + x as f32, acc.1 + y as f32));
        let (cx, cy) = (sx / n, sy / n);
        let d = (pos.0 - cx).hypot(pos.1 - cy);
        let f = if d < 10.0 {
            1.0
        } else if d >= 110.0 {
            0.5
        } else {
            1.05 - 0.005 * d
        };
        light = light.max(f);
    }
    light = light.clamp(0.5, 1.0);
    let t = 2.0 * light - 1.0;
    (1.0 - t) * base_range + t * day_range
}

/// Line of sight between two 3D points through enabled prisms (`FUN_004eff80` / `FUN_004f0230`).
pub fn line_of_sight_if<F>(prisms: &[Prism], enabled: F, extra: &[Prism], a: [f32; 3], b: [f32; 3]) -> bool
where
    F: Fn(usize) -> bool,
{
    // Points on opposite sides of z = 0 never see each other.
    if (a[2] > 0.0 && b[2] < 0.0) || (a[2] < 0.0 && b[2] > 0.0) {
        return false;
    }
    !prisms.iter().enumerate().any(|(k, p)| p.blocks(a, b) && enabled(k)) && !extra.iter().any(|p| p.blocks(a, b))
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Prism {
        let o = SightObstacle {
            points: vec![[100.0, 100.0, 0.0, 80.0], [200.0, 100.0, 0.0, 80.0], [200.0, 110.0, 0.0, 80.0], [100.0, 110.0, 0.0, 80.0]],
            min: [100.0, 100.0, 0.0],
            max: [200.0, 110.0, 80.0],
            areas: vec![],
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
}
