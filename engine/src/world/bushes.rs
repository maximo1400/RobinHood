//! Hiding spots (`HIRN/BUSH`) and archery paths/targets (`HIRN/NLIP`).

use crate::anim;
use crate::formats::level::point_in_poly;
use crate::formats::mission::{ArcheryPath, ArcheryPoint, BushRecord, Mission};

/// Ground radius (pixels, with y stretched by `1 / ISO_Y`) within which a character is inside a
/// `BUSH` hiding spot **[inf]**.
pub const BUSH_RADIUS: f32 = 28.0;

const Y_STRETCH: f32 = 1.0 / anim::ISO_Y;

/// Queries for `BUSH` hiding spots and `NLIP` archery paths.
#[derive(Debug, Clone, Default)]
pub struct BushSystem {
    pub bushes: Vec<BushRecord>,
    pub archery: Vec<ArcheryPath>,
}

impl BushSystem {
    pub fn from_mission(mission: &Mission) -> Self {
        Self {
            bushes: mission.bushes.clone(),
            archery: mission.archery.clone(),
        }
    }

    /// Nearest `BUSH` hiding spot covering map point `p` (within [`BUSH_RADIUS`]), optionally
    /// restricted to `layer` when `Some`.
    pub fn bush_at(&self, p: (f32, f32), layer: Option<u16>) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for (i, b) in self.bushes.iter().enumerate() {
            if let Some(l) = layer
                && b.layer != l
            {
                continue;
            }
            let d = (p.0 - b.x as f32).hypot((p.1 - b.y as f32) * Y_STRETCH);
            if d <= BUSH_RADIUS && best.is_none_or(|cur| d < cur.0) {
                best = Some((d, i));
            }
        }
        best.map(|x| x.1)
    }

    /// True when map point `p` lies inside any `BUSH` hiding spot (on `layer` if `Some`).
    pub fn is_in_bush(&self, p: (f32, f32), layer: Option<u16>) -> bool {
        self.bush_at(p, layer).is_some()
    }

    /// Index of the `NLIP` archery path polygon containing map point `p`, if any.
    pub fn archery_at(&self, p: (f32, f32)) -> Option<usize> {
        self.archery
            .iter()
            .position(|n| point_in_poly(&n.poly, p.0, p.1))
    }

    /// Indices of all `NLIP` archery paths whose target polygon covers `target` (matching
    /// `target_layer` against `ArcheryPath::u` when `Some`) **[inf]**.
    pub fn archery_paths_covering(&self, target: (f32, f32), target_layer: Option<u16>) -> Vec<usize> {
        self.archery
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                target_layer.is_none_or(|l| n.u == l) && point_in_poly(&n.poly, target.0, target.1)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// True when `pos` on `layer` is already within ground distance `radius` of a shooting point
    /// (`shoot == true`, matching `layer`) of an `NLIP` path covering `(target, target_layer)` **[inf]**.
    pub fn is_at_shooting_point(
        &self,
        pos: (f32, f32),
        layer: u16,
        target: (f32, f32),
        target_layer: Option<u16>,
        radius: f32,
    ) -> bool {
        self.archery.iter().any(|path| {
            target_layer.is_none_or(|l| path.u == l)
                && point_in_poly(&path.poly, target.0, target.1)
                && path.points.iter().any(|pt| {
                    pt.shoot
                        && pt.u == layer
                        && (pos.0 - pt.x as f32).hypot((pos.1 - pt.y as f32) * Y_STRETCH) <= radius
                })
        })
    }

    /// Candidate `NLIP` shooting vantage points (`shoot == true`) for an archer at
    /// `(archer_pos, archer_layer)` engaging a target at `(target, target_layer)`, sorted by
    /// travel cost (ground distance from archer + 100 px per layer difference) **[inf]**.
    ///
    /// Only points belonging to `NLIP` paths whose polygon covers `(target, target_layer)` are
    /// returned, filtered to ground distance `(min_range, max_range]` from `target` (using
    /// `elevated_max_range` when the point's layer differs from `target_layer` to account for
    /// isometric screen-Y elevation offset) and travel cost `<= max_walk`.
    #[allow(clippy::too_many_arguments)]
    pub fn shooting_points_for_target(
        &self,
        archer_pos: (f32, f32),
        archer_layer: u16,
        target: (f32, f32),
        target_layer: Option<u16>,
        min_range: f32,
        max_range: f32,
        elevated_max_range: f32,
        max_walk: f32,
    ) -> Vec<(usize, ArcheryPoint)> {
        let mut cands: Vec<(f32, usize, ArcheryPoint)> = Vec::new();
        for (i, path) in self.archery.iter().enumerate() {
            if !target_layer.is_none_or(|l| path.u == l) || !point_in_poly(&path.poly, target.0, target.1) {
                continue;
            }
            for &pt in &path.points {
                if !pt.shoot {
                    continue;
                }
                let p = (pt.x as f32, pt.y as f32);
                let dt = (p.0 - target.0).hypot((p.1 - target.1) * Y_STRETCH);
                let lim = if target_layer.is_some_and(|l| l != pt.u) {
                    elevated_max_range
                } else {
                    max_range
                };
                if dt <= min_range || dt > lim {
                    continue;
                }
                let layer_pen = 100.0 * (i32::from(pt.u) - i32::from(archer_layer)).unsigned_abs() as f32;
                let cost = (archer_pos.0 - p.0).hypot((archer_pos.1 - p.1) * Y_STRETCH) + layer_pen;
                if cost <= max_walk {
                    cands.push((cost, i, pt));
                }
            }
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        cands.into_iter().map(|(_, i, pt)| (i, pt)).collect()
    }

    /// All shooting points (`shoot == true`) across all `NLIP` archery paths: `(path_idx, point)`.
    pub fn shooting_points(&self) -> impl Iterator<Item = (usize, &ArcheryPoint)> {
        self.archery.iter().enumerate().flat_map(|(i, path)| {
            path.points
                .iter()
                .filter(|pt| pt.shoot)
                .map(move |pt| (i, pt))
        })
    }
}
