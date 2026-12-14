//! Bow and crossbow soldiers in combat (`FUN_004303e0`, decision codes 0xa, 0xb, 0xe, 0x12, 0x13)
//! [bin]. Per decision, in this order:
//!
//! 1. `FUN_00445510`: the enemy is too close for his heading and gait ([`danger_distance`]) → retire
//!    (0xb, `(4, 0xb5)`), at a run, to the first free spot of `FUN_00445210`;
//! 2. behind his shield bearer (`ai::phalanx`);
//! 3. on a shooting point of an `NLIP` path (AI `+0x278`) → shoot (0xa);
//! 4. `FUN_0044b4e0`: join the archery path whose polygon holds the enemy (0x13): run from point to
//!    point (`(4, 0xc6)`), then the final sprint to a free shooting point (`(4, 0xc7)`);
//! 5. look for a shield bearer (0xe);
//! 6. shoot (0xa), or with the enemy out of range stand and watch him (0x12, `(4, 0xb3)`, 50 ticks).
//!
//! A shot comes `(110 − ranged skill) / 2` ticks after the bow is up (`0x42af45`, `0x431d2c`). An
//! archer draws the sword only when an enemy fights him hand to hand (`EVENT-ENTER-SWORDFIGHT`,
//! `FUN_0042e450` case 0x17).
//!
//! **Bending over the parapet** (AI `+0x285`, posture 0x13): an archer who stands above his enemy
//! ([`bends_over`]) bends over the wall before he aims, sees half the circle around him and shoots
//! straight down. He stays bent while the fight lasts, [`HOLD_BENT_TICKS`] after losing the enemy
//! too, and stands up to retire, to go back on duty or when an enemy fights him sword in hand.
//!
//! **Empty quiver** (code 0x14, `FUN_00433680`): a soldier starts with [`QUIVER`] arrows
//! (`0x48646a`) and checks his count at every decision. With none left he runs to the nearest
//! building with a reserve (`(6, 0xdf) FLEEING-RUN-FOR-ARROW-RESERVES`; the sight of enemies does not
//! stop him), fills the quiver at the door (`0x42c06f`) and searches around where he saw the enemy.
//! The buildings are those whose record in the mission's `CAVE` chunk ends in a non-zero byte
//! (`0x4c2078`): H07, S01 and Str03 have some. Without one he flees (code 3), and so every time he
//! meets an enemy again; hand to hand he still draws the sword.

use super::perception::Y_STRETCH;
use super::phalanx::{ground, offset};
use super::main_state::FLEEING;
use super::{Ai, Role, dist, perception, sub};
use crate::actions::ids;
use crate::anim::{AnimTable, dir_from_vector, dir_vector, group_ticks};
use crate::formats::mission::{ArcheryPath, ArcheryPoint, ExitPoint};
use crate::formats::reader::Reader;
use crate::nav::Vec2;
use crate::save::codec::{BinReader, BinWriter};
use crate::scene::Scene;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

/// `FUN_00445210(threat, 250, 50)`: wanted and least distance after a retreat [bin].
pub const RETIRE_WANTED: f32 = 250.0;
pub const RETIRE_LEAST: f32 = 50.0;
/// Retreat directions tried, in sixteenths off "straight away" [bin].
const RETIRE_TURNS: [i32; 7] = [0, 1, -1, 2, -2, 3, -3];
/// `(4, 0xb3 BOW-OBSERVING)` timer [bin].
pub const OBSERVE_TICKS: u64 = 50;
/// How long an archer on a shooting point waits for an enemy he lost (`0x3e8`) [bin].
pub const HOLD_LOST_TICKS: u32 = 1000;
/// How long an archer bent over a parapet waits for an enemy he lost (`(4, 0xd5)`, `0x1f4`) [bin].
pub const HOLD_BENT_TICKS: u32 = 500;
/// He bends over for any enemy more than this far below him (`FUN_004334b0`) [bin].
const BEND_DEPTH: f32 = 50.0;
/// Half angle of sight while bent over the parapet (view mode 4, `0x3fc2a975`) [bin].
pub const BENT_HALF_ANGLE: f32 = 1.520_8;
/// Extra cost of a path point in another area (`FUN_0044b4e0`: `+10000` on the squared distance);
/// the engine compares layers [inf].
const OTHER_AREA_COST: f32 = 10_000.0;
/// An enemy fighting the archer within this distance makes him draw the sword **[inf: distance]**.
pub(super) const MELEE_MAX: f32 = 70.0;
/// Arrows a soldier starts with and takes from a reserve (`0x48646a`, `0x42c06f`) [bin].
pub const QUIVER: u16 = 20;
/// Arrows a ranged merry man on foot starts with in a forest level (`0x435d2b..0x435d84`) [bin].
pub const FOREST_MERRY_QUIVER: u16 = 3;
/// Distance to a `HIRN/POW ` exit's on-map point at which `(6, 0xe8)` enters `(6, 0xe9)` (`0x42bf8b`, `[0x677438] = 10.0`) [bin].
pub const LEAVE_MAP_ARRIVED: f32 = 10.0;
/// Timer in `(6, 0xe8)` to re-issue the run if stopped (`0x44d3ae`, `0x42bf1c` = `0x1e`) [bin].
const LEAVE_MAP_RETRY_TICKS: u64 = 30;
/// An archer this close to a point stands on it [eng].
const ARRIVED: f32 = 24.0;

/// Place of an archer on an `NLIP` path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Post {
    /// Path and point he is at or runs to (AI `+0x278`).
    pub path: usize,
    pub point: usize,
    /// Walking direction along the path: +1 or −1.
    pub dir: i8,
    /// He stands on his shooting point.
    pub holding: bool,
}

/// Archery path state, by sprite.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Archery {
    pub posts: BTreeMap<usize, Post>,
    /// Archers that could not walk to their path: they shoot from where they are for the rest of
    /// this fight [eng].
    pub barred: BTreeSet<usize>,
    /// Arrows left, of the soldiers who have shot.
    pub quiver: BTreeMap<usize, u16>,
}

/// Buildings (index among the enterable `FARM` entries, `is_building`) with an arrow reserve: `CAVE` chunk, per building
/// `u16 n, n × u16 tenant, u8 reserve` (`FUN_004c1f90`) [bin].
pub fn reserves(cave: &[u8]) -> Vec<usize> {
    let mut r = Reader::new(cave);
    let flags = r.list(|r| {
        r.list(|r| r.u16())?;
        r.u8()
    });
    flags.unwrap_or_default().iter().enumerate().filter(|f| *f.1 != 0).map(|f| f.0).collect()
}

impl Archery {
    pub fn serialize(&self, w: &mut BinWriter) {
        let posts: Vec<(usize, Post)> = self.posts.iter().map(|(&k, &p)| (k, p)).collect();
        w.vec(&posts, |w, (k, p)| {
            w.usize(*k);
            w.usize(p.path);
            w.usize(p.point);
            w.bool(p.dir > 0);
            w.bool(p.holding);
        });
        let barred: Vec<usize> = self.barred.iter().copied().collect();
        w.vec(&barred, |w, &k| w.usize(k));
        let quiver: Vec<(usize, u16)> = self.quiver.iter().map(|(&k, &n)| (k, n)).collect();
        w.vec(&quiver, |w, &(k, n)| {
            w.usize(k);
            w.u16(n);
        });
    }

    pub fn restore(r: &mut BinReader<'_>) -> Result<Archery> {
        let posts = r
            .vec(|r| {
                let k = r.usize()?;
                let (path, point) = (r.usize()?, r.usize()?);
                let dir = if r.bool()? { 1 } else { -1 };
                Ok((k, Post { path, point, dir, holding: r.bool()? }))
            })?
            .into_iter()
            .collect();
        let barred = r.vec(|r| r.usize())?.into_iter().collect();
        let quiver = r.vec(|r| Ok((r.usize()?, r.u16()?)))?.into_iter().collect();
        Ok(Archery { posts, barred, quiver })
    }
}

/// Distance under which an archer retires from an enemy (`FUN_00445510`), from the archer's place
/// seen from the enemy's heading (`sector` = direction enemy → archer minus the enemy's facing, in
/// sixteenths) and the enemy's gait, in ground pixels [bin].
pub fn danger_distance(sector: u8, moving: bool, running: bool) -> f32 {
    let by_gait = |idle, walk, run| {
        if !moving {
            idle
        } else if running {
            run
        } else {
            walk
        }
    };
    match sector & 15 {
        0 => by_gait(150.0, 250.0, 300.0),
        1 | 15 => by_gait(100.0, 150.0, 250.0),
        2 | 14 => by_gait(100.0, 150.0, 180.0),
        3 | 4 | 12 | 13 => 100.0,
        _ => 80.0,
    }
}

/// An archer at `me` bends over the parapet for an enemy at `enemy` (world points): the enemy is
/// more than [`BEND_DEPTH`] below, or lower by at least the screen distance to him
/// (`FUN_004334b0`) [bin].
pub fn bends_over(me: [f32; 3], enemy: [f32; 3]) -> bool {
    let dz = enemy[2] - me[2];
    dz < 0.0 && (dz < -BEND_DEPTH || (enemy[0] - me[0]).hypot(enemy[1] - me[1]) <= -dz)
}

/// Where an archer at `from` joins `path` (`FUN_0044b4e0`): start point and direction. `free` tells
/// whether a shooting point is unoccupied [bin].
pub fn join_point(path: &ArcheryPath, from: Vec2, layer: u16, free: impl Fn(usize) -> bool) -> Option<(usize, i8)> {
    let cost = |p: &ArcheryPoint| {
        let (dx, dy) = (f32::from(p.x) - from.0, (f32::from(p.y) - from.1) * Y_STRETCH);
        dx * dx + dy * dy + if p.u == layer { 0.0 } else { OTHER_AREA_COST }
    };
    let nearest = |shoot: bool| {
        path.points
            .iter()
            .enumerate()
            .filter(|&(k, p)| p.shoot == shoot && (!shoot || free(k)))
            .min_by(|a, b| cost(a.1).total_cmp(&cost(b.1)))
            .map(|(k, _)| k)
    };
    let s = nearest(true)?;
    let Some(e) = nearest(false) else { return Some((s, 1)) };
    let first = path.points.iter().position(|p| p.shoot)?;
    let last = path.points.iter().rposition(|p| p.shoot)?;
    Some(if e < first {
        (e, 1)
    } else if e > last {
        (e, -1)
    } else if e < s {
        (s - 1, 1)
    } else {
        (s + 1, -1)
    })
}

/// Run target off the map behind `exit` (`FUN_004fc8f0`): from the on-map point against its facing to
/// the map border, then on in 10 px steps until the box of a standing man (-50, -70, 50, 20) no
/// longer touches the map [C].
fn exit_off_map(exit: ExitPoint, width: f32, height: f32) -> Vec2 {
    let (fx, fy) = dir_vector((exit.dir % 16) as u8);
    let (dx, dy) = (-fx, -fy);
    let (x, y) = (f32::from(exit.x), f32::from(exit.y));
    let border = |p: f32, d: f32, size: f32| {
        if d.abs() < 1e-3 {
            f32::INFINITY
        } else {
            ((if d > 0.0 { size } else { 0.0 }) - p) / d
        }
    };
    let t = border(x, dx, width).min(border(y, dy, height)).max(0.0);
    let mut p = (x + dx * t, y + dy * t);
    while p.0 + 50.0 >= 0.0 && p.0 - 50.0 <= width && p.1 + 20.0 >= 0.0 && p.1 - 70.0 <= height {
        p = (p.0 + dx * 10.0, p.1 + dy * 10.0);
    }
    p
}

impl Ai {
    /// Aim time `(110 − ranged skill) / 2` (difficulty and drink included in the skill) [bin].
    fn aim_ticks(scene: &Scene, si: usize) -> u64 {
        u64::from(110u16.saturating_sub(scene.ranged_skill(si)) / 2)
    }

    /// Ground distance between two sprites, each at the foot of its own elevation (`FUN_0044aa70`
    /// compares it with the weapon's range).
    fn ground_gap(&self, scene: &Scene, a: usize, b: usize) -> f32 {
        let (p, q) = (self.point3(scene, a), self.point3(scene, b));
        (p[0] - q[0]).hypot((p[1] - q[1]) * Y_STRETCH)
    }

    /// `FUN_00445510`: enemy `h` is dangerously close to an archer standing at `at` [bin].
    pub(super) fn archer_in_danger(scene: &Scene, at: Vec2, h: usize) -> bool {
        let Some(m) = scene.sprites[h].motion.as_deref() else { return false };
        let (dx, dy) = (at.0 - m.pos.0, at.1 - m.pos.1);
        let sector = dir_from_vector(dx, dy).wrapping_sub(m.dir) & 15;
        dist(at, m.pos) < danger_distance(sector, m.is_moving(), m.running)
    }

    /// Retreat from `h` (`FUN_00445210`): the longest straight run, then the straightest away [bin].
    fn archer_retire(&mut self, scene: &mut Scene, i: usize, hp: Vec2) -> bool {
        let me = self.pos(scene, i);
        let d = dist(me, hp);
        let away = i32::from(dir_from_vector(me.0 - hp.0, me.1 - hp.1));
        let mut step = RETIRE_WANTED - d;
        while step > (RETIRE_LEAST - d).max(10.0) {
            for turn in RETIRE_TURNS {
                let to = offset(me, ground((away + turn).rem_euclid(16) as u8), step);
                if self.walk_ok(scene, i, me, to) && self.go(scene, i, to, true) {
                    self.archery.posts.remove(&self.npcs[i].sprite);
                    self.npcs[i].sub = sub::ARCHER_RETIRE;
                    return true;
                }
            }
            step -= 10.0;
        }
        false
    }

    /// Another archer stands on, or runs to, this shooting point.
    fn shooting_point_taken(&self, si: usize, path: usize, point: usize) -> bool {
        self.archery.posts.iter().any(|(&o, p)| o != si && p.path == path && p.point == point)
    }

    /// Decision 0x13: join the first `NLIP` path with room whose polygon holds the enemy.
    fn join_archery_path(&mut self, scene: &mut Scene, i: usize, h: usize, hp: Vec2, h_layer: Option<u16>) -> bool {
        let si = self.npcs[i].sprite;
        if self.archery.barred.contains(&si) {
            return false;
        }
        let Some(pi) = scene.world.bushes.archery_paths_covering(hp, h_layer).into_iter().find(|&pi| {
            let room = scene.world.bushes.archery[pi].points.iter().filter(|p| p.shoot).count();
            self.archery.posts.iter().filter(|(o, p)| **o != si && p.path == pi).count() < room
        }) else {
            return false;
        };
        let path = scene.world.bushes.archery[pi].clone();
        let at = |k: usize| (f32::from(path.points[k].x), f32::from(path.points[k].y));
        if self.archers_fear(i) && (0..path.points.len()).any(|k| Self::archer_in_danger(scene, at(k), h)) {
            return false;
        }
        let me = self.pos(scene, i);
        let layer = scene.sprites[si].motion.as_deref().map_or(0, |m| m.layer);
        let free = |k: usize| !self.shooting_point_taken(si, pi, k);
        // Already standing on a free shooting point: stay there [eng].
        if let Some(k) = (0..path.points.len()).find(|&k| path.points[k].shoot && path.points[k].u == layer && free(k) && dist(me, at(k)) <= ARRIVED) {
            self.archery.posts.insert(si, Post { path: pi, point: k, dir: 1, holding: true });
            return false;
        }
        let Some((start, dir)) = join_point(&path, me, layer, free) else { return false };
        let Some(p) = path.points.get(start) else { return false };
        if p.shoot && !free(start) {
            return false;
        }
        self.run_to_archery_point(scene, i, Post { path: pi, point: start, dir, holding: false })
    }

    fn run_to_archery_point(&mut self, scene: &mut Scene, i: usize, post: Post) -> bool {
        let si = self.npcs[i].sprite;
        let p = scene.world.bushes.archery[post.path].points[post.point];
        let to = (f32::from(p.x), f32::from(p.y));
        let layer = scene.sprites[si].motion.as_deref().map_or(0, |m| m.layer);
        let here = layer == p.u && dist(self.pos(scene, i), to) <= ARRIVED;
        if !here && (!self.go_to(scene, i, to, Some(p.u), true) || !self.moving(scene, i)) {
            self.archery.posts.remove(&si);
            self.archery.barred.insert(si);
            return false;
        }
        self.archery.posts.insert(si, post);
        self.npcs[i].sub = if p.shoot { sub::ARCHER_FINAL_SPRINT } else { sub::ARCHER_RUN_ON_PATH };
        true
    }

    /// REACHPOINT of `(4, 0xc6)` / `(4, 0xc7)`: the next free point along the path, or in position.
    /// False when he has to decide anew.
    fn next_archery_point(&mut self, scene: &mut Scene, i: usize) -> bool {
        let si = self.npcs[i].sprite;
        let Some(post) = self.archery.posts.get(&si).copied() else { return false };
        let Some(points) = scene.world.bushes.archery.get(post.path).map(|p| p.points.clone()) else { return false };
        let here = points[post.point];
        let layer = scene.sprites[si].motion.as_deref().map_or(0, |m| m.layer);
        if layer != here.u || dist(self.pos(scene, i), (f32::from(here.x), f32::from(here.y))) > ARRIVED {
            self.archery.posts.remove(&si);
            self.archery.barred.insert(si);
            return false;
        }
        if here.shoot {
            self.halt(scene, i);
            self.archery.posts.insert(si, Post { holding: true, ..post });
            return false;
        }
        let mut k = post.point;
        loop {
            match k.checked_add_signed(isize::from(post.dir)) {
                Some(n) if n < points.len() => k = n,
                _ => {
                    self.archery.posts.remove(&si);
                    self.archery.barred.insert(si);
                    return false;
                }
            }
            if !(points[k].shoot && self.shooting_point_taken(si, post.path, k)) {
                return self.run_to_archery_point(scene, i, Post { point: k, ..post });
            }
        }
    }

    /// Merry men of a forest mission never retire (`FUN_00445510` returns false for them) [bin].
    fn archers_fear(&self, i: usize) -> bool {
        !(self.forest && self.npcs[i].role != Role::Guard)
    }

    /// He waits on a shooting point.
    pub(super) fn holds_shooting_point(&self, i: usize) -> bool {
        self.archery.posts.get(&self.npcs[i].sprite).is_some_and(|p| p.holding)
    }

    /// On his shooting point with the enemy out of sight: he watches the spot where he lost him, then
    /// the way the point faces (`+0x16`, sixteenths), up to [`HOLD_LOST_TICKS`].
    pub(super) fn hold_shooting_point(&mut self, scene: &mut Scene, i: usize) {
        self.halt(scene, i);
        let n = &mut self.npcs[i];
        n.sub = sub::BOW_OBSERVING;
        let (at, lost) = (n.last_seen, u64::from(n.lost));
        if lost <= OBSERVE_TICKS {
            self.face_point(scene, i, at);
        } else if let Some(p) = self.archery.posts.get(&self.npcs[i].sprite)
            && let Some(pt) = scene.world.bushes.archery.get(p.path).and_then(|a| a.points.get(p.point))
        {
            self.face(scene, i, (pt.u2 & 15) as u8);
        }
    }

    /// Bent over the parapet with the enemy out of sight: he watches the spot where he lost him
    /// (`(4, 0xd5) ARCHER-WAIT-ON-BEND-POINT`) for [`HOLD_BENT_TICKS`], then stands up and goes back
    /// on duty without a search (`0x42740c`) [bin]. False when he is not (or no longer) waiting.
    pub(super) fn hold_bent(&mut self, scene: &mut Scene, i: usize) -> bool {
        let si = self.npcs[i].sprite;
        let lost = self.npcs[i].lost;
        if !scene.npc_bent(si) {
            if lost < HOLD_BENT_TICKS || self.holds_shooting_point(i) {
                return false;
            }
            self.npcs[i].target = None;
            self.resume(scene, i);
            return true;
        }
        if lost < HOLD_BENT_TICKS {
            let at = self.npcs[i].last_seen;
            self.halt(scene, i);
            self.npcs[i].sub = sub::BOW_OBSERVING;
            self.face_point(scene, i, at);
            return true;
        }
        scene.npc_unbend(si, false)
    }

    /// The enemy of an archer on open ground went out of sight: he finishes his aim and watches the spot
    /// for [`OBSERVE_TICKS`] (`(4, 0xb3)`), without a step towards it. Then `FUN_00430020` gathers the
    /// enemies in sight range whatever way he looks, and `FUN_004303e0` decides: the nearest of them, or
    /// the search for a lost enemy [bin].
    pub(super) fn archer_lost_sight(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        let n = &mut self.npcs[i];
        let at = n.last_seen;
        if u64::from(n.lost) < OBSERVE_TICKS {
            if n.sub != sub::BOW_LOADING && n.sub != sub::BOW_AIMING {
                n.sub = sub::BOW_OBSERVING;
            }
            self.halt(scene, i);
            self.face_point(scene, i, at);
            return;
        }
        if self.npcs[i].role == Role::Guard {
            let me = self.pos(scene, i);
            let mut heroes: Vec<usize> = scene.actions.heroes.keys().copied().collect();
            heroes.retain(|&o| {
                !scene.sprites[o].hidden && !scene.hero_down(o) && !self.invisible.contains(&o) && !perception::disguise_hides(scene, self.npcs[i].sprite, o)
            });
            heroes.retain(|&o| !scene.ambush_posture(o) && scene.bush_hidden(o).is_none() && self.sees_around(scene, i, o));
            let next = heroes.into_iter().min_by(|&a, &b| dist(me, scene.feet_of(a)).total_cmp(&dist(me, scene.feet_of(b))).then(a.cmp(&b)));
            if let Some(o) = next {
                let at = scene.feet_of(o);
                let n = &mut self.npcs[i];
                (n.target, n.last_seen, n.lost, n.sub, n.next_act) = (Some(o), at, 0, sub::BOW_OBSERVING, 0);
                self.face_point(scene, i, at);
                return;
            }
        }
        if !scene.actions.heroes.contains_key(&h) {
            // Not a hero (`FUN_00441f20`): the foe if he can still see him, else back to duty.
            if self.sees_around(scene, i, h) {
                let at = scene.feet_of(h);
                let n = &mut self.npcs[i];
                (n.last_seen, n.lost, n.next_act) = (at, 0, 0);
                self.face_point(scene, i, at);
            } else {
                self.npcs[i].target = None;
                self.resume(scene, i);
            }
            return;
        }
        let way = scene.sprites[h].motion.as_deref().map(|m| m.dir);
        let n = &mut self.npcs[i];
        (n.target, n.contact) = (None, false);
        self.start_lost_enemy_search(scene, i, at, way, tick);
    }

    /// Whatever sends a bent archer running (retreat, archery path, cover behind a shield, arrows, flight, an
    /// alarm), he first steps back from the wall: the walk element puts order 208 before the run
    /// (`FUN_0046e2e0`) [bin]. His way waits until then ([`crate::scene::Scene::npc_leaves_parapet`]).
    pub(super) fn step_back_from_parapet(&self, scene: &mut Scene) {
        for n in &self.npcs {
            let si = n.sprite;
            if scene.npc_bent(si)
                && !n.locked
                && !scene.npc_struck(si)
                && scene.sprites[si].motion.as_deref().is_some_and(|m| m.is_moving() && m.running)
            {
                scene.npc_unbend(si, true);
            }
        }
    }

    /// Per step: an archer bent over a parapet who left the fight stands up; a blow, a script or a
    /// walk ends the pose at once.
    pub(super) fn straighten_archers(&self, scene: &mut Scene) {
        self.step_back_from_parapet(scene); // sent off between two steps, by a script
        for i in 0..self.npcs.len() {
            let si = self.npcs[i].sprite;
            if !scene.npc_bent(si) {
                continue;
            }
            if scene.npc_leaves_parapet(si) && !self.npcs[i].locked {
                continue;
            }
            if scene.npc_struck(si) || self.npcs[i].locked || self.moving(scene, i) {
                scene.npc_bend_broken(si);
            } else if self.npcs[i].main != super::main_state::ATTACKING && !scene.npc_busy(si) {
                scene.npc_unbend(si, false);
            }
        }
    }

    /// Runs (retreat, archery path) that no decision interrupts; true while one is under way.
    pub(super) fn archer_running(&mut self, scene: &mut Scene, i: usize, hp: Vec2) -> bool {
        match self.npcs[i].sub {
            sub::ARCHER_RETIRE | sub::ARCHER_RUN_ON_PATH | sub::ARCHER_FINAL_SPRINT if self.moving(scene, i) => true,
            sub::ARCHER_RETIRE => {
                // `(4, 0xb6) SUBSTATE-ATTACKING-ARCHER-RETIRE-FROM-COMBAT-TURN`: turn back to the
                // target at `step_turn` rate (`FUN_00412f70`) before deciding again [bin].
                self.npcs[i].sub = sub::ARCHER_RETIRE_TURN;
                self.step_retire_turn(scene, i, hp)
            }
            sub::ARCHER_RETIRE_TURN => self.step_retire_turn(scene, i, hp),
            sub::ARCHER_RUN_ON_PATH | sub::ARCHER_FINAL_SPRINT => {
                if self.next_archery_point(scene, i) {
                    return true;
                }
                // `(4, 0xc8)`: he turns to the point's own facing, then to his target when the next
                // decision picks it; the engine turns to the target at once [eng].
                self.face_point(scene, i, hp);
                self.npcs[i].sub = sub::BOW_OBSERVING;
                self.npcs[i].next_act = 0;
                false
            }
            _ => false,
        }
    }

    /// One tick of `(4, 0xb6)` turning back toward `hp`; returns true while still turning.
    fn step_retire_turn(&mut self, scene: &mut Scene, i: usize, hp: Vec2) -> bool {
        let me = self.pos(scene, i);
        let si = self.npcs[i].sprite;
        let cur = scene.sprites[si].motion.as_deref().map_or(0, |m| m.dir);
        let wanted = dir_from_vector(hp.0 - me.0, hp.1 - me.1);
        if cur != wanted {
            let next = crate::orders::step_turn(cur, wanted);
            self.face(scene, i, next);
            if next != wanted {
                return true;
            }
        }
        self.npcs[i].sub = sub::BOW_OBSERVING;
        self.npcs[i].next_act = 0;
        false
    }

    /// Combat decision of an archer who sees his target `h`. False when he fights hand to hand.
    pub(super) fn chase_archer(&mut self, scene: &mut Scene, i: usize, h: usize, hp: Vec2, h_layer: Option<u16>, tick: u64) -> bool {
        let si = self.npcs[i].sprite;
        // `EVENT-ENTER-SWORDFIGHT`: the enemy fights him sword in hand.
        let fought = scene.hero_melee_target(h) == Some(si)
            || self.npc_of(h).is_some_and(|j| self.npcs[j].target == Some(si) && self.npcs[j].sub == sub::SWORDFIGHT);
        // Drawn into the fight (`(4, 0xa0)`, [`Ai::on_enter_swordfight`]) he stays in it, although some
        // bowmen have no strike to give.
        let cur = self.npcs[i].sub;
        let drawn = cur == sub::SWORDFIGHT;
        if (fought || drawn) && dist(self.pos(scene, i), hp) <= MELEE_MAX {
            // `FUN_0043db20` `0x43e1fb..0x43e254`: a ranged merry man on foot in a forest level
            // leaves the map (`FUN_0044d1d0`) when drawn into a swordfight [bin].
            if self.is_forest_merry_archer(scene, i) && self.start_leave_map(scene, i, tick) {
                return true;
            }
            let armed = !scene.strikes_against(si, h).is_empty();
            if armed || drawn {
                scene.npc_bend_broken(si);
            }
            if armed {
                return false;
            }
            if drawn {
                self.halt(scene, i);
                self.face_point(scene, i, hp);
                return true;
            }
        }
        let waiting = tick < self.npcs[i].next_act;
        // Between two decisions: aiming, or watching an enemy out of range.
        if waiting && matches!(cur, sub::BOW_LOADING | sub::BOW_AIMING | sub::BOW_OBSERVING) {
            self.halt(scene, i);
            self.face_point(scene, i, hp);
            return true;
        }
        if self.archery.quiver.get(&si) == Some(&0) {
            self.out_of_arrows(scene, i, tick);
            return true;
        }
        let covered = self.phalanx.bearer_of.contains_key(&i);
        let danger = !covered && self.archers_fear(i) && Self::archer_in_danger(scene, self.pos(scene, i), h);
        if danger && self.archer_retire(scene, i, hp) {
            return true;
        }
        let range = scene.shoot_range_of(si);
        let aimed = matches!(cur, sub::BOW_LOADING | sub::BOW_AIMING);
        if !danger && !aimed {
            if covered && self.archer_take_cover(scene, i, h, range) {
                return true;
            }
            if !self.holds_shooting_point(i) && self.join_archery_path(scene, i, h, hp, h_layer) {
                return true;
            }
            if !covered && !self.holds_shooting_point(i) && self.archer_take_cover(scene, i, h, range) {
                return true;
            }
        }
        self.halt(scene, i);
        self.face_point(scene, i, hp);
        let bent = scene.npc_bent(si);
        if !aimed && !bent && bends_over(self.point3(scene, si), self.point3(scene, h)) && scene.npc_bend(si, h) {
            (self.npcs[i].sub, self.npcs[i].next_act) = (sub::BOW_OBSERVING, 0);
            return true;
        }
        if self.ground_gap(scene, si, h) > range {
            let n = &mut self.npcs[i];
            (n.sub, n.next_act) = (sub::BOW_OBSERVING, tick + OBSERVE_TICKS);
        } else if !aimed {
            // The shot's queue raises the bow again and lowers it afterwards, which the game does
            // only once per fight: that time counts as aiming after the first shot [eng].
            let handling = if cur == sub::BOW_SHOOTING && !bent {
                let obj = scene.sprites[si].object();
                let t = AnimTable::new(obj);
                let len = |id| t.group(obj, id, 0).map_or(0, |g| group_ticks(&obj.groups[g]));
                (len(ids::BOW_DRAW) + len(ids::BOW_PUT_AWAY)).min(Self::aim_ticks(scene, si))
            } else {
                0
            };
            let n = &mut self.npcs[i];
            (n.sub, n.next_act) = (sub::BOW_LOADING, tick + Self::aim_ticks(scene, si) - handling);
        } else if scene.npc_shoot(si, h) {
            self.npcs[i].sub = sub::BOW_SHOOTING;
            if self.npcs[i].role == Role::Guard {
                let left = self.archery.quiver.entry(si).or_insert(QUIVER);
                *left = left.saturating_sub(1);
            } else if self.is_forest_merry_archer(scene, i) {
                let left = self.archery.quiver.entry(si).or_insert(FOREST_MERRY_QUIVER);
                *left = left.saturating_sub(1);
            }
        } else {
            let n = &mut self.npcs[i];
            (n.sub, n.next_act) = (sub::BOW_OBSERVING, tick + OBSERVE_TICKS);
        }
        true
    }

    /// Door point of the nearest open building with an arrow reserve (`FUN_00417ed0(0, 1)`) [bin],
    /// and its layer.
    ///
    /// The door is picked by [`Ai::house_door`]. Game.exe does not try a second stocked building when the
    /// nearest one is unreachable (`FUN_00433680` runs straight to that one door; on `COULDNT-REACHPOINT`,
    /// `0x42cd9e` → `FUN_0044d0b0` returns to duty via `vfunc 0(2)`, while the engine flees cleanly in
    /// `out_of_arrows` instead of looping).
    fn arrow_reserve(&self, scene: &Scene, i: usize) -> Option<(Vec2, u16)> {
        self.house_door(scene, i, None, true).map(|d| (d.outside, d.layer))
    }

    #[cfg(test)]
    pub(super) fn arrow_reserve_for_test(&self, scene: &Scene, i: usize) -> Option<(Vec2, u16)> {
        self.arrow_reserve(scene, i)
    }

    /// Decision 0x14: run for arrows, else decision 3 — forest merry men on foot leave the map
    /// (`0x43210b` → `FUN_0044d1d0`), everyone else flees [bin].
    fn out_of_arrows(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        self.archery.posts.remove(&si);
        self.set(i, FLEEING, sub::RUN_FOR_ARROWS, u64::MAX);
        let layer = scene.sprites[si].motion.as_deref().map_or(0, |m| m.layer);
        if let Some((p, rl)) = self.arrow_reserve(scene, i) {
            if rl == layer && dist(self.pos(scene, i), p) <= ARRIVED {
                self.refill_quiver(scene, i, tick);
                return;
            }
            if self.go_to(scene, i, p, Some(rl), true) && self.moving(scene, i) {
                return;
            }
        }
        if self.is_forest_merry_man(scene, i) && self.start_leave_map(scene, i, tick) {
            return;
        }
        self.flee(scene, i, tick);
    }

    /// Side-0 soldier on foot in a forest level (`vfunc+0x130 == 0 && [engine+0x4aa8] != 0 && !vfunc+0xf4`,
    /// checked at `0x435d3e`, `0x432116`, `0x42cefb`, `0x43e207`) [bin].
    pub(super) fn is_forest_merry_man(&self, scene: &Scene, i: usize) -> bool {
        let si = self.npcs[i].sprite;
        self.forest && self.npcs[i].role == Role::Friendly && !scene.actions.npcs.get(&si).is_some_and(|n| n.rider)
    }

    /// Ranged merry man on foot in a forest level (`soldier+0x258 != 0`, `0x435d2b`, `0x43e241`) [bin].
    pub(super) fn is_forest_merry_archer(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].ranged && self.is_forest_merry_man(scene, i)
    }

    /// `FUN_0044d1d0`: pick the nearest `HIRN/POW ` exit by ground distance, set
    /// `(6, 0xe8 MERRY_MAN_RUN_TO_LEAVE_MAP)` with a 30-tick retry timer, and run to its on-map
    /// point. Returns false when the mission has no exits or the exit is unreachable (so the caller
    /// falls back to normal flight) [bin].
    pub(super) fn start_leave_map(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let me = self.pos(scene, i);
        let Some(&exit) = scene
            .mission
            .exits
            .iter()
            .min_by(|a, b| dist(me, (a.x as f32, a.y as f32)).total_cmp(&dist(me, (b.x as f32, b.y as f32))))
        else {
            return false;
        };
        let si = self.npcs[i].sprite;
        let on_map = (exit.x as f32, exit.y as f32);
        self.archery.posts.remove(&si);
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.target, n.tracking, n.body, n.head, n.last_seen) = (None, false, None, 0.0, on_map);
        if dist(me, on_map) < LEAVE_MAP_ARRIVED {
            self.begin_leave_map_offscreen(scene, i, exit);
            return true;
        }
        if !self.go_to(scene, i, on_map, Some(exit.layer), true) {
            return false;
        }
        self.set(i, FLEEING, sub::MERRY_MAN_RUN_TO_LEAVE_MAP, tick + LEAVE_MAP_RETRY_TICKS);
        true
    }

    /// `(6, 0xe8) MERRY_MAN_RUN_TO_LEAVE_MAP` (`0x42bed2..0x42c048`): within 10 px of the exit's
    /// on-map point, switch to `(6, 0xe9)` and run straight off the map; otherwise retry every 30
    /// ticks if stopped [bin].
    pub(super) fn run_to_leave_map(&mut self, scene: &mut Scene, i: usize, arrived: bool, timed_out: bool, tick: u64) {
        let anchor = self.npcs[i].last_seen;
        let Some(&exit) = scene
            .mission
            .exits
            .iter()
            .min_by(|a, b| dist(anchor, (a.x as f32, a.y as f32)).total_cmp(&dist(anchor, (b.x as f32, b.y as f32))))
        else {
            self.flee(scene, i, tick);
            return;
        };
        let on_map = (exit.x as f32, exit.y as f32);
        if arrived {
            if dist(self.pos(scene, i), on_map) < LEAVE_MAP_ARRIVED {
                self.begin_leave_map_offscreen(scene, i, exit);
                return;
            }
            if !self.go_to(scene, i, on_map, Some(exit.layer), true) {
                self.flee(scene, i, tick);
                return;
            }
            self.npcs[i].until = tick + LEAVE_MAP_RETRY_TICKS;
        } else if timed_out {
            if !self.moving(scene, i) && !self.go_to(scene, i, on_map, Some(exit.layer), true) {
                self.flee(scene, i, tick);
                return;
            }
            self.npcs[i].until = tick + LEAVE_MAP_RETRY_TICKS;
        }
    }

    fn begin_leave_map_offscreen(&mut self, scene: &mut Scene, i: usize, exit: ExitPoint) {
        let off_map = exit_off_map(exit, scene.backdrop.width as f32, scene.backdrop.height as f32);
        self.set(i, FLEEING, sub::MERRY_MAN_LEAVE_MAP, u64::MAX);
        if !self.go_direct(scene, i, off_map, true) {
            self.leave_map_offscreen(scene, i, true);
        }
    }

    /// `(6, 0xe9) MERRY_MAN_LEAVE_MAP` (`0x42c049..0x42c065`): once off the map, disable AI
    /// (`vfunc+0x3c(4)`) and hide the sprite (`human+0x12 = 0`) [bin].
    pub(super) fn leave_map_offscreen(&mut self, scene: &mut Scene, i: usize, arrived: bool) {
        if !arrived {
            return;
        }
        let si = self.npcs[i].sprite;
        self.halt(scene, i);
        scene.sprites[si].hidden = true;
        self.set(i, super::main_state::NONE, sub::MERRY_MAN_LEAVE_MAP, u64::MAX);
    }

    fn refill_quiver(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.archery.quiver.insert(self.npcs[i].sprite, QUIVER);
        let at = self.npcs[i].last_seen;
        self.start_seek_search_with_flags(scene, i, at, super::BODY_SEARCH_RADIUS, super::SEEK_FLAG_LOOK_DIRECTED, tick);
    }

    /// `(6, 0xdf)` REACHPOINT: the quiver is full again; he searches around the enemy's last place
    /// (`FUN_0043a220(pos, 300, 2, 666)`) [bin].
    pub(super) fn run_for_arrows(&mut self, scene: &mut Scene, i: usize, arrived: bool, tick: u64) {
        if !arrived {
            return;
        }
        let layer = scene.sprites[self.npcs[i].sprite].motion.as_deref().map_or(0, |m| m.layer);
        let near = self.arrow_reserve(scene, i).is_some_and(|(p, rl)| rl == layer && dist(self.pos(scene, i), p) <= ARRIVED);
        if !near {
            self.out_of_arrows(scene, i, tick); // pushed off his way, or reserve unreachable -> flee
            return;
        }
        self.refill_quiver(scene, i, tick);
    }

    /// Per step: forget the path places of archers who left the fight.
    pub(super) fn prune_archery(&mut self, scene: &Scene) {
        if self.archery.posts.is_empty() && self.archery.barred.is_empty() {
            return;
        }
        let fighting: BTreeSet<usize> = self
            .npcs
            .iter()
            .filter(|n| n.main == super::main_state::ATTACKING && !scene.npc_disabled(n.sprite))
            .map(|n| n.sprite)
            .collect();
        self.archery.posts.retain(|s, _| fighting.contains(s));
        self.archery.barred.retain(|s| fighting.contains(s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn danger_depends_on_heading_and_gait() {
        assert_eq!(danger_distance(0, false, false), 150.0);
        assert_eq!(danger_distance(0, true, false), 250.0);
        assert_eq!(danger_distance(0, true, true), 300.0);
        assert_eq!(danger_distance(15, true, true), 250.0);
        assert_eq!(danger_distance(2, true, true), 180.0);
        assert_eq!(danger_distance(4, true, true), 100.0);
        assert_eq!(danger_distance(8, true, true), 80.0);
    }

    fn path(shoot: &[bool]) -> ArcheryPath {
        let points = shoot
            .iter()
            .enumerate()
            .map(|(k, &shoot)| ArcheryPoint { x: 100 * k as u16, y: 0, area: 0, u: 0, shoot, u2: 0 })
            .collect();
        ArcheryPath { area: 0, u: 0, poly: Vec::new(), points }
    }

    #[test]
    fn archers_join_a_path_at_its_near_end() {
        let p = path(&[false, false, true, true, false, false]);
        assert_eq!(join_point(&p, (90.0, 0.0), 0, |_| true), Some((1, 1)));
        assert_eq!(join_point(&p, (520.0, 0.0), 0, |_| true), Some((5, -1)));
        assert_eq!(join_point(&p, (90.0, 0.0), 0, |_| false), None);
        // Between shooting points: the one before or after the nearest free point.
        let p = path(&[true, false, false, true]);
        assert_eq!(join_point(&p, (160.0, 0.0), 0, |k| k != 0), Some((2, 1)));
        assert_eq!(join_point(&p, (140.0, 0.0), 0, |k| k != 3), Some((1, -1)));
    }

    #[test]
    fn posts_round_trip() {
        let mut a = Archery::default();
        a.posts.insert(4, Post { path: 1, point: 3, dir: -1, holding: true });
        a.barred.insert(9);
        a.quiver.insert(4, 0);
        let mut w = BinWriter::default();
        a.serialize(&mut w);
        let bytes = w.into_bytes();
        assert_eq!(Archery::restore(&mut BinReader::new(&bytes)).unwrap(), a);
    }
}

#[cfg(test)]
impl Scene {
    pub(super) fn ai_start_leave_map(&mut self, i: usize, tick: u64) -> bool {
        let mut ai = std::mem::take(&mut self.ai);
        let ok = ai.start_leave_map(self, i, tick);
        self.ai = ai;
        ok
    }
}
