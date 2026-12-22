//! Bow and crossbow soldiers in combat (`FUN_004303e0`) [bin]. Per decision, in this order:
//!
//! 1. `FUN_00445510`: the enemy is too close ([`danger_distance`]) → retire at a run (0xb, `FUN_00445210`);
//! 2. behind his shield bearer ([`super::phalanx`]);
//! 3. on a shooting point of an `NLIP` path (AI `+0x278`) → shoot (0xa);
//! 4. `FUN_0044b4e0`: join the archery path whose polygon holds the enemy (0x13), run from point to point, then to
//!    a free shooting point;
//! 5. look for a shield bearer (0xe);
//! 6. shoot (0xa), or watch an enemy out of range (0x12).
//!
//! A shot comes `(110 − ranged skill) / 2` ticks after the bow is up (`0x42af45`, `0x431d2c`). He draws the sword
//! only when fought hand to hand (`EVENT-ENTER-SWORDFIGHT`, `FUN_0042e450` case 0x17).
//!
//! **Bending over the parapet** (AI `+0x285`, posture 0x13): above his enemy ([`bends_over`]) he leans out to aim,
//! sees half the circle around him and shoots straight down, as long as the fight lasts.
//!
//! **Empty quiver** (code 0x14, `FUN_00433680`): he runs to the nearest building with a reserve (`(6, 0xdf)`), fills
//! the quiver at the door (`0x42c06f`) and searches around where he saw the enemy; without one he flees (code 3).

use super::main_state::{ATTACKING, FLEEING, NONE};
use super::perception::{self, Y_STRETCH};
use super::phalanx::{ground, offset};
use super::{Ai, Role, dist, facing, layer_of, rides, sub::*};
use crate::anim::{dir_from_vector, dir_vector};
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
/// How long he waits for an enemy he lost: on a shooting point (`0x3e8`), bent over a parapet (`(4, 0xd5)`,
/// `0x1f4`) [bin].
pub const HOLD_LOST_TICKS: u32 = 1000;
pub const HOLD_BENT_TICKS: u32 = 500;
/// He bends over for any enemy more than this far below him (`FUN_004334b0`) [bin].
const BEND_DEPTH: f32 = 50.0;
/// Half angle of sight while bent (view mode 4, `0x3fc2a975`) [bin].
pub const BENT_HALF_ANGLE: f32 = 1.520_8;
/// Extra cost of a path point in another area (`FUN_0044b4e0`, on the squared distance, `0x44b6c6..0x44b6ca`) [bin].
const OTHER_AREA_COST: f32 = 10_000.0;
/// A fighting enemy this near makes him draw the sword [eng]: Game.exe sends `0x17` from its list of
/// opponents (`0x47c600`).
pub(super) const MELEE_MAX: f32 = 70.0;
/// Arrows at the start and from a reserve (`0x48646a`, `0x42c06f`) [bin].
pub const QUIVER: u16 = 20;
/// Arrows of a ranged merry man on foot in a forest level (`0x435d2b..0x435d84`) [bin].
pub const FOREST_MERRY_QUIVER: u16 = 3;
/// Distance to the exit point at which `(6, 0xe8)` enters `(6, 0xe9)` (`0x42bf8b`, `[0x677438]`) [bin].
pub const LEAVE_MAP_ARRIVED: f32 = 10.0;
/// Timer in `(6, 0xe8)` (`0x44d3ae`, `0x42bf1c`) [bin].
const LEAVE_MAP_RETRY_TICKS: u64 = 30;
/// An archer this close to a point stands on it [eng]: the engine's walks may end a few px off.
const ARRIVED: f32 = 24.0;

/// Place of an archer on an `NLIP` path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Post {
    /// Path and point he is at or runs to (AI `+0x278`).
    pub path: usize,
    pub point: usize,
    /// Direction along the path: +1 or −1.
    pub dir: i8,
    /// He stands on his shooting point.
    pub holding: bool,
}

/// Archery state by sprite.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Archery {
    pub posts: BTreeMap<usize, Post>,
    /// Could not walk to their path: they shoot from where they are for the rest of this fight [eng]; else
    /// they would try again at every decision.
    pub barred: BTreeSet<usize>,
    /// Arrows left, of the soldiers who have shot.
    pub quiver: BTreeMap<usize, u16>,
}

/// `CAVE` chunk: per building (`GetBuilding` index) its tenants (`GetActor` indices) and arrow reserve,
/// `u16 n, n × u16 tenant, u8 reserve` (`FUN_004c1f90`) [bin].
pub fn houses(cave: &[u8]) -> Vec<(Vec<u16>, u8)> {
    Reader::new(cave).list(|r| Ok((r.list(|r| r.u16())?, r.u8()?))).unwrap_or_default()
}

/// Buildings with an arrow reserve.
pub fn reserves(cave: &[u8]) -> Vec<usize> {
    houses(cave).iter().enumerate().filter(|f| f.1.1 != 0).map(|f| f.0).collect()
}

impl crate::save::codec::Bin for Post {
    fn write(&self, w: &mut BinWriter) {
        w.put(&(self.path, self.point, self.dir > 0, self.holding));
    }

    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        let (path, point, forward, holding) = r.get()?;
        Ok(Self { path, point, dir: if forward { 1 } else { -1 }, holding })
    }
}

/// Distance under which an archer retires (`FUN_00445510`), by his place seen from the enemy's heading (`sector` =
/// direction enemy → archer minus the enemy's facing) and the enemy's gait, in ground pixels [bin].
pub fn danger_distance(sector: u8, moving: bool, running: bool) -> f32 {
    let [idle, walk, run] = match sector & 15 {
        0 => [150.0, 250.0, 300.0],
        1 | 15 => [100.0, 150.0, 250.0],
        2 | 14 => [100.0, 150.0, 180.0],
        3 | 4 | 12 | 13 => [100.0; 3],
        _ => [80.0; 3],
    };
    if !moving {
        idle
    } else if running {
        run
    } else {
        walk
    }
}

/// Whether an archer at `me` bends over the parapet for an enemy at `enemy` (world points): more than
/// [`BEND_DEPTH`] below, or lower by at least the screen distance to him (`FUN_004334b0`) [bin].
pub fn bends_over(me: [f32; 3], enemy: [f32; 3]) -> bool {
    let dz = enemy[2] - me[2];
    dz < 0.0 && (dz < -BEND_DEPTH || (enemy[0] - me[0]).hypot(enemy[1] - me[1]) <= -dz)
}

fn place(p: &ArcheryPoint) -> Vec2 {
    (f32::from(p.x), f32::from(p.y))
}

/// Where an archer at `from` joins `path` (`FUN_0044b4e0`): start point and direction; `free` = the shooting point
/// is unoccupied [bin].
pub fn join_point(path: &ArcheryPath, from: Vec2, here: impl Fn(&ArcheryPoint) -> bool, free: impl Fn(usize) -> bool) -> Option<(usize, i8)> {
    let cost = |p: &ArcheryPoint| {
        let (dx, dy) = (f32::from(p.x) - from.0, (f32::from(p.y) - from.1) * Y_STRETCH);
        dx * dx + dy * dy + if here(p) { 0.0 } else { OTHER_AREA_COST }
    };
    let nearest = |shoot: bool| {
        let points = path.points.iter().enumerate().filter(|&(k, p)| p.shoot == shoot && (!shoot || free(k)));
        points.min_by(|a, b| cost(a.1).total_cmp(&cost(b.1))).map(|(k, _)| k)
    };
    let s = nearest(true)?;
    let Some(e) = nearest(false) else { return Some((s, 1)) };
    let first = path.points.iter().position(|p| p.shoot)?;
    let last = path.points.iter().rposition(|p| p.shoot)?;
    Some(match e {
        _ if e < first => (e, 1),
        _ if e > last => (e, -1),
        _ if e < s => (s - 1, 1),
        _ => (s + 1, -1),
    })
}

/// Run target off the map behind `exit` (`FUN_004fc8f0`): against its facing to the map border, then on in 10 px
/// steps until the box of a standing man (-50, -70, 50, 20) no longer touches the map [bin].
pub(crate) fn exit_off_map(exit: ExitPoint, width: f32, height: f32) -> Vec2 {
    let (fx, fy) = dir_vector((exit.dir % 16) as u8);
    let (dx, dy) = (-fx, -fy);
    let (x, y) = (f32::from(exit.x), f32::from(exit.y));
    let border = |p: f32, d: f32, size: f32| {
        if d.abs() < 1e-3 { f32::INFINITY } else { ((if d > 0.0 { size } else { 0.0 }) - p) / d }
    };
    let t = border(x, dx, width).min(border(y, dy, height)).max(0.0);
    let mut p = (x + dx * t, y + dy * t);
    while p.0 + 50.0 >= 0.0 && p.0 - 50.0 <= width && p.1 + 20.0 >= 0.0 && p.1 - 70.0 <= height {
        p = (p.0 + dx * 10.0, p.1 + dy * 10.0);
    }
    p
}

/// The `HIRN/POW ` exit nearest to `at` and its on-map point.
fn nearest_exit(scene: &Scene, at: Vec2) -> Option<(ExitPoint, Vec2)> {
    let exits = scene.mission.exits.iter().map(|&e| (e, (f32::from(e.x), f32::from(e.y))));
    exits.min_by(|a, b| dist(at, a.1).total_cmp(&dist(at, b.1)))
}

impl Ai {
    /// Aim time (difficulty and drink included in the skill) [bin].
    fn aim_ticks(scene: &Scene, si: usize) -> u64 {
        u64::from(110u16.saturating_sub(scene.ranged_skill(si)) / 2)
    }

    /// Ground distance between two sprites, each at the foot of its own elevation (`FUN_0044aa70`).
    fn ground_gap(&self, scene: &Scene, a: usize, b: usize) -> f32 {
        let (p, q) = (self.point3(scene, a), self.point3(scene, b));
        (p[0] - q[0]).hypot((p[1] - q[1]) * Y_STRETCH)
    }

    /// `FUN_00445510`: enemy `h` is dangerously close to an archer at `at` [bin].
    pub(super) fn archer_in_danger(scene: &Scene, at: Vec2, h: usize) -> bool {
        let Some(m) = scene.sprites[h].motion.as_deref() else { return false };
        let sector = dir_from_vector(at.0 - m.pos.0, at.1 - m.pos.1).wrapping_sub(m.dir);
        dist(at, m.pos) < danger_distance(sector, m.is_moving(), m.running)
    }

    /// Retreat (`FUN_00445210`): the longest straight run, then the straightest away [bin].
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
                    self.npcs[i].sub = ARCHER_RETIRE;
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

    /// Archer `i` stands on point `at` of `layer`.
    fn arrived_on(&self, scene: &Scene, i: usize, at: Vec2, layer: u16) -> bool {
        layer_of(&scene.sprites[self.npcs[i].sprite]).unwrap_or(0) == layer && dist(self.pos(scene, i), at) <= ARRIVED
    }

    /// Decision 0x13: join the first `NLIP` path with room whose polygon holds the enemy.
    fn join_archery_path(&mut self, scene: &mut Scene, i: usize, h: usize, hp: Vec2, h_layer: Option<u16>) -> bool {
        let si = self.npcs[i].sprite;
        if self.archery.barred.contains(&si) {
            return false;
        }
        let bushes = &scene.world.bushes;
        let has_room = |&pi: &usize| {
            let room = bushes.archery[pi].points.iter().filter(|p| p.shoot).count();
            self.archery.posts.iter().filter(|(o, p)| **o != si && p.path == pi).count() < room
        };
        let Some(pi) = bushes.archery_paths_covering(hp, h_layer).into_iter().find(has_room) else { return false };
        let path = bushes.archery[pi].clone();
        if self.archers_fear(i) && path.points.iter().any(|p| Self::archer_in_danger(scene, place(p), h)) {
            return false;
        }
        let free = |k: usize| !self.shooting_point_taken(si, pi, k);
        // Already standing on a free shooting point: he stays there [eng]; Game.exe sends him to the plain point and back.
        let mut points = path.points.iter().enumerate();
        let there = points.find(|&(k, p)| p.shoot && free(k) && self.arrived_on(scene, i, place(p), p.u));
        if let Some((k, _)) = there {
            self.archery.posts.insert(si, Post { path: pi, point: k, dir: 1, holding: true });
            return false;
        }
        let area = scene.sprites[si].motion.as_deref().and_then(|m| m.area);
        let here = |p: &ArcheryPoint| scene.nav.as_ref().and_then(|n| n.area_of(place(p), i32::from(p.area), p.u)) == area;
        let Some((point, dir)) = join_point(&path, self.pos(scene, i), here, free) else { return false };
        if path.points.get(point).is_none_or(|p| p.shoot && !free(point)) {
            return false;
        }
        self.run_to_archery_point(scene, i, Post { path: pi, point, dir, holding: false })
    }

    fn bar_from_paths(&mut self, si: usize) {
        self.archery.posts.remove(&si);
        self.archery.barred.insert(si);
    }

    fn run_to_archery_point(&mut self, scene: &mut Scene, i: usize, post: Post) -> bool {
        let si = self.npcs[i].sprite;
        let p = scene.world.bushes.archery[post.path].points[post.point];
        if !self.arrived_on(scene, i, place(&p), p.u)
            && (!self.go_to(scene, i, place(&p), Some(p.u), true) || !self.moving(scene, i))
        {
            self.bar_from_paths(si);
            return false;
        }
        self.archery.posts.insert(si, post);
        self.npcs[i].sub = if p.shoot { ARCHER_FINAL_SPRINT } else { ARCHER_RUN_ON_PATH };
        true
    }

    /// REACHPOINT of `(4, 0xc6)` / `(4, 0xc7)`: the next free point along the path, or in position. False when he
    /// has to decide anew.
    fn next_archery_point(&mut self, scene: &mut Scene, i: usize) -> bool {
        let si = self.npcs[i].sprite;
        let Some(post) = self.archery.posts.get(&si).copied() else { return false };
        let Some(points) = scene.world.bushes.archery.get(post.path).map(|p| p.points.clone()) else { return false };
        let here = points[post.point];
        if self.arrived_on(scene, i, place(&here), here.u) {
            if here.shoot {
                self.halt(scene, i);
                self.archery.posts.insert(si, Post { holding: true, ..post });
                return false;
            }
            let mut k = post.point;
            while let Some(next) = k.checked_add_signed(isize::from(post.dir)).filter(|&n| n < points.len()) {
                k = next;
                if !(points[k].shoot && self.shooting_point_taken(si, post.path, k)) {
                    return self.run_to_archery_point(scene, i, Post { point: k, ..post });
                }
            }
        }
        self.bar_from_paths(si);
        false
    }

    /// Merry men of a forest mission never retire (`FUN_00445510`) [bin].
    fn archers_fear(&self, i: usize) -> bool {
        !self.forest || self.npcs[i].role == Role::Guard
    }

    /// He waits on a shooting point.
    pub(super) fn holds_shooting_point(&self, i: usize) -> bool {
        self.archery.posts.get(&self.npcs[i].sprite).is_some_and(|p| p.holding)
    }

    /// The enemy is out of sight: he watches the spot where he lost him, then the way his shooting point faces
    /// (`+0x16`, sixteenths).
    pub(super) fn hold_shooting_point(&mut self, scene: &mut Scene, i: usize) {
        self.halt(scene, i);
        let n = &mut self.npcs[i];
        n.sub = BOW_OBSERVING;
        if u64::from(n.lost) <= OBSERVE_TICKS {
            let at = n.last_seen;
            self.face_point(scene, i, at);
        } else if let Some(p) = self.archery.posts.get(&n.sprite)
            && let Some(pt) = scene.world.bushes.archery.get(p.path).and_then(|a| a.points.get(p.point))
        {
            self.face(scene, i, (pt.u2 & 15) as u8);
        }
    }

    /// Bent over the parapet, the enemy out of sight: he watches the spot for [`HOLD_BENT_TICKS`] (`(4, 0xd5)`),
    /// then stands up and goes back on duty (`0x42740c`) [bin]. False when he does not wait (any more).
    pub(super) fn hold_bent(&mut self, scene: &mut Scene, i: usize) -> bool {
        let super::Npc { sprite: si, lost, last_seen, .. } = self.npcs[i];
        let waits = lost < HOLD_BENT_TICKS;
        match (scene.npc_bent(si), waits) {
            (true, true) => {
                self.npcs[i].sub = BOW_OBSERVING;
                self.turn_to(scene, i, last_seen);
                true
            }
            (true, false) => scene.npc_unbend(si, false),
            (false, _) if waits || self.holds_shooting_point(i) => false,
            _ => {
                self.npcs[i].target = None;
                self.resume(scene, i);
                true
            }
        }
    }

    /// On open ground, the enemy out of sight: he watches the spot for [`OBSERVE_TICKS`] (`(4, 0xb3)`). Then the
    /// nearest enemy in sight range whatever way he looks (`FUN_00430020`), or the search for the lost one
    /// (`FUN_004303e0`) [bin].
    pub(super) fn archer_lost_sight(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        let n = &mut self.npcs[i];
        let (si, at) = (n.sprite, n.last_seen);
        if u64::from(n.lost) < OBSERVE_TICKS {
            if n.sub != BOW_LOADING && n.sub != BOW_AIMING {
                n.sub = BOW_OBSERVING;
            }
            self.turn_to(scene, i, at);
            return;
        }
        if n.role == Role::Guard {
            let me = self.pos(scene, i);
            let d = |o: usize| dist(me, scene.feet_of(o));
            let heroes = scene.actions.heroes.keys().copied().filter(|&o| {
                !scene.sprites[o].hidden
                    && !scene.hero_down(o)
                    && !self.invisible.contains(&o)
                    && !perception::disguise_hides(scene, si, o)
                    && !scene.ambush_posture(o)
                    && scene.bush_hidden(o).is_none()
                    && self.sees_around(scene, i, o)
            });
            if let Some(o) = heroes.min_by(|&a, &b| d(a).total_cmp(&d(b)).then(a.cmp(&b))) {
                let at = scene.feet_of(o);
                let n = &mut self.npcs[i];
                (n.target, n.last_seen, n.lost, n.sub, n.next_act) = (Some(o), at, 0, BOW_OBSERVING, 0);
                self.face_point(scene, i, at);
                return;
            }
        }
        if scene.actions.heroes.contains_key(&h) {
            let way = scene.sprites[h].motion.as_deref().map(|m| m.dir);
            (self.npcs[i].target, self.npcs[i].contact) = (None, false);
            self.start_lost_enemy_search(scene, i, at, way, tick);
        } else if self.sees_around(scene, i, h) {
            // An NPC foe (`FUN_00441f20`).
            let at = scene.feet_of(h);
            let n = &mut self.npcs[i];
            (n.last_seen, n.lost, n.next_act) = (at, 0, 0);
            self.face_point(scene, i, at);
        } else {
            self.npcs[i].target = None;
            self.resume(scene, i);
        }
    }

    /// A bent archer sent running first steps back from the wall (order 208, `FUN_0046e2e0`) [bin]; his way waits
    /// until then ([`crate::scene::Scene::npc_leaves_parapet`]).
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

    /// Per step: a bent archer who left the fight stands up; a blow, a script or a walk ends the pose at once.
    pub(super) fn straighten_archers(&self, scene: &mut Scene) {
        self.step_back_from_parapet(scene); // sent off between two steps, by a script
        for (i, n) in self.npcs.iter().enumerate() {
            let si = n.sprite;
            if scene.npc_bow_up(si) {
                let shooting = n.main == ATTACKING && matches!(n.sub, BOW_LOADING | BOW_AIMING | BOW_SHOOTING | BOW_OBSERVING);
                if scene.npc_struck(si) && scene.sprites[si].anim == crate::actions::ids::HIT_BOW {
                    continue;
                }
                if scene.npc_struck(si) || n.locked {
                    scene.npc_bend_broken(si);
                } else if self.moving(scene, i) || !shooting && !scene.npc_busy(si) {
                    let _ = scene.npc_stow_bow(si);
                }
                continue;
            }
            if !scene.npc_bent(si) || scene.npc_leaves_parapet(si) && !n.locked {
                continue;
            }
            if scene.npc_struck(si) || n.locked || self.moving(scene, i) {
                scene.npc_bend_broken(si);
            } else if n.main != ATTACKING && !scene.npc_busy(si) {
                scene.npc_unbend(si, false);
            }
        }
    }

    /// Runs (retreat, archery path) that no decision interrupts; true while one is under way.
    pub(super) fn archer_running(&mut self, scene: &mut Scene, i: usize, hp: Vec2) -> bool {
        match self.npcs[i].sub {
            ARCHER_RETIRE | ARCHER_RUN_ON_PATH | ARCHER_FINAL_SPRINT if self.moving(scene, i) => true,
            ARCHER_RETIRE | ARCHER_RETIRE_TURN => {
                self.npcs[i].sub = ARCHER_RETIRE_TURN;
                self.step_retire_turn(scene, i, hp)
            }
            ARCHER_RUN_ON_PATH | ARCHER_FINAL_SPRINT => {
                if self.next_archery_point(scene, i) {
                    return true;
                }
                // The game turns him to the point's own facing first (`(4, 0xc8)`), a turn he
                // takes back when he aims [eng].
                self.face_point(scene, i, hp);
                (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_OBSERVING, 0);
                false
            }
            _ => false,
        }
    }

    /// One tick of `(4, 0xb6)`: back toward `hp` (`FUN_00412f70`); true while still turning [bin].
    fn step_retire_turn(&mut self, scene: &mut Scene, i: usize, hp: Vec2) -> bool {
        let me = self.pos(scene, i);
        let cur = facing(&scene.sprites[self.npcs[i].sprite]);
        let wanted = dir_from_vector(hp.0 - me.0, hp.1 - me.1);
        if cur != wanted {
            let next = crate::orders::step_turn(cur, wanted);
            self.face(scene, i, next);
            if next != wanted {
                return true;
            }
        }
        (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_OBSERVING, 0);
        false
    }

    /// Combat decision of an archer who sees his target `h`. False when he fights hand to hand.
    pub(super) fn chase_archer(
        &mut self,
        scene: &mut Scene,
        i: usize,
        h: usize,
        hp: Vec2,
        h_layer: Option<u16>,
        tick: u64,
    ) -> bool {
        let super::Npc { sprite: si, sub: cur, next_act, role, .. } = self.npcs[i];
        let fought = scene.hero_melee_target(h) == Some(si)
            || self.npc_of(h).is_some_and(|j| self.npcs[j].target == Some(si) && self.npcs[j].sub == SWORDFIGHT);
        // Drawn into the fight (`(4, 0xa0)`) he stays in it, although some bowmen have no strike to give.
        let drawn = cur == SWORDFIGHT;
        if (fought || drawn) && dist(self.pos(scene, i), hp) <= MELEE_MAX {
            // `0x43e1fb..0x43e254`: a forest merry man leaves the map instead [bin].
            if self.is_forest_merry_archer(scene, i) && self.start_leave_map(scene, i, tick) {
                return true;
            }
            let armed = !scene.usable_strikes(si).is_empty();
            if armed || drawn {
                scene.npc_bend_broken(si);
            }
            if armed {
                return false;
            }
            if drawn {
                self.turn_to(scene, i, hp);
                return true;
            }
        }
        // Between two decisions: aiming, or watching an enemy out of range.
        let aimed = matches!(cur, BOW_LOADING | BOW_AIMING);
        if tick < next_act && (aimed || cur == BOW_OBSERVING) {
            self.turn_to(scene, i, hp);
            return true;
        }
        if self.archery.quiver.get(&si) == Some(&0) {
            self.out_of_arrows(scene, i, tick);
            return true;
        }
        if matches!(cur, BOW_SHOOTING | BOW_OBSERVING) && !drawn && self.archer_loses_heart(scene, i, tick) {
            return true;
        }
        let covered = self.phalanx.bearer_of.contains_key(&i);
        let danger = !covered && self.archers_fear(i) && Self::archer_in_danger(scene, self.pos(scene, i), h);
        if danger && self.archer_retire(scene, i, hp) {
            return true;
        }
        let range = scene.shoot_range_of(si);
        if !danger
            && !aimed
            && (covered && self.archer_take_cover(scene, i, h)
                || !self.holds_shooting_point(i) && self.join_archery_path(scene, i, h, hp, h_layer)
                || !covered && !self.holds_shooting_point(i) && self.archer_take_cover(scene, i, h))
        {
            return true;
        }
        self.turn_to(scene, i, hp);
        let bent = scene.npc_bent(si);
        if !aimed && !bent && bends_over(self.point3(scene, si), self.point3(scene, h)) && scene.npc_bend(si, h) {
            (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_OBSERVING, 0);
            return true;
        }
        let in_range = self.ground_gap(scene, si, h) <= range;
        if in_range && !aimed && !bent && !scene.npc_bow_up(si) && scene.npc_raise_bow(si, h) {
            (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_LOADING, 0);
        } else if in_range && cur != BOW_AIMING {
            (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_AIMING, tick + Self::aim_ticks(scene, si));
        } else if in_range && scene.npc_shoot(si, h) {
            self.npcs[i].sub = BOW_SHOOTING;
            if role == Role::Guard || self.is_forest_merry_archer(scene, i) {
                let full = if role == Role::Guard { QUIVER } else { FOREST_MERRY_QUIVER };
                let left = self.archery.quiver.entry(si).or_insert(full);
                *left = left.saturating_sub(1);
            }
        } else {
            (self.npcs[i].sub, self.npcs[i].next_act) = (BOW_OBSERVING, tick + OBSERVE_TICKS);
        }
        true
    }

    /// Door point and layer of the nearest open building with an arrow reserve (`FUN_00417ed0(0, 1)`,
    /// [`Ai::house_door`]) [bin]. If he cannot get there he flees; the game returns him to duty (`0x42cd9e`) [eng].
    pub(super) fn arrow_reserve(&self, scene: &Scene, i: usize) -> Option<(Vec2, u16)> {
        self.house_door(scene, i, None, true).map(|d| (d.outside, d.layer))
    }

    /// Decision 0x14: run for arrows, else decision 3: forest merry men on foot leave the map (`0x43210b`), the
    /// others flee [bin].
    fn out_of_arrows(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.archery.posts.remove(&self.npcs[i].sprite);
        self.set(i, FLEEING, RUN_FOR_ARROWS, u64::MAX);
        if let Some((p, layer)) = self.arrow_reserve(scene, i) {
            if self.arrived_on(scene, i, p, layer) {
                self.refill_quiver(scene, i, tick);
                return;
            }
            if self.go_to(scene, i, p, Some(layer), true) && self.moving(scene, i) {
                return;
            }
        }
        if !(self.is_forest_merry_man(scene, i) && self.start_leave_map(scene, i, tick)) {
            self.flee(scene, i, tick);
        }
    }

    /// Soldier of the heroes' side on foot in a forest level (`0x435d3e`, `0x432116`, `0x42cefb`, `0x43e207`)
    /// [bin].
    pub(super) fn is_forest_merry_man(&self, scene: &Scene, i: usize) -> bool {
        self.forest && self.npcs[i].role == Role::Friendly && !rides(scene, self.npcs[i].sprite)
    }

    /// ... with a bow (`soldier+0x258 != 0`, `0x435d2b`, `0x43e241`) [bin].
    pub(super) fn is_forest_merry_archer(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].ranged && self.is_forest_merry_man(scene, i)
    }

    /// `FUN_0044d1d0`: run to the nearest `HIRN/POW ` exit. False without one, or without a way to it [bin].
    pub(super) fn start_leave_map(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let me = self.pos(scene, i);
        let Some((exit, on_map)) = nearest_exit(scene, me) else { return false };
        let si = self.npcs[i].sprite;
        self.archery.posts.remove(&si);
        self.release_seek_sprite(si);
        let n = &mut self.npcs[i];
        (n.target, n.tracking, n.body, n.head, n.last_seen) = (None, false, None, 0.0, on_map);
        if dist(me, on_map) < LEAVE_MAP_ARRIVED {
            self.begin_leave_map_offscreen(scene, i, exit);
            return true;
        }
        let goes = self.go_to(scene, i, on_map, Some(exit.layer), true);
        if goes {
            self.set(i, FLEEING, MERRY_MAN_RUN_TO_LEAVE_MAP, tick + LEAVE_MAP_RETRY_TICKS);
        }
        goes
    }

    /// `(6, 0xe8) MERRY_MAN_RUN_TO_LEAVE_MAP` (`0x42bed2..0x42c048`) [bin].
    pub(super) fn run_to_leave_map(&mut self, scene: &mut Scene, i: usize, arrived: bool, timed_out: bool, tick: u64) {
        let Some((exit, on_map)) = nearest_exit(scene, self.npcs[i].last_seen) else {
            self.flee(scene, i, tick);
            return;
        };
        if arrived {
            if dist(self.pos(scene, i), on_map) < LEAVE_MAP_ARRIVED {
                self.begin_leave_map_offscreen(scene, i, exit);
                return;
            }
            if !self.go_to(scene, i, on_map, Some(exit.layer), true) {
                self.flee(scene, i, tick);
                return;
            }
        }
        if arrived || timed_out {
            self.npcs[i].until = tick + LEAVE_MAP_RETRY_TICKS;
        }
    }

    fn begin_leave_map_offscreen(&mut self, scene: &mut Scene, i: usize, exit: ExitPoint) {
        let off_map = exit_off_map(exit, scene.backdrop.width as f32, scene.backdrop.height as f32);
        self.set(i, FLEEING, MERRY_MAN_LEAVE_MAP, u64::MAX);
        if !self.go_direct(scene, i, off_map, true) {
            self.leave_map_offscreen(scene, i, true);
        }
    }

    /// `(6, 0xe9) MERRY_MAN_LEAVE_MAP` (`0x42c049..0x42c065`): off the map he is hidden, his AI off [bin].
    pub(super) fn leave_map_offscreen(&mut self, scene: &mut Scene, i: usize, arrived: bool) {
        if arrived {
            self.halt(scene, i);
            scene.sprites[self.npcs[i].sprite].hidden = true;
            self.set(i, NONE, MERRY_MAN_LEAVE_MAP, u64::MAX);
        }
    }

    fn refill_quiver(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.archery.quiver.insert(self.npcs[i].sprite, QUIVER);
        let at = self.npcs[i].last_seen;
        let flags = super::SEEK_FLAG_LOOK_DIRECTED;
        self.start_seek_search_with_flags(scene, i, at, super::BODY_SEARCH_RADIUS, flags, tick);
    }

    /// `(6, 0xdf)` REACHPOINT: he fills the quiver and searches around the enemy's last place [bin].
    pub(super) fn run_for_arrows(&mut self, scene: &mut Scene, i: usize, arrived: bool, tick: u64) {
        if !arrived {
            return;
        }
        if self.arrow_reserve(scene, i).is_some_and(|(p, layer)| self.arrived_on(scene, i, p, layer)) {
            self.refill_quiver(scene, i, tick);
        } else {
            self.out_of_arrows(scene, i, tick); // pushed off his way
        }
    }

    /// Per step: forgets the path places of archers who left the fight.
    pub(super) fn prune_archery(&mut self, scene: &Scene) {
        let archery = &mut self.archery;
        if archery.posts.is_empty() && archery.barred.is_empty() {
            return;
        }
        let fights = |s: &usize| {
            self.npcs.iter().any(|n| n.sprite == *s && n.main == ATTACKING && !scene.npc_disabled(n.sprite))
        };
        archery.posts.retain(|s, _| fights(s));
        archery.barred.retain(fights);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn danger_depends_on_heading_and_gait() {
        for (sector, moving, running, d) in [
            (0, false, false, 150.0),
            (0, true, false, 250.0),
            (0, true, true, 300.0),
            (15, true, true, 250.0),
            (2, true, true, 180.0),
            (4, true, true, 100.0),
            (8, true, true, 80.0),
        ] {
            assert_eq!(danger_distance(sector, moving, running), d, "sector {sector}");
        }
    }

    #[test]
    fn archers_join_a_path_at_its_near_end() {
        let path = |shoot: &[bool]| {
            let point = |(k, &shoot)| ArcheryPoint { x: 100 * k as u16, y: 0, area: 0, u: 0, shoot, u2: 0 };
            ArcheryPath { area: 0, u: 0, poly: Vec::new(), points: shoot.iter().enumerate().map(point).collect() }
        };
        let p = path(&[false, false, true, true, false, false]);
        assert_eq!(join_point(&p, (90.0, 0.0), |_| true, |_| true), Some((1, 1)));
        assert_eq!(join_point(&p, (520.0, 0.0), |_| true, |_| true), Some((5, -1)));
        assert_eq!(join_point(&p, (90.0, 0.0), |_| true, |_| false), None);
        // Between shooting points: the one before or after the nearest free point.
        let p = path(&[true, false, false, true]);
        assert_eq!(join_point(&p, (160.0, 0.0), |_| true, |k| k != 0), Some((2, 1)));
        assert_eq!(join_point(&p, (140.0, 0.0), |_| true, |k| k != 3), Some((1, -1)));
    }

    #[test]
    fn posts_round_trip() {
        let a = Archery {
            posts: [(4, Post { path: 1, point: 3, dir: -1, holding: true })].into(),
            barred: [9].into(),
            quiver: [(4, 0)].into(),
        };
        let mut w = BinWriter::default();
        w.put(&a);
        assert_eq!(BinReader::new(&w.into_bytes()).get::<Archery>().unwrap(), a);
    }
}
