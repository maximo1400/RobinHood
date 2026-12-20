//! A mounted knight's charge (`FUN_0044b940`), substates `ATTACKING-RIDER-CHARGING-*` 0xd0..0xd3 [bin].
//!
//! He passes his man on a tangent and rides 80 px beyond him; while the pass point is further than 80 px he only
//! runs there (`APPROACHING`). The charge itself (`PASSING`, order 290) plays one cycle of animation 156 and
//! strikes whoever it passes on his right. He then rides straight on (`GETTING-DISTANCE`), turns back
//! (`RETURNING`) and decides again.

use super::perception::{self, Y_STRETCH};
use super::sub::{
    RIDER_APPROACHING, RIDER_GETTING_DISTANCE, RIDER_PASSING, RIDER_RETURNING, RUNNING_TO_ENEMY,
};
use super::{Ai, HeroStimulus, main_state::ATTACKING};
use crate::actions::{NpcState, ids};
use crate::anim::{AnimTable, ISO_Y, dir_from_vector, dir_vector, group_ticks};
use crate::nav::Vec2;
use crate::scene::Scene;

/// Ground distance by which the pass goes past the man's side (`0x44bee7`) [bin].
const PASS_SIDE: f32 = 40.0;
/// The ride goes this far beyond the pass point; the charge starts once that point is nearer (`0x44c5e7`) [bin].
const PASS_BEYOND: f32 = 80.0;
/// Width beside the last 80 px that must hold no comrade (`0x44c35a`) [bin].
const CLEAR_WIDTH: f32 = 65.0;
/// Straight ride after the pass, 10 px shorter until the line is free (`0x44c8e3`) [bin].
const DISTANCE: f32 = 500.0;
/// The charge's strike (`0x481a65`) [bin].
const CHARGE_STRIKE: usize = 9;

/// How far the whole pass goes: to the pass point `v`, then on.
pub(super) fn ride(v: Vec2) -> Vec2 {
    let k = 1.0 + PASS_BEYOND / v.0.hypot(v.1);
    (v.0 * k, v.1 * k)
}

struct Charge {
    target: usize,
    end: Vec2,
    close: bool,
}

fn off(p: Vec2, a: Vec2, u: f32, b: Vec2, v: f32) -> Vec2 {
    (p.0 + a.0 * u + b.0 * v, p.1 + a.1 * u + b.1 * v)
}

/// `p` inside the convex quad `q`, given in order.
fn inside(q: &[Vec2; 4], p: Vec2) -> bool {
    let side = |k: usize| {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    (0..4).all(|k| side(k) >= 0.0) || (0..4).all(|k| side(k) <= 0.0)
}

/// The pass (`0x44bc70`) of a rider at `me` facing `facing` by a man at `target`: the vector to the point where
/// the line from the rider touches the 40 px circle around him. `None` if the man is behind or too near.
pub(super) fn pass(me: Vec2, facing: u8, target: Vec2) -> Option<Vec2> {
    let (x, y) = (target.0 - me.0, (target.1 - me.1) * Y_STRETCH);
    let f = dir_vector(facing);
    let d = x.hypot(y);
    if f.0 * x + f.1 / ISO_Y * y < 0.0 || d <= PASS_SIDE {
        return None;
    }
    let cos = (1.0 - (PASS_SIDE / d).powi(2)).sqrt();
    let (ux, uy) = (x + y / d * PASS_SIDE / cos, y - x / d * PASS_SIDE / cos);
    let k = d * cos / ux.hypot(uy);
    Some((ux * k, uy * k * ISO_Y))
}

impl Ai {
    fn rider(&self, scene: &Scene, i: usize) -> bool {
        scene.actions.npcs.get(&self.npcs[i].sprite).is_some_and(|n| n.rider)
    }

    /// A human he can ride down: on his feet and in the open.
    fn standing(scene: &Scene, s: usize) -> bool {
        if scene.sprites[s].hidden || scene.is_down(s) {
            return false;
        }
        match scene.actions.npcs.get(&s) {
            Some(n) => n.state == NpcState::Active && !n.tied && n.netted.is_none() && n.carried_by.is_none(),
            None => scene.actions.heroes.contains_key(&s) && !scene.hero_netted(s),
        }
    }

    /// A clear line and no comrade where the pass ends (`0x44c083`, `0x44b870`).
    fn pass_clear(&self, scene: &Scene, i: usize, v: Vec2, end: Vec2) -> bool {
        let si = self.npcs[i].sprite;
        let (Some(nav), Some(m)) = (scene.nav.as_ref(), scene.sprites[si].motion.as_deref()) else { return false };
        let Some(area) = m.area else { return false };
        if !nav.areas[area].segment_free(m.pos, end, nav.half) {
            return false;
        }
        let len = v.0.hypot(v.1);
        let u = (v.0 / len, v.1 / len);
        let n = (-u.1 / ISO_Y, u.0 * ISO_Y);
        let rem = match len % PASS_BEYOND {
            0.0 => PASS_BEYOND,
            r => r,
        };
        let s = off(m.pos, u, len - rem, n, 0.0);
        let quad = [
            s,
            off(s, u, PASS_BEYOND, n, 0.0),
            off(s, u, PASS_BEYOND, n, CLEAR_WIDTH),
            off(s, u, 0.0, n, CLEAR_WIDTH),
        ];
        let side = self.sheriff_side(scene, i);
        !(0..self.npcs.len()).any(|j| {
            let o = self.npcs[j].sprite;
            j != i
                && self.sheriff_side(scene, j) == side
                && Self::standing(scene, o)
                && scene.sprites[o].motion.as_deref().is_some_and(|om| om.layer == m.layer && inside(&quad, om.pos))
        })
    }

    /// His man first, then any hero he sees (`0x44b940`).
    fn find_charge(&self, scene: &Scene, i: usize, heroes: &[HeroStimulus]) -> Option<Charge> {
        let n = &self.npcs[i];
        let m = scene.sprites[n.sprite].motion.as_deref()?;
        let others = heroes.iter().map(|h| h.sprite).filter(|&h| Some(h) != n.target);
        n.target.into_iter().chain(others).find_map(|target| {
            if !Self::standing(scene, target) || self.visibility(scene, i, target) <= 0.0 {
                return None;
            }
            let v = pass(m.pos, m.dir, scene.feet_of(target))?;
            let len = v.0.hypot(v.1);
            let r = ride(v);
            let end = (m.pos.0 + r.0, m.pos.1 + r.1);
            self.pass_clear(scene, i, v, end).then_some(Charge { target, end, close: len < PASS_BEYOND })
        })
    }

    /// A rider about to close on an enemy charges him instead, if he can. False for everybody else.
    pub(super) fn start_charge(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) -> bool {
        if !self.rider(scene, i) {
            return false;
        }
        let Some(c) = self.find_charge(scene, i, heroes) else { return false };
        let at = scene.feet_of(c.target);
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.contact) = (Some(c.target), at, 0, false);
        if !self.go_direct(scene, i, c.end, true) {
            return false;
        }
        if c.close {
            self.start_pass(scene, i, tick);
        } else {
            self.set(i, ATTACKING, RIDER_APPROACHING, u64::MAX);
        }
        true
    }

    /// Order 290: he is already under way to the end of the pass.
    fn start_pass(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        let victims = self.charge_victims(scene, i);
        let s = &mut scene.sprites[si];
        let obj = &s.rhs.objects[s.object];
        let table = AnimTable::new(obj);
        let mut ticks = 0;
        if let Some(m) = s.motion.as_deref_mut().filter(|_| table.has(ids::CHARGE)) {
            m.weapon_ready = true;
            m.set_anim(ids::CHARGE, obj, &table);
            ticks = obj.groups.get(m.group).map_or(0, group_ticks);
            (s.anim, s.group, s.anim_hold) = (m.anim, m.group, false);
        }
        self.npcs[i].victims = victims;
        self.set(i, ATTACKING, RIDER_PASSING, tick + ticks);
    }

    /// Everybody standing ahead of him as the charge starts, friend or foe (`0x481240..0x4815d6`, `0x483070`).
    fn charge_victims(&self, scene: &Scene, i: usize) -> Vec<usize> {
        let si = self.npcs[i].sprite;
        let Some(m) = scene.sprites[si].motion.as_deref() else { return Vec::new() };
        let (f, r) = (dir_vector(m.dir), dir_vector(m.dir + 4));
        let quad = [
            off(m.pos, f, -20.0, r, -20.0),
            off(m.pos, f, 180.0, r, -20.0),
            off(m.pos, f, 180.0, r, 80.0),
            off(m.pos, f, -20.0, r, 80.0),
        ];
        let (enabled, carts) = self.sight_blockers(scene);
        let eye = self.point3(scene, si);
        let sees = |s: usize| {
            let at = self.point3(scene, s);
            let up = |p: [f32; 3]| [p[0], p[1], p[2] + perception::EYE_STANDING];
            perception::line_of_sight(&self.prisms, enabled, &carts, up(eye), up(at))
        };
        let people = scene.actions.npcs.keys().chain(scene.actions.heroes.keys()).copied();
        let mut found: Vec<usize> = people
            .filter(|&s| s != si && Self::standing(scene, s))
            .filter(|&s| scene.sprites[s].motion.as_deref().is_some_and(|o| o.layer == m.layer && inside(&quad, o.pos)))
            .filter(|&s| sees(s))
            .collect();
        found.sort_unstable();
        found
    }

    /// Strikes those of the listed who are now beside him, each once (`0x481637..0x481bc4`).
    fn sweep(&mut self, scene: &mut Scene, i: usize) {
        let si = self.npcs[i].sprite;
        let s = &scene.sprites[si];
        let Some(m) = s.motion.as_deref().filter(|m| m.anim == ids::CHARGE) else { return };
        let frames = s.object().groups.get(m.group).map_or(0, |g| g.frames.len());
        let (f, r) = (dir_vector(m.dir), dir_vector(m.dir + 4));
        let back = -(5.0 * m.frame as f32).min(50.0);
        let ahead = if m.frame + 1 == frames { 15.0 } else { 0.0 };
        let quad = [
            off(m.pos, f, back, r, 0.0),
            off(m.pos, f, ahead, r, 0.0),
            off(m.pos, f, ahead, r, 60.0),
            off(m.pos, f, back, r, 60.0),
        ];
        let layer = m.layer;
        let mut hit = Vec::new();
        self.npcs[i].victims.retain(|&v| {
            let beside = scene.sprites[v].motion.as_deref().is_some_and(|o| o.layer == layer && inside(&quad, o.pos));
            if beside {
                hit.push(v);
            }
            !beside
        });
        for v in hit {
            scene.ride_down(si, v, CHARGE_STRIKE);
        }
    }

    /// Straight on, as far as the way is free, turning at most one step aside (`0x44c850`).
    fn get_distance(&mut self, scene: &mut Scene, i: usize) -> bool {
        let si = self.npcs[i].sprite;
        let (Some(nav), Some(m)) = (scene.nav.as_ref(), scene.sprites[si].motion.as_deref()) else { return false };
        let Some(area) = m.area else { return false };
        let dirs = [m.dir, m.dir + 1, m.dir + 15];
        let mut ways = (0..49)
            .map(|k| DISTANCE - 10.0 * k as f32)
            .flat_map(|d| dirs.map(|dir| off(m.pos, dir_vector(dir), d, (0.0, 0.0), 0.0)));
        let Some(to) = ways.find(|&to| nav.areas[area].segment_free(m.pos, to, nav.half)) else { return false };
        self.go_direct(scene, i, to, true)
    }

    /// Back to the decision: another charge, else he closes on foot.
    fn charge_again(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        self.npcs[i].victims.clear();
        if !self.start_charge(scene, i, heroes, tick) {
            self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
            self.npcs[i].next_repath = 0;
            self.chase(scene, i, heroes, tick);
        }
    }

    pub(super) fn behave_charge(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        let n = &self.npcs[i];
        let (cur, until, si, at) = (n.sub, n.until, n.sprite, n.last_seen);
        let arrived = !self.moving(scene, i);
        match cur {
            // GALOPP-LOOP-END (0x34) re-tests the charge on the way (`0x42ba2d`): no charge → (4, 0x9b) and the chase.
            RIDER_APPROACHING if !arrived => {
                if gallop_mark(scene, si) && !self.start_charge(scene, i, heroes, tick) {
                    self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
                    self.npcs[i].next_repath = 0;
                }
            }
            RIDER_APPROACHING => self.charge_again(scene, i, heroes, tick),
            RIDER_PASSING if !arrived => {
                self.sweep(scene, i);
                // One cycle of 156, then the rest of the way at a run (`0x481be7`).
                if tick >= until {
                    let s = &mut scene.sprites[si];
                    let obj = &s.rhs.objects[s.object];
                    if let Some(m) = s.motion.as_deref_mut().filter(|m| m.anim == ids::CHARGE) {
                        let table = AnimTable::new(obj);
                        m.set_anim(m.move_anim(&table), obj, &table);
                        (s.anim, s.group) = (m.anim, m.group);
                    }
                }
            }
            RIDER_PASSING => {
                self.npcs[i].victims.clear();
                if self.get_distance(scene, i) {
                    self.set(i, ATTACKING, RIDER_GETTING_DISTANCE, u64::MAX);
                } else {
                    self.charge_again(scene, i, heroes, tick);
                }
            }
            // REACHPOINT: turn to the man's point a sector a tick (`0x42badd` → `FUN_00412d60`), decide again at the
            // turn's DONE (`0x42bb08` → `FUN_0044ca90`) [bin].
            RIDER_GETTING_DISTANCE if arrived => {
                let me = self.pos(scene, i);
                if scene.npc_turn(si, dir_from_vector(at.0 - me.0, at.1 - me.1)) {
                    self.set(i, ATTACKING, RIDER_RETURNING, u64::MAX);
                } else {
                    self.charge_again(scene, i, heroes, tick);
                }
            }
            RIDER_RETURNING if !scene.npc_busy(si) => self.charge_again(scene, i, heroes, tick),
            _ => {}
        }
    }
}

/// The order step posts GALOPP-LOOP-END while a `0x4000` ride (`+0x88`) shows the middle or last frame of its
/// group: frame `+0x186` equal to `count / 2 - 1` or `count - 1` (`0x4a371d..0x4a37c9`) [bin].
fn gallop_mark(scene: &Scene, si: usize) -> bool {
    let s = &scene.sprites[si];
    let Some(m) = s.motion.as_deref() else { return false };
    let count = s.rhs.objects[s.object].groups.get(m.group).map_or(0, |g| g.frames.len());
    count > 0 && (m.frame + 1 == count || m.frame + 1 == count / 2)
}
