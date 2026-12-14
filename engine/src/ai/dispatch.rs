//! Officers who send a man to look at a noise, and soldiers who ask an officer first. Addresses: Game.exe
//! (`FUN_00424d50`, case label = substate − 4; events 3 reached, 5 anim done, 7 timer) **[bin]**.
//!
//! - **Asking** (`0x443d10`): a rank-0 soldier about to look for a whistle (`(2, 0x43)`) or a step / cry
//!   (`(3, 0x47)`) who sees an officer of his side that heard the same noise (equal `+0xd0`) turns to him
//!   and waits 100 ticks in `(1, 0x12)`, then goes back to duty unless the officer calls him.
//! - **Looking for a man** (`0x443af0`): an officer after a whistle (`(2, 0x43)`) or a look at a noise
//!   (`(3, 0x53)` done) enters `(3, 0x73)`, turned to his first man, else the nearest soldier on duty within
//!   200 px (`0x443e20`), else +5 sixteenths. `0x73` → side glance `0x74` → +5 sixteenths, 30 ticks
//!   `0x75` → `0x76` → `0x77` → `0x78` → duty.
//! - **The call** (`FUN_0042c9c0` event 0xb, 24): a rank-0 soldier he sees meanwhile: `(3, 0x55)` facing him,
//!   CALL 0x24, accepted in DEFAULT / WONDERING and the substates 0x47, 0x6d, 0x79, 0x7a; refused → duty.
//!   Officer `(3, 0x56)`, bark 0x41; soldier `(3, 0x5b)` 20 ticks → `0x5c` walks to within 40 px → `0x5d`,
//!   bark 0x12; officer `0x57` points at the noise, bark 0x42 → `0x58`.
//! - **The errand**: the soldier searches the noise with radius 0 and flags 0x12 and, the search done,
//!   returns to the officer (`0x5e`, flag 0x10 in the duty function `0x435530`), reports (`0x5f`, bark 0x13,
//!   100 ticks); officer `0x59` 100 ticks → duty. An officer who has not seen his man for 100 ticks calls
//!   the group to his place, else looks around himself.
//!
//! - **Bodies** (case 0x69, [`Ai::delegate_body`]): a soldier who sees an officer that knows of the body too
//!   leaves it to him (`0x443c40`, again `(1, 0x12)`). The officer looks for a man (`0x443af0(2)`) when the
//!   body is more than 150 px off and he has men or little initiative (`FUN_00438cb0(0xc)`). The man walks
//!   there with the body put back on his list of unseen ones (`0x42881b`): he notices and examines it himself.
//!
//! The barks run on fixed times instead of their end events, and the sight of a man is tested each tick
//! without the "new in view" edge **[eng]**. A man who already examined the body (list `+0x230`,
//! [`Ai::examined`]) reports at once (`0x428799`). One who finds a body on his errand reports it to his officer,
//! who calls a group (`0x43ca3b`).
//!
//! Men of a group (`radio`) come back the same way, to the officer in `0x69`; he turns to each and waits for the
//! rest. A man whose officer no longer waits goes straight back to duty **[eng]** (Game.exe: once he sees him).

use super::radio::{BARK_FLAGS_PLAIN, GROUP_SEARCH_RADIUS, GROUP_WAIT_TICKS, POINT_TICKS, REPORT_DIST, Radio};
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
/// Looking for a man: `0x73` / `0x75` / `0x77` look, the odd ones' successors glance sideways.
pub const LOOK_FOR_MAN_1: u8 = 0x73;
pub const LOOK_FOR_MAN_6: u8 = 0x78;

const ASK_TICKS: u64 = 100;
pub(super) const REPORT_TICKS: u64 = 100;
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

/// Substates of this module.
fn dispatch_sub(main: u8, s: u8) -> bool {
    (main == DEFAULT && s == ASKING_OFFICER)
        || (main == SEEKING
            && matches!(s, CALL_SOLDIER..=GET_REPORT | CALLED_BY_OFFICER..=GIVE_REPORT | LOOK_FOR_MAN_1..=LOOK_FOR_MAN_6))
}

impl Ai {
    fn sees_comrade(&self, scene: &Scene, i: usize, j: usize) -> bool {
        self.visibility(scene, i, self.npcs[j].sprite) > 0.0
    }

    /// `0x443d10`: rank-0 soldier `i` leaves the noise at his `last_seen` to an officer who heard it too.
    pub(super) fn ask_officer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        if self.rank(scene, i) != 0 {
            return false;
        }
        let at = self.npcs[i].last_seen;
        let Some(o) = (0..self.npcs.len()).find(|&o| {
            o != i
                && self.able(scene, o)
                && self.rank(scene, o) == 1
                && self.npcs[o].main < ATTACKING
                && self.npcs[o].last_seen == at
                && self.same_side(scene, i, o)
                && self.sees_comrade(scene, i, o)
        }) else {
            return false;
        };
        self.halt(scene, i);
        let op = self.pos(scene, o);
        self.face_point(scene, i, op);
        self.set(i, DEFAULT, ASKING_OFFICER, tick + ASK_TICKS);
        true
    }

    /// Case 0x69: NPC `i`, startled by the body at his `last_seen`, leaves it to somebody else. False when he
    /// goes himself.
    pub(super) fn delegate_body(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Some(b) = self.npcs[i].body else { return false };
        let at = self.npcs[i].last_seen;
        match self.rank(scene, i) {
            0 => {
                let Some(o) = (0..self.npcs.len()).find(|&o| {
                    o != i
                        && self.able(scene, o)
                        && self.rank(scene, o) == 1
                        && !self.npcs[o].locked
                        && self.npcs[o].known.contains(&b)
                        && self.same_side(scene, i, o)
                        && self.sees_comrade(scene, i, o)
                }) else {
                    return false;
                };
                self.halt(scene, i);
                let op = self.pos(scene, o);
                self.face_point(scene, i, op);
                self.npcs[i].body = None;
                self.set(i, DEFAULT, ASKING_OFFICER, tick + ASK_TICKS);
                true
            }
            1 if dist(self.pos(scene, i), at) > BODY_NEAR && self.sends_men(scene, i) => {
                self.look_for_man(scene, i, tick);
                true
            }
            _ => false,
        }
    }

    /// `FUN_00438cb0(0xc)`: officer `i` has men, or too little initiative (`+0x36` < 50) to go himself.
    pub(super) fn sends_men(&self, scene: &Scene, i: usize) -> bool {
        scene.soldier_quick_skill(self.npcs[i].sprite) < 50 || !self.patrol_men(i).is_empty()
    }

    fn same_side(&self, scene: &Scene, a: usize, b: usize) -> bool {
        scene.is_enemy_soldier(self.npcs[a].sprite) == scene.is_enemy_soldier(self.npcs[b].sprite)
    }

    /// `0x443af0`: officer `i` looks round for a man to send to the noise, or to his `body`, at his `last_seen`.
    pub(super) fn look_for_man(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let me = self.pos(scene, i);
        let rank0 = |ai: &Self, j: usize| ai.able(scene, j) && ai.rank(scene, j) == 0;
        let man = self.patrol_men(i).first().copied().filter(|&j| rank0(self, j)).or_else(|| {
            (0..self.npcs.len())
                .filter(|&j| {
                    j != i
                        && rank0(self, j)
                        && self.same_side(scene, i, j)
                        && (self.npcs[j].main == DEFAULT || self.npcs[j].sub == sub::BODY_REACTIONTIME)
                })
                .map(|j| (dist(self.pos(scene, j), me), j))
                .filter(|&(d, _)| d <= MAN_RADIUS)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, j)| j)
        });
        self.halt(scene, i);
        match man {
            Some(j) => {
                let p = self.pos(scene, j);
                self.face_point(scene, i, p);
            }
            None => self.turn_by_five(scene, i),
        }
        // A body he noticed counts as kind 2 (`0x4343b7`).
        let kind = if self.npcs[i].body.is_some() { 2 } else { 0 };
        self.radio.insert(i, Radio { pos: self.npcs[i].last_seen, kind, since: tick, ..Default::default() });
        self.npcs[i].head = 0.0;
        self.set(i, SEEKING, LOOK_FOR_MAN_1, tick + GROUP_WAIT_TICKS);
    }

    fn turn_by_five(&mut self, scene: &mut Scene, i: usize) {
        let dir = scene.sprites[self.npcs[i].sprite].motion.as_deref().map_or(0, |m| m.dir);
        self.face(scene, i, (dir + 5) & 15);
    }

    /// The search of a man sent by an officer is over (`0x435530`: flag 0x10 and his officer known): back to
    /// the officer. False when nobody waits for him.
    pub(super) fn return_to_officer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Some(o) = self.officer_waiting_for(i) else { return false };
        let at = self.npcs[i].last_seen;
        self.run_back(scene, i, o, at, 0, tick);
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
        let op = self.pos(scene, o);
        self.release_seek_sprite(self.npcs[i].sprite);
        self.radio.insert(i, Radio { link: Some(o), pos: at, kind, ..Default::default() });
        self.go(scene, i, op, true);
        self.set(i, SEEKING, RETURN_TO_OFFICER, tick + GROUP_WAIT_TICKS);
    }

    /// Event `0x29` of a man back from his errand: he reports, his officer listens (`0x4284a4`, `0x428ec9`).
    fn give_report(&mut self, scene: &mut Scene, i: usize, o: usize, tick: u64) {
        let (me, op) = (self.pos(scene, i), self.pos(scene, o));
        self.halt(scene, i);
        self.face_point(scene, i, op);
        self.face_point(scene, o, me);
        self.emit_radio_bark(self.npcs[i].sprite, BARK_NOTHING, BARK_FLAGS);
        self.set(i, SEEKING, GIVE_REPORT, tick + REPORT_TICKS);
        let r = self.radio.get(&i).cloned().unwrap_or_default();
        if self.npcs[o].sub == WAIT_FOR_INSTRUCTED_SOLDIER {
            if !self.take_report(o, &r, tick) {
                self.set(o, SEEKING, GET_REPORT, tick + REPORT_TICKS);
            }
        } else if self.radio.get(&o).is_none_or(|x| x.kind != radio::REPORT_MISSING) || !self.take_report(o, &r, tick) {
            self.npcs[o].until = tick + radio::OFFICER_REPORT_TICKS;
        }
    }

    /// One tick of the substates above; true when handled.
    pub(super) fn behave_dispatch(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let (main, cur) = (self.npcs[i].main, self.npcs[i].sub);
        if !dispatch_sub(main, cur) {
            return false;
        }
        let timed_out = tick >= self.npcs[i].until;
        if cur == ASKING_OFFICER {
            if timed_out {
                self.resume(scene, i);
            }
            return true;
        }
        let Some(r) = self.radio.get(&i).cloned() else {
            self.resume(scene, i);
            return true;
        };
        let me = self.pos(scene, i);
        let si = self.npcs[i].sprite;
        // The other one, still able and in substate `s` with this NPC as his partner.
        let partner = r.link.filter(|&j| self.able(scene, j) && self.npcs[j].main == SEEKING);
        let partner_in = |ai: &Self, subs: std::ops::RangeInclusive<u8>| {
            partner.filter(|&j| subs.contains(&ai.npcs[j].sub) && ai.radio.get(&j).and_then(|x| x.link) == Some(i))
        };
        match cur {
            LOOK_FOR_MAN_1..=LOOK_FOR_MAN_6 => {
                let seen = (0..self.npcs.len())
                    .filter(|&j| j != i && self.able(scene, j) && self.rank(scene, j) == 0 && self.same_side(scene, i, j))
                    .filter(|&j| self.sees_comrade(scene, i, j))
                    .min_by(|&a, &b| dist(self.pos(scene, a), me).total_cmp(&dist(self.pos(scene, b), me)));
                if let Some(j) = seen {
                    scene.npc_cancel_glance(si);
                    let p = self.pos(scene, j);
                    self.face_point(scene, i, p);
                    self.npcs[i].head = 0.0;
                    self.radio.insert(i, Radio { link: Some(j), ..r });
                    self.set(i, SEEKING, CALL_SOLDIER, tick + 1);
                } else if timed_out && (cur - LOOK_FOR_MAN_1).is_multiple_of(2) {
                    let left = self.next_rand() & 1 == 0;
                    self.npcs[i].head = if left { -LOOK_SIDE } else { LOOK_SIDE };
                    let started = scene.npc_side_glance(si, left, true);
                    self.set(i, SEEKING, cur + 1, if started { 0 } else { tick + SEEK_LOOK_TICKS });
                } else if timed_out && cur < LOOK_FOR_MAN_6 {
                    self.npcs[i].head = 0.0;
                    self.turn_by_five(scene, i);
                    self.set(i, SEEKING, cur + 1, tick + 30);
                } else if timed_out {
                    self.drop_radio(scene, i);
                }
            }
            CALL_SOLDIER if timed_out => {
                let j = r.link.unwrap_or(i);
                let n = &self.npcs[j];
                let accepts = j != i
                    && self.attends(j, attention::ORDERS)
                    && self.able(scene, j)
                    && (matches!(n.main, DEFAULT | WONDERING)
                        || (n.main == SEEKING
                            && matches!(n.sub, sub::SEEKING_HEARDSTEPS_REACTIONTIME | sub::BODY_REACTIONTIME | radio::RUNNING_TO_OFFICER | radio::RUNNING_TO_OFFICER_SEEN)));
                if !accepts {
                    self.drop_radio(scene, i);
                    return true;
                }
                let sj = self.npcs[j].sprite;
                scene.npc_cancel_glance(sj);
                self.release_seek_sprite(sj);
                self.halt(scene, j);
                self.face_point(scene, j, me);
                (self.npcs[j].head, self.npcs[j].body) = (0.0, None);
                self.radio.insert(j, Radio { link: Some(i), ..Default::default() });
                self.attention.insert(j, attention::ORDERS);
                self.set(j, SEEKING, CALLED_BY_OFFICER, tick + GROUP_WAIT_TICKS);
                self.emit_radio_bark(si, BARK_CALL_SOLDIER, BARK_FLAGS_PLAIN);
                self.set(i, SEEKING, WAIT_FOR_SOLDIER, tick + GROUP_WAIT_TICKS);
            }
            WAIT_FOR_SOLDIER if timed_out => match partner_in(self, CALLED_BY_OFFICER..=GO_TO_OFFICER) {
                Some(j) => {
                    let p = self.pos(scene, j);
                    self.face_point(scene, i, p);
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                }
                None => self.drop_radio(scene, i),
            },
            INSTRUCT_SOLDIER if timed_out => match partner_in(self, GET_INSTRUCTED..=GET_INSTRUCTED) {
                Some(j) => {
                    self.emit_radio_bark(si, BARK_INSTRUCT, BARK_FLAGS);
                    self.radio.insert(i, Radio { since: tick, ..r.clone() });
                    self.set(i, SEEKING, WAIT_FOR_INSTRUCTED_SOLDIER, tick + 30);
                    if let Some(b) = self.npcs[i].body.take() {
                        if self.examined.contains(&(j, b)) {
                            self.radio.insert(j, Radio { link: Some(i), pos: r.pos, ..Default::default() });
                            self.give_report(scene, j, i, tick);
                            return true;
                        }
                        self.npcs[j].known.retain(|&k| k != b);
                    }
                    self.radio.remove(&j);
                    self.start_seek_search_with_flags(scene, j, r.pos, 0.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUIET, tick);
                }
                None => self.drop_radio(scene, i),
            },
            WAIT_FOR_INSTRUCTED_SOLDIER if timed_out => {
                let sees = r.link.filter(|&j| self.able(scene, j) && self.sees_comrade(scene, i, j));
                if let Some(j) = sees {
                    if self.npcs[j].main == SEEKING {
                        self.radio.insert(i, Radio { since: tick, ..r });
                    } else {
                        self.drop_radio(scene, i);
                    }
                } else if tick.saturating_sub(r.since) > UNSEEN_TICKS {
                    self.radio.remove(&i);
                    if !self.officer_call_group(scene, i, me, 0, tick) {
                        self.start_seek_search_with_flags(scene, i, me, GROUP_SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED, tick);
                    }
                }
            }
            GET_REPORT | GIVE_REPORT if timed_out => self.drop_radio(scene, i),
            CALLED_BY_OFFICER if timed_out => match partner_in(self, WAIT_FOR_SOLDIER..=WAIT_FOR_SOLDIER) {
                Some(o) => {
                    let op = self.pos(scene, o);
                    self.go(scene, i, op, false);
                    self.set(i, SEEKING, GO_TO_OFFICER, tick + GROUP_WAIT_TICKS);
                }
                None => self.drop_radio(scene, i),
            },
            GO_TO_OFFICER => {
                let Some(o) = partner_in(self, WAIT_FOR_SOLDIER..=WAIT_FOR_SOLDIER) else {
                    self.drop_radio(scene, i);
                    return true;
                };
                let op = self.pos(scene, o);
                if dist(me, op) <= TALK_DIST || (!self.moving(scene, i) && dist(me, op) <= REPORT_DIST) {
                    self.halt(scene, i);
                    self.face_point(scene, i, op);
                    self.emit_radio_bark(si, BARK_AT_YOUR_ORDERS, BARK_FLAGS);
                    self.set(i, SEEKING, GET_INSTRUCTED, tick + GROUP_WAIT_TICKS);
                    // Event 0x28: the officer points at the noise (`FUN_004130b0`).
                    let at = self.radio.get(&o).map_or(me, |x| x.pos);
                    self.face_point(scene, o, at);
                    let started = scene.npc_point(self.npcs[o].sprite);
                    self.set(o, SEEKING, INSTRUCT_SOLDIER, if started { 0 } else { tick + POINT_TICKS });
                } else if !self.moving(scene, i) && !self.go(scene, i, op, false) {
                    self.drop_radio(scene, i);
                }
            }
            GET_INSTRUCTED if timed_out => {
                if partner_in(self, INSTRUCT_SOLDIER..=INSTRUCT_SOLDIER).is_some() {
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            RETURN_TO_OFFICER => {
                let Some(o) = self.officer_waiting_for(i).filter(|&o| self.able(scene, o)) else {
                    self.drop_radio(scene, i);
                    return true;
                };
                let op = self.pos(scene, o);
                if dist(me, op) <= TALK_DIST || (!self.moving(scene, i) && dist(me, op) <= REPORT_DIST) {
                    self.give_report(scene, i, o, tick);
                } else if !self.moving(scene, i) && !self.go(scene, i, op, true) {
                    self.drop_radio(scene, i);
                }
            }
            _ => {}
        }
        true
    }
}
