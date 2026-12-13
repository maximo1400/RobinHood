//! Movement orders for player characters (see `notes/movement.md`).
//!
//! Confirmed from Game.exe:
//! * The move animation is the order's action: 6 walk, 10 run (`RecordMove` 0x5740b0). The sprite
//!   plays `table[anim] + facing` (`FUN_005b86b0` → `FUN_005b8050`).
//! * Frames advance as in `FUN_005b7820` (a frame lasts `duration + 1` ticks); when a frame starts the
//!   character moves |extra| × speed pixels (`FUN_005bdc20`).
//! * Turn rate (`0x55f0f0` / `0x55f140` / `0x55f210`, called before `FUN_005b86b0` in `FUN_00464b20`) [bin]:
//!   normal walking turns 1/16 step per tick toward wanted facing (`diff = (wanted - dir) & 15`,
//!   `+1` when `diff < 8`, `-1` when `diff >= 8`); fast turns (`0x55f140`, element `0x1c`) step 2/16;
//!   inertial turns (`0x55f210`, `[sprite+0x102] != 0`) ramp momentum ±1/tick to ±2 before turning 1/16.
//!   When current facing `+0xd8` still differs from wanted `+0xda` after stepping, `FUN_005b86b0`
//!   multiplies stride by `0.6` (`[0x679e40]`) clamped up to `0.7` (`[0x677db8]`).
//! * Arrived (order state 2 in `FUN_00467a50`): the character switches to action 0 (idle).

use crate::anim::{self, AnimTable, dir_from_vector, ids};
use crate::formats::rhs::RhsObject;
use crate::nav::{NavMesh, PathPoint, Vec2};

/// Speed factor of a plain move order (`param_5` of `FUN_005b86b0`, `0x464d96` = `1.0f`) [bin].
pub const SPEED: f32 = 1.0;
/// Movement stride multiplier while still turning (`FUN_005b86b0` `0x5b8ac7`, `[0x679e40]`) [bin].
pub const TURN_SPEED_FACTOR: f32 = 0.6;
/// Minimum stride while still turning (`FUN_005b86b0` `0x5b8ad5..0x5b8ae9`, `[0x677db8]`) [bin].
pub const TURN_MIN_STEP: f32 = 0.7;

/// Advance `current` facing (0..15) one tick toward `wanted` (`0x55f0f0`, `RHObjPosition::StepTurn`) [bin].
///
/// Normal walking / turning steps 1/16 clockwise when `(wanted - current) & 15 < 8`, and 1/16
/// counter-clockwise when `>= 8` (exact 180° `diff == 8` turns counter-clockwise: `cmp dx, 8; jae`).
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

/// Fast turn: up to 2/16 steps per tick toward `wanted` (`0x55f140`, element `0x1c`) [bin].
pub fn step_turn_fast(current: u8, wanted: u8) -> u8 {
    let cur = current & 15;
    let diff = wanted.wrapping_sub(cur) & 15;
    if diff == 0 {
        cur
    } else if diff < 8 {
        (cur + diff.min(2)) & 15
    } else {
        let ccw = 16 - diff;
        cur.wrapping_sub(ccw.min(2)) & 15
    }
}

/// Inertial turn (`0x55f210`, used by `0x55f0f0` when `[sprite+0x102] != 0`): ramps signed
/// `momentum` (`[ecx+0xd9]`) toward ±2 before advancing facing 1/16 per tick [bin].
pub fn step_turn_inertial(current: u8, wanted: u8, momentum: &mut i8) -> u8 {
    let cur = current & 15;
    let diff = wanted.wrapping_sub(cur) & 15;
    if diff == 0 {
        return cur;
    }
    if diff < 8 {
        if *momentum >= 2 {
            (cur + 1) & 15
        } else if *momentum < 0 {
            *momentum = 0;
            cur
        } else {
            *momentum += 1;
            cur
        }
    } else if *momentum <= -2 {
        cur.wrapping_sub(1) & 15
    } else if *momentum > 0 {
        *momentum = 0;
        cur
    } else {
        *momentum -= 1;
        cur
    }
}

/// A player character that can be ordered around.
#[derive(Debug, Clone)]
pub struct Mover {
    /// Exact map position of the feet.
    pub pos: Vec2,
    /// Walk area (index into [`NavMesh::areas`]) and layer the character stands on.
    pub area: Option<usize>,
    pub layer: u16,
    /// Current facing (0 = up, clockwise).
    pub dir: u8,
    /// Remaining path; `path[next]` is the point walked to.
    pub path: Vec<PathPoint>,
    pub next: usize,
    pub running: bool,
    /// Stride factor of the order (`FUN_00412240`, 5th argument of `FUN_005b86b0`); 1 for all but
    /// patrol men keeping their places (`ai::patrol`).
    pub speed: f32,
    /// Animation played and its group.
    pub anim: u16,
    pub group: usize,
    /// Frame index and tick counter inside it (`+0x186` / `+0x188`); `u16::MAX` = just reset.
    pub frame: usize,
    pub frame_tick: u16,
    /// Tick the current (idle) animation started at (idle loops are played from the clock).
    pub anim_start: u64,
    /// Ticks simulated.
    pub ticks: u64,
    /// Crouched: moves sneak-walking (16) and idles crouched (14); a run order gets up (`crate::actions`).
    pub crouched: bool,
    /// Door / stairs / ladder / jump in progress ([`crate::climb`]).
    pub climb: crate::climb::ClimbState,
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
            climb: Default::default(),
        }
    }

    pub fn is_moving(&self) -> bool {
        self.next < self.path.len()
    }

    /// Feet rounded to map pixels.
    pub fn feet(&self) -> (i32, i32) {
        (self.pos.0.round() as i32, self.pos.1.round() as i32)
    }

    /// Remaining waypoints including the current position (for the overlay).
    pub fn remaining_path(&self) -> Vec<Vec2> {
        if !self.is_moving() {
            return Vec::new();
        }
        std::iter::once(self.pos).chain(self.path[self.next..].iter().map(|p| p.pos)).collect()
    }

    /// Start following `path` (from the current position). Returns false if the path is empty.
    pub fn follow(&mut self, path: Vec<PathPoint>, running: bool, obj: &RhsObject, table: &AnimTable) -> bool {
        if path.is_empty() {
            return false;
        }
        self.speed = SPEED;
        // A new order interrupts lock picking; the door stays locked [inf].
        let was_picking = self.climb.pick.take().is_some();
        if self.climb.transit.is_some() {
            // Mid-crossing: `path` was planned from the far end ([`Mover::plan_from`]); keep crossing
            // and let `crate::climb::step` pick the path up where the link lands.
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
        // Standing on a door / lift stop / jump end already: cross it first.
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
        self.running = running;
        let anim = self.move_anim(table);
        self.running = anim == ids::RUN;
        // Hidden in a bush: keep the pose, `step` plays the way out first (`crate::actions::bush`).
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

    /// Drop a door / ladder / jump in progress on the spot (knocked out or killed mid-crossing) and
    /// forget the order. The character keeps standing where it is if that is inside a walk area of
    /// its layer, else it is put on the nearest one (else on the crossing's far end). Returns true
    /// when a crossing was cancelled.
    pub fn cancel_transit(&mut self, nav: Option<&NavMesh>) -> bool {
        let Some(t) = self.climb.transit.take() else {
            return false;
        };
        self.path.clear();
        self.next = 0;
        self.climb.at_link = None;
        self.climb.lift = 0.0;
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

    /// Walk, run or sneak anim for the current order.
    pub fn move_anim(&self, table: &AnimTable) -> u16 {
        let sneak = crate::actions::ids::CROUCH_WALK;
        if self.running && table.has(ids::RUN) {
            ids::RUN
        } else if self.crouched && table.has(sneak) {
            sneak
        } else {
            ids::WALK
        }
    }

    /// Stop where the character stands and go idle (a door, ladder or jump in progress is finished first).
    pub fn stop(&mut self, obj: &RhsObject, table: &AnimTable) {
        if let Some(t) = &self.climb.transit {
            let end = t.end_idx();
            if self.path.get(end) == Some(t.end()) {
                self.path.truncate(end + 1);
            } else {
                // Re-ordered mid-crossing: the old index is stale; stop on the landing point.
                self.path = vec![PathPoint { link: None, ..*t.end() }];
                self.next = 0;
            }
            return;
        }
        self.path.clear();
        self.next = 0;
        self.climb.pick = None;
        self.climb.at_link = None;
        self.go_idle(obj, table);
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
        let idle = if self.crouched && table.has(crouch_idle) {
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
        // Inside a bush (orders 134–136): come out first (order 137, `crate::actions::bush`).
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
        let target = self.path[self.next].pos;
        // In a lift shaft: stairs walk, or climb up/down facing the ladder (mode 2).
        let mut mode2 = false;
        let mut fixed = None;
        let base = self.move_anim(table);
        let want = match self.climb.shaft.and_then(|s| crate::climb::shaft_anim(s, target.1 < self.pos.1, self.running, table)) {
            Some((a, m2, d)) => {
                mode2 = m2;
                fixed = d;
                a
            }
            None => base,
        };
        if want != self.anim {
            self.set_anim(want, obj, table);
        }
        // Facing: `FUN_00464b20` calls `0x55f0f0` (1/16 step/tick, CCW at 180°) BEFORE `FUN_005b86b0`,
        // which then checks `dir != wanted` (`0x5b8aa5`) to apply the ×0.6 / min 0.7 turning penalty [bin].
        let wanted = fixed.unwrap_or_else(|| dir_from_vector(target.0 - self.pos.0, target.1 - self.pos.1));
        if fixed.is_some() {
            self.dir = wanted;
        } else {
            self.dir = step_turn(self.dir, wanted);
        }
        let still_turning = fixed.is_none() && self.dir != wanted;
        self.group = table.group(obj, self.anim, self.dir).unwrap_or(self.group);
        let Some(mut step) = self.frame_step(obj, mode2) else { return };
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
            self.go_idle(obj, table);
        }
    }

    /// Advance the frame clock one tick (`FUN_005b7820` loop mode, or mode 2: one frame per tick);
    /// returns the stride |extra| × speed of a frame that starts now (0 otherwise), `None` without frames.
    pub(crate) fn frame_step(&mut self, obj: &RhsObject, mode2: bool) -> Option<f32> {
        let g = &obj.groups[self.group];
        if g.frames.is_empty() {
            return None;
        }
        self.frame %= g.frames.len();
        self.frame_tick = self.frame_tick.wrapping_add(1);
        if self.frame_tick != 0 && (mode2 || self.frame_tick > g.frames[self.frame].duration) {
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

    /// Ticks of one pass of the current group.
    pub(crate) fn group_ticks(&self, obj: &RhsObject) -> u64 {
        obj.groups.get(self.group).map_or(0, anim::group_ticks)
    }

    pub(crate) fn advance(&mut self, mut d: f32) {
        while d > 0.0 && self.is_moving() {
            let p = self.path[self.next];
            let rem = dist(self.pos, p.pos);
            if rem <= d {
                self.pos = p.pos;
                self.area = Some(p.area);
                self.layer = p.layer;
                d -= rem;
                self.next += 1;
                if p.link.is_some() && self.next < self.path.len() {
                    // A door, lift stop or jump: `crate::climb::prepare` takes over next tick.
                    self.climb.at_link = Some(self.next - 1);
                    break;
                }
            } else {
                let t = d / rem;
                self.pos = (self.pos.0 + (p.pos.0 - self.pos.0) * t, self.pos.1 + (p.pos.1 - self.pos.1) * t);
                d = 0.0;
            }
        }
    }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Targets for a group order: the clicked point for the first character, then free points on rings
/// around it, so that the group does not stack up **[inf: the game's formation code is not decoded]**.
pub fn group_targets(nav: &NavMesh, area: usize, target: Vec2, count: usize) -> Vec<(usize, Vec2)> {
    let mut out = vec![(area, target)];
    let a = &nav.areas[area];
    let mut ring = 1;
    while out.len() < count && ring < 6 {
        let n = 6 * ring;
        for i in 0..n {
            if out.len() >= count {
                break;
            }
            let ang = i as f32 / n as f32 * std::f32::consts::TAU;
            let r = 18.0 * ring as f32;
            let p = (target.0 + r * ang.cos(), target.1 + r * ang.sin() * anim::ISO_Y);
            if a.point_free(p, nav.half) && a.find_path(target, p, nav.half).is_some() {
                out.push((area, p));
            }
        }
        ring += 1;
    }
    while out.len() < count {
        out.push((area, target));
    }
    out
}

/// Double-click detection for "run" orders: a second click within `DOUBLE_CLICK_MS` and 8 screen px.
#[derive(Debug, Clone, Default)]
pub struct ClickTracker {
    last: Option<(u64, f32, f32)>,
}

/// Windows default double-click time **[inf]** (the game uses the system's double click).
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
    use crate::gamedata::test_game_data;
    use crate::scene::Scene;

    #[test]
    fn step_turn_matches_0x55f0f0_including_180_ccw() {
        assert_eq!(step_turn(0, 0), 0);
        // Short CW arcs (diff 1..=7) step +1.
        assert_eq!(step_turn(0, 1), 1);
        assert_eq!(step_turn(0, 7), 1);
        assert_eq!(step_turn(14, 3), 15);
        // Exact 180° (diff == 8) turns CCW (`cmp dx, 8; jae` at `0x55f11b`).
        assert_eq!(step_turn(0, 8), 15);
        assert_eq!(step_turn(4, 12), 3);
        // Short CCW arcs (diff 9..=15) step -1.
        assert_eq!(step_turn(0, 9), 15);
        assert_eq!(step_turn(0, 15), 15);
        assert_eq!(step_turn(2, 15), 1);
    }

    #[test]
    fn step_turn_fast_and_inertial_match_binary() {
        // Fast turn (`0x55f140`): up to 2/16 per tick without overshooting.
        assert_eq!(step_turn_fast(0, 0), 0);
        assert_eq!(step_turn_fast(0, 1), 1);
        assert_eq!(step_turn_fast(0, 5), 2);
        assert_eq!(step_turn_fast(0, 8), 14);
        assert_eq!(step_turn_fast(0, 15), 15);
        assert_eq!(step_turn_fast(1, 14), 15);

        // Inertial turn (`0x55f210`): ramps momentum 0 → 1 → 2 before turning CW.
        let mut mom = 0i8;
        assert_eq!(step_turn_inertial(0, 4, &mut mom), 0);
        assert_eq!(mom, 1);
        assert_eq!(step_turn_inertial(0, 4, &mut mom), 0);
        assert_eq!(mom, 2);
        assert_eq!(step_turn_inertial(0, 4, &mut mom), 1);
        assert_eq!(mom, 2);
        // Reversing direction zeroes momentum first.
        assert_eq!(step_turn_inertial(1, 13, &mut mom), 1);
        assert_eq!(mom, 0);
        assert_eq!(step_turn_inertial(1, 13, &mut mom), 1);
        assert_eq!(mom, -1);
        assert_eq!(step_turn_inertial(1, 13, &mut mom), 1);
        assert_eq!(mom, -2);
        assert_eq!(step_turn_inertial(1, 13, &mut mom), 0);
    }

    /// On real `RobinHood.rhs` walk data: a 1/16 turn finishes inside `step_turn` before
    /// `FUN_005b86b0` checks `dir != wanted`, so stride is unpenalized; a 4/16 turn leaves
    /// `dir != wanted` and applies `(step * 0.6).max(0.7)`.
    #[test]
    fn mover_step_turn_penalty_matches_post_step_check() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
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
        assert!(m_aligned.pos.0 > 0.0, "aligned mover advances");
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
}
