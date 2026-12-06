//! Searching guards check bushes they pass (`notes/ai.md` "Round 26: bush checks").
//!
//! Decoded from Game.exe **[C]** unless tagged:
//! * The level's `BUSH` spots (`DAT_006c071c`, loader `FUN_004faf40`) get an eye point 32 px above
//!   the ground at load (`FUN_00413e40`).
//! * `FUN_004387e0`, run on every soldier tick, returns unless the difficulty-scaled intel
//!   (`0x438600`) is at least 31 (`0x1f`). It works only while the guard walks to a seek point
//!   (`(3, 0x49)`) or glances at a bush (`0x4c` / `0x4d`); in any other state it resets its per-bush
//!   memory once. Each bush of the guard's area and layer that `FUN_00608400` accepts has a state:
//!   0 not noticed, 1 hidden behind something, 2 seen.
//!   - 0 → `FUN_004eff80(eye, bush, 2)` (line of sight to the bush's eye point): 2 if clear, else 1.
//!   - 1 → when the line of sight clears, `FUN_00438aa0(bush, several)` and state 2.
//!   - 2 → back to 0 once the bush is no longer accepted.
//! * `FUN_00438aa0` — the guard notices a bush coming out from cover. The side is the sign of
//!   `cross(bush − guard, heading)`. Alone, he stops and looks at it `(3, 0x4e
//!   CHECKING-AMBUSH-POINT)` with the look anim by side (vfunc `+4`, element `0x86`, modes 0/1/2,
//!   `FUN_0043d890`); with several bushes uncovered at once he only turns his head in passing
//!   `(3, 0x4c / 0x4d PASSED-LEFT / RIGHT)`, timer 3. `0x4e` ends on the anim's DONE, back to
//!   `(3, 0x49)` and the walk to the current seek point.
//!
//! Engine choices **[inf]**: `FUN_00608400` is read as "within [`AMBUSH_RANGE`] px", the area
//! test is the layer test, the look lasts [`AMBUSH_CHECK_TICKS`], and a hero hiding in the checked
//! bush (`Scene::bush_hidden`, orders 134–136) within [`AMBUSH_FIND_DIST`] is seen. In Game.exe the
//! only hidden heroes are the mission-start poses (posture 0x15 / 0x16, `Scene::ambush_posture`),
//! which no observer ever sees [bin]; the reveal applies only to the engine's own crouch-dive.

use super::*;

/// Intel needed to check bushes (`FUN_004387e0`: `0x438600() < 0x1f` returns) [C].
pub const AMBUSH_INTEL_MIN: u16 = 31;
pub const PASSED_AMBUSH_LEFT: u8 = 0x4c;
pub const PASSED_AMBUSH_RIGHT: u8 = 0x4d;
pub const CHECKING_AMBUSH_POINT: u8 = 0x4e;
/// Bush eye point height (`FUN_00413e40`: `z + 32`) [C].
pub const BUSH_EYE_Z: f32 = 32.0;
/// Range of the per-bush test (`FUN_00608400`) **[inf]**.
pub const AMBUSH_RANGE: f32 = 150.0;
/// Look at a bush (`0x4e`, the original waits for the look anim's end) **[inf]**.
pub const AMBUSH_CHECK_TICKS: u64 = 25;
/// Head turn when passing several bushes (`0x4c` / `0x4d`: timer 3) [C].
pub const AMBUSH_PASS_TICKS: u64 = 3;
/// A hidden hero this close to a checking guard is found **[inf]**.
pub const AMBUSH_FIND_DIST: f32 = 120.0;

impl Ai {
    /// The bush NPC `i` is looking at (`0x4e`), if any.
    pub(super) fn checked_bush(&self, scene: &Scene, i: usize) -> Option<usize> {
        let n = &self.npcs[i];
        if n.main != SEEKING || n.sub != CHECKING_AMBUSH_POINT {
            return None;
        }
        let layer = scene.sprites[n.sprite].motion.as_deref().map_or(0, |m| m.layer);
        scene.bush_at_layer(n.last_seen, layer)
    }

    fn bush_visible(&self, scene: &Scene, i: usize, b: usize) -> bool {
        let rec = &scene.world.bushes.bushes[b];
        let eye = self.view(scene, i).eye;
        let base = self.point3(scene, self.npcs[i].sprite)[2];
        let target = [f32::from(rec.x), f32::from(rec.y), base + BUSH_EYE_Z];
        perception::line_of_sight(&self.prisms, eye, target)
    }

    /// `FUN_004387e0` and the `0x4c..0x4e` substates; true when `i` is checking a bush (the rest of
    /// `behave` is skipped).
    pub(super) fn behave_ambush(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let n = &self.npcs[i];
        let si = n.sprite;
        if n.role != Role::Guard || !self.perception || scene.soldier_intel(si) < AMBUSH_INTEL_MIN {
            self.ambush.remove(&i);
            return false;
        }
        let (main, cur, timed_out) = (n.main, n.sub, tick >= n.until);
        if main == SEEKING && matches!(cur, PASSED_AMBUSH_LEFT | PASSED_AMBUSH_RIGHT | CHECKING_AMBUSH_POINT) {
            if cur == CHECKING_AMBUSH_POINT
                && let Some(b) = self.checked_bush(scene, i)
            {
                let me = self.pos(scene, i);
                let found = self.hidden_in_bush(scene, b).into_iter().find(|&h| dist(me, scene.feet_of(h)) <= AMBUSH_FIND_DIST);
                if let Some(h) = found {
                    self.ambush.remove(&i);
                    self.on_view(scene, i, h, tick);
                    return true;
                }
            }
            if timed_out {
                self.back_to_seek_walk(scene, i, tick);
            }
            return true;
        }
        if main != SEEKING || cur != sub::SEEKPOINT {
            self.ambush.remove(&i);
            return false;
        }
        // Walking to a seek point: update the per-bush memory.
        let Some(m) = scene.sprites[si].motion.as_deref() else { return false };
        let (me, layer, dir) = (m.pos, m.layer, m.dir);
        let mut states = self.ambush.remove(&i).unwrap_or_default();
        let mut uncovered: Vec<usize> = Vec::new();
        for (b, rec) in scene.world.bushes.bushes.iter().enumerate() {
            let near = rec.layer == layer && dist(me, (f32::from(rec.x), f32::from(rec.y))) <= AMBUSH_RANGE;
            let st = states.get(&b).copied().unwrap_or(0);
            if !near {
                if st != 0 {
                    states.remove(&b);
                }
                continue;
            }
            match st {
                0 => {
                    let s = if self.bush_visible(scene, i, b) { 2 } else { 1 };
                    states.insert(b, s);
                }
                1 if self.bush_visible(scene, i, b) => {
                    states.insert(b, 2);
                    uncovered.push(b);
                }
                _ => {}
            }
        }
        let several = states.values().filter(|&&s| s == 1).count() > 1;
        self.ambush.insert(i, states);
        let Some(&b) = uncovered.first() else { return false };
        let rec = &scene.world.bushes.bushes[b];
        let bp = (f32::from(rec.x), f32::from(rec.y));
        // `FUN_00438aa0`: side = sign of cross(bush − guard, heading).
        let (hx, hy) = crate::anim::dir_vector(dir);
        let cross = (bp.0 - me.0) * hy - (bp.1 - me.1) * hx;
        if several {
            let s = if cross < 0.0 { PASSED_AMBUSH_LEFT } else { PASSED_AMBUSH_RIGHT };
            self.npcs[i].head = if cross < 0.0 { -LOOK_SIDE } else { LOOK_SIDE };
            self.set(i, SEEKING, s, tick + AMBUSH_PASS_TICKS);
        } else {
            self.halt(scene, i);
            self.face_point(scene, i, bp);
            self.npcs[i].last_seen = bp;
            self.set(i, SEEKING, CHECKING_AMBUSH_POINT, tick + AMBUSH_CHECK_TICKS);
        }
        true
    }

    /// Heroes hidden in bush `b` (orders 134–136).
    fn hidden_in_bush(&self, scene: &Scene, b: usize) -> Vec<usize> {
        let mut v: Vec<usize> = scene.actions.heroes.keys().copied().filter(|&h| scene.bush_hidden(h) == Some(b) && !self.invisible.contains(&h)).collect();
        v.sort_unstable();
        v
    }

    /// End of a bush look: on to the current seek point (`(3, 0x49)`).
    fn back_to_seek_walk(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        self.npcs[i].head = 0.0;
        let step = self.seek_queue.get(&si).and_then(|q| q.front()).map(|s| (s.pos, s.layer));
        let Some((pos, layer)) = step else {
            self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
            self.advance_seek(scene, i, tick);
            return;
        };
        self.npcs[i].last_seen = pos;
        self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
        if self.moving(scene, i) {
            return;
        }
        if dist(self.pos(scene, i), pos) <= 16.0 || !self.go_to(scene, i, pos, Some(layer), false) {
            self.begin_seek_look(scene, i, tick);
        }
    }
}
