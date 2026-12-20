//! Waypoint ops 5 / 6 `CheckFor` / `CheckForSync` (`FUN_00439080`, soldier AI vfunc `+0x40`): a guard looks out for
//! a comrade, "Charly", and goes looking for him when he does not see him in time [bin]. See `notes/ai.md`,
//! "Checking on a comrade".
//!
//! - The man is BORG record `id` (`[level+0x4d4c]`, the list squad ids index). He is watched for as sight kind 4
//!   (`0x41a300` → `FUN_0048c700(man, 4)`): every 8 ticks `FUN_00489680 × 8` (`0x489354..0x489375`, `[0x677690]`),
//!   0 when he is dead (vfunc `+0x48`) or out cold (`+0x1ce`, `0x489319..0x489332`), × 20 into the list's meter each
//!   tick (`0x488239..0x48825e`); at 1000 the list posts `SEES-CHARLY` 0x12 once (`0x4882de`, `0x488c8c`).
//! - Skipped while the guard reacted to an enemy (`FUN_00433060`, `0x43314a`) or reported a missing man (`0x43cf72`)
//!   less than 3000 ticks ago (AI `+0x2a8`, `0x43937c..0x43939a`).
//! - `(DEFAULT, LOOKING-SIDEWARDS-FOR-CHARLY 0x14)` with a side glance (`FUN_0043d890(2 | 3)`, `0x439c46`); at its DONE
//!   `(DEFAULT, LOOKING-FOR-CHARLY 0x13)` with a 10-tick timer (`0x42508e`). Each timer (`0x424faf..0x425063`): a
//!   glance again when `rand() % 5000 < meter + 10`; the meter (`+0xaa`) grows by `1000 / (ticks / 10 + 1)`
//!   (`0x439bc7..0x439c15`); past 1000 he misses the man (`FUN_004444a0`).
//! - Seen in 0x13 / 0x14 (`0x42d63b` → `FUN_00444bb0`): remark 0x17, he faces the man and waits 50 ticks in
//!   `DETECTED-CHARLY` 0x15 (`0x444fd5..0x44507e`), then the program goes on (`0x4250b6`). With a sync waypoint he
//!   goes on at once if the man is out of DEFAULT or at that waypoint, else he waits in `SYNCHRONIZING` 0x16 (timer
//!   20) for the man's `SYNC-CHARLY` 0x13 from that waypoint (`0x4250e4`); a man out of DEFAULT or dead sends him
//!   back to duty (`0x425120`, `0x4289d0`). `ticks == 0` syncs without looking (`0x43943d..0x43969a`).
//! - Missed (`FUN_004444a0`): an officer (profile `+0x58 == 1`) reports at once (`FUN_0043cec0`); a soldier says
//!   remark 0x15 and runs the man's whole route from its nearest waypoint (or to his post) in
//!   `(SEEKING, SEEKING-CHARLY 0x80)`, then glances (0x81, `0x429b68`) and reports (`0x429c15`). Seen on the way:
//!   remark 0x17, he faces him, `(SEEKING, SEEKING-DETECTED-CHARLY 0x82)` for 50 ticks, then back to duty
//!   (`0x429c2a`).

use super::filter::event;
use super::main_state::{DEFAULT, SEEKING};
use super::sub::{
    DETECTED_CHARLY, ENROUTE, LOOKING_FOR_CHARLY, LOOKING_SIDEWARDS_FOR_CHARLY, SEEKING_CHARLY,
    SEEKING_CHARLY_WATCHING, SEEKING_DETECTED_CHARLY, SYNCHRONIZING,
};
use super::{Ai, METER_VIEW, PERCEPTION_LOOKOUT_MULT, PERCEPTION_MULT, dist};
use crate::formats::actors::ActorKind;
use crate::nav::Vec2;
use crate::scene::Scene;

/// AI `+0x2a8`: no `CheckFor` this long after an enemy or a missing-man report (`0x439394`) [bin].
pub const CHECK_WINDOW: u64 = 3000;
/// Timer of `LOOKING-FOR-CHARLY` (`0x425063`, `0x4250a5`) [bin].
const LOOK_TIMER: u64 = 10;
/// `DETECTED-CHARLY` / `SEEKING-DETECTED-CHARLY` (`0x44507e`) [bin].
const DETECTED_TICKS: u64 = 50;
/// `SYNCHRONIZING` (`0x444fae`, `0x42514d`) [bin].
const SYNC_TIMER: u64 = 20;
/// Kind-4 sight value per score (`[0x677690]`) [bin].
const CHARLY_VALUE: f32 = 8.0;
/// Remarks: "where is he?" (`0x4444fb`), the call on seeing him (`0x444dfd`, `0x444c37`) [bin].
const BARK_WHERE: u8 = 0x15;
const BARK_SEEN: u8 = 0x17;

/// The comrade a guard checks on and the waypoint he syncs with.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Charly {
    /// NPC watched for (AI `+0x1fc`, sight kind 4).
    pub npc: Option<usize>,
    /// NPC and waypoint of the sync (AI `+0x200`, `+0x52`).
    pub sync: Option<(usize, u16)>,
    /// Timeout meter (`+0xaa`) and its step per timer (`+0x2a`).
    pub acc: u16,
    pub step: u16,
    /// Kind-4 sight meter and the score cached between recomputes.
    pub meter: f32,
    pub score: f32,
    /// `SEEKING-CHARLY` points still to run to (`0x4448d7..0x44499e`).
    pub route: Vec<Vec2>,
}

impl Ai {
    /// NPC of BORG record `id`.
    fn borg(&self, scene: &Scene, id: u16) -> Option<usize> {
        (0..self.npcs.len()).find(|&j| {
            let a = &scene.actors[self.npcs[j].actor];
            a.kind == ActorKind::Soldier && a.index == usize::from(id)
        })
    }

    fn dead(&self, scene: &Scene, j: usize) -> bool {
        scene.actions.npcs.get(&self.npcs[j].sprite).is_some_and(|n| n.state == crate::actions::NpcState::Dead)
    }

    /// The man is at waypoint `wp` (`0x43950e..0x439609`: `+0x4cc` while he stands at it, `+0x4cd` once he walks on
    /// from it in ENROUTE) [bin].
    fn at_sync_point(&self, scene: &Scene, j: usize, wp: u16) -> bool {
        let o = &self.npcs[j];
        let wp = usize::from(wp);
        if o.sub == ENROUTE && self.moving(scene, j) { o.cursor.prev == wp } else { o.cursor.index == wp }
    }

    /// `FUN_00439080`: `Some((substate, until))` while he checks, `None` when the program goes on.
    pub(super) fn check_for(
        &mut self,
        scene: &mut Scene,
        i: usize,
        id: u16,
        ticks: u16,
        wp: Option<u16>,
        tick: u64,
    ) -> Option<(u8, u64)> {
        let j = self.borg(scene, id)?;
        self.npcs[i].charly = Charly::default();
        if self.npcs[i].alarmed_at.is_some_and(|t| tick.saturating_sub(t) < CHECK_WINDOW) {
            return None;
        }
        if ticks == 0 && let Some(wp) = wp {
            self.npcs[i].charly.sync = Some((j, wp));
            return self.sync_wait(scene, i, tick).then_some((SYNCHRONIZING, u64::MAX));
        }
        let count = u16::from(((ticks / 10) as u8).wrapping_add(1).max(1));
        self.npcs[i].charly =
            Charly { npc: Some(j), sync: wp.map(|w| (j, w)), step: 1000 / count, ..Charly::default() };
        let left = self.next_rand() & 1 == 0;
        Some((LOOKING_SIDEWARDS_FOR_CHARLY, self.glance(scene, i, left, false, tick)))
    }

    /// True when he has to wait for his sync man (`0x4394e8..0x43960e`, `0x444e39..0x444eba`) [bin].
    fn sync_wait(&self, scene: &Scene, i: usize, _tick: u64) -> bool {
        let Some((j, wp)) = self.npcs[i].charly.sync else { return false };
        self.npcs[j].main == DEFAULT && !self.dead(scene, j) && !self.at_sync_point(scene, j, wp)
    }

    /// Kind-4 sight of the man (see the module notes).
    pub(super) fn perceive_charly(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(j) = self.npcs[i].charly.npc else { return };
        if !matches!(
            (self.npcs[i].main, self.npcs[i].sub),
            (DEFAULT, LOOKING_FOR_CHARLY | LOOKING_SIDEWARDS_FOR_CHARLY) | (SEEKING, SEEKING_CHARLY | SEEKING_CHARLY_WATCHING)
        ) {
            return;
        }
        let (observer, sj) = (self.npcs[i].sprite, self.npcs[j].sprite);
        if (tick as u16).wrapping_add(self.actor_id(scene, i)) & 7 == 0 {
            let out = self.dead(scene, j) || scene.npc_disabled(sj);
            self.npcs[i].charly.score = if out { 0.0 } else { self.visibility(scene, i, sj) * CHARLY_VALUE };
        }
        let mult = if scene.npc_bent(observer) { PERCEPTION_LOOKOUT_MULT } else { PERCEPTION_MULT };
        let c = &mut self.npcs[i].charly;
        c.meter += (c.score * mult).floor();
        if c.meter < METER_VIEW {
            return;
        }
        (c.meter, c.npc) = (0.0, None);
        if self.allow(i, Some(sj), event::SEES_CHARLY) {
            self.sees_charly(scene, i, j, tick);
        }
    }

    /// `FUN_00444bb0` for a guard of his own (no officer link `+0x90`).
    fn sees_charly(&mut self, scene: &mut Scene, i: usize, j: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        self.emit_radio_bark(si, BARK_SEEN, 0);
        self.npcs[i].charly.acc = 0;
        let main = self.npcs[i].main;
        if main == DEFAULT && self.npcs[i].charly.sync.is_some() {
            if self.sync_wait(scene, i, tick) {
                self.set(i, DEFAULT, SYNCHRONIZING, tick + SYNC_TIMER);
            } else {
                self.go_on(scene, i, tick);
            }
            return;
        }
        scene.npc_cancel_glance(si);
        self.turn_to(scene, i, self.pos(scene, j));
        if main == DEFAULT {
            self.set(i, DEFAULT, DETECTED_CHARLY, tick + DETECTED_TICKS);
        } else {
            self.set(i, SEEKING, SEEKING_DETECTED_CHARLY, tick + DETECTED_TICKS);
        }
    }

    /// `(1, 0xf)`, then the rest of the waypoint program (`0x425103`).
    fn go_on(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        self.npcs[i].charly = Charly::default();
        self.npcs[i].sub = super::sub::ONPOST;
        self.run_program(scene, i, tick);
    }

    /// `FUN_004444a0`.
    fn misses_charly(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let si = self.npcs[i].sprite;
        if scene.soldier_ai_role(si) == 1 {
            self.missing_comrade_search(scene, i, tick);
            return;
        }
        self.emit_radio_bark(si, BARK_WHERE, 0);
        let Some(j) = self.npcs[i].charly.npc else { return };
        let me = self.pos(scene, i);
        let route = match self.npcs[j].path.map(|p| &self.rails[p]).filter(|r| !r.is_empty()) {
            // 0x44470b..0x4448c8: the nearest waypoint k first, or k + 1 when the step k → k + 1 turns back
            // towards him (dot < 0); then the whole ring in waypoint order.
            Some(r) => {
                let n = r.len();
                let pt = |k: usize| r[k % n].pos;
                let k = (0..n).min_by(|&a, &b| dist(pt(a), me).total_cmp(&dist(pt(b), me))).unwrap_or(0);
                let (a, b) = (pt(k), pt(k + 1));
                let dot = (a.0 - me.0) * (b.0 - a.0) + (a.1 - me.1) * (b.1 - a.1);
                let start = if dot < 0.0 { k + 1 } else { k };
                (start..start + n).map(pt).collect()
            }
            None => vec![self.npcs[j].home.0],
        };
        self.npcs[i].charly.route = route;
        self.set(i, SEEKING, SEEKING_CHARLY, u64::MAX);
        self.next_charly_point(scene, i, tick);
    }

    /// `0x429b68`: on to the next point; at the end he glances round (0x81), or with nobody left to look for, back
    /// to duty.
    fn next_charly_point(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        while !self.npcs[i].charly.route.is_empty() {
            let p = self.npcs[i].charly.route.remove(0);
            if self.go(scene, i, p, true) {
                return;
            }
        }
        if self.npcs[i].charly.npc.is_none() {
            self.resume(scene, i);
            return;
        }
        let left = self.next_rand() & 1 == 0;
        let until = self.glance(scene, i, left, true, tick);
        self.set(i, SEEKING, SEEKING_CHARLY_WATCHING, until);
    }

    /// The substates above; true when handled.
    pub(super) fn behave_check_for(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let (main, sub, until) = (self.npcs[i].main, self.npcs[i].sub, self.npcs[i].until);
        let timed_out = tick >= until;
        match (main, sub) {
            (DEFAULT, LOOKING_SIDEWARDS_FOR_CHARLY) => {
                if timed_out {
                    self.npcs[i].head = 0.0;
                    self.set(i, DEFAULT, LOOKING_FOR_CHARLY, tick + LOOK_TIMER);
                }
            }
            (DEFAULT, LOOKING_FOR_CHARLY) => {
                if !timed_out {
                    return true;
                }
                let roll = self.next_rand() % 5000;
                let c = &self.npcs[i].charly;
                let mut next = (LOOKING_FOR_CHARLY, tick + LOOK_TIMER);
                if roll < c.acc.saturating_add(10) {
                    let left = self.next_rand() & 1 == 0;
                    next = (LOOKING_SIDEWARDS_FOR_CHARLY, self.glance(scene, i, left, false, tick));
                }
                self.set(i, DEFAULT, next.0, next.1);
                let c = &mut self.npcs[i].charly;
                c.acc = c.acc.saturating_add(c.step);
                if c.acc > 1000 {
                    c.acc = 0;
                    scene.npc_cancel_glance(self.npcs[i].sprite);
                    self.misses_charly(scene, i, tick);
                }
            }
            (DEFAULT, DETECTED_CHARLY) => {
                if timed_out {
                    self.go_on(scene, i, tick);
                }
            }
            (DEFAULT, SYNCHRONIZING) => {
                let Some((j, _)) = self.npcs[i].charly.sync else {
                    self.go_on(scene, i, tick);
                    return true;
                };
                let (alive, wp) = (self.npcs[j].main == DEFAULT && !self.dead(scene, j), self.npcs[i].charly.sync.unwrap().1);
                if alive && self.at_sync_point(scene, j, wp) {
                    self.go_on(scene, i, tick); // SYNC-CHARLY from his waypoint
                } else if timed_out && until != u64::MAX {
                    if !alive {
                        self.npcs[i].charly = Charly::default();
                        self.resume(scene, i);
                    } else {
                        self.npcs[i].until = tick + SYNC_TIMER;
                    }
                }
            }
            (SEEKING, SEEKING_CHARLY) => {
                if !self.moving(scene, i) {
                    self.next_charly_point(scene, i, tick);
                }
            }
            (SEEKING, SEEKING_CHARLY_WATCHING) => {
                if timed_out {
                    self.npcs[i].head = 0.0;
                    self.missing_comrade_search(scene, i, tick);
                }
            }
            (SEEKING, SEEKING_DETECTED_CHARLY) => {
                if timed_out {
                    self.npcs[i].charly = Charly::default();
                    self.resume(scene, i);
                }
            }
            _ => return false,
        }
        true
    }
}
