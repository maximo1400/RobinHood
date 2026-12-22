//! Movement and turning. Stride depends on facing after the turn. See notes/movement.md.
//! Movement — 0x5740b0 FUN_005b86b0 FUN_005b8050 FUN_005b7820 FUN_005bdc20
//! Turn and arrival — 0x55f0f0 0x55f140 0x55f210 FUN_00464b20 [bin] 0x679e40 0x677db8 FUN_00467a50

use crate::anim::{self, AnimTable, dir_from_vector, ids};
use crate::formats::rhs::RhsObject;
use crate::nav::{NavMesh, PathPoint, Vec2};

/// FUN_005b86b0 0x464d96 [bin]
pub const SPEED: f32 = 1.0;
/// FUN_005b86b0 0x5b8ac7 0x679e40 [bin]
pub const TURN_SPEED_FACTOR: f32 = 0.6;
/// FUN_005b86b0 0x5b8ad5..0x5b8ae9 0x677db8 [bin]
pub const TURN_MIN_STEP: f32 = 0.7;

/// 0x55f0f0 [bin]
pub fn step_turn(current: u8, wanted: u8) -> u8 {
    let cur = current & 15;
    let diff = wanted.wrapping_sub(cur) & 15;
    if diff == 0 {
        cur
    } else if diff < 8 {
        (cur + 1) & 15
    } else {
        cur.wrapping_sub(1) & 15
    }
}

#[derive(Debug, Clone)]
pub struct Mover {
    pub pos: Vec2,
    pub area: Option<usize>,
    pub layer: u16,
    pub dir: u8,
    pub path: Vec<PathPoint>,
    pub next: usize,
    pub running: bool,
    /// FUN_00412240 FUN_005b86b0
    pub speed: f32,
    pub anim: u16,
    pub group: usize,
    /// Frame index and tick counter inside it (`+0x186` / `+0x188`); `u16::MAX` = just reset.
    pub frame: usize,
    pub frame_tick: u16,
    pub anim_start: u64,
    pub ticks: u64,
    pub crouched: bool,
    /// Soldier +0xa2c [bin]. Updated on completion of the raise or lower order.
    pub weapon_ready: bool,
    pub climb: crate::climb::ClimbState,
    pub avoid: crate::avoid::Avoid,
}

impl Mover {
    pub fn new(pos: Vec2, area: Option<usize>, layer: u16, dir: u8, anim: u16, group: usize) -> Mover {
        Mover {
            pos,
            area,
            layer,
            dir: dir & 15,
            path: Vec::new(),
            next: 0,
            running: false,
            speed: SPEED,
            anim,
            group,
            frame: 0,
            frame_tick: u16::MAX,
            anim_start: 0,
            ticks: 0,
            crouched: false,
            weapon_ready: false,
            climb: Default::default(),
            avoid: Default::default(),
        }
    }

    pub fn is_moving(&self) -> bool {
        self.next < self.path.len()
    }

    /// Feet rounded to map pixels.
    pub fn feet(&self) -> (i32, i32) {
        (self.pos.0.round() as i32, self.pos.1.round() as i32)
    }

    pub fn remaining_path(&self) -> Vec<Vec2> {
        if !self.is_moving() {
            return Vec::new();
        }
        std::iter::once(self.pos).chain(self.path[self.next..].iter().map(|p| p.pos)).collect()
    }

    pub fn follow(&mut self, path: Vec<PathPoint>, running: bool, obj: &RhsObject, table: &AnimTable) -> bool {
        if path.is_empty() {
            return false;
        }
        self.speed = SPEED;
        self.avoid.reset();
        self.avoid.to_place = false;
        let was_moving = self.is_moving();
        let was_picking = self.climb.pick.take().is_some();
        if self.climb.transit.is_some() {
            self.path = path;
            self.next = 0;
            if running {
                self.crouched = false;
            }
            self.running = running;
            self.running = self.move_anim(table) == ids::RUN;
            return true;
        }
        self.climb.at_link = None;
        let first_far = path.iter().position(|p| dist(p.pos, self.pos) > 0.5).unwrap_or(path.len());
        self.path = path;
        self.next = first_far;
        if first_far > 0 && first_far < self.path.len() && self.path[first_far - 1].link.is_some() {
            self.climb.at_link = Some(first_far - 1);
        }
        if !self.is_moving() {
            self.path.clear();
            self.next = 0;
            if was_picking {
                self.go_idle(obj, table);
            }
            return false;
        }
        if running {
            self.crouched = false;
        }
        let was_running = self.running;
        self.running = running && table.has(ids::RUN);
        if self.changing_weapon() {
            return true;
        }
        if self.weapon_ready {
            if !was_moving || was_running != self.running {
                self.start_gait(was_moving, obj, table);
                return true;
            }
            if matches!(self.anim, 144 | 147 | 149) {
                return true; // keep the first strides across a replan
            }
        }
        let anim = self.move_anim(table);
        if (anim != self.anim || self.frame_tick == u16::MAX) && !crate::actions::bush::holds_pose(self) {
            self.set_anim(anim, obj, table);
        }
        true
    }

    /// Where a new path must start: the far end of a door / ladder / jump in progress (the crossing
    /// is always finished first), else where the character stands.
    pub fn plan_from(&self) -> (Option<usize>, Vec2) {
        match &self.climb.transit {
            Some(t) => (Some(t.end().area), t.end().pos),
            None => (self.area, self.pos),
        }
    }

    pub fn cancel_transit(&mut self, nav: Option<&NavMesh>) -> bool {
        let Some(t) = self.climb.transit.take() else {
            return false;
        };
        self.path.clear();
        self.next = 0;
        self.climb.at_link = None;
        self.climb.lift = 0.0;
        self.climb.falls = None;
        let inside = |a: usize| nav.and_then(|n| n.areas.get(a)).is_some_and(|x| x.layer == self.layer && x.contains(self.pos));
        if self.area.is_some_and(inside) {
            return true;
        }
        let near = nav.and_then(|n| n.resolve(self.pos, Some(self.layer), 64).map(|(a, p)| (a, p, n.areas[a].layer)));
        match near {
            Some((a, p, layer)) if layer == self.layer => (self.area, self.pos) = (Some(a), p),
            _ => {
                let end = t.end();
                (self.area, self.pos, self.layer) = (Some(end.area), end.pos, end.layer);
            }
        }
        self.climb.shaft = self.area.and_then(|a| nav.and_then(|n| crate::climb::shaft_of(n, a)));
        true
    }

    pub(crate) fn changing_weapon(&self) -> bool {
        matches!(self.anim, 141 | 142 | 233)
    }

    /// 0x4a3040, 0x469770 [bin]. Order 10 keeps its stride. 150 belongs to turn
    /// order 0x32 (0x4a3819) and has no movement in the soldier banks.
    pub(crate) fn ready_anim(&self, anim: u16, table: &AnimTable) -> u16 {
        let ready = match anim {
            7 => 151,
            34 | 36 | 37 | 39 => anim + 193,
            _ => return anim,
        };
        if self.weapon_ready && table.has(ready) { ready } else { anim }
    }

    /// 0x46b81e..0x46b9a8: start walking, run from a walk or slow to a walk.
    pub(crate) fn start_gait(&mut self, was_moving: bool, obj: &RhsObject, table: &AnimTable) {
        let start = if !was_moving { 144 } else if self.running { 149 } else { 147 };
        let anim = if self.weapon_ready && table.has(start) { start } else { self.move_anim(table) };
        self.set_anim(anim, obj, table);
    }

    pub(crate) fn end_gait(&mut self, obj: &RhsObject, table: &AnimTable) {
        let stop = if self.running { 148 } else { 146 };
        if self.weapon_ready && table.has(stop) {
            self.set_anim(stop, obj, table);
        } else {
            self.go_idle(obj, table);
        }
    }

    pub fn move_anim(&self, table: &AnimTable) -> u16 {
        let sneak = crate::actions::ids::CROUCH_WALK;
        if self.running && table.has(ids::RUN) {
            ids::RUN
        } else if self.weapon_ready && table.has(143) {
            143
        } else if self.crouched && table.has(sneak) {
            sneak
        } else {
            ids::WALK
        }
    }

    pub fn stop(&mut self, obj: &RhsObject, table: &AnimTable) {
        if let Some(t) = &self.climb.transit {
            let end = t.end_idx();
            if self.path.get(end) == Some(t.end()) {
                self.path.truncate(end + 1);
            } else {
                self.path = vec![PathPoint { link: None, ..*t.end() }];
                self.next = 0;
            }
            return;
        }
        self.path.clear();
        self.next = 0;
        self.climb.pick = None;
        self.climb.at_link = None;
        if !self.changing_weapon() {
            self.end_gait(obj, table);
        }
    }

    pub(crate) fn set_anim(&mut self, anim: u16, obj: &RhsObject, table: &AnimTable) {
        self.anim = anim;
        self.group = table.group(obj, anim, self.dir).unwrap_or(self.group);
        self.frame = 0;
        self.frame_tick = u16::MAX;
        self.anim_start = self.ticks;
    }

    pub(crate) fn go_idle(&mut self, obj: &RhsObject, table: &AnimTable) {
        let crouch_idle = crate::actions::ids::CROUCH_IDLE;
        let idle = if self.weapon_ready && table.has(140) {
            140
        } else if self.crouched && table.has(crouch_idle) {
            crouch_idle
        } else {
            [ids::IDLE_REST, ids::STAND].into_iter().find(|&a| table.has(a)).unwrap_or(self.anim)
        };
        self.set_anim(idle, obj, table);
    }

    /// One 40 ms tick.
    pub fn step(&mut self, obj: &RhsObject, table: &AnimTable) {
        self.ticks += 1;
        self.climb.vis_change = None;
        if !self.is_moving() {
            return;
        }
        if crate::actions::bush::exit_before_move(self, obj, table) {
            return;
        }
        if crate::climb::step_pick(self, obj, table) {
            return;
        }
        if crate::climb::step(self, obj, table) {
            if !self.is_moving() {
                self.path.clear();
                self.next = 0;
                self.go_idle(obj, table);
            }
            return;
        }
        // A point he stands on already gives no direction.
        let ahead = &self.path[self.next..];
        let target = ahead.iter().find(|p| dist(p.pos, self.pos) > 0.01).unwrap_or(&ahead[0]).pos;
        let mut twice = false;
        let mut fixed = None;
        // A charge keeps its own gallop until the AI ends it (`0x48162b`).
        let charging = self.running && self.anim == crate::actions::ids::CHARGE;
        let base = if charging {
            self.anim
        } else if self.weapon_ready && matches!(self.anim, 144 | 147 | 149) && !self.last_tick(obj) {
            self.anim
        } else if self.weapon_ready && self.anim == 144 && self.running && table.has(149) {
            149
        } else {
            self.move_anim(table)
        };
        let want = match self.climb.shaft.and_then(|s| crate::climb::shaft_anim(s, target.1 < self.pos.1, self.running, table)) {
            Some((a, t2, d)) => {
                twice = t2;
                fixed = d;
                self.ready_anim(a, table)
            }
            None => base,
        };
        if want != self.anim {
            self.set_anim(want, obj, table);
        }
        // FUN_00464b20 0x55f0f0 FUN_005b86b0 0x5b8aa5 [bin]
        let straight = || dir_from_vector(target.0 - self.pos.0, target.1 - self.pos.1);
        let wanted = fixed.or(self.avoid.heading).unwrap_or_else(straight);
        if fixed.is_some() {
            self.dir = wanted;
        } else {
            self.dir = step_turn(self.dir, wanted);
        }
        let still_turning = fixed.is_none() && self.dir != wanted;
        self.group = table.group(obj, self.anim, self.dir).unwrap_or(self.group);
        let Some(mut step) = self.frame_step(obj, twice) else { return };
        if step == 0.0 {
            return;
        }
        step *= self.speed;
        if still_turning {
            step = (step * TURN_SPEED_FACTOR).max(TURN_MIN_STEP);
        }
        self.advance(step);
        if !self.is_moving() {
            self.path.clear();
            self.next = 0;
            self.end_gait(obj, table);
        }
    }

    fn last_tick(&self, obj: &RhsObject) -> bool {
        let frames = &obj.groups[self.group].frames;
        frames.is_empty() || (self.frame + 1 >= frames.len() && self.frame_tick != u16::MAX
            && self.frame_tick >= frames[frames.len() - 1].duration)
    }

    /// Advance the frame clock one tick, or two when `twice`; returns the stride of the frames that
    /// start now, `None` without frames.
    pub(crate) fn frame_step(&mut self, obj: &RhsObject, twice: bool) -> Option<f32> {
        let first = self.frame_stride(obj)?;
        Some(if twice { first + self.frame_stride(obj)? } else { first })
    }

    /// One tick of the frame clock (`FUN_005b7820` mode 0): |extra| × speed of a frame that starts now, else 0.
    fn frame_stride(&mut self, obj: &RhsObject) -> Option<f32> {
        let g = &obj.groups[self.group];
        if g.frames.is_empty() {
            return None;
        }
        self.frame %= g.frames.len();
        self.frame_tick = self.frame_tick.wrapping_add(1);
        if self.frame_tick != 0 && self.frame_tick > g.frames[self.frame].duration {
            self.frame = (self.frame + 1) % g.frames.len();
            self.frame_tick = 0;
        }
        if self.frame_tick != 0 {
            return Some(0.0);
        }
        Some(g.frames[self.frame].extra.unsigned_abs() as f32 * SPEED)
    }

    /// Advance a play-once / hold animation one tick (mode 8: stays on the last frame).
    pub(crate) fn play_tick(&mut self, obj: &RhsObject, hold: bool) {
        let g = &obj.groups[self.group];
        if g.frames.is_empty() {
            return;
        }
        self.frame = self.frame.min(g.frames.len() - 1);
        self.frame_tick = self.frame_tick.wrapping_add(1);
        if self.frame_tick != 0 && self.frame_tick > g.frames[self.frame].duration {
            if self.frame + 1 < g.frames.len() {
                self.frame += 1;
                self.frame_tick = 0;
            } else if hold {
                self.frame_tick = g.frames[self.frame].duration;
            } else {
                self.frame = 0;
                self.frame_tick = 0;
            }
        }
    }

    pub(crate) fn group_ticks(&self, obj: &RhsObject) -> u64 {
        obj.groups.get(self.group).map_or(0, anim::group_ticks)
    }

    /// Walk `d` along the path. A stride ends at the path point it reaches: the walker is put on it and
    /// the rest of the stride is lost.
    /// 0x560460 0x5b9397..0x5b9465 [bin]
    pub(crate) fn advance(&mut self, d: f32) {
        self.climb.stride = d;
        if self.avoid.on || !self.avoid.around.is_empty() {
            self.avoid.due = Some(d); // `Self::step_around`
        } else {
            self.advance_straight(d);
        }
    }

    pub(crate) fn advance_straight(&mut self, d: f32) {
        while d > 0.0 && self.is_moving() {
            let p = self.path[self.next];
            let rem = dist(self.pos, p.pos);
            if rem > d {
                let t = d / rem;
                self.pos = (self.pos.0 + (p.pos.0 - self.pos.0) * t, self.pos.1 + (p.pos.1 - self.pos.1) * t);
                break;
            }
            self.pos = p.pos;
            self.area = Some(p.area);
            self.layer = p.layer;
            self.next += 1;
            self.avoid.reset();
            if p.link.is_some() && self.next < self.path.len() {
                // A door, lift stop or jump: `crate::climb::prepare` takes over next tick.
                self.climb.at_link = Some(self.next - 1);
                break;
            }
            if rem > 0.0 {
                break;
            }
        }
    }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Heroes farther apart than this do not count as a formation (`0x677df0`).
const FORMATION_REACH: f32 = 70.0;
/// Heroes closer than this are spread out again (`0x677438`).
const FORMATION_CROWD: f32 = 10.0;
/// Radius of the circle a scattered group ends on (`0xc1b80000` at `0x4cb37e`).
const GROUP_RADIUS: f32 = 23.0;
/// [eng] Slack between the walls a spot is pushed out of and the free ground of the paths.
const SPOT_SEARCH: i32 = 4;

/// Goals of a group sent to `target`, one per hero standing at `from`; `None`: no room, he stays.
/// A group in formation keeps its offsets from its middle. Others go on a circle around the target. A spot in or
/// behind a wall is pushed back to the target's side (`FUN_004f5e50`, `0x4cb26b`).
/// FUN_004cac00 [bin]
pub fn group_targets(nav: &NavMesh, area: usize, target: Vec2, from: &[Vec2]) -> Vec<Option<Vec2>> {
    let n = from.len();
    if n < 2 {
        return from.iter().map(|_| nav.areas[area].nearest_free(target, nav.half, SPOT_SEARCH)).collect();
    }
    let push = crate::actions::legup::PushOut::new(nav, nav.areas[area].layer, target);
    let free = |p: Vec2| nav.areas[area].nearest_free(push.spot(p, nav.half)?, nav.half, SPOT_SEARCH);
    if in_formation(from) {
        let sum = from.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        let mid = (sum.0 / n as f32, sum.1 / n as f32);
        return from.iter().map(|p| free((target.0 + p.0 - mid.0, target.1 + p.1 - mid.1))).collect();
    }
    let mut out = vec![None; n];
    let mut waiting = Vec::new();
    let mut spots = Vec::new();
    for i in 0..n {
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / n as f32).sin_cos();
        if let Some(p) = free((target.0 + GROUP_RADIUS * sin, target.1 - GROUP_RADIUS * cos)) {
            spots.push(p);
            waiting.push(i);
        }
    }
    deal_spots(from, &mut waiting, &mut spots, &mut out);
    out
}

/// Every hero in turn has a partner within reach. A pair counts once, except towards the last hero.
/// `0x4cae34..0x4caf7b` [bin]
fn in_formation(from: &[Vec2]) -> bool {
    let n = from.len();
    let mut used: Vec<(usize, usize)> = Vec::new();
    (0..n).all(|i| {
        let near = (0..n).find(|&j| {
            let seen = used.contains(&(i.min(j), i.max(j)));
            j != i && (j == n - 1 || !seen) && dist(from[i], from[j]) < FORMATION_REACH
        });
        near.is_some_and(|j| {
            used.push((i.min(j), i.max(j)));
            dist(from[i], from[j]) > FORMATION_CROWD
        })
    })
}

/// Each hero asks for the spot nearest to him; a spot goes to the farthest of those who ask.
/// `0x4cb805..0x4cbda8` [bin]
fn deal_spots(from: &[Vec2], waiting: &mut Vec<usize>, spots: &mut Vec<Vec2>, out: &mut [Option<Vec2>]) {
    while !spots.is_empty() && !waiting.is_empty() {
        let mut asked: Vec<Vec<usize>> = vec![Vec::new(); spots.len()];
        for &h in waiting.iter() {
            let mut best = 0;
            for k in 1..spots.len() {
                if dist(from[h], spots[k]) < dist(from[h], spots[best]) {
                    best = k;
                }
            }
            asked[best].push(h);
        }
        let mut k = 0;
        while k < spots.len() {
            let Some(&first) = asked[k].first() else {
                k += 1;
                continue;
            };
            let contested = asked[k].len() > 1;
            let far = asked[k].iter().fold(first, |b, &h| if dist(from[h], spots[k]) > dist(from[b], spots[k]) { h } else { b });
            out[far] = Some(spots.remove(k));
            asked.remove(k);
            waiting.retain(|&h| h != far);
            // After a contested spot the scan goes on at the second one (`0x4cbc5a`).
            if contested {
                k = 1;
            }
        }
    }
}

/// Double-click detection for "run" orders: a second click within `DOUBLE_CLICK_MS` and 8 screen px.
#[derive(Debug, Clone, Default)]
pub struct ClickTracker {
    last: Option<(u64, f32, f32)>,
}

/// Windows' default [eng]: Game.exe's own timer (`0x6c1214`) is loaded from `0x6c1248`, which nothing ever sets.
pub const DOUBLE_CLICK_MS: u64 = 500;

impl ClickTracker {
    /// Register a click at screen `(x, y)` and time `ms`; true if it completes a double click.
    pub fn click(&mut self, ms: u64, x: f32, y: f32) -> bool {
        let dbl = self.last.is_some_and(|(t, lx, ly)| ms.saturating_sub(t) <= DOUBLE_CLICK_MS && (lx - x).abs() <= 8.0 && (ly - y).abs() <= 8.0);
        self.last = if dbl { None } else { Some((ms, x, y)) };
        dbl
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;

    #[test]
    fn step_turn_matches_0x55f0f0_including_180_ccw() {
        assert_eq!(step_turn(0, 0), 0);
        assert_eq!(step_turn(0, 1), 1);
        assert_eq!(step_turn(0, 7), 1);
        assert_eq!(step_turn(14, 3), 15);
        // 0x55f11b
        assert_eq!(step_turn(0, 8), 15);
        assert_eq!(step_turn(4, 12), 3);
        assert_eq!(step_turn(0, 9), 15);
        assert_eq!(step_turn(0, 15), 15);
        assert_eq!(step_turn(2, 15), 1);
    }

    /// FUN_005b86b0
    #[test]
    fn mover_step_turn_penalty_matches_post_step_check() {
        let Some(scene) = Scene::test_load("H01_Lin_VL") else { return };
        let robin = scene.heroes()[0];
        let obj = scene.sprites[robin].object();
        let table = AnimTable::new(obj);
        let walk_g = table.group(obj, ids::WALK, 4).unwrap();
        let target = (1000.0f32, 0.0f32); // east = dir 4
        let make = |start_dir: u8| {
            let mut m = Mover::new((0.0, 0.0), Some(0), 0, start_dir, ids::WALK, walk_g);
            m.path = vec![PathPoint { pos: target, area: 0, layer: 0, link: None }];
            m.next = 0;
            m
        };
        let mut m_aligned = make(4);
        let mut m_one = make(3); // 1 step away: reaches 4 before stride check
        let mut m_four = make(0); // 4 steps away: still turning (dir=1 != 4)
        // Step until the first non-zero stride frame fires.
        for _ in 0..8 {
            m_aligned.step(obj, &table);
            m_one.step(obj, &table);
            m_four.step(obj, &table);
            if m_aligned.pos.0 > 0.0 {
                break;
            }
        }
        assert!(m_aligned.pos.0 > 0.0);
        assert_eq!(m_one.dir, 4);
        assert!((m_one.pos.0 - m_aligned.pos.0).abs() < 1e-4, "1-step turn takes full stride");
        assert!(m_four.dir < 4, "4-step turn still turning");
        let expected_penalized = (m_aligned.pos.0 * TURN_SPEED_FACTOR).max(TURN_MIN_STEP);
        assert!(
            (m_four.pos.0 - expected_penalized).abs() < 1e-3,
            "multi-step turn stride {} != expected {}",
            m_four.pos.0,
            expected_penalized
        );
    }

    /// 0x560460 0x5b9465 [bin]
    #[test]
    fn a_stride_ends_at_the_path_point_it_reaches() {
        let mut m = Mover::new((0.0, 0.0), Some(0), 0, 4, ids::WALK, 0);
        m.path = [3.0, 20.0].map(|x| PathPoint { pos: (x, 0.0), area: 0, layer: 0, link: None }).to_vec();
        m.advance(5.0);
        assert_eq!((m.pos.0, m.next), (3.0, 1));
        m.advance(5.0);
        assert_eq!(m.pos.0, 8.0);
    }

    /// FUN_004cac00 [bin]
    #[test]
    fn groups_keep_their_formation_or_spread_on_a_circle() {
        let Some(scene) = Scene::test_load("H01_Lin_VL") else { return };
        let nav = scene.nav.as_ref().unwrap();
        let near = |a: Vec2, b: Vec2| dist(a, b) < 0.01;
        let open = |area: usize, c: Vec2| {
            (0..16).all(|i| {
                let (s, c2) = (i as f32 * std::f32::consts::TAU / 16.0).sin_cos();
                [23.0, 50.0].iter().all(|r| {
                    let p = (c.0 + r * s, c.1 + r * c2);
                    nav.areas[area].nearest_free(p, nav.half, SPOT_SEARCH).is_some_and(|q| near(p, q))
                })
            })
        };
        let (area, at) = (0..nav.areas.len())
            .find_map(|a| {
                let b = nav.areas[a].bbox;
                (0..400).find_map(|k| {
                    let p = (b.0 + (b.2 - b.0) * ((k % 20) as f32 + 0.5) / 20.0, b.1 + (b.3 - b.1) * ((k / 20) as f32 + 0.5) / 20.0);
                    let p = (p.0.floor(), p.1.floor());
                    open(a, p).then_some((a, p))
                })
            })
            .unwrap();
        // Three men about 40 px apart walk as they stand.
        let line = [(0.0, 0.0), (40.0, 0.0), (20.0, 30.0)];
        let got = group_targets(nav, area, at, &line);
        for (g, p) in got.iter().zip(line) {
            assert!(near(g.unwrap(), (at.0 + p.0 - 20.0, at.1 + p.1 - 10.0)), "{got:?}");
        }
        // Two never count as a formation: they end above and below the point, each on his side.
        let got = group_targets(nav, area, at, &[(at.0, at.1 + 300.0), (at.0, at.1 - 300.0)]);
        assert!(near(got[0].unwrap(), (at.0, at.1 + 23.0)) && near(got[1].unwrap(), (at.0, at.1 - 23.0)), "{got:?}");
        // Both ask for the upper spot: the farther one gets it.
        let got = group_targets(nav, area, at, &[(at.0, at.1 - 100.0), (at.0, at.1 - 300.0)]);
        assert!(near(got[1].unwrap(), (at.0, at.1 - 23.0)) && near(got[0].unwrap(), (at.0, at.1 + 23.0)), "{got:?}");
        // Crowded men spread out.
        let got = group_targets(nav, area, at, &[at, (at.0 + 5.0, at.1), (at.0, at.1 + 5.0)]);
        assert!(got.iter().all(|g| (dist(g.unwrap(), at) - 23.0).abs() < 0.01), "{got:?}");
    }

    /// `FUN_004f5e50` [bin]
    #[test]
    fn group_spots_stay_on_the_clicked_side_of_a_wall() {
        let Some(scene) = Scene::test_load("H01_Lin_VL") else { return };
        let nav = scene.nav.as_ref().unwrap();
        let mut pushed = 0;
        for (area, a) in nav.areas.iter().enumerate().filter(|(_, a)| !a.interior) {
            for at in a.outline.iter().filter_map(|&p| a.nearest_free(p, nav.half, 8)) {
                let push = crate::actions::legup::PushOut::new(nav, a.layer, at);
                for (i, g) in group_targets(nav, area, at, &[(at.0, at.1 + 300.0), (at.0, at.1 - 300.0)]).into_iter().enumerate() {
                    let Some(g) = g else { continue };
                    let own = (at.0, at.1 + if i == 0 { GROUP_RADIUS } else { -GROUP_RADIUS });
                    pushed += usize::from(dist(g, own) > 0.5 && dist(g, (own.0, 2.0 * at.1 - own.1)) > 0.5);
                    let back = push.spot(g, (0.0, 0.0));
                    assert!(back.is_some_and(|b| dist(b, g) <= 6.0), "area {area}: {at:?} -> {g:?}, pushed {back:?}");
                }
            }
        }
        assert!(pushed > 20, "{pushed}");
    }
}
