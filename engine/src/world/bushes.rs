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
