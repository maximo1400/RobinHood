//! Walkers step around each other: the anticollision of the walk step, `FUN_00561040` (from `0x5b8b2f`) [bin].
//!
//! Everybody on the same walk area is a circle with a hard core and a soft rim (`0x47a520`). A stride that would end in
//! one is bent along it (`0x520e10`), away to the side it already leans to. A bent stride needs free ground and a clear
//! line to the target (`0x4f9170`, `0x4f6c20`) and must not lead back where the leg has been (`0x563ed0`); else the
//! walker goes straight on through the others, and gives the walk up after 50 such strides (`0x563e90`).
//! Walls count as well while somebody is in the way, carts always: their sides and corners bend a stride like a person.

use crate::nav::{NavArea, Vec2};
use crate::nav::PathPoint;
use crate::orders::Mover;

/// Radius of a walker (`+0x11c`, `0x55f0b7`); a failed stride takes [`SHRINK`] off it, down to 1.
const RADIUS: f32 = 4.0;
const SHRINK: f32 = 0.2;
/// Tries before the walk is given up (`0x563e90`).
const TRIES: u16 = 50;
/// Reach around the end of the stride in which others count (`[0x677554]`), and how far ahead they must be (`[0x67748c]`).
const SIGHT: f32 = 60.0;
const AHEAD: f32 = 5.0;
/// Once a try has failed the walker has arrived this close to his target (`0x560673`).
const NEAR: f32 = 10.0;
/// Half a stop in the box of the places a leg has been to (`0x563f45`).
const SEEN: f32 = 0.49;

/// Somebody in the way: centre, core and rim (`+0x30`, `+0x24`: `0x520c50(core, soft)`, rim = core + soft).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub at: Vec2,
    pub core: f32,
    pub rim: f32,
}

/// The circle's core and soft rim by posture (`0x47a520`, jump table `0x47a810`).
pub const STANDING: (f32, f32) = (4.0, 12.0);
pub const LYING: (f32, f32) = (10.0, 15.0);
pub const RIDER: (f32, f32) = (20.0, 35.0);

/// Soft band along a wall (`0x4e9a97`, `0x4ea0c2`) and along a cart's footprint (`0x4ad886`, `0x4ad911`); the core is 0.
const WALL: f32 = 5.0;
const CART: f32 = 15.0;

/// What a stride is bent along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Round(Circle),
    /// Between the normals of the two sides that meet there, from the corner to its neighbours (`0x4e9f40`, `0x520ce0`).
    Corner(Circle, [Vec2; 2]),
    /// A straight side, its unit normal and band (`0x51fdc0`).
    Side { a: Vec2, b: Vec2, normal: Vec2, rim: f32 },
}

impl Shape {
    /// The sides and corners of the walls within [`WALL`] of `pos` (`0x4ec560`, `0x4ed070`, `0x561bac`, `0x561ccd`).
    fn walls(area: &NavArea, pos: Vec2) -> Vec<Shape> {
        let edges = area.edges_near(pos, WALL);
        let mut out = Vec::new();
        for (k, &(a, b)) in edges.iter().enumerate() {
            let mut normal = normal(a, b);
            let d = dot(sub(pos, a), normal);
            if d < 0.0 {
                normal = (-normal.0, -normal.1);
            }
            if d.abs() <= WALL {
                out.push(Shape::Side { a, b, normal, rim: WALL });
            }
            for &(c, e) in &edges[k + 1..] {
                let met = [(a, b, c, e), (a, b, e, c), (b, a, c, e), (b, a, e, c)];
                if let Some(&(at, p, _, q)) = met.iter().find(|m| m.0 == m.2)
                    && len(sub(pos, at)) <= WALL
                {
                    out.push(Shape::Corner(Circle { at, core: 0.0, rim: WALL }, [sub(p, at), sub(q, at)]));
                }
            }
        }
        out
    }

    /// The sides and corners of a cart's footprint (`0x4ad84c..0x4ad957`).
    pub fn cart(poly: &[Vec2]) -> Vec<Shape> {
        let n = poly.len();
        let area: f32 = (0..n).map(|k| poly[k].0 * poly[(k + 1) % n].1 - poly[(k + 1) % n].0 * poly[k].1).sum();
        (0..n)
            .flat_map(|k| {
                let (a, b, c) = (poly[k], poly[(k + 1) % n], poly[(k + 2) % n]);
                let out = if area > 0.0 { normal(b, a) } else { normal(a, b) };
                [
                    Shape::Side { a, b, normal: out, rim: CART },
                    Shape::Corner(Circle { at: b, core: 0.0, rim: CART }, [sub(a, b), sub(c, b)]),
                ]
            })
            .collect()
    }

    fn rim(&self) -> f32 {
        match self {
            Shape::Round(c) | Shape::Corner(c, _) => c.rim,
            Shape::Side { rim, .. } => *rim,
        }
    }

    /// How near the stride's line passes, the order they are taken in (`0x560840`).
    fn nearness(&self, pos: Vec2, new: Vec2, radius: f32) -> f32 {
        match self {
            Shape::Round(c) | Shape::Corner(c, _) => {
                dot(sub(c.at, pos), normal(pos, new)).abs() - radius - c.core
            }
            Shape::Side { a, normal, .. } => dot(sub(pos, *a), *normal).min(dot(sub(new, *a), *normal)) - radius,
        }
    }

    fn bend(&self, pos: Vec2, new: Vec2, radius: f32) -> Option<Vec2> {
        match *self {
            Shape::Round(c) => c.bend(pos, new, radius),
            Shape::Corner(c, sides) => {
                let out = sub(new, c.at);
                if sides.iter().any(|&s| dot(out, s) > 0.0) {
                    return None;
                }
                c.bend(pos, new, radius)
            }
            // `0x51fea0`, `0x51ff60`
            Shape::Side { a, b, normal, rim } => {
                let (was, dist) = (dot(sub(pos, a), normal), dot(sub(new, a), normal));
                let beside = dot(sub(new, a), sub(b, a)) >= 0.0 && dot(sub(new, b), sub(a, b)) >= 0.0;
                if !(0.0..rim).contains(&dist) || !beside {
                    return None;
                }
                let stride = sub(new, pos);
                let far = len(stride);
                let inward = if dist >= radius {
                    (dist - radius) / rim * (was - dist)
                } else if was < radius {
                    -0.95 * far
                } else {
                    was - radius
                };
                if inward.abs() > far {
                    return None;
                }
                let along = (far * far - inward * inward).sqrt();
                let t = (-normal.1, normal.0);
                let along = if dot(stride, t) >= 0.0 { along } else { -along };
                Some((pos.0 + t.0 * along - normal.0 * inward, pos.1 + t.1 * along - normal.1 * inward))
            }
        }
    }
}

impl Circle {
    pub fn new(at: Vec2, (core, soft): (f32, f32)) -> Circle {
        Circle { at, core, rim: core + soft }
    }

    /// The stride from `pos` to `new` bent to keep the distance the circle asks for (`0x520ce0`, `0x520e10`).
    fn bend(&self, pos: Vec2, new: Vec2, radius: f32) -> Option<Vec2> {
        let (stride, dist, was) = (len(sub(new, pos)), len(sub(new, self.at)), len(sub(pos, self.at)));
        if dist > self.rim || was < 1e-6 {
            return None;
        }
        let gap = dist - radius;
        let keep = if gap >= self.core {
            let w = (gap - self.core) / (self.rim - self.core);
            w * dist + (1.0 - w) * was
        } else if was - radius < self.core {
            was.min(dist) + 0.99 * stride
        } else {
            radius + self.core
        };
        // The stride of the same length that ends `keep` from the centre.
        let inward = ((stride * stride - keep * keep) / was + was) * 0.5;
        if inward.abs() > stride {
            return None;
        }
        let along = (stride * stride - inward * inward).sqrt();
        let u = ((pos.0 - self.at.0) / was, (pos.1 - self.at.1) / was);
        let side = if dot((-u.1, u.0), sub(new, pos)) > 0.0 { along } else { -along };
        Some((pos.0 - inward * u.0 - side * u.1, pos.1 - inward * u.1 + side * u.0))
    }
}

/// The state of a leg (`mover+0xfe..+0x118`), and who is around this tick.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Avoid {
    /// `+0xfe`: off the straight line.
    pub on: bool,
    /// `+0x100`
    pub tries: u16,
    /// `+0x104`: box of the places the bent strides of this leg ended in.
    pub seen: Option<(Vec2, Vec2)>,
    /// `+0xd6`: where the last bent stride went.
    pub heading: Option<u8>,
    /// Not saved: set by the scene before each step.
    pub around: Vec<Shape>,
    /// The walk is to a place only, so whoever stands there is in the way (`+0x120` is nobody).
    pub to_place: bool,
    /// Not saved: a stride due that [`Mover::step_around`] takes.
    pub due: Option<f32>,
}

impl Avoid {
    /// A new leg (`0x563ea0`, `0x5b8963`).
    pub fn reset(&mut self) {
        (self.on, self.tries, self.seen, self.heading) = (false, 0, None, None);
    }

    fn fail(&mut self) {
        self.tries += 1;
    }

    /// False where the leg has been before (`0x563ed0`).
    fn new_ground(&mut self, p: Vec2) -> bool {
        if let Some((lo, hi)) = self.seen
            && p.0 >= lo.0 && p.0 <= hi.0 && p.1 >= lo.1 && p.1 <= hi.1
        {
            return false;
        }
        let (lo, hi) = self.seen.unwrap_or((p, p));
        self.seen = Some((
            (lo.0.min(p.0 - SEEN), lo.1.min(p.1 - SEEN)),
            (hi.0.max(p.0 + SEEN), hi.1.max(p.1 + SEEN)),
        ));
        self.tries = 0;
        true
    }
}

impl Mover {
    /// The stride `d` that [`Mover::advance`] left to the walk around others. False: the walk is given up.
    pub fn step_around(&mut self, d: f32, area: &NavArea, half: Vec2) -> bool {
        let Some(&PathPoint { pos: target, .. }) = self.path.get(self.next) else { return true };
        let pos = self.pos;
        let to = sub(target, pos);
        let far = len(to);
        // [eng] Where he already touches a wall no stride is free: the planned path leads out.
        if far <= d || !area.point_free(pos, half) {
            self.advance_straight(d);
            return true;
        }
        let ahead = (to.0 / far, to.1 / far);
        let straight = (pos.0 + ahead.0 * d, pos.1 + ahead.1 * d);
        let radius = (RADIUS - SHRINK * f32::from(self.avoid.tries)).max(1.0);
        let reach = SIGHT + radius;
        let mut shapes: Vec<Shape> = self.avoid.around.iter().copied()
            .filter(|s| match s {
                Shape::Round(c) => {
                    (c.at.0 - straight.0).abs() <= reach
                        && (c.at.1 - straight.1).abs() <= reach
                        && dot(sub(c.at, pos), ahead) >= AHEAD
                }
                _ => true,
            })
            .collect();
        if !shapes.is_empty() {
            shapes.extend(Shape::walls(area, pos));
        }
        let mut new = straight;
        let mut bent = false;
        // The nearest to the line of the stride first, the line drawn anew after each (`0x562083..0x56259f`).
        loop {
            shapes.retain(|s| s.nearness(pos, new, radius) <= s.rim());
            let by = |k: &usize| shapes[*k].nearness(pos, new, radius);
            let Some(k) = (0..shapes.len()).min_by(|a, b| by(a).total_cmp(&by(b))) else { break };
            if let Some(p) = shapes.swap_remove(k).bend(pos, new, radius) {
                (new, bent) = (p, true);
            }
        }
        if !bent && (!self.avoid.on || area.segment_free(straight, target, half)) {
            (self.avoid.on, self.avoid.heading) = (false, None);
            self.advance_straight(d);
            return true;
        }
        self.avoid.on = true;
        let free = area.point_free(new, half) && area.segment_free(pos, new, half) && area.segment_free(new, target, half);
        if free && self.avoid.new_ground(new) {
            self.pos = new;
            self.avoid.heading = Some(crate::anim::dir_from_vector(new.0 - pos.0, new.1 - pos.1));
        } else {
            self.avoid.fail();
            self.avoid.heading = None;
            // Straight on, as far as the walls let him (`0x5631bd..0x563592`).
            let mut step = d;
            while step > 0.1 {
                let p = (pos.0 + ahead.0 * step, pos.1 + ahead.1 * step);
                if area.segment_free(pos, p, half) {
                    self.pos = p;
                    break;
                }
                step *= 0.8;
            }
        }
        // `0x560460`: a corner of the path is done as soon as the next leg is clear, the end when he is near.
        let link = self.path[self.next].link.is_some();
        let done = match self.path.get(self.next + 1) {
            Some(after) => !link && area.segment_free(self.pos, after.pos, half),
            None => self.avoid.tries > 0 && len(sub(target, self.pos)) < NEAR,
        };
        if done {
            self.avoid.reset();
            self.next += 1;
        }
        self.avoid.tries <= TRIES
    }
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    (a.0 - b.0, a.1 - b.1)
}

/// Unit normal of the line from `a` to `b`.
fn normal(a: Vec2, b: Vec2) -> Vec2 {
    let (d, l) = (sub(b, a), len(sub(b, a)).max(1e-6));
    (-d.1 / l, d.0 / l)
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

fn len(a: Vec2) -> f32 {
    a.0.hypot(a.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `0x520e10`: the bent stride keeps its length and side, ends at the core when it would enter it, and slides along
    /// the soft rim; outside the rim nothing changes.
    #[test]
    fn a_stride_bends_along_the_circle() {
        let c = Circle::new((0.0, 0.0), STANDING);
        let (pos, new) = ((-10.0, 1.0), (-6.0, 1.0));
        let p = c.bend(pos, new, RADIUS).unwrap();
        assert!((len(sub(p, pos)) - 4.0).abs() < 1e-3);
        assert!((len(p) - 8.0).abs() < 1e-3 && p.1 > 1.0, "{p:?}");
        let rim = c.bend((-19.0, 1.0), (-15.0, 1.0), RADIUS).unwrap();
        assert!(len(rim) > 15.0 && len(rim) < 19.0, "{rim:?}");
        assert_eq!(c.bend((-30.0, 1.0), (-26.0, 1.0), RADIUS), None);
    }

    /// `0x51ff60`, `0x520ce0`: a stride towards a side of the footprint ends at the walker's radius from it, one past a
    /// corner is bent around the corner, one inside or farther off than the soft band is let alone.
    #[test]
    fn a_stride_keeps_off_a_footprint() {
        for poly in [[(0.0, 0.0), (40.0, 0.0), (40.0, 20.0), (0.0, 20.0)], [(0.0, 20.0), (40.0, 20.0), (40.0, 0.0), (0.0, 0.0)]] {
            let bend = |pos, new| Shape::cart(&poly).iter().find_map(|s| s.bend(pos, new, RADIUS));
            let beside = bend((10.0, 25.0), (13.0, 22.0)).unwrap();
            assert!((beside.1 - 24.0).abs() < 1e-3 && beside.0 > 13.0, "{beside:?}");
            let corner = bend((45.0, 25.0), (42.0, 22.0)).unwrap();
            assert!((len(sub(corner, (40.0, 20.0))) - RADIUS).abs() < 1e-3, "{corner:?}");
            assert_eq!(bend((10.0, 40.0), (13.0, 37.0)), None);
            assert_eq!(bend((10.0, 10.0), (13.0, 12.0)), None);
        }
    }
}
