//! A soldier's answer to a blow he has met before (event 0x19, `FUN_00442190`, `FUN_0044d400`) [bin].

use super::main_state::ATTACKING;
use super::sub::{RUNNING_TO_ENEMY, STEP_BACK, SWORDFIGHT};
use super::*;
use crate::actions::StartedBlow;
use crate::anim::dir_vector;

/// Room he wants beyond the reach of the blow, and the least he takes (`0x442350..0x442370`) [bin].
const ROOM: (f32, f32) = (20.0, 10.0);
/// Remaining ticks when his opponent does not strike (`0x48531e`) [bin].
const NO_BLOW: u64 = 1000;
/// Half the box in which comrades learn a wide blow too, and the skill that takes (`0x44d4a0..0x44d5c1`) [bin].
const TAUGHT: (f32, u16) = (200.0, 70);

impl Ai {
    /// He remembers blow `slot`; the second and third last only with skill 50 and 80 (`FUN_0044d400`) [bin].
    fn learn_blow(&mut self, scene: &Scene, i: usize, slot: usize) {
        let skill = scene.soldier_skill(self.npcs[i].sprite);
        let kept = 1 + usize::from(skill >= 50) + usize::from(skill >= 80);
        let id = slot as u8 + 1;
        let mut list: Vec<u8> = self.npcs[i].blows.into_iter().filter(|&b| b != 0 && b != id).collect();
        list.insert(0, id);
        list.truncate(kept);
        list.resize(3, 0);
        self.npcs[i].blows = [list[0], list[1], list[2]];
    }

    /// The soldier's own lesson, and that of his fighting comrades around for the two widest blows.
    pub(super) fn meet_blow(&mut self, scene: &Scene, i: usize, slot: usize) {
        if self.npcs[i].role == Role::Civilian {
            return;
        }
        self.learn_blow(scene, i, slot);
        if !matches!(slot, 7 | 8) {
            return;
        }
        let me = self.npcs[i].sprite;
        let at = scene.feet_of(me);
        for j in 0..self.npcs.len() {
            let n = &self.npcs[j];
            let p = scene.feet_of(n.sprite);
            if j != i
                && n.role != Role::Civilian
                && n.main == ATTACKING
                && scene.sheriff_side(n.sprite) == scene.sheriff_side(me)
                && (p.0 - at.0).abs() <= TAUGHT.0
                && (p.1 - at.1).abs() <= TAUGHT.0
                && scene.soldier_skill(n.sprite) >= TAUGHT.1
            {
                self.learn_blow(scene, j, slot);
            }
        }
    }

    /// Everybody in a swordfight whom the blow will reach answers it, if he knows it.
    pub(super) fn see_blow(&mut self, scene: &mut Scene, blow: &StartedBlow, tick: u64) {
        for &v in &blow.victims {
            let Some(i) = self.npc_of(v) else { continue };
            let n = &self.npcs[i];
            if n.main == ATTACKING
                && n.sub == SWORDFIGHT
                && !n.script_locked()
                && n.blows.contains(&(blow.slot as u8 + 1))
                && !scene.npc_disabled(v)
                && (!scene.npc_busy(v) || scene.npc_striking(v))
            {
                self.answer_blow(scene, i, blow, tick);
            }
        }
    }

    fn answer_blow(&mut self, scene: &mut Scene, i: usize, blow: &StartedBlow, tick: u64) {
        self.meet_blow(scene, i, blow.slot);
        let Npc { sprite: si, target, .. } = self.npcs[i];
        let Some(h) = target else { return };
        let skill = scene.soldier_skill(si);
        let left = scene.blow_left(h).unwrap_or(NO_BLOW);
        // `FUN_00485240(1)`: a blow of his own that is over first, else the guard (the second roll at `0x4852b0` is
        // the heroes' only). Either breaks off the blow he is striking (`0x41a3e0`).
        let mut counter = None;
        if self.next_rand() % 100 < skill.max(50) {
            let foe = Melee { h, d: scene.blow_dist(si, h), skill, drunk: drunkenness(scene, si) };
            let mut strikes = scene.strikes_against(si, h);
            strikes.retain(|&k| {
                let len = crate::actions::sword::anim_of_strike(k).and_then(|a| scene.ticks_of(si, a));
                k < 9 && (left >= NO_BLOW || len.is_some_and(|l| l + 2 < left))
            });
            counter = self.pick_strike(scene, i, &foe, &strikes);
        }
        if let Some(k) = counter {
            scene.break_off_acts(si);
            if scene.npc_strike(si, h, k) {
                self.stop_step(i, scene);
                self.npcs[i].next_act = AFTER_STRIKE;
            }
            return;
        }
        if scene.ticks_of(si, crate::actions::ids::PARRY_RAISE).is_none_or(|l| l >= left) {
            return;
        }
        scene.break_off_acts(si);
        if skill >= 50
            && let Some(reach) = scene.knock_reach(blow.by, blow.slot)
            && let Some(to) = self.room_from(scene, i, blow.by, reach)
        {
            self.set(i, ATTACKING, STEP_BACK, u64::MAX);
            self.go_direct(scene, i, to, true);
            return;
        }
        let until = tick + scene.blow_len(blow.by).unwrap_or(0) + 10;
        if scene.npc_parry(si, blow.by, until) {
            self.stop_step(i, scene);
            self.npcs[i].next_act = AFTER_STRIKE;
        }
    }

    /// A walk up to the enemy (`(4, 0xad)`) ends with the answer.
    fn stop_step(&mut self, i: usize, scene: &mut Scene) {
        self.npcs[i].placing = 0;
        if self.npcs[i].goal.take().is_some() && !scene.npc_busy(self.npcs[i].sprite) {
            self.halt(scene, i);
        }
    }

    /// Where the blow of `by` does not reach him: straight away from it or up to three sectors aside
    /// (`FUN_00445210`) [bin]. His own place if he is far enough already.
    fn room_from(&self, scene: &Scene, i: usize, by: usize, reach: f32) -> Option<Vec2> {
        let (nav, m) = (scene.nav.as_ref()?, scene.sprites[self.npcs[i].sprite].motion.as_deref()?);
        let area = &nav.areas[m.area?];
        let from = scene.feet_of(by);
        let v = (m.pos.0 - from.0, m.pos.1 - from.1);
        let d = v.0.hypot(v.1);
        let (most, least) = (reach + ROOM.0 - d, reach + ROOM.1 - d);
        if most <= 0.0 {
            return Some(m.pos);
        }
        let away = i32::from(dir_from_vector(v.0, v.1));
        let least = least.max(10.0);
        let mut len = most;
        while len > least {
            for k in [0, 1, -1, 2, -2, 3, -3] {
                let u = dir_vector(((away + k) % 15).rem_euclid(16) as u8); // `% 15` as in `0x4453b5`
                let n = u.0.hypot(u.1);
                let to = (m.pos.0 + u.0 / n * len, m.pos.1 + u.1 / n * len);
                if area.segment_free(m.pos, to, nav.half) {
                    return Some(to);
                }
            }
            len -= 10.0;
        }
        None
    }

    /// `(4, 0xec)`: on arrival back to the stance, timer 20 (`0x42a63d..0x42a65e`) [bin].
    pub(super) fn behave_step_back(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        if self.moving(scene, i) {
            return;
        }
        self.npcs[i].goal = None;
        let Some(h) = self.npcs[i].target else {
            self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
            return;
        };
        self.turn_to(scene, i, scene.feet_of(h));
        self.set(i, ATTACKING, SWORDFIGHT, u64::MAX);
        self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS;
    }
}
