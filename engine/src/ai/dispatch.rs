//! Officers who send a man to look at a noise or a body, and soldiers who ask an officer first (`FUN_00424d50`, case
//! label = substate − 4) [bin].
//!
//! - **Asking** (`0x443d10`, `0x443c40`): a rank-0 soldier who sees an officer that knows of the same noise or body
//!   waits in `(1, 0x12)` to be called.
//! - **Looking for a man** (`0x443af0`): `0x73..=0x78`, looks and side glances in turn.
//! - **The call** (`FUN_0042c9c0` event 0xb, 24): officer `0x55` → `0x56` → points `0x57` → `0x58` → `0x59`; soldier
//!   `0x5b` → `0x5c` → `0x5d` → a search of radius 0 → back `0x5e` → reports `0x5f`. Men of a group ([`radio`]) come
//!   back the same way. An officer who has not seen his man for 100 ticks calls a group, else looks himself.
//! - A man sent to a body notices it himself (`0x42881b`); one who already examined it ([`Ai::examined`]) reports
//!   at once (`0x428799`).
//!
//! [eng]: without audio barks run on fixed times; sight of a man is tested each tick.

use super::radio::{BARK_FLAGS_PLAIN, GROUP_SEARCH_RADIUS, GROUP_WAIT_TICKS, REPORT_DIST, Radio};
use super::*;

/// Soldier waiting for the officer he asked (main state 1).
pub const ASKING_OFFICER: u8 = 0x12;
pub const CALL_SOLDIER: u8 = 0x55;
pub const WAIT_FOR_SOLDIER: u8 = 0x56;
pub const INSTRUCT_SOLDIER: u8 = 0x57;
pub const WAIT_FOR_INSTRUCTED_SOLDIER: u8 = 0x58;
pub const GET_REPORT: u8 = 0x59;
pub const CALLED_BY_OFFICER: u8 = 0x5b;
pub const GO_TO_OFFICER: u8 = 0x5c;
pub const GET_INSTRUCTED: u8 = 0x5d;
pub const RETURN_TO_OFFICER: u8 = 0x5e;
pub const GIVE_REPORT: u8 = 0x5f;
/// Looking for a man: `0x73` / `0x75` / `0x77` look, the ones after them glance sideways.
pub const LOOK_FOR_MAN_1: u8 = 0x73;
pub const LOOK_FOR_MAN_6: u8 = 0x78;

const ASK_TICKS: u64 = 100;
pub(super) const REPORT_TICKS: u64 = 100;
/// `0x443e20`.
const MAN_RADIUS: f32 = 200.0;
/// An officer goes to a body no further off than this himself (`0x677430`).
const BODY_NEAR: f32 = 150.0;
/// How close a called man walks (`0x28`).
const TALK_DIST: f32 = 40.0;
/// Unseen ticks (`+0x18e` ≥ 0x65) before the officer acts himself.
const UNSEEN_TICKS: u64 = 100;
const BARK_CALL_SOLDIER: u8 = 0x41;
const BARK_INSTRUCT: u8 = 0x42;
const BARK_AT_YOUR_ORDERS: u8 = 0x12;
const BARK_NOTHING: u8 = 0x13;
const BARK_FLAGS: u16 = 0x100;
/// The officer's answer to a report (`0x4285f3`) [bin].
const BARK_THANKS: u8 = 0x40;

impl Ai {
    fn sees_comrade(&self, scene: &Scene, i: usize, j: usize) -> bool {
        self.visibility(scene, i, self.npcs[j].sprite) > 0.0
    }

    pub(super) fn same_side(&self, scene: &Scene, a: usize, b: usize) -> bool {
        scene.is_enemy_soldier(self.npcs[a].sprite) == scene.is_enemy_soldier(self.npcs[b].sprite)
    }

    /// Rank-0 soldier `i` leaves the matter to an officer he sees who `knows` of it.
    fn ask(&mut self, scene: &mut Scene, i: usize, tick: u64, knows: impl Fn(&Npc) -> bool) -> bool {
        let officer = (0..self.npcs.len()).find(|&o| {
            o != i
                && self.able(scene, o)
                && self.rank(scene, o) == 1
                && knows(&self.npcs[o])
                && self.same_side(scene, i, o)
                && self.sees_comrade(scene, i, o)
        });
        let Some(o) = officer else { return false };
        self.turn_to(scene, i, self.pos(scene, o));
        self.set(i, DEFAULT, ASKING_OFFICER, tick + ASK_TICKS);
        true
    }

    /// `0x443d10`: the noise at `last_seen`.
    pub(super) fn ask_officer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let at = self.npcs[i].last_seen;
        self.rank(scene, i) == 0 && self.ask(scene, i, tick, |o| o.main < ATTACKING && o.last_seen == at)
    }

    /// Case 0x69: NPC `i`, startled by the body at his `last_seen`, leaves it to somebody else. False when he goes
    /// himself.
    pub(super) fn delegate_body(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { body, last_seen, .. } = self.npcs[i];
        let Some(b) = body else { return false };
        match self.rank(scene, i) {
            0 if self.ask(scene, i, tick, |o| o.known.contains(&b)) => self.npcs[i].body = None,
            1 if dist(self.pos(scene, i), last_seen) > BODY_NEAR && self.sends_men(scene, i) => {
                self.look_for_man(scene, i, tick);
            }
            _ => return false,
        }
        true
    }

    /// `FUN_00438cb0(0xc)`: officer `i` has men, or too little initiative (`+0x36` < 50) to go himself.
    pub(super) fn sends_men(&self, scene: &Scene, i: usize) -> bool {
        scene.soldier_quick_skill(self.npcs[i].sprite) < 50 || !self.patrol_men(i).is_empty()
    }

    /// `0x443af0`: officer `i` looks round for a man to send to his `last_seen`.
    pub(super) fn look_for_man(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let rank0 = |&j: &usize| self.able(scene, j) && self.rank(scene, j) == 0;
        let d = |j: usize| dist(self.pos(scene, j), self.pos(scene, i));
        let near = |&j: &usize| {
            j != i
                && rank0(&j)
                && self.same_side(scene, i, j)
                && (self.npcs[j].main == DEFAULT || self.npcs[j].sub == sub::BODY_REACTIONTIME)
                && d(j) <= MAN_RADIUS
        };
        let man = self.patrol_men(i).first().copied().filter(rank0);
        let man = man.or_else(|| (0..self.npcs.len()).filter(near).min_by(|&a, &b| d(a).total_cmp(&d(b))));
        self.halt(scene, i);
        match man {
            Some(j) => self.face_point(scene, i, self.pos(scene, j)),
            None => self.turn_by_five(scene, i),
        }
        // A body he noticed counts as kind 2 (`0x4343b7`).
        let kind = if self.npcs[i].body.is_some() { 2 } else { 0 };
        self.radio.insert(i, Radio { pos: self.npcs[i].last_seen, kind, since: tick, ..Default::default() });
        self.npcs[i].head = 0.0;
        self.set(i, SEEKING, LOOK_FOR_MAN_1, tick + GROUP_WAIT_TICKS);
    }

    fn turn_by_five(&mut self, scene: &mut Scene, i: usize) {
        self.face(scene, i, facing(&scene.sprites[self.npcs[i].sprite]) + 5);
    }

    /// The search of a man sent by an officer is over (`0x435530`). Keep his destination even after the officer leaves.
    pub(super) fn return_to_officer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let sender = self.radio.get(&i).filter(|r| r.meeting.is_some()).and_then(|r| r.link)
            .or_else(|| self.officer_waiting_for(i));
        let Some(o) = sender else { return false };
        self.run_back(scene, i, o, self.npcs[i].last_seen, 0, tick);
        true
    }

    /// The officer who sent `i` out, alone (`0x58`) or in a group (`0x69`), and waits for him.
    pub(super) fn officer_waiting_for(&self, i: usize) -> Option<usize> {
        (0..self.npcs.len()).find(|&o| {
            self.npcs[o].main == SEEKING
                && self.radio.get(&o).is_some_and(|r| match self.npcs[o].sub {
                    WAIT_FOR_INSTRUCTED_SOLDIER => r.link == Some(i),
                    radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP => r.group.contains(&i),
                    _ => false,
                })
        })
    }

    /// `(3, 0x5e)`: `i` runs back to officer `o` with a report of `kind` about `at` (0: nothing found).
    pub(super) fn run_back(&mut self, scene: &mut Scene, i: usize, o: usize, at: Vec2, kind: u8, tick: u64) {
        self.release_seek_sprite(self.npcs[i].sprite);
        let meeting = self.radio.get(&i).and_then(|r| r.meeting).unwrap_or_else(|| self.pos(scene, o));
        self.radio.insert(i, Radio { link: Some(o), pos: at, kind, meeting: Some(meeting), ..Default::default() });
        self.go(scene, i, meeting, true);
        self.set(i, SEEKING, RETURN_TO_OFFICER, tick + GROUP_WAIT_TICKS);
    }

    /// A man back from his errand reports, his officer listens (event `0x29`, `0x4284a4`, `0x428ec9`).
    pub(super) fn give_report(&mut self, scene: &mut Scene, i: usize, o: usize, tick: u64) {
        self.turn_to(scene, i, self.pos(scene, o));
        self.face_point(scene, o, self.pos(scene, i));
        self.emit_radio_bark(self.npcs[i].sprite, BARK_NOTHING, BARK_FLAGS);
        self.set(i, SEEKING, GIVE_REPORT, tick + REPORT_TICKS);
        self.npcs[i].next_act = if self.bark_end_feedback { radio::TALKING } else { 0 };
        let r = self.radio.get(&i).cloned().unwrap_or_default();
        if self.npcs[o].sub == WAIT_FOR_INSTRUCTED_SOLDIER {
            if !self.take_report(o, &r, tick) {
                self.set(o, SEEKING, GET_REPORT, tick + REPORT_TICKS);
            }
        } else if self.radio.get(&o).is_none_or(|x| x.kind != radio::REPORT_MISSING) || !self.take_report(o, &r, tick)
        {
            self.npcs[o].until = tick + radio::OFFICER_REPORT_TICKS;
        }
    }

    /// One tick of the substates above; true when handled.
    pub(super) fn behave_dispatch(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { main, sub: cur, until, sprite: si, .. } = self.npcs[i];
        let timed_out = tick >= until;
        match (main, cur) {
            (DEFAULT, ASKING_OFFICER) => {
                if timed_out {
                    self.resume(scene, i);
                }
                return true;
            }
            (SEEKING, CALL_SOLDIER..=GET_REPORT | CALLED_BY_OFFICER..=GIVE_REPORT | LOOK_FOR_MAN_1..=LOOK_FOR_MAN_6) => {}
            _ => return false,
        }
        let Some(r) = self.radio.get(&i).cloned() else {
            self.resume(scene, i);
            return true;
        };
        let me = self.pos(scene, i);
        // The other one, if still able, in one of `subs` and with this NPC as his partner.
        let partner_in = |subs: std::ops::RangeInclusive<u8>| {
            r.link.filter(|&j| {
                self.able(scene, j)
                    && self.npcs[j].main == SEEKING
                    && subs.contains(&self.npcs[j].sub)
                    && self.radio.get(&j).and_then(|x| x.link) == Some(i)
            })
        };
        match cur {
            LOOK_FOR_MAN_1..=LOOK_FOR_MAN_6 => {
                // A fresh list at each look round (`FUN_0041a140`), sampled every 8 ticks (`0x489354`): whoever comes
                // first on it, seen before or not.
                let looks = (tick as u16).wrapping_add(self.actor_id(scene, i)) & 7 == 0;
                let seen = |&j: &usize| {
                    j != i
                        && self.able(scene, j)
                        && self.rank(scene, j) == 0
                        && self.same_side(scene, i, j)
                        && self.sees_comrade(scene, i, j)
                };
                if let Some(j) = (0..self.npcs.len()).filter(|_| looks).find(seen) {
                    scene.npc_cancel_glance(si);
                    self.face_point(scene, i, self.pos(scene, j));
                    self.npcs[i].head = 0.0;
                    self.radio.insert(i, Radio { link: Some(j), ..r });
                    self.set(i, SEEKING, CALL_SOLDIER, tick + 1);
                } else if timed_out && (cur - LOOK_FOR_MAN_1).is_multiple_of(2) {
                    let left = self.next_rand() & 1 == 0;
                    let until = self.glance(scene, i, left, true, tick);
                    self.set(i, SEEKING, cur + 1, until);
                } else if timed_out && cur < LOOK_FOR_MAN_6 {
                    self.npcs[i].head = 0.0;
                    self.turn_by_five(scene, i);
                    self.set(i, SEEKING, cur + 1, tick + 30);
                } else if timed_out {
                    self.drop_radio(scene, i);
                }
            }
            CALL_SOLDIER if timed_out => {
                let accepts = |&j: &usize| {
                    let n = &self.npcs[j];
                    j != i
                        && self.attends(j, attention::ORDERS)
                        && self.able(scene, j)
                        && (matches!(n.main, DEFAULT | WONDERING)
                            || n.main == SEEKING
                                && matches!(
                                    n.sub,
                                    sub::SEEKING_HEARDSTEPS_REACTIONTIME
                                        | sub::BODY_REACTIONTIME
                                        | radio::RUNNING_TO_OFFICER
                                        | radio::RUNNING_TO_OFFICER_SEEN
                                ))
                };
                let Some(j) = r.link.filter(accepts) else {
                    self.drop_radio(scene, i);
                    return true;
                };
                self.drop_task(scene, j, me);
                (self.npcs[j].head, self.npcs[j].body) = (0.0, None);
                self.radio.insert(j, Radio { link: Some(i), ..Default::default() });
                self.attention.insert(j, attention::ORDERS);
                self.set(j, SEEKING, CALLED_BY_OFFICER, tick + GROUP_WAIT_TICKS);
                self.emit_radio_bark(si, BARK_CALL_SOLDIER, BARK_FLAGS_PLAIN);
                self.set(i, SEEKING, WAIT_FOR_SOLDIER, tick + GROUP_WAIT_TICKS);
            }
            WAIT_FOR_SOLDIER if timed_out => match partner_in(CALLED_BY_OFFICER..=GO_TO_OFFICER) {
                Some(j) => {
                    self.face_point(scene, i, self.pos(scene, j));
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                }
                None => self.drop_radio(scene, i),
            },
            INSTRUCT_SOLDIER if timed_out => {
                let Some(j) = partner_in(GET_INSTRUCTED..=GET_INSTRUCTED) else {
                    self.drop_radio(scene, i);
                    return true;
                };
                let at = r.pos;
                self.emit_radio_bark(si, BARK_INSTRUCT, BARK_FLAGS);
                self.radio.insert(i, Radio { since: tick, ..r });
                self.set(i, SEEKING, WAIT_FOR_INSTRUCTED_SOLDIER, tick + 30);
                if let Some(b) = self.npcs[i].body.take() {
                    if self.examined.contains(&(j, b)) {
                        self.radio.insert(j, Radio { link: Some(i), pos: at, ..Default::default() });
                        self.give_report(scene, j, i, tick);
                        return true;
                    }
                    self.npcs[j].known.retain(|&k| k != b);
                }
                self.radio.entry(j).or_default().meeting = Some(me); // 0x428883
                let flags = SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUIET;
                self.start_seek_search_with_flags(scene, j, at, 0.0, flags, tick);
            }
            WAIT_FOR_INSTRUCTED_SOLDIER if timed_out => {
                if let Some(j) = r.link.filter(|&j| self.able(scene, j) && self.sees_comrade(scene, i, j)) {
                    if self.npcs[j].main == SEEKING {
                        self.radio.insert(i, Radio { since: tick, ..r });
                    } else {
                        self.drop_radio(scene, i);
                    }
                } else if tick.saturating_sub(r.since) > UNSEEN_TICKS {
                    self.radio.remove(&i);
                    if !self.officer_call_group(scene, i, me, 0, None, tick) {
                        let flags = SEEK_FLAG_LOOK_DIRECTED;
                        self.start_seek_search_with_flags(scene, i, me, GROUP_SEARCH_RADIUS, flags, tick);
                    }
                }
            }
            // `0x428a6a..0x428aa3`: at the end of his words he waits 20 ticks more; the officer answers and goes at the
            // end of that (`0x4285e4..0x4285f3`) [bin].
            GIVE_REPORT if timed_out && self.npcs[i].next_act == radio::TALKING => {
                let officer = partner_in(GET_REPORT..=GET_REPORT);
                (self.npcs[i].next_act, self.npcs[i].until) = (0, tick + GROUP_WAIT_TICKS);
                if let Some(o) = officer {
                    self.emit_radio_bark(self.npcs[o].sprite, BARK_THANKS, BARK_FLAGS);
                }
            }
            GET_REPORT | GIVE_REPORT if timed_out => self.drop_radio(scene, i),
            CALLED_BY_OFFICER if timed_out => match partner_in(WAIT_FOR_SOLDIER..=WAIT_FOR_SOLDIER) {
                Some(o) => {
                    self.go(scene, i, self.pos(scene, o), false);
                    self.set(i, SEEKING, GO_TO_OFFICER, tick + GROUP_WAIT_TICKS);
                }
                None => self.drop_radio(scene, i),
            },
            GO_TO_OFFICER | RETURN_TO_OFFICER => {
                let returns = cur == RETURN_TO_OFFICER;
                let officer = if returns {
                    r.link
                } else {
                    partner_in(WAIT_FOR_SOLDIER..=WAIT_FOR_SOLDIER)
                };
                let Some(o) = officer else {
                    self.drop_radio(scene, i);
                    return true;
                };
                let op = r.meeting.unwrap_or_else(|| self.pos(scene, o));
                let stands = !self.moving(scene, i);
                // 0x4288f5..0x428a0a: every 20 ticks test the sight radius around the
                // saved place, even if the officer is out of view or no longer there.
                if returns && (!self.able(scene, o)
                    || !matches!(self.npcs[o].sub, WAIT_FOR_INSTRUCTED_SOLDIER | radio::OFFICER_WAIT_FOR_INSTRUCTED_GROUP))
                {
                    if stands || dist(me, op) <= TALK_DIST || timed_out && self.npcs[o].sub != 0x82 && dist(me, op) < self.range {
                        self.drop_radio(scene, i);
                    } else if timed_out {
                        self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                    }
                    return true;
                }
                if dist(me, op) > if stands { REPORT_DIST } else { TALK_DIST } {
                    if stands && !self.go(scene, i, op, returns) {
                        self.drop_radio(scene, i);
                    }
                } else if returns {
                    self.give_report(scene, i, o, tick);
                } else {
                    self.turn_to(scene, i, op);
                    self.emit_radio_bark(si, BARK_AT_YOUR_ORDERS, BARK_FLAGS);
                    self.set(i, SEEKING, GET_INSTRUCTED, tick + GROUP_WAIT_TICKS);
                    let at = self.radio.get(&o).map_or(me, |x| x.pos);
                    self.point_at(scene, o, at, INSTRUCT_SOLDIER, tick); // event 0x28
                }
            }
            GET_INSTRUCTED if timed_out => {
                if partner_in(INSTRUCT_SOLDIER..=INSTRUCT_SOLDIER).is_some() {
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            _ => {}
        }
        true
    }
}
