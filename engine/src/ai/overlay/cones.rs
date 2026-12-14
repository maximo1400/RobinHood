//! Horizontal strips in map pixels. Resolve overlapping floors once per patch change,
//! then intersect those strips with each view and split them wherever LOS changes.
use super::{Ai, Scene, Y_STRETCH};
use crate::ai::perception::{Prism, View};
use std::sync::Mutex;

pub(super) const STEP: f32 = 3.0;
type Interval = (f32, f32);

#[derive(Clone, Copy, Debug)]
struct Floor {
    x: Interval,
    prism: Option<usize>,
}

#[derive(Debug, Default)]
struct Cache {
    enabled: Vec<bool>,
    rows: Vec<Vec<Floor>>,
    carts: Vec<(f32, f32)>,
    moving: Vec<Prism>,
    guards: Vec<Option<([f32; 6], Vec<Strip>)>>,
}

#[derive(Default, Debug)]
pub(crate) struct ConeCache(Mutex<Cache>);

// A cloned scene will build its own cache if its overlay is ever opened.
impl Clone for ConeCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Strip {
    pub y: f32,
    pub left: f32,
    pub right: f32,
    pub prism: Option<usize>,
    pub(super) arc: [f32; 2],
    pub(super) center_line: Interval,
}

impl Strip {
    /// Hit-test in map pixels, before camera zoom and pixel rounding.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        self.left <= x && x < self.right && y >= self.y - STEP / 2. && y < self.y + STEP / 2.
    }
}

fn crossings(poly: &[(f32, f32)], y: f32, xs: &mut Vec<f32>) {
    let Some(&(mut x0, mut y0)) = poly.last() else { return };
    for &(x, h) in poly {
        if (h > y) != (y0 > y) {
            xs.push(x0 + (x - x0) * (y - y0) / (h - y0));
        }
        (x0, y0) = (x, h);
    }
}

// Higher faces own their pixels even when the guard cannot see them.
fn add_floor(row: &mut Vec<Floor>, (mut l, r): Interval, prism: Option<usize>) {
    let n = row.len();
    for i in 0..n {
        let (a, b) = row[i].x;
        if b <= l {
            continue;
        }
        if a >= r {
            break;
        }
        if l < a {
            row.push(Floor { x: (l, a), prism });
        }
        l = b;
        if l >= r {
            break;
        }
    }
    if l < r {
        row.push(Floor { x: (l, r), prism });
    }
    if row.len() > n {
        row.sort_unstable_by(|a, b| a.x.0.total_cmp(&b.x.0));
    }
}

fn terrain(scene: &Scene, ai: &Ai) -> Vec<Vec<Floor>> {
    let Some(nav) = &scene.nav else { return Vec::new() };
    let height = nav.areas.iter().map(|a| a.bbox.3).fold(0., f32::max);
    let mut rows = vec![Vec::new(); (height / STEP).ceil() as usize];
    let mut faces = Vec::new();
    for (i, area) in nav.areas.iter().enumerate() {
        if area.interior {
            continue;
        }
        if area.layer == 0 {
            faces.push((area, None, 0.));
        }
        for &k in ai.area_prism.get(&i).into_iter().flatten() {
            if let Some(p) = ai.prisms.get(k)
                && scene.world.patches.is_obstacle_enabled(k)
            {
                faces.push((area, Some(k), p.zmax));
            }
        }
    }
    faces.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut xs = Vec::new();
    let mut cuts = Vec::new();
    for (area, prism, _) in faces {
        let start = (area.bbox.1 / STEP) as usize;
        let end = (area.bbox.3 / STEP).ceil() as usize;
        for (j, row) in rows.iter_mut().enumerate().take(end).skip(start) {
            let y = (j as f32 + 0.5) * STEP;
            cuts.clear();
            if let Some(k) = prism {
                crossings(&ai.prisms[k].screen, y, &mut cuts);
                if cuts.is_empty() {
                    continue;
                }
                cuts.sort_unstable_by(f32::total_cmp);
            } else {
                cuts.extend([area.bbox.0, area.bbox.2]);
            }
            xs.clear();
            crossings(&area.outline, y, &mut xs);
            for hole in &area.holes {
                crossings(hole, y, &mut xs);
            }
            xs.sort_unstable_by(f32::total_cmp);
            for pair in xs.chunks_exact(2) {
                for cut in cuts.chunks_exact(2) {
                    let x = (pair[0].max(cut[0]), pair[1].min(cut[1]));
                    if x.0 < x.1 {
                        add_floor(row, x, prism);
                    }
                }
            }
        }
    }
    rows
}

// Bucket blockers by direction around the eye. The ratio along each side of
// a diamond is monotone in angle. Each box covers a contiguous range of bins
// (two ranges if it straddles the seam on the positive X axis).
const BINS: usize = 64;
fn direction(dx: f32, dy: f32) -> usize {
    let u = dy / (dx.abs() + dy.abs());
    let t = if dx < 0. {
        2. - u
    } else if dy < 0. {
        4. + u
    } else {
        u
    };
    (t * (BINS / 4) as f32) as usize % BINS
}

fn buckets(eye: [f32; 3], blockers: &[(f32, &Prism)]) -> [Vec<usize>; BINS] {
    let mut bins: [Vec<usize>; BINS] = std::array::from_fn(|_| Vec::new());
    for (i, (_, p)) in blockers.iter().enumerate() {
        let (x0, y0, x1, y1) = p.bbox;
        let (l, r, t, b) = (x0 - eye[0], x1 - eye[0], y0 - eye[1], y1 - eye[1]);
        if l <= 0. && r >= 0. && t <= 0. && b >= 0. {
            for bin in &mut bins {
                bin.push(i);
            }
            continue;
        }
        let mut lo = BINS * 2;
        let mut hi = 0;
        for (x, y) in [(l, t), (l, b), (r, t), (r, b)] {
            let mut bin = direction(x, y);
            if l > 0. && t < 0. && b >= 0. && y >= 0. {
                bin += BINS;
            }
            lo = lo.min(bin);
            hi = hi.max(bin);
        }
        for bin in lo..=hi {
            bins[bin % BINS].push(i);
        }
    }
    bins
}

// Along a map row the lifted height is affine in x, even on stairs. Intersect
// the line with the range sphere and the two sides of the cone before testing LOS.
fn project(ai: &Ai, v: View, rows: &[Vec<Floor>], blockers: &[&Prism]) -> Vec<Strip> {
    let [ex, ey, ez] = v.eye;
    let mut sorted: Vec<_> = blockers
        .iter()
        .map(|&p| {
            let dx = (p.bbox.0 - ex).max(ex - p.bbox.2).max(0.);
            let dy = (p.bbox.1 - ey).max(ey - p.bbox.3).max(0.);
            (dx * dx + dy * dy, p)
        })
        .collect();
    sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let bins = buckets(v.eye, &sorted);
    let sy = ey - ez;
    let pad = v.range * (1. + Y_STRETCH.recip().powi(2)).sqrt();
    let start = ((sy - pad) / STEP) as usize;
    let end = ((sy + pad) / STEP).ceil() as usize;
    let (sl, cl) = (v.angle - v.half_angle).sin_cos();
    let (sr, cr) = (v.angle + v.half_angle).sin_cos();
    let (s, c) = v.angle.sin_cos();
    let mut out = Vec::new();
    for (j, row) in rows.iter().enumerate().take(end).skip(start) {
        let y = (j as f32 + 0.5) * STEP;
        for floor in row {
            let (mut l, mut r) = (floor.x.0 - ex, floor.x.1 - ex);
            if l >= v.range || r <= -v.range {
                continue;
            }
            let (z, slope) = floor.prism.map_or((0., 0.), |k| {
                let p = &ai.prisms[k];
                let d = 1. - p.top.q;
                (p.lift((ex, y))[2], if d.abs() < 1e-3 { p.top.p } else { p.top.p / d })
            });
            let dy = (y + z - ey) * Y_STRETCH;
            let m = slope * Y_STRETCH;
            // Inside both half planes when a * dx + b >= 0.
            for (a, b) in [(cl + sl * m, sl * dy), (-cr - sr * m, -sr * dy)] {
                if a > 0. {
                    l = l.max(-b / a);
                } else if a < 0. {
                    r = r.min(-b / a);
                } else if b < 0. {
                    r = l;
                }
            }
            if l >= r {
                continue;
            }
            let dz = z - ez;
            let a = 1. + m * m + slope * slope;
            let center = -(dy * m + dz * slope) / a;
            let radius2 = center * center + (v.range * v.range - dy * dy - dz * dz) / a;
            if radius2 <= 0. {
                continue;
            }
            let radius = radius2.sqrt();
            l = l.max(center - radius);
            r = r.min(center + radius);
            if l >= r {
                continue;
            }
            let mid = (radius2 - 0.75 * v.range * v.range / a).sqrt();
            let arc = [ex + center - mid, ex + center + mid];
            // Intersect the centre ray with the full row so horizontal rays survive.
            let w = s.abs() * Y_STRETCH * STEP / 2.;
            let d = c + s * m;
            let center_line = if d.abs() < 1e-5 {
                if dy.abs() <= Y_STRETCH * STEP / 2. {
                    (ex + l, ex + r)
                } else {
                    (ex, ex)
                }
            } else {
                let x = ex - s * dy / d;
                let half = (w / d.abs()).max(0.5);
                (x - half, x + half)
            };
            let clear = |x: f32| {
                let h = z + slope * x;
                // Stay just above the receiving face: touching its top counts as a hit.
                let target = [ex + x, y + h, h + 0.1];
                if target[2] < 0. && ez > 0. {
                    return false;
                }
                let dx = target[0] - ex;
                let dy = target[1] - ey;
                let dist2 = dx * dx + dy * dy;
                for &k in &bins[direction(dx, dy)] {
                    let (near2, p) = sorted[k];
                    if near2 > dist2 {
                        break;
                    }
                    if p.blocks(v.eye, target) {
                        return false;
                    }
                }
                true
            };
            let mut emit = |left, right| {
                out.push(Strip {
                    y,
                    left: ex + left,
                    right: ex + right,
                    prism: floor.prism,
                    arc,
                    center_line,
                })
            };
            if blockers.is_empty() && z + slope * l >= 0. && z + slope * r >= 0. {
                emit(l, r);
                continue;
            }
            let mut x = l;
            let mut open = clear(x);
            let mut from = x;
            while x < r {
                let next = (x + 12.).min(r);
                let visible = clear(next);
                if visible != open {
                    let (mut lo, mut hi) = (x, next);
                    for _ in 0..4 {
                        let t = (lo + hi) * 0.5;
                        if clear(t) == open {
                            lo = t;
                        } else {
                            hi = t;
                        }
                    }
                    let edge = (lo + hi) * 0.5;
                    if open {
                        emit(from, edge);
                    }
                    from = edge;
                    open = visible;
                }
                x = next;
            }
            if open {
                emit(from, r);
            }
        }
    }
    out
}

impl ConeCache {
    pub(super) fn with_strips<R>(&self, scene: &Scene, ai: &Ai, i: usize, v: View, f: impl FnOnce(&[Strip]) -> R) -> R {
        let mut cache = self.0.lock().unwrap();
        let cache = &mut *cache;
        let enabled = &scene.world.patches.obstacle_enabled;
        if cache.rows.is_empty() || cache.enabled != *enabled {
            cache.rows = terrain(scene, ai);
            cache.enabled.clone_from(enabled);
            cache.guards.clear();
        }
        let positions = || scene.world.carts.carts.iter().map(|c| c.pos);
        if positions().ne(cache.carts.iter().copied()) {
            cache.carts = positions().collect();
            cache.moving = scene.world.carts.sight_obstacles().iter().map(Prism::new).collect();
            cache.guards.clear();
        }
        cache.guards.resize_with(ai.npcs.len(), || None);
        let [x, y, z] = v.eye;
        let key = [x, y, z, v.angle, v.half_angle, v.range];
        let entry = &mut cache.guards[i];
        if let Some((old, strips)) = entry
            && *old == key
        {
            return f(strips);
        }
        let rx = v.range;
        let ry = rx / Y_STRETCH;
        let blockers: Vec<_> = ai
            .prisms
            .iter()
            .enumerate()
            .filter(|(k, p)| p.blocks_sight() && scene.world.patches.is_obstacle_enabled(*k))
            .map(|(_, p)| p)
            .chain(&cache.moving)
            .filter(|p| {
                p.bbox.0 <= x + rx && p.bbox.2 >= x - rx && p.bbox.1 <= y + ry && p.bbox.3 >= y - ry && p.zmax >= z - rx
            })
            .collect();
        let strips = project(ai, v, &cache.rows, &blockers);
        f(&entry.insert((key, strips)).1)
    }
}

/// The same visible map strips used by the renderer, for headless geometry checks.
pub fn cone_strips(scene: &Scene, ai: &Ai, i: usize) -> Vec<Strip> {
    ai.cone_cache
        .with_strips(scene, ai, i, ai.view(scene, i), |s| s.to_vec())
}
