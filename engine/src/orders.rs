//! Movement orders for player characters (see `notes/movement.md`).
//!
//! Confirmed from Game.exe:
//! * The move animation is the order's action: 6 walk, 10 run (`RecordMove` 0x5740b0). The sprite
//!   plays `table[anim] + facing` (`FUN_005b86b0` → `FUN_005b8050`).
//! * Frames advance as in `FUN_005b7820` (a frame lasts `duration + 1` ticks); when a frame starts the
//!   character moves |extra| × speed pixels (`FUN_005bdc20`). While the facing `+0xd8` differs from
//!   the wanted facing `+0xda` the step is × 0.6, at least 0.7 px (`FUN_005b86b0`).
//! * Arrived (order state 2 in `FUN_00467a50`): the character switches to action 0 (idle).
//!
//! **[inf]** The facing turns one 1/16 step per tick toward the wanted one (turn rate not located).

use crate::anim::{self, AnimTable, dir_from_vector, ids};
use crate::formats::rhs::RhsObject;
use crate::nav::{NavMesh, PathPoint, Vec2};

/// Speed factor of a plain move order (`param_5` of `FUN_005b86b0`) **[inf: 1.0 for heroes]**.
pub const SPEED: f32 = 1.0;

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
            return false;
        }
        if running {
            self.crouched = false;
        }
        self.running = running;
        let anim = self.move_anim(table);
        self.running = anim == ids::RUN;
        if anim != self.anim || self.frame_tick == u16::MAX {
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
        // Facing: wanted = direction to the next point; turn one step per tick.
        let wanted = fixed.unwrap_or_else(|| dir_from_vector(target.0 - self.pos.0, target.1 - self.pos.1));
        let turning = wanted != self.dir && fixed.is_none();
        if fixed.is_some() {
            self.dir = wanted;
        } else if turning {
            let d = (wanted as i32 - self.dir as i32).rem_euclid(16);
            self.dir = ((self.dir as i32 + if d <= 8 { 1 } else { -1 }).rem_euclid(16)) as u8;
        }
        self.group = table.group(obj, self.anim, self.dir).unwrap_or(self.group);
        let Some(mut step) = self.frame_step(obj, mode2) else { return };
        if step == 0.0 {
            return;
        }
        if turning {
            step = (step * 0.6).max(0.7);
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
