//! Arrow shots at characters as Game.exe flies them (`FUN_0047bb60`, `FUN_004b44b0`, `FUN_004b82e0`)
//! **[bin]** unless marked.
//!
//! All points here are Game.exe's `(x, ground y, z)`: the sprite stands at screen `y − z`.
//!
//! * **Aim and eye points.** The shot leaves from the bow group's `point` at feet + 40 (direct, anim
//!   93) or + 50 (arc, anim 94) (`FUN_004795f0`); it aims at the target's feet + 25 (standing), 30
//!   (rider), 10 (crouched), 5 (lying, tied, netted), 65 (on Little John's hands) (`FUN_00479320`).
//!   Thrown apples and stones aim higher: 45 / 60 / 25 / 5 / 85 (`FUN_00478c20`).
//! * **Range** (`FUN_0047b8a0`): see [`Scene::target_in_bow_range`].
//! * **Direct or arc** (`FUN_0047b8a0`): an arc beyond the direct range, or whenever the straight line
//!   to the target (+ 1) is blocked by a sight-and-projection obstacle (`FUN_004eff80(…, 3)`).
//! * **Flight** (`FUN_004b4260` / `FUN_004b44b0`): one straight segment per 4 ticks, `p += 2·v`, then
//!   `v.z −= 1.602` (direct) or `14.418` (arc); a moving target is led by its current velocity. The
//!   flight does not stop at the aim point: it goes on until a projection obstacle or the ground
//!   (`FUN_004f0fd0`) ends it, so walls stop arrows and a miss can strike someone further on.
//! * **Who is hit** (`FUN_004b7b30`, every tick): anyone but the shooter, the lying, tied, netted and
//!   dead, whose aim point lies within 15 of the line flown and within one step ahead. A soldier's
//!   arrow ignores civilians and his own side.
//! * **What a hit does** (`0x4a68e0`): an armoured character (`vfunc 0xf8`) is flown through. An
//!   enemy (or anyone, for a PC's arrow on Hard, `FUN_004859b0`) is hit unless he turns the arrow
//!   aside, `rand() % 101 <= swordprofile +0x14` (`0x4a18c0`; 0 = no such chance): 100 for foot
//!   knights and riders, so arrows never hurt those. An own-side soldier or PC also stops the arrow
//!   unhurt; a civilian lets it pass.

use super::*;
use crate::ai::perception::{Prism, point_in_poly};
use crate::formats::level::{WOAW_PROJECTION, WOAW_SIGHT};

/// Steps `FUN_004b44b0` generates at most (`0x32`).
const MAX_STEPS: u64 = 50;
/// `v.z` change per step: `2 · 0.1 · −8.01` / `2 · 0.9 · −8.01`.
const GRAVITY_DIRECT: f32 = -1.602;
const GRAVITY_ARC: f32 = -14.418;

/// The trajectory of an arrow shot at a character (`Projectile::flight`). It starts at
/// `Projectile::from` and ends (wall or ground) at `to` after `ticks` ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Flight {
    /// Velocity per half step (2 ticks).
    pub vel: (f32, f32, f32),
    /// Arc shot (projectile flag `+0x160` clear).
    pub arc: bool,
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

impl Flight {
    /// Position at the start of step `n`, without obstacles.
    fn node(&self, from: P3, n: u64) -> P3 {
        let (n, g) = (n as f32, if self.arc { GRAVITY_ARC } else { GRAVITY_DIRECT });
        (from.0 + 2.0 * n * self.vel.0, from.1 + 2.0 * n * self.vel.1, from.2 + 2.0 * n * self.vel.2 + g * n * (n - 1.0))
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
}

/// First point (as a fraction) where segment a→b enters or leaves prism `p` (`FUN_004f0fd0`; same
/// crossings as [`Prism::blocks`]).
fn prism_hit(p: &Prism, a: P3, b: P3) -> Option<f32> {
    let n = p.ground.len();
    if n < 3 || !p.blocks([a.0, a.1, a.2], [b.0, b.1, b.2]) {
        return None;
    }
    let d = sub(b, a);
    let mut best = f32::INFINITY;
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
            best = best.min(t);
        }
    }
    let mut plane = |fa: f32, fb: f32| {
        if (fa > 0.0) != (fb > 0.0) {
            let t = fa / (fa - fb);
            let c = lerp(a, b, t);
            if point_in_poly((c.0, c.1), &p.ground) {
                best = best.min(t);
            }
        }
    };
    plane(a.2 - p.top.at(a.0, a.1), b.2 - p.top.at(b.0, b.1));
    if !p.flat {
        plane(a.2 - p.bottom.at(a.0, a.1), b.2 - p.bottom.at(b.0, b.1));
    }
    best.is_finite().then_some(best)
}

impl Scene {
    /// Ground point of character `i`'s feet, on its own walk area's obstacle.
    pub(super) fn foot3(&self, i: usize) -> P3 {
        let p = self.feet_of(i);
        let area = self.sprites.get(i).and_then(|s| s.motion.as_deref()).and_then(|m| m.area);
        match area.and_then(|a| self.ai.area_prism.get(&a)).and_then(|&k| self.ai.prisms.get(k)) {
            Some(prism) => {
                let q = prism.lift(p);
                (q[0], q[1], q[2])
            }
            None => (p.0, p.1, 0.0),
        }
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
        (p.0 + o.0, p.1 + o.1, p.2 + up)
    }

    fn facing_to(&self, i: usize, t: usize) -> u8 {
        let (a, b) = (self.feet_of(i), self.feet_of(t));
        if (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1.0 {
            sprite_dir(&self.sprites[i])
        } else {
            dir_from_vector(b.0 - a.0, b.1 - a.1)
        }
    }

    /// Whether `f` holds for an enabled obstacle having all of `flags`, or a cart (`FUN_004eef30`).
    fn obstacles(&self, flags: u32, mut f: impl FnMut(&Prism)) {
        let ai = &self.ai;
        let patched = ai.prisms.len() == self.level.obstacles.len();
        for (k, p) in ai.prisms.iter().enumerate() {
            if p.flags & flags == flags && (!patched || self.world.patches.is_obstacle_enabled(k)) {
                f(p);
            }
        }
        for o in self.world.carts.sight_obstacles() {
            f(&Prism::new(&o));
        }
    }

    /// Whether `i` shoots at character `t` in an arc: too far for a direct shot, or no straight line
    /// to it (`FUN_0047b8a0` [bin]). Needs the arc animation (crossbows have none).
    pub(super) fn shoots_arc(&self, i: usize, t: usize) -> bool {
        if !AnimTable::new(self.sprites[i].object()).has(ids::BOW_SHOOT_ARC) {
            return false;
        }
        let to = self.arrow_aim(t);
        let from = self.bow_point(i, ids::BOW_SHOOT, self.facing_to(i, t));
        if self.ranged_profile_of(i).is_some_and(|r| len(sub(to, from)) > f32::from(r.direct_range)) {
            return true;
        }
        let mut blocked = false;
        self.obstacles(WOAW_SIGHT | WOAW_PROJECTION, |p| {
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

    /// Trajectory of an arrow from `i` at character `t` (`FUN_0047bb60`): `(flight, from, to, ticks)`.
    pub(super) fn arrow_path(&mut self, i: usize, t: usize) -> (Flight, P3, P3, u64) {
        let arc = self.sprites[i].anim == ids::BOW_SHOOT_ARC;
        let anim = if arc { ids::BOW_SHOOT_ARC } else { ids::BOW_SHOOT };
        let from = self.bow_point(i, anim, sprite_dir(&self.sprites[i]));
        let d = sub(self.arrow_aim(t), from);
        let dist = len(d);
        let (aim_ticks, _) = stats::arrow_flight(dist, arc);
        let steps = aim_ticks / items::SEGMENT_TICKS;
        // `FUN_004b4260`: a single step flies straight at the target, more make up for the fall.
        let g = if arc { GRAVITY_ARC } else { GRAVITY_DIRECT };
        let k = 0.5 / steps as f32;
        let lead = self.velocity(t);
        let mut vel = (d.0 * k + 2.0 * lead.0, d.1 * k + 2.0 * lead.1, d.2 * k - 0.5 * (steps - 1) as f32 * g);
        let j = self.arrow_scatter(i, dist);
        vel = (vel.0 + j.0, vel.1 + j.1, vel.2 + j.2);
        let f = Flight { vel, arc };
        let (to, ticks) = self.flight_end(&f, from);
        (f, from, to, ticks)
    }

    /// Where and when a flight meets a projection obstacle or the ground (`FUN_004b44b0`) [bin].
    fn flight_end(&self, f: &Flight, from: P3) -> (P3, u64) {
        for n in 0..MAX_STEPS {
            let (a, b) = (f.node(from, n), f.node(from, n + 1));
            let mut t = if a.2 >= 0.0 && b.2 < 0.0 { a.2 / (a.2 - b.2) } else { f32::INFINITY };
            self.obstacles(WOAW_PROJECTION, |p| {
                if let Some(h) = prism_hit(p, a, b) {
                    t = t.min(h);
                }
            });
            if t.is_finite() {
                let last = ((t * items::SEGMENT_TICKS as f32) as u64).max(1);
                return (lerp(a, b, t), n * items::SEGMENT_TICKS + last);
            }
        }
        (f.node(from, MAX_STEPS), MAX_STEPS * items::SEGMENT_TICKS)
    }

    /// Screen point of the ground (or the roof) under `p`.
    fn floor_under(&self, p: P3) -> (f32, f32) {
        let mut z = 0.0f32;
        self.obstacles(WOAW_PROJECTION, |o| {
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

    /// The characters the arrow meets between `a` and `b` (`FUN_004b7b30`) [bin]. Several in reach:
    /// Game.exe takes the last of its list, the engine the one aimed at, then the nearest, going on
    /// to the next when one is flown through [eng].
    fn arrow_victims(&self, p: &Projectile, a: P3, b: P3) -> Vec<usize> {
        let d = sub(b, a);
        let step = len(d);
        if step == 0.0 {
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
                    // A PC's arrow passes a PC behind a raised shield (`+0x144` 0xc..0xe).
                    && !(pc && self.actions.heroes.contains_key(&v) && self.shield_raised(v))
            })
            .filter_map(|v| {
                let w = sub(self.arrow_aim(v), a);
                let along = (w.0 * d.0 + w.1 * d.1 + w.2 * d.2) / step;
                let off = (len(w).powi(2) - along * along).max(0.0).sqrt();
                (off <= ARROW_HIT_RADIUS && len(w) <= step).then_some((v != p.target, len(w), v))
            })
            .collect();
        met.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)).then(x.2.cmp(&y.2)));
        met.into_iter().map(|x| x.2).collect()
    }

    /// One tick of an arrow shot at a character. True when projectile `i` was removed.
    pub(super) fn step_arrow(&mut self, i: usize, tick: u64) -> bool {
        let p = self.actions.projectiles[i];
        let cur = Self::arrow_at(&p, tick);
        let met = if tick > p.start { self.arrow_victims(&p, Self::arrow_at(&p, tick - 1), cur) } else { Vec::new() };
        if let Some((v, hit)) = met.into_iter().find_map(|v| Some((v, self.arrow_strikes(&p, v)?))) {
            let at = self.feet_of(v);
            self.actions.push(ActionEvent::ArrowLanded { tick, pos: at, hit: hit.then_some(v) });
            if hit {
                self.actions.stimuli.arrow_hits.push((v, p.shooter));
                let health = self.arrow_damage(p.shooter, p.flight.is_some_and(|f| f.arc));
                self.on_hit(v, Some(p.shooter), Hit { health, ko: 0 });
                // `0x473995..0x4739af`: a victim left at `health <= 0` (`vfunc +0x48` = `0x470160`)
                // gives the shooter 20 archery points [bin].
                if self.health_of(v).is_some_and(|hp| hp <= 0) {
                    self.actions.add_experience(p.shooter, 1, stats::ARROW_KILL_XP);
                }
                if let Some(s) = self.sprites.get_mut(p.sprite) {
                    s.hidden = true;
                }
                self.actions.projectiles.remove(i);
                return true;
            }
            // Turned aside (`FUN_004a6b80`): the arrow drops by the victim. Its short tumble is not
            // drawn [eng].
            let z = self.foot3(v);
            self.land_arrow(i, tick, (z.0 + 6.0, z.1 + 3.0, z.2), at);
            return false;
        }
        if tick >= p.start + p.ticks {
            let pos = self.floor_under(p.to);
            self.actions.push(ActionEvent::ArrowLanded { tick, pos, hit: None });
            self.land_arrow(i, tick, p.to, pos);
            return false;
        }
        self.place_arrow(&p, tick);
        false
    }

    fn land_arrow(&mut self, i: usize, tick: u64, to: P3, noise: (f32, f32)) {
        let q = &mut self.actions.projectiles[i];
        (q.to, q.landed) = (to, Some(tick));
        let q = *q;
        self.actions.noise(noise, NoiseKind::ArrowImpact, q.shooter);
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
