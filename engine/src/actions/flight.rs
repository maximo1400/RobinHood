//! Missile trajectories in (x, ground y, z). Screen y is ground y − z. Each segment lasts 4 ticks. A miss
//! continues past the aim point until impact. See notes/actions.md.
//! Launch and trajectory — FUN_0047bb60 FUN_004b4260 FUN_004b44b0 FUN_004b82e0
//! Aim points — [bin] FUN_004795f0 FUN_00479320 FUN_00479430 FUN_00478c20 FUN_004bb180
//! Range and obstacles — FUN_0047b8a0 FUN_004eff80 FUN_004f0fd0
//! Bounce and water — FUN_004f3510 FUN_004b6720
//! Collision — FUN_004b7b30 FUN_004b8000 0x4a68e0 FUN_004859b0 0x4a18c0 0x4a6450 0x4baa30

use super::*;
use crate::ai::perception::{Plane, Prism, point_in_poly};
use crate::formats::level::{WOAW_HAS_AREA, WOAW_PROJECTION, WOAW_SIGHT};

/// FUN_004b44b0
const MAX_STEPS: u64 = 50;
const GRAVITY: f32 = -16.02;
const G_DIRECT: f32 = 0.1;
const G_ARC: f32 = 0.9;
const ISO: f32 = 0.573_576_45;
/// Ground px around the shooter within which teammates let his arrow pass [eng, user choice].
const DODGE_RADIUS: f32 = 150.0;

/// The trajectory of a missile (`Projectile::flight`). It starts at `Projectile::from` and ends (wall
/// or ground) at `to` after `ticks` ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Flight {
    /// Velocity per half step (2 ticks).
    pub vel: (f32, f32, f32),
    pub g: f32,
    /// Arc shot (projectile flag `+0x160` clear).
    pub arc: bool,
    /// [eng]
    pub free: bool,
    pub steps: u64,
}

fn throw_anim(kind: Missile) -> Option<u16> {
    use Missile::*;
    Some(match kind {
        Apple => ids::THROW_APPLE,
        Stone => ids::CATAPULT,
        Purse => ids::THROW_PURSE,
        Net => ids::THROW_NET,
        Nest => ids::THROW_WASPS,
        Arrow | Coin => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Face {
    Ground,
    /// Side of an obstacle, with the edge normal in map units.
    Side(f32, f32),
    Top(P3),
    Bottom(P3),
    Air,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct End {
    at: P3,
    ticks: u64,
    step: u64,
    face: Face,
    obstacle: Option<usize>,
}

/// [`Scene::throw_preview`]: corners `(x, ground y, z)`; `warn`: the net would catch nobody.
#[derive(Debug, Clone, PartialEq)]
pub struct ThrowPreview {
    pub path: Vec<(f32, f32, f32)>,
    pub warn: bool,
}

enum Landing {
    Flying,
    Gone,
    Rest(P3),
}

type P3 = (f32, f32, f32);

fn sub(a: P3, b: P3) -> P3 {
    (a.0 - b.0, a.1 - b.1, a.2 - b.2)
}

fn len(v: P3) -> f32 {
    (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt()
}

fn lerp(a: P3, b: P3, t: f32) -> P3 {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

/// FUN_004b4260
fn solve(from: P3, to: P3, segs: u64, g: f32) -> P3 {
    let (d, k) = (sub(to, from), 0.5 / segs as f32);
    (d.0 * k, d.1 * k, d.2 * k - 0.5 * (segs - 1) as f32 * g)
}

impl Flight {
    fn new(vel: P3, gravity: f32) -> Flight {
        Flight { vel, g: gravity * GRAVITY, arc: false, free: false, steps: 0 }
    }

    /// A straight flight, for tests.
    #[cfg(test)]
    pub(super) fn level(from: P3, to: P3, ticks: u64) -> Flight {
        let (d, k) = (sub(to, from), 0.5 * items::SEGMENT_TICKS as f32 / ticks as f32);
        Flight { vel: (d.0 * k, d.1 * k, d.2 * k), g: 0.0, arc: false, free: true, steps: 0 }
    }

    /// Position at the start of step `n`, without obstacles.
    fn node(&self, from: P3, n: u64) -> P3 {
        let n = n as f32;
        (from.0 + 2.0 * n * self.vel.0, from.1 + 2.0 * n * self.vel.1, from.2 + 2.0 * n * self.vel.2 + self.g * n * (n - 1.0))
    }

    /// Position `t` ticks after the shot for a flight of `ticks` ticks ending at `to`.
    pub fn at(&self, from: P3, to: P3, ticks: u64, t: u64) -> P3 {
        if t >= ticks {
            return to;
        }
        let last = ticks.saturating_sub(1) / items::SEGMENT_TICKS;
        let n = t / items::SEGMENT_TICKS;
        let k = (t % items::SEGMENT_TICKS) as f32;
        let a = self.node(from, n);
        if n == last {
            lerp(a, to, k / (ticks - n * items::SEGMENT_TICKS) as f32)
        } else {
            lerp(a, self.node(from, n + 1), k / items::SEGMENT_TICKS as f32)
        }
    }

    /// Trajectory segment displacement `(dx, dy, dz)` at elapsed tick `t` (`FUN_004a66f0`:
    /// `next_node - cur_pos`) **[bin]**.
    pub fn segment_dir(&self, from: P3, to: P3, ticks: u64, t: u64) -> P3 {
        let last = ticks.saturating_sub(1) / items::SEGMENT_TICKS;
        let clamped = t.min(ticks.saturating_sub(1));
        let n = clamped / items::SEGMENT_TICKS;
        let a = self.node(from, n);
        let b = if n == last { to } else { self.node(from, n + 1) };
        sub(b, a)
    }
}

/// Once landed (`p.landed.is_some()`), the arrow keeps its impact direction and pitch instead of rotating.
/// FUN_004a66f0 FUN_004a6cb0 0x4a6da5..0x4a6dc8 [bin] 0x4a6da5
pub(super) fn arrow_pose(p: &Projectile, now: u64) -> (u8, usize) {
    let eval = p.landed.unwrap_or(now);
    let (dx, dy, dz) = match p.flight {
        Some(f) => f.segment_dir(p.from, p.to, p.ticks, eval.saturating_sub(p.start)),
        None => {
            let t = eval.min(p.start + p.ticks.saturating_sub(1));
            let (x, y, z) = Scene::arrow_at(p, t);
            let (x2, y2, z2) = Scene::arrow_at(p, t + 1);
            (x2 - x, y2 - y, z2 - z)
        }
    };
    let horiz = dx.hypot(dy);
    let dir = if horiz > 1e-4 {
        dir_from_vector(dx, dy)
    } else {
        dir_from_vector(p.to.0 - p.from.0, p.to.1 - p.from.1)
    };
    let mut deg = (dz.abs().atan2(horiz).to_degrees() as i32).min(60);
    if dz < 0.0 {
        deg = -deg;
    }
    let frame = (4 + ((f64::from(deg) * (1.0 / 15.0) + 0.5) as i32)).clamp(0, 8) as usize;
    (dir, frame)
}

/// `Projectile::peak` of a spent arrow (`+0x161`).
const TUMBLING: f32 = -1.0;

/// Heading and pitch frame of a spent arrow: it turns by -2/16 a tick with a random frame 3..5 (`0x4a6d0a..0x4a6d6c`) [bin].
pub(super) fn tumble(p: &Projectile, now: u64) -> Option<(u8, usize)> {
    let v = p.flight.filter(|_| p.peak == TUMBLING)?.vel;
    let n = now.saturating_sub(p.start);
    let flat = if v.2 < 0.0 { 1.0 } else { 3.0 };
    let dir = (i64::from(dir_from_vector(v.0, v.1 * flat)) - 2 * n as i64).rem_euclid(16) as u8;
    Some((dir, 3 + (n * 7 % 3) as usize))
}

/// FUN_004f0fd0 FUN_004f3510
fn prism_hit(p: &Prism, a: P3, b: P3) -> Option<(f32, Face)> {
    let n = p.ground.len();
    if n < 3 || !p.blocks([a.0, a.1, a.2], [b.0, b.1, b.2]) {
        return None;
    }
    let d = sub(b, a);
    let mut best: Option<(f32, Face)> = None;
    let mut meet = |t: f32, f: Face| {
        if best.is_none_or(|b| t < b.0) {
            best = Some((t, f));
        }
    };
    for i in 0..n {
        let (q, r) = (p.ground[i], p.ground[(i + 1) % n]);
        let e = (r.0 - q.0, r.1 - q.1);
        let den = d.0 * e.1 - d.1 * e.0;
        if den == 0.0 {
            continue;
        }
        let w = (q.0 - a.0, q.1 - a.1);
        let (t, u) = ((w.0 * e.1 - w.1 * e.0) / den, (w.0 * d.1 - w.1 * d.0) / den);
        if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
            continue;
        }
        let c = lerp(a, b, t);
        if c.2 <= p.top.at(c.0, c.1) && (p.flat || p.bottom.at(c.0, c.1) <= c.2) {
            meet(t, Face::Side(e.1, -e.0));
        }
    }
    let mut plane = |pl: &Plane, face: fn(P3) -> Face| {
        let (fa, fb) = (a.2 - pl.at(a.0, a.1), b.2 - pl.at(b.0, b.1));
        if (fa > 0.0) != (fb > 0.0) {
            let t = fa / (fa - fb);
            let c = lerp(a, b, t);
            if point_in_poly((c.0, c.1), &p.ground) {
                meet(t, face((-pl.p, -pl.q, 1.0)));
            }
        }
    };
    plane(&p.top, Face::Top);
    if !p.flat {
        plane(&p.bottom, Face::Bottom);
    }
    best
}

impl Scene {
    pub(super) fn flight_ground(&self, p: (f32, f32), area: Option<usize>) -> P3 {
        let q = self.ai.lift_in(area, p);
        (q[0], q[1], q[2])
    }

    pub fn foot3(&self, i: usize) -> P3 {
        let p = self.feet_of(i);
        let area = self.sprites.get(i).and_then(|s| s.motion.as_deref()).and_then(|m| {
            m.area.or_else(|| self.nav.as_ref()?.locate(p, Some(m.layer)))
        });
        self.flight_ground(p, area)
    }

    fn posture_height(&self, i: usize, h: [f32; 5]) -> f32 {
        let npc = self.actions.npcs.get(&i);
        if self.is_down(i) || self.hero_netted(i) || npc.is_some_and(|n| n.netted.is_some() || n.tied) {
            h[0]
        } else if self.on_legup_hands(i) {
            h[4]
        } else if self.crouched_any(i) {
            h[1]
        } else if npc.is_some_and(|n| n.rider) {
            h[3]
        } else {
            h[2]
        }
    }

    /// FUN_00479320 [bin]
    pub(super) fn arrow_aim(&self, i: usize) -> P3 {
        let p = self.foot3(i);
        (p.0, p.1, p.2 + self.posture_height(i, [5.0, 10.0, 25.0, 30.0, 65.0]))
    }

    /// FUN_00478c20 [bin] [eng]
    pub(super) fn throw_aim_height(&self, i: usize) -> f32 {
        self.posture_height(i, [5.0, 25.0, 45.0, 60.0, 85.0])
    }

    /// FUN_004795f0 [bin]
    fn bow_point(&self, i: usize, anim: u16, dir: u8) -> P3 {
        let p = self.foot3(i);
        let obj = self.sprites[i].object();
        let o = AnimTable::new(obj)
            .group(obj, anim, dir)
            .map(|g| obj.groups[g].point)
            .filter(|&q| q != (0, 0))
            .map_or((0.0, 0.0), |q| (q.0 as f32 - obj.anchor.0 as f32, q.1 as f32 - obj.anchor.1 as f32));
        let up = if anim == ids::BOW_SHOOT_ARC { 50.0 } else { 40.0 };
        // Bent over the parapet the bow is 20 px out in front of the wall (`0x41a00000`).
        let out = if anim == ids::BOW_SHOOT_DOWN { items::dir_offset(dir, 20.0) } else { (0.0, 0.0) };
        (p.0 + o.0 + out.0, p.1 + o.1 + out.1, p.2 + up)
    }

    pub(crate) fn facing_to(&self, i: usize, t: usize) -> u8 {
        let (a, b) = (self.feet_of(i), self.feet_of(t));
        if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
            sprite_dir(&self.sprites[i])
        } else {
            dir_from_vector(b.0 - a.0, b.1 - a.1)
        }
    }

    /// FUN_004eef30
    fn obstacles(&self, flags: u32, mut f: impl FnMut(Option<usize>, &Prism)) {
        let ai = &self.ai;
        let patched = ai.prisms.len() == self.level.obstacles.len();
        for (k, p) in ai.prisms.iter().enumerate() {
            if p.flags & flags == flags && (!patched || self.world.patches.is_obstacle_enabled(k)) {
                f(patched.then_some(k), p);
            }
        }
        for o in self.world.carts.sight_obstacles() {
            f(None, &Prism::new(&o));
        }
    }

    /// FUN_004eff80
    pub(super) fn line_blocked(&self, a: P3, b: P3) -> bool {
        let mut blocked = (a.2 < 0.0) != (b.2 < 0.0);
        self.obstacles(WOAW_PROJECTION, |_, p| blocked |= p.blocks([a.0, a.1, a.2], [b.0, b.1, b.2]));
        blocked
    }

    /// FUN_004bb820 [bin]
    pub(crate) fn target_foot(&self, t: usize) -> P3 {
        let p = self.sprites[t].pos;
        let p = (p.0 as f32, p.1 as f32);
        let Some(x) = self.world.targets.target_of_sprite(t).map(|k| &self.world.targets.targets[k]) else {
            return (p.0, p.1, 0.0);
        };
        if x.z >= 0 {
            return (p.0, p.1 + f32::from(x.z), f32::from(x.z));
        }
        match usize::try_from(x.sight_area).ok().and_then(|k| self.ai.prisms.get(k)) {
            Some(prism) => {
                let q = prism.lift(p);
                (q[0], q[1], q[2])
            }
            None => (p.0, p.1, 0.0),
        }
    }

    /// FUN_004bb180 [bin]
    pub(super) fn target_aim(&self, t: usize) -> P3 {
        let p = self.target_foot(t);
        let half = crate::scene::sprite_rect_at(&self.sprites[t], &self.frame_sizes, self.actions.now).map_or(0.0, |r| r.3 / 2.0);
        (p.0, p.1, p.2 + half)
    }

    pub(super) fn is_boom(&self, t: usize) -> bool {
        self.sprites.get(t).is_some_and(|s| s.kind == SpriteKind::Target)
    }

    /// FUN_0047b8a0
    pub(super) fn range_point(&self, t: usize) -> P3 {
        if self.is_boom(t) { self.target_foot(t) } else { self.arrow_aim(t) }
    }

    /// FUN_0047b8a0 [bin]
    pub(super) fn shoots_arc(&self, i: usize, t: usize) -> bool {
        if !AnimTable::new(self.sprites[i].object()).has(ids::BOW_SHOOT_ARC) {
            return false;
        }
        let boom = self.is_boom(t);
        let to = if boom { self.target_aim(t) } else { self.arrow_aim(t) };
        let from = self.bow_point(i, ids::BOW_SHOOT, self.facing_to(i, t));
        if self.ranged_profile_of(i).is_some_and(|r| len(sub(to, from)) > f32::from(r.direct_range)) {
            return true;
        }
        if boom && self.level.forest {
            return false;
        }
        let mut blocked = false;
        self.obstacles(WOAW_SIGHT | WOAW_PROJECTION, |_, p| {
            blocked |= p.blocks([from.0, from.1, from.2], [to.0, to.1, to.2 + 1.0]);
        });
        blocked
    }

    /// Velocity of character `t`, px per tick (world position `+0x138`).
    fn velocity(&self, t: usize) -> (f32, f32) {
        match self.actions.npcs.get(&t) {
            Some(n) => n.vel,
            None => self.actions.hero_track.get(&t).map_or((0.0, 0.0), |h| h.1),
        }
    }

    pub(super) fn track_heroes(&mut self, heroes: &[usize]) {
        for &h in heroes {
            let p = self.feet_of(h);
            let e = self.actions.hero_track.entry(h).or_insert((p, (0.0, 0.0)));
            let v = (p.0 - e.0.0, p.1 - e.0.1);
            *e = (p, if v.0.abs() + v.1.abs() < 40.0 { v } else { (0.0, 0.0) });
        }
    }

    /// Trajectory of an arrow from `i` at sprite `t` (`FUN_0047bb60`): `(flight, from, to, ticks)`.
    /// A `BOOM` target gets no lead and no miss scatter.
    pub(super) fn arrow_path(&mut self, i: usize, t: usize) -> (Flight, P3, P3, u64) {
        let arc = self.sprites[i].anim == ids::BOW_SHOOT_ARC;
        let anim = match self.sprites[i].anim {
            a @ (ids::BOW_SHOOT_ARC | ids::BOW_SHOOT_DOWN) => a,
            _ => ids::BOW_SHOOT,
        };
        let from = self.bow_point(i, anim, sprite_dir(&self.sprites[i]));
        let boom = self.is_boom(t);
        let to = if boom { self.target_aim(t) } else { self.arrow_aim(t) };
        let dist = len(sub(to, from));
        let segs = stats::arrow_flight(dist, arc).0 / items::SEGMENT_TICKS;
        let mut f = Flight::new((0.0, 0.0, 0.0), if arc { G_ARC } else { G_DIRECT });
        (f.arc, f.free) = (arc, boom && self.level.forest);
        f.vel = solve(from, to, segs, f.g);
        if !boom {
            let (lead, j) = (self.velocity(t), self.arrow_scatter(i, dist));
            f.vel = (f.vel.0 + 2.0 * lead.0 + j.0, f.vel.1 + 2.0 * lead.1 + j.1, f.vel.2 + j.2);
        }
        let end = self.flight_end(&f, from);
        (f, from, end.at, end.ticks)
    }

    pub(super) fn ground_point(&self, at: (f32, f32)) -> P3 {
        let area = self.nav.as_ref().and_then(|nv| nv.locate(at, None));
        self.flight_ground(at, area)
    }

    /// FUN_00479430 [bin]
    fn throw_point(&self, i: usize, kind: Missile, dir: u8) -> P3 {
        let p = self.foot3(i);
        let obj = self.sprites[i].object();
        let o = throw_anim(kind)
            .and_then(|a| AnimTable::new(obj).group(obj, a, dir))
            .map(|g| obj.groups[g].point)
            .filter(|&q| q != (0, 0))
            .map_or((0.0, 0.0), |q| (q.0 as f32 - obj.anchor.0 as f32, q.1 as f32 - obj.anchor.1 as f32));
        (p.0 + o.0, p.1 + o.1, p.2 + 25.0)
    }

    /// Trajectory of a throw by `h` at sprite `target`, or at map point `at` when it is `usize::MAX`:
    /// `(flight, from, end point, ticks)`.
    pub(super) fn throw_path(&self, h: usize, kind: Missile, target: usize, at: (f32, f32)) -> (Flight, P3, P3, u64) {
        let goal = if target == usize::MAX { at } else { self.feet_of(target) };
        let me = self.feet_of(h);
        let dir = if (me.0 - goal.0).abs() + (me.1 - goal.1).abs() < 1.0 {
            sprite_dir(&self.sprites[h])
        } else {
            dir_from_vector(goal.0 - me.0, goal.1 - me.1)
        };
        let from = self.throw_point(h, kind, dir);
        let (to, lead) = if target == usize::MAX {
            (self.ground_point(at), (0.0, 0.0))
        } else if self.is_boom(target) {
            (self.target_aim(target), (0.0, 0.0))
        } else {
            let p = self.foot3(target);
            // 0x49ece0 0x49eeb0 [bin]
            let lead = if self.actions.npcs.contains_key(&target) { self.velocity(target) } else { (0.0, 0.0) };
            ((p.0, p.1, p.2 + self.throw_aim_height(target)), lead)
        };
        self.missile_path(kind, from, to, lead)
    }

    /// Trajectory of a thrown missile between two world points: `(flight, from, end point, ticks)`.
    pub(super) fn missile_path(&self, kind: Missile, from: P3, to: P3, lead: (f32, f32)) -> (Flight, P3, P3, u64) {
        let (segs, gravity) = items::flight(kind);
        let mut f = Flight::new((0.0, 0.0, 0.0), gravity);
        f.vel = solve(from, to, segs, f.g);
        (f.vel.0, f.vel.1) = (f.vel.0 + 2.0 * lead.0, f.vel.1 + 2.0 * lead.1);
        let end = self.flight_end(&f, from);
        (f, from, end.at, end.ticks)
    }

    /// FUN_004b44b0 [bin]
    fn flight_end(&self, f: &Flight, from: P3) -> End {
        let steps = MAX_STEPS.saturating_sub(f.steps);
        for n in 0..steps {
            let (a, b) = (f.node(from, n), f.node(from, n + 1));
            let mut hit = (a.2 >= 0.0 && b.2 < 0.0).then(|| (a.2 / (a.2 - b.2), Face::Ground, None));
            if !f.free {
                self.obstacles(WOAW_PROJECTION, |k, p| {
                    if let Some((t, face)) = prism_hit(p, a, b)
                        && hit.is_none_or(|h| t < h.0)
                    {
                        hit = Some((t, face, k));
                    }
                });
            }
            if let Some((t, face, obstacle)) = hit {
                let last = ((t * items::SEGMENT_TICKS as f32) as u64).max(1);
                return End { at: lerp(a, b, t), ticks: n * items::SEGMENT_TICKS + last, step: n, face, obstacle };
            }
        }
        let at = f.node(from, steps);
        End { at, ticks: steps * items::SEGMENT_TICKS, step: steps, face: Face::Air, obstacle: None }
    }

    /// FUN_004b6720 [bin]
    fn landing_material(&self, end: &End) -> u8 {
        let lost = |m: u8| m == 5 || m == 8;
        let p = (end.at.0, end.at.1 - end.at.2);
        match (end.face, end.obstacle) {
            (Face::Air, _) => 0,
            (Face::Ground, _) => self.ai.materials.find(p, |k, m| lost(m) && !self.level.obstacles.iter().any(|o| o.areas.contains(&(k as u16)))),
            (_, Some(k)) => self.ai.materials.find(p, |z, m| lost(m) && self.level.obstacles[k].areas.contains(&(z as u16))),
            (_, None) => 0,
        }
    }

    /// FUN_004b44b0 [bin]
    fn bounce(&self, kind: Missile, f: &Flight, end: &End) -> Option<(Flight, P3)> {
        let (h, k) = match kind {
            Missile::Net => (0.1, 0.1),
            Missile::Nest => (0.3, 0.33),
            _ => return None,
        };
        let v = (f.vel.0, f.vel.1, f.vel.2 + end.step as f32 * f.g);
        let reflect = |n: P3| {
            let l = len(n).max(1e-6);
            let n = (n.0 / l, n.1 / l, n.2 / l);
            let d = 2.0 * (v.0 * n.0 + v.1 * n.1 + v.2 * n.2);
            (v.0 - d * n.0, v.1 - d * n.1, v.2 - d * n.2)
        };
        let vel = match end.face {
            Face::Air => return None,
            Face::Ground => (v.0 * h, v.1 * h, -v.2 * k),
            Face::Side(x, y) => {
                let l = (x * Y_STRETCH).hypot(y).max(1e-6);
                let n = (x * Y_STRETCH / l, y / l);
                let d = 2.0 * (v.0 * n.0 + v.1 * n.1);
                ((v.0 - d * n.0) * h, (v.1 - d * n.1) * h * ISO, v.2)
            }
            Face::Top(n) | Face::Bottom(n) => {
                let r = reflect((n.0 * Y_STRETCH, n.1, n.2 * Y_STRETCH));
                (r.0 * h, r.1 * h * ISO, r.2 * k)
            }
        };
        let rest = match end.face {
            Face::Ground => vel.2 + f.g <= 0.0,
            Face::Top(_) => len(vel) < 5.0,
            _ => false,
        };
        let steps = f.steps + end.step + 1;
        if rest || steps >= MAX_STEPS {
            return None;
        }
        // A hair off the surface, on the side it came from: the next step must not meet it again.
        let l = len(v).max(1e-6);
        let off = 0.05 / l;
        let from = (end.at.0 - v.0 * off, end.at.1 - v.1 * off, (end.at.2 - v.2 * off).max(0.0));
        Some((Flight { vel, steps, ..*f }, from))
    }

    /// Whether a purse thrown by `h` at `at` comes to rest on a walk area: one of the ground layer, or
    /// one of the obstacle it falls on; an obstacle without any (`+0x00` bit 2: walls, roofs) loses it.
    /// Reject purses landing outside a walk area (trajectory end layer `+0xde == -1`, set at `FUN_004b44b0`, in
    /// `FUN_004dd410`) [bin].
    pub(super) fn purse_lands(&self, h: usize, at: (f32, f32)) -> bool {
        let (f, from, ..) = self.throw_path(h, Missile::Purse, usize::MAX, at);
        let end = self.flight_end(&f, from);
        let p = (end.at.0, end.at.1 - end.at.2);
        if self.landing_material(&end) != 0 {
            return false;
        }
        match (end.face, end.obstacle) {
            (Face::Ground, None) => self.nav.as_ref().is_none_or(|n| n.areas_at(p).iter().any(|&a| n.areas[a].layer == 0)),
            (Face::Top(_), Some(k)) => {
                self.ai.prisms.get(k).is_some_and(|o| o.flags & WOAW_HAS_AREA != 0)
                    && self.nav.as_ref().is_none_or(|n| {
                        n.areas_at(p).iter().any(|&a| self.ai.area_prism.get(&a).is_some_and(|ks| ks.contains(&k)))
                    })
            }
            _ => false,
        }
    }

    /// Whether a net coming to rest at `at` falls crumpled and catches nobody (`FUN_004b1730`, flag `+0x1c4`, set at
    /// the throw `0x49f475`): off the walk areas, on a slope (normal z ≤ 0.87), or with a wall or an edge within
    /// 40 px, looked for in 8 directions 20 px above the ground and 40 px below it [bin].
    pub(super) fn net_crumples(&self, at: P3) -> bool {
        const REACH: f32 = 40.0;
        const ABOVE: f32 = 20.0;
        const BELOW: f32 = 40.0;
        let mut under: Option<(usize, Plane)> = None;
        if at.2 > 0.0 {
            self.obstacles(WOAW_PROJECTION, |k, o| {
                if let Some(k) = k
                    && (o.top.at(at.0, at.1) - at.2).abs() < 1.0
                    && point_in_poly((at.0, at.1), &o.ground)
                {
                    under = Some((k, o.top));
                }
            });
        }
        if let Some(n) = self.nav.as_ref() {
            let areas = n.areas_at((at.0, at.1 - at.2));
            let on_area = match under {
                Some((k, _)) => areas.iter().any(|a| self.ai.area_prism.get(a).is_some_and(|ks| ks.contains(&k))),
                None => areas.iter().any(|&a| n.areas[a].layer == 0),
            };
            if !on_area {
                return true;
            }
        }
        let top = under.map_or(Plane { p: 0.0, q: 0.0, r: 0.0 }, |u| u.1);
        if 1.0 / len((top.p, top.q, 1.0)) <= 0.87 {
            return true;
        }
        let centre = (at.0, at.1, at.2 + ABOVE);
        (0..8).any(|k| {
            let (sin, cos) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            // The point of the plane drawn at that place of the screen.
            let (x, y) = (at.0 + REACH * cos, at.1 + REACH * sin - at.2);
            let z = (top.p * x + top.q * y + top.r) / (1.0 - top.q);
            let up = (x, y + z, z + ABOVE);
            self.line_blocked(centre, up) || !self.line_blocked(up, (x, y + z, z - BELOW))
        })
    }

    /// The arc shown while `h` aims `order` at character or target `target`, or at map point `at`: its corners on
    /// the map with bounces (`FUN_004d9770`), and whether the net would crumple, which only Easy tells
    /// (`0x4d9c1d`, `+0x471b`) [bin].
    pub fn throw_preview(&self, h: usize, order: Order, target: Option<usize>, at: (f32, f32)) -> Option<ThrowPreview> {
        let kind = match order {
            Order::ThrowApple => Missile::Apple,
            Order::Catapult => Missile::Stone,
            Order::ThrowPurse => Missile::Purse,
            Order::ThrowNet => Missile::Net,
            Order::ThrowWasps => Missile::Nest,
            _ => return None,
        };
        let (mut f, mut from, ..) = self.throw_path(h, kind, target.unwrap_or(usize::MAX), at);
        let mut path = vec![from];
        let rest = loop {
            let end = self.flight_end(&f, from);
            path.extend((1..=end.step).map(|n| f.node(from, n)));
            path.push(end.at);
            if self.landing_material(&end) != 0 {
                break None;
            }
            match self.bounce(kind, &f, &end) {
                Some(next) => (f, from) = next,
                None => break Some(end.at),
            }
        };
        let warn = kind == Missile::Net && self.difficulty() == 0 && rest.is_none_or(|p| self.net_crumples(p));
        Some(ThrowPreview { path, warn })
    }

    fn floor_under(&self, p: P3) -> (f32, f32) {
        let mut z = 0.0f32;
        self.obstacles(WOAW_PROJECTION, |_, o| {
            let top = o.top.at(p.0, p.1);
            if top <= p.2 + 1.0 && top > z && point_in_poly((p.0, p.1), &o.ground) {
                z = top;
            }
        });
        (p.0, p.1 - z)
    }

    /// Whether characters `a` and `b` are on the same side (`vfunc +0x130`).
    fn same_side(&self, a: usize, b: usize) -> bool {
        self.is_hostile_npc(a) == self.is_hostile_npc(b)
    }

    fn is_civilian(&self, i: usize) -> bool {
        self.actions.npcs.get(&i).is_some_and(|n| n.is_civilian)
    }

    fn on_line(a: P3, b: P3, at: P3) -> Option<f32> {
        let (d, w) = (sub(b, a), sub(at, a));
        let step = len(d);
        if step == 0.0 {
            return None;
        }
        let along = (w.0 * d.0 + w.1 * d.1 + w.2 * d.2) / step;
        let off = (len(w).powi(2) - along * along).max(0.0).sqrt();
        (off <= ARROW_HIT_RADIUS && len(w) <= step).then_some(len(w))
    }

    /// FUN_004b8000 [bin]
    fn target_met(&self, kind: Missile, a: P3, b: P3) -> Option<usize> {
        let mask = match kind {
            Missile::Arrow => crate::world::TARGET_FLAG_ARROW,
            Missile::Apple => crate::world::TARGET_FLAG_APPLE,
            Missile::Stone => crate::world::TARGET_FLAG_STONE,
            _ => return None,
        };
        self.world
            .targets
            .targets
            .iter()
            .filter(|t| t.active && t.flags & mask != 0)
            .filter_map(|t| t.sprite.filter(|&s| !self.sprites[s].hidden))
            .find(|&s| Self::on_line(a, b, self.target_aim(s)).is_some())
    }

    /// [bin] [eng, user choice]
    fn lets_arrow_pass(&self, p: &Projectile, v: usize) -> bool {
        p.kind == Missile::Arrow
            && v != p.target
            && !self.is_hostile_npc(v)
            && !self.is_civilian(v)
            && ground_dist(p.origin.0, self.feet_of(v)) <= DODGE_RADIUS
    }

    /// FUN_004b7b30 [bin] [eng]
    fn missile_victims(&self, p: &Projectile, a: P3, b: P3) -> Vec<usize> {
        if !matches!(p.kind, Missile::Arrow | Missile::Apple | Missile::Stone) {
            return Vec::new();
        }
        let pc = self.actions.heroes.contains_key(&p.shooter);
        let mut met: Vec<(bool, f32, usize)> = self
            .actions
            .npcs
            .keys()
            .chain(self.actions.heroes.keys())
            .copied()
            .filter(|&v| {
                let Some(s) = self.sprites.get(v) else { return false };
                v != p.shooter
                    && !s.hidden
                    && !self.is_down(v)
                    && !self.hero_netted(v)
                    && self.actions.npcs.get(&v).is_none_or(|n| n.netted.is_none() && n.carried_by.is_none())
                    && (pc || (!self.is_civilian(v) && !self.same_side(p.shooter, v)))
                    // A PC's missile passes a PC behind a raised shield (`+0x144` 0xc..0xe).
                    && !(pc && self.actions.heroes.contains_key(&v) && self.shield_raised(v))
                    && !(pc && self.lets_arrow_pass(p, v))
            })
            .filter_map(|v| {
                // FUN_00478c20
                let mut at = self.arrow_aim(v);
                if p.kind == Missile::Stone {
                    at.2 = self.foot3(v).2 + self.throw_aim_height(v);
                }
                Self::on_line(a, b, at).map(|d| (v != p.target, d, v))
            })
            .collect();
        met.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)));
        met.into_iter().map(|x| x.2).collect()
    }

    /// FUN_004b82e0 [bin]
    pub(super) fn step_flight(&mut self, i: usize, tick: u64, blocked: bool) -> bool {
        let p = self.actions.projectiles[i];
        let (a, cur) = (Self::arrow_at(&p, tick.saturating_sub(1).max(p.start)), Self::arrow_at(&p, tick));
        let tests = tick > p.start && !blocked && p.peak != TUMBLING;
        let met = if tests { self.missile_victims(&p, a, cur) } else { Vec::new() };
        if p.kind == Missile::Arrow {
            return self.step_arrow(i, tick, a, cur, met);
        }
        let boom = if tests { self.target_met(p.kind, a, cur) } else { None };
        let victim = met.into_iter().next();
        if victim.or(boom).is_some() {
            // FUN_004b82e0
            self.actions.projectiles.remove(i);
            match victim {
                Some(v) => self.missile_hits(&p, v),
                None => self.missile_hits_target(&p, boom.unwrap()),
            }
            self.break_missile(&p, a);
            return true;
        }
        if tick < p.start + p.ticks {
            self.place_missile(&p, tick);
            return false;
        }
        match self.missile_ends(i, tick) {
            Landing::Flying => false,
            Landing::Gone => {
                self.release_prop(p.sprite);
                self.actions.projectiles.remove(i);
                true
            }
            Landing::Rest(at) => {
                self.actions.projectiles.remove(i);
                self.missile_landed(&p, at);
                true
            }
        }
    }

    fn missile_ends(&mut self, i: usize, tick: u64) -> Landing {
        let p = self.actions.projectiles[i];
        let Some(f) = p.flight else { return Landing::Rest(p.to) };
        let end = self.flight_end(&f, p.from);
        match self.landing_material(&end) {
            0 => {}
            m => {
                if m == 5 {
                    let pos = (end.at.0, end.at.1 - end.at.2);
                    self.actions.push(ActionEvent::Splash { tick, pos });
                    // FUN_0048cca0 [bin]
                    self.actions.noise_typed(pos, end.at.2, NoiseKind::ArrowImpact, 300.0, noise_type::PROJECTILE_IMPACT, p.shooter);
                }
                return Landing::Gone;
            }
        }
        if let Some((f, from)) = self.bounce(p.kind, &f, &end) {
            let next = self.flight_end(&f, from);
            let q = &mut self.actions.projectiles[i];
            (q.flight, q.from, q.to, q.start, q.ticks) = (Some(f), from, next.at, tick, next.ticks);
            let q = *q;
            self.place_missile(&q, tick);
            return Landing::Flying;
        }
        let z = if end.face == Face::Ground { 0.0 } else { end.at.2 };
        Landing::Rest((end.at.0, end.at.1, z))
    }

    /// One tick of an arrow that met `met` between `a` and `cur`. True when projectile `i` was removed.
    fn step_arrow(&mut self, i: usize, tick: u64, a: P3, cur: P3, met: Vec<usize>) -> bool {
        let p = self.actions.projectiles[i];
        if let Some((v, hit)) = met.into_iter().find_map(|v| Some((v, self.arrow_strikes(&p, v)?))) {
            let at = self.feet_of(v);
            if hit {
                self.actions.push(ActionEvent::ArrowLanded { tick, pos: at, hit: Some(v) });
                self.actions.stimuli.arrow_hits.push(super::ArrowHit { victim: v, shooter: p.shooter, from: p.origin.0, layer: p.origin.1 });
                let health = self.arrow_damage(p.shooter, p.flight.is_some_and(|f| f.arc));
                self.on_hit(v, Some(p.shooter), Hit { health, ko: 0 });
                // 0x473995..0x4739af 0x470160 [bin]
                if self.health_of(v).is_some_and(|hp| hp <= 0) {
                    self.actions.add_experience(p.shooter, 1, stats::ARROW_KILL_XP);
                }
                // 0x4739cb..0x4739e4 [bin]
                self.face_dir(v, dir_from_vector(p.from.0 - p.to.0, p.from.1 - p.to.1));
                if let Some(s) = self.sprites.get_mut(p.sprite) {
                    s.hidden = true;
                }
                self.actions.projectiles.remove(i);
                return true;
            }
            self.arrow_spent(i, tick, cur, false);
            return false;
        }
        if tick > p.start
            && p.peak != TUMBLING
            && let Some(t) = self.target_met(Missile::Arrow, a, cur)
        {
            // No landing noise: `0x4b859f` skips the vfunc `+0x80` [bin].
            self.actions.push(ActionEvent::ArrowLanded { tick, pos: self.feet_of(t), hit: Some(t) });
            self.actions.target_arrow_hits.push((t, p.shooter));
            self.stop_arrow(i, tick, cur);
            return false;
        }
        if tick >= p.start + p.ticks {
            if let Landing::Gone = self.missile_ends(i, tick) {
                if let Some(s) = self.sprites.get_mut(p.sprite) {
                    s.hidden = true;
                }
                self.actions.projectiles.remove(i);
                return true;
            }
            let pos = self.floor_under(p.to);
            let z = (p.to.1 - pos.1).max(0.0);
            self.actions.push(ActionEvent::ArrowLanded { tick, pos, hit: None });
            self.actions.noise(pos, z, NoiseKind::ArrowImpact, p.shooter);
            self.stop_arrow(i, tick, p.to);
            return false;
        }
        self.place_arrow(&p, tick);
        false
    }

    fn stop_arrow(&mut self, i: usize, tick: u64, to: P3) {
        let q = &mut self.actions.projectiles[i];
        (q.to, q.landed) = (to, Some(tick));
        let q = *q;
        self.place_arrow(&q, tick);
    }

    /// `FUN_004a6b80`: a deflected arrow flies on harmlessly, back from a man (30 x 10 px a half step) or aside
    /// and down from a shield (30 x 30, -20) [bin].
    pub(super) fn arrow_spent(&mut self, i: usize, tick: u64, cur: P3, shield: bool) {
        let p = self.actions.projectiles[i];
        let turn = if shield { 4 } else { 8 };
        let a = f32::from((arrow_pose(&p, tick).0 + turn) & 15) * std::f32::consts::FRAC_PI_8;
        let (x, y) = (a.sin() * 30.0, -a.cos() * ISO);
        let vel = if shield { (x, y * 30.0, -20.0) } else { (x, y * 10.0, 0.0) };
        let f = Flight { arc: true, ..Flight::new(vel, G_ARC) };
        let end = self.flight_end(&f, cur);
        let q = &mut self.actions.projectiles[i];
        (q.flight, q.from, q.to, q.start, q.ticks, q.peak) = (Some(f), cur, end.at, tick, end.ticks, TUMBLING);
        let q = *q;
        self.place_arrow(&q, tick);
    }

    /// 0x4a68e0 [bin]
    fn arrow_strikes(&mut self, p: &Projectile, v: usize) -> Option<bool> {
        let n = self.actions.npcs.get(&v);
        if n.is_some_and(|n| n.armoured) {
            return None;
        }
        let civilian = self.is_civilian(v);
        let hard = self.actions.heroes.contains_key(&p.shooter) && self.actions.difficulty == 2;
        if !hard && (civilian || self.same_side(p.shooter, v)) {
            return (!civilian).then_some(false);
        }
        if civilian {
            return Some(true);
        }
        let aside = self.sword_of(v).map_or(0, |s| s.stone_dodge());
        Some(aside < self.actions.rand_mod(101))
    }

    /// 0x4502e0 [bin]
    fn arrow_damage(&self, shooter: usize, arc: bool) -> u16 {
        match self.ranged_profile_of(shooter) {
            Some(r) if arc && r.has_arc => r.damage(true),
            _ => self.arrow_damage_of(shooter),
        }
    }
}

#[cfg(test)]
#[path = "flight_tests.rs"]
mod tests;
