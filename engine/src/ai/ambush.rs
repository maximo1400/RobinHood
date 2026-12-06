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
//! * The per-bush test [bin]: the guard's area (`+0xe0`) and layer (`+0xde`) equal the bush's
//!   (`+0xc` / `+0x10`), and `FUN_00608400` (point in an axis-aligned box) puts his feet inside the
//!   bush's box `+0x20`, built by the `BUSH` loader `FUN_005215f0` as the bush point ±
//!   ([`AMBUSH_BOX_HALF_X`], [`AMBUSH_BOX_HALF_Y`]) = ±(100, 100 × 0.5736): 100 px of ground.
//! * The look [bin]: `FUN_0043d890` mode 0 queues element `0x87`, mode 1 `0x88` (the side glances,
//!   soldier accept `0x4a2590`: 205 / 204 alert); `0x4e` ends on the anim's DONE.
//!
//! Engine choices **[inf]**: a bush with no area (`-1`, the level's default area `+0x4184`) matches
//! on the layer only; without the glance anims the look lasts [`AMBUSH_CHECK_TICKS`]; a hero hiding
//! in the checked bush (`Scene::bush_hidden`, orders 134–136) within [`AMBUSH_FIND_DIST`] is seen. In Game.exe the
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
/// Half extents of a bush's check box (`FUN_005215f0`: `100.0f`, `0x42656e3a` = 57.358f) [bin].
pub const AMBUSH_BOX_HALF_X: f32 = 100.0;
pub const AMBUSH_BOX_HALF_Y: f32 = 57.358;
/// Look at a bush when the guard has no glance anims (`0x4e` ends on the anim's DONE) **[inf]**.
pub const AMBUSH_CHECK_TICKS: u64 = 25;

/// `FUN_00608400` on the bush box: `feet` within ±(100, 57.358) of the bush point, inclusive [bin].
pub fn in_bush_box(bush: (f32, f32), feet: (f32, f32)) -> bool {
    (feet.0 - bush.0).abs() <= AMBUSH_BOX_HALF_X && (feet.1 - bush.1).abs() <= AMBUSH_BOX_HALF_Y
}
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
        let (me, layer, dir, area) = (m.pos, m.layer, m.dir, m.area);
        let mut states = self.ambush.remove(&i).unwrap_or_default();
        let mut uncovered: Vec<usize> = Vec::new();
        for (b, rec) in scene.world.bushes.bushes.iter().enumerate() {
            let same_area = match usize::try_from(rec.area) {
                Ok(fa) => scene.nav.as_ref().and_then(|n| n.flat.get(fa).copied().flatten()) == area && area.is_some(),
                Err(_) => true,
            };
            let near = rec.layer == layer && same_area && in_bush_box((f32::from(rec.x), f32::from(rec.y)), me);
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
            // `FUN_0043d890(0 | 1)`: element 0x87 (cross ≤ 0) or 0x88, one glance; DONE ends it.
            let started = scene.npc_glance(si, cross <= 0.0, true);
            let until = if started { 0 } else { tick + AMBUSH_CHECK_TICKS };
            self.set(i, SEEKING, CHECKING_AMBUSH_POINT, until);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// `FUN_00608400` on the box from `FUN_005215f0`: ±100 px across, ±57.358 px (100 px of ground)
    /// up and down, edges included; no circle.
    #[test]
    fn bush_check_box_is_100_ground_px() {
        let b = (500.0, 300.0);
        assert!(in_bush_box(b, (600.0, 357.0)), "corner inside");
        assert!(in_bush_box(b, (400.0, 242.7)));
        assert!(!in_bush_box(b, (600.5, 300.0)));
        assert!(!in_bush_box(b, (500.0, 357.5)));
        // 120 px straight down is out even though the old 150 px circle took it.
        assert!(!in_bush_box(b, (500.0, 420.0)));
    }

    /// The bush look queues one side glance (`FUN_0043d890` mode 0 → element 0x87 → anim 205).
    #[test]
    fn bush_look_is_one_side_glance() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut guards: Vec<usize> = s.actions.npcs.keys().copied().filter(|&g| s.is_hostile_npc(g)).collect();
        guards.sort_unstable();
        let Some(g) = guards.into_iter().find(|&g| crate::anim::AnimTable::new(s.sprites[g].object()).has(205)) else { return };
        assert!(s.npc_glance(g, true, true));
        assert!(s.npc_busy(g));
        s.step(1);
        assert_eq!(s.sprites[g].anim, 205);
    }
}
