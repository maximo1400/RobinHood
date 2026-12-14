//! Flying missiles as Game.exe moves them: arrows (`FUN_0047bb60`) and everything thrown, with the
//! trajectory `FUN_004b4260` / `FUN_004b44b0` and the flight step `FUN_004b82e0` **[bin]** unless
//! marked.
//!
//! All points here are Game.exe's `(x, ground y, z)`: the sprite stands at screen `y − z`.
//!
//! * **Aim and launch points.** An arrow leaves from the bow group's `point` at feet + 40 (direct,
//!   anim 93) or + 50 (arc, anim 94) (`FUN_004795f0`); it aims at the target's feet + 25 (standing),
//!   30 (rider), 10 (crouched), 5 (lying, tied, netted), 65 (on Little John's hands)
//!   (`FUN_00479320`). Throws leave from the throw group's `point` at feet + 25 (`FUN_00479430`);
//!   apples and stones aim at 45 / 60 / 25 / 5 / 85 (`FUN_00478c20`), the rest at the ground point
//!   clicked. A `BOOM` target is aimed at half its frame height over its point (`FUN_004bb180`).
//! * **Range** (`FUN_0047b8a0`): see [`Scene::target_in_bow_range`]; throws [`Scene::in_throw_range`].
//! * **Direct or arc** (`FUN_0047b8a0`): an arc beyond the direct range, or whenever the straight line
//!   to the target (+ 1) is blocked by a sight-and-projection obstacle (`FUN_004eff80(…, 3)`; not
//!   tested for `BOOM` targets in the forest).
//! * **Flight** (`FUN_004b4260` / `FUN_004b44b0`): one straight segment per 4 ticks, `p += 2·v`, then
//!   `v.z −= 16.02 · g` with `g` = 0.1 (direct arrow, stone, coin), 0.9 (arc), 0.8 (apple), 0.2
//!   (purse), 0.6 (net), 0.5 (nest). A moving target is led by its current velocity. The flight does
//!   not stop at the aim point: it goes on until a projection obstacle or the ground (`FUN_004f0fd0`)
//!   ends it, so walls stop every missile and a miss can strike someone further on. Nobody refuses a
//!   throw because of a wall. Only a shot at a `BOOM` target in a forest level (projectile `+0x135`)
//!   goes through obstacles.
//! * **Bounces** (`FUN_004f3510`): nets and nests bounce off what they meet until they come to rest,
//!   the other missiles stop there ([`Scene::bounce`]).
//! * **Water** (`FUN_004b6720`): a missile that meets a `TEXT` zone of material 5 ends in a splash
//!   (effect 0xb, sound 0x1d6) and does nothing else; material 8 (a void) swallows it silently.
//! * **Who is hit** (`FUN_004b7b30`, every tick): anyone but the shooter, the lying, tied, netted and
//!   dead, whose aim point lies within 15 of the line flown and within one step ahead. A soldier's
//!   arrow ignores civilians and his own side. Purses, nets, nests and coins hit nobody.
//! * **`BOOM` targets hit** (`FUN_004b8000`): any active one with the missile's flag (arrow 1, stone
//!   0x20, apple 0x40), by the same test on its aim point, aimed at or not.
//! * **What an arrow does** (`0x4a68e0`): an armoured character (`vfunc 0xf8`) is flown through. An
//!   enemy (or anyone, for a PC's arrow on Hard, `FUN_004859b0`) is hit unless he turns the arrow
//!   aside, `rand() % 101 <= swordprofile +0x14` (`0x4a18c0`; 0 = no such chance): 100 for foot
//!   knights and riders, so arrows never hurt those. An own-side soldier or PC also stops the arrow
//!   unhurt; a civilian lets it pass. Apples (`0x4a6450`) and stones (`0x4baa30`) stop at anyone.

use super::*;
use crate::ai::perception::{Plane, Prism, point_in_poly};
use crate::formats::level::{WOAW_HAS_AREA, WOAW_PROJECTION, WOAW_SIGHT};

/// Steps `FUN_004b44b0` generates at most (`0x32`).
const MAX_STEPS: u64 = 50;
/// `v.z` change per step for solver gravity 1 (`2 · −8.01`).
const GRAVITY: f32 = -16.02;
/// Solver gravity of a direct and an arc arrow.
const G_DIRECT: f32 = 0.1;
const G_ARC: f32 = 0.9;
/// Ground px around the shooter within which teammates let his arrow pass [eng, user choice].
const DODGE_RADIUS: f32 = 150.0;

/// The trajectory of a missile (`Projectile::flight`). It starts at `Projectile::from` and ends (wall
/// or ground) at `to` after `ticks` ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Flight {
    /// Velocity per half step (2 ticks).
    pub vel: (f32, f32, f32),
    /// `v.z` change per step.
    pub g: f32,
    /// Arc shot (projectile flag `+0x160` clear).
    pub arc: bool,
    /// Forest shot at a `BOOM` target (`+0x135`): flies through obstacles (the engine still ends it
    /// on the ground **[eng]**).
    pub free: bool,
    /// Trajectory steps used up by earlier bounces (at most [`MAX_STEPS`] in all).
    pub steps: u64,
}

/// The animation of a throw.
fn throw_anim(kind: Missile) -> Option<u16> {
    Some(match kind {
        Missile::Apple => ids::THROW_APPLE,
        Missile::Stone => ids::CATAPULT,
        Missile::Purse => ids::THROW_PURSE,
        Missile::Net => ids::THROW_NET,
        Missile::Nest => ids::THROW_WASPS,
        Missile::Arrow | Missile::Coin => return None,
    })
}

/// What ended a trajectory.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Face {
    Ground,
    /// Side of an obstacle, with the edge normal in map units.
    Side(f32, f32),
    /// Top or bottom plane, with its normal.
    Top(P3),
    Bottom(P3),
    /// Out of steps in mid-air.
    Air,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct End {
    at: P3,
    ticks: u64,
    /// Full steps flown before the last one.
    step: u64,
    face: Face,
    /// Level obstacle met (`None` for the ground and for carts).
    obstacle: Option<usize>,
}

/// Where [`Scene::missile_ends`] leaves a missile at the end of a flight.
enum Landing {
    /// Bounced: goes on.
    Flying,
    /// Lost in water or a void.
    Gone,
    /// At rest at this world point.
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

/// Launch velocity reaching `to` from `from` in `segs` steps (`FUN_004b4260`): a single step flies
/// straight at the target, more make up for the fall.
fn solve(from: P3, to: P3, segs: u64, g: f32) -> P3 {
    let (d, k) = (sub(to, from), 0.5 / segs as f32);
    (d.0 * k, d.1 * k, d.2 * k - 0.5 * (segs - 1) as f32 * g)
}

impl Flight {
    fn new(vel: P3, gravity: f32) -> Flight {
        Flight { vel, g: gravity * GRAVITY, arc: false, free: false, steps: 0 }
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

/// Direction (`0..16`) and pitch frame (`0..=8`) of an arrow at `now` (`Game.exe` `FUN_004a66f0` +
/// `FUN_004a6cb0` `0x4a6da5..0x4a6dc8`) **[bin]**.
///
/// `ACCESSORIES_Arrow.rhs` (`anim 95`) stores 9 pitch frames per direction: `0` = −60° (pointing
/// down), `4` = 0° (level), `8` = +60° (pointing up). `FUN_004a66f0` measures `atan2(|dz|, hypot(dx,
/// dy))` in unstretched world units, clamps to `60°`, restores the sign of `dz`, and `0x4a6da5`
/// selects `4 + trunc(angle_deg * (1 / 15) + 0.5)`. Once landed (`p.landed.is_some()`), the arrow
/// keeps its impact direction and pitch instead of rotating.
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

/// [`Projectile::peak`] of an arrow somebody turned aside: after `landed` it still falls from `from` to `to`.
const TUMBLING: f32 = -1.0;
/// Ticks of that fall **[eng]**.
const TUMBLE_TICKS: u64 = 10;

/// Place, direction and pitch frame of a tumbling arrow (`0x4a6cb0`): it turns by −2 of 16 directions each
/// tick, with a pitch frame 3..=5 **[bin]** (random there, by the tick here). `None` for every other arrow.
pub(super) fn tumble(p: &Projectile, now: u64) -> Option<(P3, u8, usize)> {
    let landed = p.landed.filter(|_| p.peak == TUMBLING)?;
    let n = now.saturating_sub(landed).min(TUMBLE_TICKS);
    let f = n as f32 / TUMBLE_TICKS as f32;
    let lerp = |a: f32, b: f32| a + (b - a) * f;
    let at = (lerp(p.from.0, p.to.0), lerp(p.from.1, p.to.1), p.from.2 + (p.to.2 - p.from.2) * f * f);
    let dir = (i64::from(dir_from_vector(p.to.0 - p.from.0, p.to.1 - p.from.1)) - 2 * n as i64).rem_euclid(16) as u8;
    Some((at, dir, 3 + (n * 7 % 3) as usize))
}

/// First point (as a fraction) where segment a→b enters or leaves prism `p`, and through which face
/// (`FUN_004f0fd0` / `FUN_004f3510`; same crossings as [`Prism::blocks`]).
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

    /// Ground point of character `i`'s feet, on its own walk area's obstacle.
    pub(super) fn foot3(&self, i: usize) -> P3 {
        let p = self.feet_of(i);
        let area = self.sprites.get(i).and_then(|s| s.motion.as_deref()).and_then(|m| {
            m.area.or_else(|| self.nav.as_ref()?.locate(p, Some(m.layer)))
        });
        self.flight_ground(p, area)
    }

    /// Height over the feet picked by posture from `[lying, crouched, standing, rider, on hands]`.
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

    /// Arrow aim point of character `i` (`FUN_00479320`) [bin].
    pub(super) fn arrow_aim(&self, i: usize) -> P3 {
        let p = self.foot3(i);
        (p.0, p.1, p.2 + self.posture_height(i, [5.0, 10.0, 25.0, 30.0, 65.0]))
    }

    /// Height over the feet that thrown missiles and wasps aim at (`FUN_00478c20`) [bin]. (For a
    /// lying character the point is also moved 8–16 px toward the head, which is left out [eng].)
    pub(super) fn throw_aim_height(&self, i: usize) -> f32 {
        self.posture_height(i, [5.0, 25.0, 45.0, 60.0, 85.0])
    }

    /// Where the arrow of shot animation `anim` leaves shooter `i` facing `dir` (`FUN_004795f0`) [bin].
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

    fn facing_to(&self, i: usize, t: usize) -> u8 {
        let (a, b) = (self.feet_of(i), self.feet_of(t));
        if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
            sprite_dir(&self.sprites[i])
        } else {
            dir_from_vector(b.0 - a.0, b.1 - a.1)
        }
    }

    /// Calls `f` with every enabled obstacle having all of `flags` (and its level index), and with the
    /// carts (`FUN_004eef30`).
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

    /// Whether a projection obstacle or the ground stops the straight line a→b (`FUN_004eff80(a, b, 1)`).
    pub(super) fn line_blocked(&self, a: P3, b: P3) -> bool {
        let mut blocked = (a.2 < 0.0) != (b.2 < 0.0);
        self.obstacles(WOAW_PROJECTION, |_, p| blocked |= p.blocks([a.0, a.1, a.2], [b.0, b.1, b.2]));
        blocked
    }

    /// World point of `BOOM` target sprite `t` (`FUN_004bb820`) [bin]: its record's height, or the top
    /// of the obstacle it stands on. Other sprites stand on the ground.
    fn target_foot(&self, t: usize) -> P3 {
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

    /// Aim point of `BOOM` target sprite `t` (`FUN_004bb180`) [bin]: half its frame height up.
    pub(super) fn target_aim(&self, t: usize) -> P3 {
        let p = self.target_foot(t);
        let half = crate::scene::sprite_rect_at(&self.sprites[t], &self.frame_sizes, self.actions.now).map_or(0.0, |r| r.3 / 2.0);
        (p.0, p.1, p.2 + half)
    }

    pub(super) fn is_boom(&self, t: usize) -> bool {
        self.sprites.get(t).is_some_and(|s| s.kind == SpriteKind::Target)
    }

    /// Range point of sprite `t` (`FUN_0047b8a0`): characters' arrow aim, `BOOM` targets' own point.
    pub(super) fn range_point(&self, t: usize) -> P3 {
        if self.is_boom(t) { self.target_foot(t) } else { self.arrow_aim(t) }
    }

    /// Whether `i` shoots at sprite `t` in an arc: too far for a direct shot, or no straight line to
    /// it (`FUN_0047b8a0` [bin]). Needs the arc animation (crossbows have none).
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

    /// Track the heroes' velocities for the lead of arrows.
    pub(super) fn track_heroes(&mut self, heroes: &[usize]) {
        for &h in heroes {
            let p = self.feet_of(h);
            let e = self.actions.hero_track.entry(h).or_insert((p, (0.0, 0.0)));
            let v = (p.0 - e.0.0, p.1 - e.0.1);
            // A door or a script warp is no movement.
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

    /// World point of map point `at` on the walk area there (the ground when there is none).
    pub(super) fn ground_point(&self, at: (f32, f32)) -> P3 {
        let area = self.nav.as_ref().and_then(|nv| nv.locate(at, None));
        self.flight_ground(at, area)
    }

    /// Where a throw of `kind` leaves hero `i` facing `dir` (`FUN_00479430`) [bin]: the throw
    /// group's `point`, 25 over the feet.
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
            // Only NPCs are led (`type & 0xf == 4`, `0x49ece0` / `0x49eeb0`) [bin].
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

    /// Where, when and against what a flight ends (`FUN_004b44b0`) [bin].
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

    /// Material a missile falls on (`FUN_004b6720`) [bin]: 5 = water, 8 = a void, 0 = solid. On an
    /// obstacle only the `TEXT` zones lying on it count, on the ground the others.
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

    /// The flight a net or a nest goes on with after meeting `end`, or `None` when it comes to rest
    /// (`FUN_004b44b0`, types 9 and 0xb) [bin]: on the ground once the bounce would not outlast the
    /// next step, on a roof below speed 5. Side and roof hits reflect the velocity on the surface
    /// (Game.exe leaves the map-y part of the velocity unstretched there), everything is damped.
    fn bounce(&self, kind: Missile, f: &Flight, end: &End) -> Option<(Flight, P3)> {
        let (h, k) = match kind {
            Missile::Net => (0.1, 0.1),
            Missile::Nest => (0.3, 0.33),
            _ => return None,
        };
        const ISO: f32 = 0.573_576_45;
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
    /// Otherwise the click is refused (trajectory end layer `+0xde == -1`, set at `FUN_004b44b0`, in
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

    /// Screen point of the ground (or the roof) under `p`.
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

    /// Whether point `at` lies within 15 of the line a→b and within one step of `a`.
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

    /// The `BOOM` target a missile meets between `a` and `b` (`FUN_004b8000`) [bin], as a sprite.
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

    /// A teammate (hero or allied man) next to the shooter steps out of the way of his arrow. In
    /// Game.exe the arrow hits him [bin]; the user wants it to fly on [eng, user choice].
    fn lets_arrow_pass(&self, p: &Projectile, v: usize) -> bool {
        p.kind == Missile::Arrow
            && v != p.target
            && !self.is_hostile_npc(v)
            && !self.is_civilian(v)
            && ground_dist(p.origin.0, self.feet_of(v)) <= DODGE_RADIUS
    }

    /// The characters an arrow, apple or stone meets between `a` and `b` (`FUN_004b7b30`) [bin].
    /// Several in reach: Game.exe takes the last of its list, the engine the one aimed at, then the
    /// nearest, going on to the next when one is flown through [eng].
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
                // Stones aim higher (`FUN_00478c20`), apples are tested like arrows.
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

    /// One tick of a flying missile. In the step it strikes a shield (`blocked`) it hits nobody: that
    /// branch of `FUN_004b82e0` returns before the hit tests [bin]. True when projectile `i` was removed.
    pub(super) fn step_flight(&mut self, i: usize, tick: u64, blocked: bool) -> bool {
        let p = self.actions.projectiles[i];
        let (a, cur) = (Self::arrow_at(&p, tick.saturating_sub(1).max(p.start)), Self::arrow_at(&p, tick));
        let tests = tick > p.start && !blocked;
        let met = if tests { self.missile_victims(&p, a, cur) } else { Vec::new() };
        if p.kind == Missile::Arrow {
            return self.step_arrow(i, tick, a, cur, met);
        }
        let boom = if tests { self.target_met(p.kind, a, cur) } else { None };
        let victim = met.into_iter().next();
        if victim.or(boom).is_some() {
            // It stops where it was the step before (`FUN_004b82e0`).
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

    /// The end of flight of projectile `i`: water and voids take it, nets and nests may bounce.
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
                    // Noise type 0, heard within 300 (`FUN_0048cca0(0, …)`); no soldier reacts to it [bin].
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
            self.actions.push(ActionEvent::ArrowLanded { tick, pos: at, hit: hit.then_some(v) });
            if hit {
                self.actions.stimuli.arrow_hits.push(super::ArrowHit { victim: v, shooter: p.shooter, from: p.origin.0, layer: p.origin.1 });
                let health = self.arrow_damage(p.shooter, p.flight.is_some_and(|f| f.arc));
                self.on_hit(v, Some(p.shooter), Hit { health, ko: 0 });
                // `0x473995..0x4739af`: a victim left at `health <= 0` (`vfunc +0x48` = `0x470160`)
                // gives the shooter 20 archery points [bin].
                if self.health_of(v).is_some_and(|hp| hp <= 0) {
                    self.actions.add_experience(p.shooter, 1, stats::ARROW_KILL_XP);
                }
                // `0x4739cb..0x4739e4`: he is turned to where the arrow came from (`dir ^ 8`) [bin].
                self.face_dir(v, dir_from_vector(p.from.0 - p.to.0, p.from.1 - p.to.1));
                if let Some(s) = self.sprites.get_mut(p.sprite) {
                    s.hidden = true;
                }
                self.actions.projectiles.remove(i);
                return true;
            }
            // Turned aside (`FUN_004a6b80`): it bounces back 30 x 10 px and tumbles to the ground [bin].
            // It counts as landed at once; only the drawing falls ([`tumble`]).
            let z = self.foot3(v);
            let (dx, dy) = (p.from.0 - cur.0, p.from.1 - cur.1);
            let len = dx.hypot(dy).max(1.0);
            let to = (z.0 + dx / len * 30.0, z.1 + dy / len * 10.0, z.2);
            let q = &mut self.actions.projectiles[i];
            (q.from, q.flight, q.peak) = (cur, None, TUMBLING);
            self.land_arrow(i, tick, to, at, z.2);
            return false;
        }
        if tick > p.start
            && let Some(t) = self.target_met(Missile::Arrow, a, cur)
        {
            let at = self.target_aim(t);
            let pos = self.feet_of(t);
            let tz = self.foot3(t).2;
            self.actions.push(ActionEvent::ArrowLanded { tick, pos, hit: Some(t) });
            self.actions.target_arrow_hits.push((t, p.shooter));
            self.land_arrow(i, tick, at, pos, tz);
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
            self.land_arrow(i, tick, p.to, pos, z);
            return false;
        }
        self.place_arrow(&p, tick);
        false
    }

    fn land_arrow(&mut self, i: usize, tick: u64, to: P3, noise: (f32, f32), noise_z: f32) {
        let q = &mut self.actions.projectiles[i];
        (q.to, q.landed) = (to, Some(tick));
        let q = *q;
        self.actions.noise(noise, noise_z, NoiseKind::ArrowImpact, q.shooter);
        self.place_arrow(&q, tick);
    }

    /// Hit callback `0x4a68e0` + `vfunc +0x10c` [bin]: `Some(true)` wounds `v`, `Some(false)` is
    /// turned aside, `None` flies on.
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

    /// Health damage of a direct or arc arrow of `shooter` (`0x4502e0`) [bin].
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
