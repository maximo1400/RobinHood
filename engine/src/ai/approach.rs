//! An enemy whom he cannot simply walk up to: across a low jump (`FUN_00484870`), on a ladder or a wall (`0x42f4ca`),
//! behind something that stops only him (`FUN_0044dd70`); and whom he leaves to others (`FUN_0044afa0`) [bin].

use super::main_state::ATTACKING;
use super::sub::{RUNNING_TO_ENEMY, RUNNING_TO_LADDER, RUNNING_TO_LIMIT, WAITING_AT_LADDER, WAITING_AT_LIMIT};
use super::*;

/// He stops this near the foot of the ladder, and thinks again after so long on the way (`0x42f56c`, `0x42f581`) [bin].
const LADDER_STOP: f32 = 30.0;
const LADDER_TICKS: u64 = 30;
/// Between two looks up (`0x42bc45`) [bin].
const LADDER_WAIT_TICKS: u64 = 20;
/// The same for the last place he can reach, then his first look and the others (`0x42fd56`, `0x42bca4`, `0x42bd1a`) [bin].
const LIMIT_STOP: f32 = 50.0;
const LIMIT_WAIT_TICKS: u64 = 100;
const LIMIT_AGAIN_TICKS: u64 = 30;

/// A lift that only one man at a time can use: anything but stairs (area `+0x30` bit 9, `+0xf0`).
fn on_ladder(scene: &Scene, s: usize) -> Option<usize> {
    let a = scene.sprites[s].motion.as_deref()?.area?;
    (scene.nav.as_ref()?.areas[a].lift > 1).then_some(a)
}

impl Ai {
    /// `FUN_0044afa0` [bin]: a boss in full armour fights nobody but Robin, and no soldier attacks such a boss.
    pub(super) fn may_attack(&self, scene: &Scene, i: usize, t: usize) -> bool {
        let boss = |s: usize| scene.actions.npcs.get(&s).is_some_and(|n| n.armoured && !n.is_civilian);
        !boss(t) && (!boss(self.npcs[i].sprite) || scene.is_robin(t))
    }

    /// Where `a` stands to fight `b` across a low jump.
    pub(crate) fn strike_line(&self, scene: &Scene, a: usize, b: usize) -> Option<Vec2> {
        let area = |s: usize| scene.sprites[s].motion.as_deref().filter(|m| m.climb.transit.is_none())?.area;
        let reach = f32::from(scene.sword_of(a)?.dist[2]);
        scene.nav.as_ref()?.strike_line(area(a)?, area(b)?, scene.feet_of(b), reach)
    }

    /// `0x42f1c8..0x42f4c0` [bin]: he swaps enemies with a comrade who runs too, if that makes both ways together shorter.
    pub(super) fn swap_enemies(&mut self, scene: &Scene, i: usize) {
        let gap = |a: usize, b: usize| {
            let (a, b) = (scene.feet_of(a), scene.feet_of(b));
            (a.0 - b.0).hypot(a.1 - b.1)
        };
        for j in 0..self.npcs.len() {
            let (me, o) = (&self.npcs[i], &self.npcs[j]);
            let (Some(mine), Some(his)) = (me.target, o.target) else { continue };
            if j == i || mine == his || o.main != ATTACKING || o.sub != RUNNING_TO_ENEMY
                || self.side_of(scene, o.sprite) != self.side_of(scene, me.sprite)
                || gap(me.sprite, mine) + gap(o.sprite, his) <= gap(me.sprite, his) + gap(o.sprite, mine)
            {
                continue;
            }
            for (k, t) in [(i, his), (j, mine)] {
                let n = &mut self.npcs[k];
                (n.target, n.last_seen) = (Some(t), scene.feet_of(t));
            }
        }
    }

    /// `0x42f4ca..0x42f588` [bin]: his enemy is on a ladder or a climbable wall. He runs to its foot, or its head if
    /// that is on his floor.
    pub(super) fn run_to_ladder(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) -> bool {
        let Some(a) = on_ladder(scene, h) else { return false };
        let own = layer_of(&scene.sprites[self.npcs[i].sprite]);
        let Some(nav) = scene.nav.as_ref() else { return false };
        let mut stops = nav.areas[a].links.iter().map(|&l| {
            let l = &nav.links[l];
            let e = if l.a.area == a { l.b } else { l.a };
            (e.pos, e.area, nav.areas[e.area].layer)
        });
        let Some(first) = stops.next() else { return false };
        let (at, area, _) = if Some(first.2) == own { first } else { stops.find(|s| Some(s.2) == own).unwrap_or(first) };
        if !self.go_into(scene, i, at, None, Some(area), true) {
            self.npcs[i].goal = None;
        }
        self.set(i, ATTACKING, RUNNING_TO_LADDER, tick + LADDER_TICKS);
        true
    }

    /// `FUN_0044dd70` [bin]: there is no way for him. He takes his enemy's way as far as he can.
    pub(super) fn run_to_limit(&mut self, scene: &mut Scene, i: usize, h: usize) -> bool {
        use crate::nav::Caps;
        let at = |s: usize| scene.sprites[s].motion.as_deref().and_then(|m| {
            let (area, pos) = m.plan_from();
            Some((area?, pos))
        });
        let caps = |s: usize| match scene.actions.heroes.contains_key(&s) {
            true => scene.caps_of(s),
            false => Caps::npc(crate::scene::door_user(&scene.actions, self, s)),
        };
        let si = self.npcs[i].sprite;
        let place = scene.nav.as_ref().zip(at(si).zip(at(h)))
            .and_then(|(nav, (me, his))| nav.last_reach(me, his, caps(h), caps(si)));
        let Some((area, p)) = place else { return false };
        if dist(self.pos(scene, i), p) > LIMIT_STOP && !self.go_into(scene, i, p, None, Some(area), true) {
            return false;
        }
        self.npcs[i].goal = Some(p);
        self.set(i, ATTACKING, RUNNING_TO_LIMIT, u64::MAX);
        true
    }

    /// He runs to a ladder or to where his way ends, or waits there.
    pub(super) fn behave_held_up(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Npc { sub, until, goal, target, .. } = self.npcs[i];
        let Some(t) = target else {
            self.resume(scene, i);
            return;
        };
        if self.visibility(scene, i, t) > 0.0 {
            (self.npcs[i].last_seen, self.npcs[i].lost) = (scene.feet_of(t), 0);
        } else {
            self.npcs[i].lost += 1; // losing sight of him changes nothing here (`0x42cd92`) [bin]
        }
        let timed_out = tick >= until;
        let there = |ai: &Ai, stop: f32| !ai.moving(scene, i) || goal.is_some_and(|g| dist(ai.pos(scene, i), g) <= stop);
        match sub {
            RUNNING_TO_LADDER if there(self, LADDER_STOP) => {
                self.turn_to(scene, i, scene.feet_of(t));
                self.set(i, ATTACKING, WAITING_AT_LADDER, tick + 1);
            }
            WAITING_AT_LADDER if timed_out && on_ladder(scene, t).is_some() && !scene.is_down(t) => {
                self.turn_to(scene, i, scene.feet_of(t));
                self.npcs[i].until = tick + LADDER_WAIT_TICKS;
            }
            RUNNING_TO_LADDER | WAITING_AT_LADDER if timed_out => {
                self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
                self.npcs[i].next_repath = 0;
                self.chase(scene, i, tick);
            }
            RUNNING_TO_LIMIT if there(self, LIMIT_STOP) => {
                self.turn_to(scene, i, scene.feet_of(t));
                self.set(i, ATTACKING, WAITING_AT_LIMIT, tick + LIMIT_WAIT_TICKS);
            }
            // `0x42bcb0..0x42bd4d` [bin]: as long as he sees him he only watches him.
            WAITING_AT_LIMIT if timed_out && !scene.is_down(t) && self.sees_before_or_near(scene, i, t) => {
                self.turn_to(scene, i, scene.feet_of(t));
                self.npcs[i].until = tick + LIMIT_AGAIN_TICKS;
            }
            WAITING_AT_LIMIT if timed_out => {
                self.npcs[i].target = None;
                let me = self.pos(scene, i);
                self.start_seek_search_with_flags(scene, i, me, BODY_SEARCH_RADIUS, 0, tick);
            }
            _ => {}
        }
    }
}
