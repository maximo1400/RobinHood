//! Cones as horizontal strips in map pixels: the visible floor of each row is found once per patch change, then cut
//! to each view, split wherever the line of sight changes and cut out where a FACE mask covers that floor.
use super::{Ai, Scene, Y_STRETCH};
use crate::ai::perception::{NEAR2, Prism, TARGET_HEIGHT, TOUCH2, View};
use crate::occlusion::DecodedMask;
use std::sync::Mutex;

pub(super) const STEP: f32 = 2.0;
type Interval = (f32, f32);
/// Masked stretches of one strip row as (layer, x), sorted by left edge.
type Masked = Vec<(u16, Interval)>;

/// FACE flag bit 2: the mask is cut out of view cones (`FUN_004ee470`, applied by `FUN_0058ec60` [bin]). Bit 0,
/// which hides characters, is independent of it.
pub const MASK_CUTS_CONE: u8 = 4;

#[derive(Clone, Copy, Debug)]
struct Floor {
    x: Interval,
    layer: u16,
    prism: Option<usize>,
}

#[derive(Debug, Default)]
struct Cache {
    enabled: Vec<bool>,
    masks: Vec<bool>,
    rows: Vec<Vec<Floor>>,
    masked: Vec<Masked>,
    carts: Vec<(f32, f32)>,
    moving: Vec<Prism>,
    guards: Vec<Option<([f32; 7], Vec<Strip>)>>,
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

// Higher faces come first and own their pixels, seen or not.
fn add_floor(row: &mut Vec<Floor>, (mut l, r): Interval, prism: Option<usize>, layer: u16) {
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
            row.push(Floor { x: (l, a), prism, layer });
        }
        l = b;
        if l >= r {
            break;
        }
    }
    if l < r {
        row.push(Floor { x: (l, r), prism, layer });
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
    let (mut xs, mut cuts) = (Vec::new(), Vec::new());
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
                        add_floor(row, x, prism, area.layer);
                    }
                }
            }
        }
    }
    rows
}

fn masked_rows(scene: &Scene, rows: usize) -> Vec<Masked> {
    let mut out = vec![Masked::new(); rows];
    for (i, m) in scene.level.masks.iter().enumerate() {
        if m.flags & MASK_CUTS_CONE == 0 || !scene.world.patches.is_mask_enabled(i) {
            continue;
        }
        let Ok(bits) = DecodedMask::new(m) else { continue };
        // The pixel row under each strip's centre line.
        let step = STEP as i32;
        let first = (bits.y.max(0) + step / 2 - 1) / step;
        for j in first.. {
            let y = j * step + step / 2 - bits.y;
            if y >= bits.h || j as usize >= rows {
                break;
            }
            let mut start = None;
            for x in 0..=bits.w {
                match (x < bits.w && bits.bit(x, y), start) {
                    (true, None) => start = Some(x),
                    (false, Some(a)) => {
                        out[j as usize].push((m.layer, ((bits.x + a) as f32, (bits.x + x) as f32)));
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    }
    for row in &mut out {
        row.sort_unstable_by(|a, b| a.1.0.total_cmp(&b.1.0));
    }
    out
}

/// The parts of `x`, on a floor of `layer`, that stay uncovered. The original writes each mask's layer into the cone
/// bitmap, for the layers the cone reaches, and draws a floor pixel only where that layer is below the floor's
/// (`0x58f200`, `0x58c960` [bin]): a mask also hides the floors under its own.
fn unmasked(row: &[(u16, Interval)], reached: &[u16], layer: u16, (mut l, r): Interval, mut emit: impl FnMut(f32, f32)) {
    for &(k, (a, b)) in row {
        if a >= r {
            break;
        }
        if k < layer || b <= l || !reached.contains(&k) {
            continue;
        }
        if a > l {
            emit(l, a);
        }
        l = b;
    }
    if l < r {
        emit(l, r);
    }
}

// Blockers by direction around the eye: the ratio along each side of a diamond is monotone in angle, so a box covers
// a contiguous range of bins (two if it straddles the seam on the positive X axis).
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

// Along a map row the lifted height is affine in x, even on stairs: the line is cut by the range sphere and the two
// sides of the cone before the line of sight is tested.
fn project(
    scene: &Scene,
    ai: &Ai,
    v: View,
    rows: &[Vec<Floor>],
    masked: &[Masked],
    blockers: &[&Prism],
    carts: &[Prism],
) -> Vec<Strip> {
    let mut reaches = std::collections::HashMap::new();
    let bound = v.bound(scene);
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
    let pad = bound * (1. + Y_STRETCH.recip().powi(2)).sqrt();
    let start = ((sy - pad) / STEP) as usize;
    let end = ((sy + pad) / STEP).ceil() as usize;
    let (sl, cl) = (v.angle - v.half_angle).sin_cos();
    let (sr, cr) = (v.angle + v.half_angle).sin_cos();
    let (s, c) = v.angle.sin_cos();
    let mut drawn = Vec::new();
    for (j, row) in rows.iter().enumerate().take(end).skip(start) {
        let y = (j as f32 + 0.5) * STEP;
        for floor in row {
            let (mut l, mut r) = (floor.x.0 - ex, floor.x.1 - ex);
            if l >= bound || r <= -bound {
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
            // Enclose the close-range sectors too. A standing target in this
            // sphere can be visible beside or even behind the ordinary cone.
            let dz = z + TARGET_HEIGHT - ez;
            let a = 1. + m * m + slope * slope;
            let center = -(dy * m + dz * slope) / a;
            let near2 = center * center + (NEAR2 - dy * dy - dz * dz) / a;
            let near = near2 > 0. && center + near2.sqrt() > floor.x.0 - ex
                && center - near2.sqrt() < floor.x.1 - ex;
            if near {
                let left = (center - near2.sqrt()).max(floor.x.0 - ex);
                let right = (center + near2.sqrt()).min(floor.x.1 - ex);
                (l, r) = if l >= r { (left, right) } else { (l.min(left), r.max(right)) };
            }
            if l >= r {
                continue;
            }
            // As in visibility_from, range is measured on the target's plane.
            let reach = *reaches.entry((floor.prism, floor.layer)).or_insert_with(|| {
                ai.sight_reach(scene, v, floor.prism.map(|k| &ai.prisms[k]), floor.layer, carts)
            });
            let limit = if near { reach.max(v.range.min(TOUCH2.sqrt())) } else { reach };
            let a = 1. + m * m;
            let center = -dy * m / a;
            let radius2 = center * center + (limit * limit - dy * dy) / a;
            if radius2 <= 0. {
                continue;
            }
            let radius = radius2.sqrt();
            l = l.max(center - radius);
            r = r.min(center + radius);
            if l >= r {
                continue;
            }
            let mid = (radius2 - 0.75 * limit * limit / a).sqrt();
            let arc = [ex + center - mid, ex + center + mid];
            // The centre ray is cut by the full row so horizontal rays survive.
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
                // Show where standing feet are exposed. A parapet can hide
                // the pavement while the ray to the hero still clears it.
                let target = [ex + x, y + h, h + TARGET_HEIGHT];
                if near {
                    let Some(d) = v.in_cone(target) else { return false };
                    if d.space_sq < TOUCH2 {
                        return d.visible(&v, reach, || true);
                    }
                    if reach <= 0. || d.ground_sq > reach * reach {
                        return false;
                    }
                }
                if target[2] < 0. && ez > 0. {
                    return false;
                }
                let (dx, dy) = (target[0] - ex, target[1] - ey);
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
            let prism = floor.prism;
            let mut emit = |l: f32, r: f32| {
                let (left, right) = (ex + l, ex + r);
                drawn.push((j, floor.layer, Strip { y, left, right, prism, arc, center_line }));
            };
            if !near && blockers.is_empty() && z + slope * l >= 0. && z + slope * r >= 0. {
                emit(l, r);
                continue;
            }
            let (mut x, mut from, mut open) = (l, l, clear(l));
            while x < r {
                let next = (x + if near { STEP } else { 8. }).min(r);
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
    let mut reached: Vec<u16> = drawn.iter().map(|&(_, layer, _)| layer).collect();
    reached.sort_unstable();
    reached.dedup();
    let mut out = Vec::new();
    for (j, layer, strip) in drawn {
        let cuts = masked.get(j).map_or(&[][..], Vec::as_slice);
        unmasked(cuts, &reached, layer, (strip.left, strip.right), |left, right| {
            out.push(Strip { left, right, ..strip });
        });
    }
    out
}

impl ConeCache {
    pub(super) fn with_strips<R>(&self, scene: &Scene, ai: &Ai, i: usize, v: View, f: impl FnOnce(&[Strip]) -> R) -> R {
        let cache = &mut *self.0.lock().unwrap();
        let enabled = &scene.world.patches.obstacle_enabled;
        let masks = &scene.world.patches.mask_enabled;
        if cache.rows.is_empty() || cache.enabled != *enabled || cache.masks != *masks {
            cache.rows = terrain(scene, ai);
            cache.masked = masked_rows(scene, cache.rows.len());
            cache.enabled.clone_from(enabled);
            cache.masks.clone_from(masks);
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
        let key = [x, y, z, v.angle, v.half_angle, v.range, f32::from(v.facing)];
        let entry = &mut cache.guards[i];
        if let Some((old, strips)) = entry
            && *old == key
        {
            return f(strips);
        }
        let rx = v.bound(scene);
        let ry = rx / Y_STRETCH;
        let in_place = |(k, p): &(usize, &Prism)| p.blocks_sight() && scene.world.patches.is_obstacle_enabled(*k);
        let near = |p: &&Prism| {
            let b = p.bbox;
            b.0 <= x + rx && b.2 >= x - rx && b.1 <= y + ry && b.3 >= y - ry && p.zmax >= z - rx
        };
        let fixed = ai.prisms.iter().enumerate().filter(in_place).map(|(_, p)| p);
        let blockers: Vec<_> = fixed.chain(&cache.moving).filter(near).collect();
        let strips = project(scene, ai, v, &cache.rows, &cache.masked, &blockers, &cache.moving);
        f(&entry.insert((key, strips)).1)
    }
}

/// The strips the renderer draws, for headless geometry checks.
pub fn cone_strips(scene: &Scene, ai: &Ai, i: usize) -> Vec<Strip> {
    if super::cone_suppressed(scene, &ai.npcs[i]) {
        return vec![];
    }
    ai.cone_cache.with_strips(scene, ai, i, ai.view(scene, i), |s| s.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::perception::HALF_ANGLE;
    use crate::formats::level::{SightObstacle, WOAW_SIGHT};
    use crate::gamedata::test_game_data;

    #[test]
    fn strips_include_touch_sides_and_standing_sight_over_parapets() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let v = View { eye: [100., 100., 45.], angle: 0., facing: 0, half_angle: HALF_ANGLE, range: 400. };
        let rows = vec![vec![Floor { x: (0., 200.), layer: 0, prism: None }]; (200. / STEP) as usize];
        let wall = |height| Prism::new(&SightObstacle {
            area: None,
            points: [(0., 70.), (200., 70.), (200., 75.), (0., 75.)]
                .map(|(x, y)| [x, y, 0., height]).to_vec(),
            min: [0.; 3], max: [0.; 3], areas: vec![], flags: WOAW_SIGHT,
        });
        for height in [30., 80.] {
            let wall = wall(height);
            let strips = project(&scene, &scene.ai, v, &rows, &[], &[&wall], &[]);
            let drawn = |x, y| strips.iter().any(|s| s.contains((x, y)));
            assert!(drawn(100., 108.), "behind within 20");
            assert!(!drawn(100., 116.), "behind beyond 20");
            assert!(drawn(145., 101.), "close side sector");
            assert!(!drawn(170., 101.), "far side");
            assert_eq!(drawn(100., 20.), height < 45., "parapet height {height}");
        }
    }

    #[test]
    fn view_cones_are_cut_where_a_mask_stands_on_the_floor() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let masked = masked_rows(&scene, 2000);
        let cut = |layer, x: f32, row: usize| masked[row].iter().any(|&(k, (a, b))| k == layer && a <= x && x < b);
        let (mut cutting, mut other) = (0, 0);
        for (i, m) in scene.level.masks.iter().enumerate() {
            let bits = DecodedMask::new(m).unwrap();
            // A pixel of the mask on a row a strip samples.
            let Some((x, y)) = (0..bits.h)
                .filter(|y| (bits.y + y) % 2 == 1 && bits.y + y >= 0)
                .flat_map(|y| (0..bits.w).map(move |x| (x, y)))
                .find(|&(x, y)| bits.bit(x, y))
            else {
                continue;
            };
            let (px, row) = ((bits.x + x) as f32, ((bits.y + y) / 2) as usize);
            if m.flags & MASK_CUTS_CONE != 0 && scene.world.patches.is_mask_enabled(i) {
                assert!(cut(m.layer, px, row), "mask {i}");
                let mut kept = Vec::new();
                unmasked(&masked[row], &[m.layer], m.layer, (px - 100., px + 100.), |l, r| kept.push((l, r)));
                assert!(!kept.iter().any(|&(l, r)| l <= px && px < r), "mask {i}: {kept:?}");
                cutting += 1;
            } else {
                other += 1;
            }
        }
        assert!(cutting > 100 && other > 0, "{cutting} {other}");
    }

    #[test]
    fn masks_cut_the_floors_of_their_layer_and_below() {
        let row = [(1_u16, (0.0_f32, 100.)), (0, (10., 20.)), (2, (30., 40.))];
        let mut row = row.to_vec();
        row.sort_unstable_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let kept = |reached: &[u16], layer| {
            let mut out = Vec::new();
            unmasked(&row, reached, layer, (5., 50.), |l, r| out.push((l, r)));
            out
        };
        // The cone reaches no layer above the ground: only its own mask cuts it.
        assert_eq!(kept(&[0], 0), [(5., 10.), (20., 50.)]);
        // Reaching layer 2 as well, that layer's mask cuts the ground too.
        assert_eq!(kept(&[0, 2], 0), [(5., 10.), (20., 30.), (40., 50.)]);
        // A lower layer's mask never cuts a higher floor.
        assert_eq!(kept(&[0, 1, 2], 2), [(5., 30.), (40., 50.)]);
        assert_eq!(kept(&[0, 1, 2], 1), []);
    }
}
