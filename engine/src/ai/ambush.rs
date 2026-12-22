//! Searching guards check the bushes they pass (`FUN_004387e0`, `notes/ai.md`) [bin].
//!
//! While he walks to a seek point each bush around him has a state: 0 not noticed, 1 hidden behind something, 2 seen.
//! One that comes out from cover (1 → 2) is noticed (`FUN_00438aa0`): he stops and looks at it, or only turns his
//! head when several are still hidden.
//!
//! [eng]: a bush with no area matches on the layer only; a hero hiding in the checked bush within
//! [`AMBUSH_FIND_DIST`] is seen, because hiding in bushes (`Scene::bush_hidden`) is the engine's own.

use super::*;

/// Intel (`0x438600`) needed to check bushes [bin].
pub const AMBUSH_INTEL_MIN: u16 = 31;
pub const PASSED_AMBUSH_LEFT: u8 = 0x4c;
const PASSED_AMBUSH_RIGHT: u8 = 0x4d;
pub const CHECKING_AMBUSH_POINT: u8 = 0x4e;
/// Height of a bush's eye point (`FUN_00413e40`) [bin].
const BUSH_EYE_Z: f32 = 32.0;
/// Half extents of a bush's check box (`FUN_005215f0`) [bin].
const AMBUSH_BOX_HALF_X: f32 = 100.0;
const AMBUSH_BOX_HALF_Y: f32 = 57.358;
/// Look at a bush without glance anims, which end it otherwise [eng].
const AMBUSH_CHECK_TICKS: u64 = 25;

/// `FUN_00608400` on the bush box [bin].
fn in_bush_box(bush: Vec2, feet: Vec2) -> bool {
    (feet.0 - bush.0).abs() <= AMBUSH_BOX_HALF_X && (feet.1 - bush.1).abs() <= AMBUSH_BOX_HALF_Y
}
/// Head turn in passing [bin].
const AMBUSH_PASS_TICKS: u64 = 3;
/// A hidden hero this close to a checking guard is found [eng]: hiding in bushes is the engine's own.
pub const AMBUSH_FIND_DIST: f32 = 120.0;

impl Ai {
    /// The bush NPC `i` is looking at (`0x4e`), if any.
    pub(super) fn checked_bush(&self, scene: &Scene, i: usize) -> Option<usize> {
        let n = &self.npcs[i];
        if n.main != SEEKING || n.sub != CHECKING_AMBUSH_POINT {
            return None;
        }
        scene.bush_at_layer(n.last_seen, self.layer(scene, i))
    }

    fn bush_visible(&self, scene: &Scene, i: usize, b: usize) -> bool {
        let rec = &scene.world.bushes.bushes[b];
        let eye = self.view(scene, i).eye;
        let base = self.point3(scene, self.npcs[i].sprite)[2];
        let target = [f32::from(rec.x), f32::from(rec.y), base + BUSH_EYE_Z];
        perception::line_of_sight(&self.prisms, |_| true, &[], eye, target)
    }

    /// `FUN_004387e0` and the substates `0x4c..0x4e`; true when `i` is checking a bush.
    pub(super) fn behave_ambush(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { sprite: si, role, main, sub: cur, until, .. } = self.npcs[i];
        if main != SEEKING || role != Role::Guard || !self.perception || scene.soldier_intel(si) < AMBUSH_INTEL_MIN {
            self.ambush.remove(&i);
            return false;
        }
        if matches!(cur, PASSED_AMBUSH_LEFT | PASSED_AMBUSH_RIGHT | CHECKING_AMBUSH_POINT) {
            if let Some(b) = self.checked_bush(scene, i) {
                let me = self.pos(scene, i);
                let found = |&h: &usize| {
                    scene.bush_hidden(h) == Some(b)
                        && !self.invisible.contains(&h)
                        && dist(me, scene.feet_of(h)) <= AMBUSH_FIND_DIST
                };
                if let Some(h) = scene.actions.heroes.keys().copied().filter(found).min() {
                    self.ambush.remove(&i);
                    self.on_view(scene, i, h, tick);
                    return true;
                }
            }
            if tick >= until {
                self.back_to_seek_walk(scene, i, tick);
            }
            return true;
        }
        if cur != sub::SEEKPOINT {
            self.ambush.remove(&i);
            return false;
        }
        let Some(m) = scene.sprites[si].motion.as_deref() else { return false };
        let (me, layer, dir, area) = (m.pos, m.layer, m.dir, m.area);
        let mut states = self.ambush.remove(&i).unwrap_or_default();
        let mut uncovered: Vec<usize> = Vec::new();
        for (b, rec) in scene.world.bushes.bushes.iter().enumerate() {
            let same_area = match usize::try_from(rec.area) {
                Ok(fa) => scene.nav.as_ref().and_then(|n| n.flat.get(fa).copied().flatten()) == area && area.is_some(),
                // Area −1 is the level's default area (`0x521681..0x5216c7`), the area of a man off every walk
                // area [bin]; no shipped bush has it [data].
                Err(_) => area.is_none(),
            };
            let near = rec.layer == layer && same_area && in_bush_box((f32::from(rec.x), f32::from(rec.y)), me);
            if !near {
                states.remove(&b);
                continue;
            }
            let st = states.entry(b).or_insert(0);
            if *st < 2 {
                let was_hidden = *st == 1;
                *st = if self.bush_visible(scene, i, b) { 2 } else { 1 };
                if was_hidden && *st == 2 {
                    uncovered.push(b);
                }
            }
        }
        let several = states.values().filter(|&&s| s == 1).count() > 1;
        self.ambush.insert(i, states);
        let Some(&b) = uncovered.first() else { return false };
        let rec = &scene.world.bushes.bushes[b];
        let bp = (f32::from(rec.x), f32::from(rec.y));
        let (hx, hy) = crate::anim::dir_vector(dir);
        let cross = (bp.0 - me.0) * hy - (bp.1 - me.1) * hx;
        if several {
            let s = if cross < 0.0 { PASSED_AMBUSH_LEFT } else { PASSED_AMBUSH_RIGHT };
            self.npcs[i].head = if cross < 0.0 { -LOOK_SIDE } else { LOOK_SIDE };
            self.set(i, SEEKING, s, tick + AMBUSH_PASS_TICKS);
        } else {
            self.turn_to(scene, i, bp);
            self.npcs[i].last_seen = bp;
            // `FUN_0043d890(0 | 1)`: one glance.
            let started = scene.npc_glance(si, cross <= 0.0, true);
            let until = if started { 0 } else { tick + AMBUSH_CHECK_TICKS };
            self.set(i, SEEKING, CHECKING_AMBUSH_POINT, until);
        }
        true
    }

    /// On to the current seek point.
    fn back_to_seek_walk(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.npcs[i].head = 0.0;
        let step = self.seek_queue.get(&self.npcs[i].sprite).and_then(|q| q.front()).map(|s| (s.pos, s.layer));
        self.set(i, SEEKING, sub::SEEKPOINT, u64::MAX);
        let Some((pos, layer)) = step else {
            self.advance_seek(scene, i, tick);
            return;
        };
        self.npcs[i].last_seen = pos;
        if self.moving(scene, i) {
            return;
        }
        if dist(self.pos(scene, i), pos) <= 16.0 || !self.go_to(scene, i, pos, Some(layer), false) {
            self.arrive_at_seek(scene, i, tick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bush_check_box_is_100_ground_px() {
        let inside = |x, y| in_bush_box((500.0, 300.0), (x, y));
        assert!(inside(600.0, 357.0) && inside(400.0, 242.7));
        assert!(!inside(600.5, 300.0) && !inside(500.0, 357.5));
    }

    /// `FUN_0043d890` mode 0 → element 0x87 → anim 205.
    #[test]
    fn bush_look_is_one_side_glance() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let mut s = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let glances = |&g: &usize| s.is_hostile_npc(g) && AnimTable::new(s.sprites[g].object()).has(205);
        let g = s.actions.npcs.keys().copied().filter(glances).min().unwrap();
        assert!(s.npc_glance(g, true, true));
        assert!(s.npc_busy(g));
        s.step(1);
        assert_eq!(s.sprites[g].anim, 205);
    }
}
