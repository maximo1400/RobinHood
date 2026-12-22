//! Reports to officers: a soldier runs to the nearest free officer and reports, the officer gathers the soldiers
//! around him and sends them to search (`notes/ai.md`; `FUN_00424d50`, case label = substate − 4)
//! [bin].
//!
//! Runner `0x79` → `0x7a` → report `0x60` → points `0x61` → `0x62`; officer `0x7b` → takes it `0x5a` → calls the
//! group `0x64` → instructs it `0x67`, `0x68` → waits for its return `0x69` (at [`dispatch`], the men's `0x5e`);
//! group member `0x6a` → `0x6b` → `0x6c`.
//!
//! [eng]: distances are straight lines. With audio `0x60` waits for the end of the report bark (event `0x3b`,
//! [`Ai::radio_bark_ended`]), a tick fixed when the bark starts, else for [`REPORT_TICKS`]. A group that never
//! gathers is released after [`GATHER_MAX_TICKS`]. After a search for a missing comrade Game.exe's officer also
//! waits while that man walks back (`0x85` / `0x86`, `0x428fcc`).

use super::*;
use anyhow::Result;

pub const GROUP_CALLED_BY_OFFICER: u8 = 0x6a;
pub const GROUP_GO_TO_OFFICER: u8 = 0x6b;
pub const GROUP_GET_INSTRUCTED: u8 = 0x6c;
pub const OFFICER_GET_ALERTING_REPORT: u8 = 0x5a;
pub const GIVE_ALERTING_REPORT_START: u8 = 0x60;
pub const GIVE_ALERTING_REPORT_POINT: u8 = 0x61;
pub const GIVE_ALERTING_REPORT_END: u8 = 0x62;
pub const OFFICER_CALL_GROUP: u8 = 0x63;
pub const OFFICER_WAIT_FOR_GROUP: u8 = 0x64;
pub const OFFICER_WAIT_INSIDE: u8 = 0x65;
pub const OFFICER_LEAVING_HOUSE: u8 = 0x66;
pub const OFFICER_INSTRUCT_GROUP: u8 = 0x67;
pub const OFFICER_INSTRUCT_GROUP_POINTING: u8 = 0x68;
pub const OFFICER_WAIT_FOR_INSTRUCTED_GROUP: u8 = 0x69;
pub const RUNNING_TO_OFFICER: u8 = 0x79;
pub const RUNNING_TO_OFFICER_SEEN: u8 = 0x7a;
pub const OFFICER_WAIT_FOR_ALERTING_SOLDIER: u8 = 0x7b;
pub const SEND_CHARLY: u8 = 0x83;
pub const LOOKING_AT_CHARLY: u8 = 0x84;
pub const CHARLY_SENT: u8 = 0x85;
pub const CHARLY_RETURNING: u8 = 0x86;
pub const CHARLY_SEEN: u8 = 0x87;
pub const CHARLY_LISTENING: u8 = 0x88;
pub const OFFICER_WAIT_CHARLY: u8 = 0x89;
pub const OFFICER_LECTURE: u8 = 0x8a;
pub const OFFICER_LECTURE_POINT: u8 = 0x8b;
pub const CHARLY_ANSWER: u8 = 0xf5;

/// Report kinds (`+0x27c`): missing comrade (`0x43cec0`), body (`0x43ccc0`), look there (`0x43a080`) [bin].
pub const REPORT_MISSING: u8 = 3;
pub const REPORT_BODY: u8 = 4;
pub const REPORT_ENEMY: u8 = 5;

/// Global NPC remark ids (`FUN_00418c40` callers `0x4295fb..0x42961d`, `0x42977f`, `0x43bf61`, `0x428bd2`) [bin].
pub const BARK_REPORT_BODY: u8 = 0x0d;
pub const BARK_REPORT_ENEMY: u8 = 0x0e;
pub const BARK_REPORT_PROBLEM: u8 = 0x0f;
pub const BARK_REPORT_MISSING: u8 = 0x10;
pub const BARK_REPORT_THERE: u8 = 0x11;
pub const BARK_OFFICER_CALL: u8 = 0x43;
pub const BARK_OFFICER_SEARCH: u8 = 0x44;
pub const BARK_OFFICER_FIND_MISSING: u8 = 0x45;
/// Flags of the report bark: `0x02` interrupt, `0x100` post event `0x3b` at its end [bin].
pub const BARK_FLAGS_REPORT: u16 = 0x102;
pub const BARK_FLAGS_PLAIN: u16 = 0;

/// Bark of a report (jump table `0x42c64c`) [bin].
pub fn report_start_bark(kind: u8) -> Option<u8> {
    match kind {
        0 | 1 => Some(BARK_REPORT_PROBLEM),
        2 | REPORT_BODY => Some(BARK_REPORT_BODY),
        REPORT_MISSING => Some(BARK_REPORT_MISSING),
        REPORT_ENEMY => Some(BARK_REPORT_ENEMY),
        _ => None,
    }
}

/// Bark of an instructing officer (`0x428bcd`) [bin].
pub fn officer_instruct_bark(kind: u8) -> u8 {
    if kind == REPORT_MISSING { BARK_OFFICER_FIND_MISSING } else { BARK_OFFICER_SEARCH }
}

/// A bark for `audio::triggers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadioBark {
    /// The speaker.
    pub sprite: usize,
    /// Global NPC remark id.
    pub bark: u8,
    /// `FUN_00418c40` flags.
    pub flags: u16,
}
/// Farthest officer a soldier runs to (`0x578`, distance + 100 per layer) [bin].
pub const OFFICER_REACH: f32 = 1400.0;
/// Report distance (`4900.0` = 70²) [bin].
pub const REPORT_DIST: f32 = 70.0;
/// Re-path period of the runner [bin].
pub const RUN_REPATH_TICKS: u64 = 50;
/// Radius and size of an officer's group (`FUN_0043b1b0`) [bin].
pub const GROUP_RADIUS: f32 = 500.0;
pub const GROUP_MAX: usize = 20;
/// The officer listens (`FUN_004436e0`), the group steps [bin].
pub const OFFICER_REPORT_TICKS: u64 = 30;
pub const GROUP_WAIT_TICKS: u64 = 20;
/// Length of a report without bark [eng], and at most with one (`0x429625`) [bin].
pub const REPORT_TICKS: u64 = 30;
pub const REPORT_BARK_TIMEOUT: u64 = 150;
/// [`Npc::next_act`] of a man whose bark the talk waits for.
pub(super) const TALKING: u64 = 1;
/// Pointing anim (element `0x77`, `FUN_0048d1b0`) [bin], and the time without it [eng].
pub const POINT_ANIM: u16 = 206;
pub const POINT_TICKS: u64 = 40;
pub const GATHER_MAX_TICKS: u64 = 400;
/// The group search; flag `0x40` for a missing comrade; a look at the point if the officer stands farther than
/// [`GROUP_LOOK_DIST`] (`0x428d3d..0x428d6b`) [bin].
pub const GROUP_SEARCH_RADIUS: f32 = 300.0;
pub const GROUP_SEARCH_FLAGS: u16 = 0x10;
pub const GROUP_MISSING_FLAG: u16 = 0x40;
pub const GROUP_LOOK_DIST: f32 = 100.0;

/// One link of the report chain (AI `+0x90`, `+0xd0`, `+0x27c`, `+0x12c`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Radio {
    /// NPC index: the officer (for a runner or a group member) or the runner (for an officer).
    pub link: Option<usize>,
    /// Reported point (`+0xd0`).
    pub pos: Vec2,
    pub kind: u8,
    /// RAIL path of the missing comrade (`+0x2a4` → `+0x4cc`, `0x428d3f..0x428d63`) [bin].
    pub route: Option<usize>,
    /// Missing soldier (+0x2a4), even when he has no patrol route.
    pub missing: Option<usize>,
    /// Outside rendezvous during a house call, then the officer's position at dispatch (+0x174).
    pub meeting: Option<Vec2>,
    /// Facing at the exterior position for an indoor group call (+0x14c).
    pub facing: Option<u8>,
    /// An officer's group (NPC indices).
    pub group: Vec<usize>,
    /// Tick the officer started gathering.
    pub since: u64,
}

/// Search points of `count` members along the missing comrade's route: `(k · step) % n`, `step` =
/// `(n − 1) / (count − 1)` (`0x428d41..0x428e0c`) [bin].
pub(super) fn spread_route_targets(pts: &[RailPoint], count: usize) -> Vec<Vec2> {
    let step = if count > 1 { (pts.len() - 1) / (count - 1) } else { 0 };
    (0..count).map(|k| pts[k * step % pts.len()].pos).collect()
}

/// Does the reporter point at the place (`0x429647`, table `0x42c664`)? `officer` = the kind the officer already
/// deals with [bin].
pub fn points_for(kind: u8, officer: u8) -> bool {
    match kind {
        1 | REPORT_MISSING => officer == 0,
        2 | REPORT_BODY => officer <= 1,
        REPORT_ENEMY => officer <= 4,
        _ => false,
    }
}

/// Substates of a group member the officer waits for in `0x69` (table `0x42c610`) [bin].
fn group_member_busy(s: u8) -> bool {
    matches!(s, 0x49..=0x51 | 0x5e | 0x5f | 0x6d..=0x6f | 0x71 | 0x72 | 0x79 | 0x7a | 0x82)
}

fn radio_sub(s: u8) -> bool {
    matches!(
        s,
        OFFICER_GET_ALERTING_REPORT
            | GIVE_ALERTING_REPORT_START..=GROUP_GET_INSTRUCTED
            | SEND_CHARLY..=OFFICER_LECTURE_POINT | CHARLY_ANSWER
            | RUNNING_TO_OFFICER..=OFFICER_WAIT_FOR_ALERTING_SOLDIER
    )
}

impl Ai {
    pub(super) fn able(&self, scene: &Scene, j: usize) -> bool {
        let o = &self.npcs[j];
        o.role == Role::Guard && !o.napping() && !o.locked && !scene.npc_disabled(o.sprite) && !scene.sprites[o.sprite].hidden
    }

    /// [`Ai::able`], also while inside a house, where he is not drawn: a man searching a house is still at work.
    pub(super) fn able_indoors(&self, scene: &Scene, j: usize) -> bool {
        let si = self.npcs[j].sprite;
        let indoors = scene.sprites[si].motion.as_deref().is_some_and(|m| m.climb.inside)
            && !scene.script_absent.contains(&si)
            && !self.has_left_map(si);
        let o = &self.npcs[j];
        o.role == Role::Guard && !o.napping() && !o.locked && !scene.npc_disabled(si) && (!scene.sprites[si].hidden || indoors)
    }

    pub(super) fn rank(&self, scene: &Scene, j: usize) -> u32 {
        scene.soldier_ai_role(self.npcs[j].sprite)
    }

    pub(super) fn layer(&self, scene: &Scene, j: usize) -> u16 {
        layer_of(&scene.sprites[self.npcs[j].sprite]).unwrap_or(0)
    }

    pub(super) fn emit_radio_bark(&mut self, sprite: usize, bark: u8, flags: u16) {
        self.radio_barks.push(RadioBark { sprite, bark, flags });
    }

    /// Event 0x3b (the end of his bark) advances a talk: a report (`0x42963e`, `0x428a6a`, `0x4285d8`), the call to
    /// a missing comrade and the officer's words with him (`0x429ce5`, `0x429f11`, `0x42a005`), an officer who calls
    /// for help after an arrow (`0x427280`) [bin].
    pub fn radio_bark_ended(&mut self, sprite: usize, tick: u64) {
        let Some(i) = self.npc_of(sprite).filter(|&i| self.npcs[i].main == SEEKING) else { return };
        let waits = match self.npcs[i].sub {
            GIVE_ALERTING_REPORT_START | SEND_CHARLY | OFFICER_LECTURE | dispatch::GET_REPORT => Some(i),
            dispatch::GIVE_REPORT | sub::ARROW_JUST_WATCHING if self.npcs[i].next_act == TALKING => Some(i),
            // The officer waits for the man's answer.
            CHARLY_ANSWER => self.radio.get(&i).and_then(|r| r.link)
                .filter(|&o| self.npcs.get(o).is_some_and(|n| n.main == SEEKING && n.sub == OFFICER_LECTURE)),
            _ => None,
        };
        if let Some(j) = waits {
            self.npcs[j].until = self.npcs[j].until.min(tick);
        }
    }

    /// How long a bark holds up the talk: to its end with audio ([`Self::radio_bark_ended`]), else `fixed`.
    pub(super) fn speech(&self, fixed: u64) -> u64 {
        if self.bark_end_feedback { REPORT_BARK_TIMEOUT } else { fixed }
    }

    /// Saves before v45 carry the missing man's route alone. Keep it across a
    /// change of officer and when the officer passes the report to his group.
    fn report_route(&self, i: usize, kind: u8, missing: Option<usize>) -> Option<usize> {
        if kind != REPORT_MISSING {
            return None;
        }
        match missing {
            Some(j) => self.npcs.get(j)?.path,
            None => self.radio.get(&i).filter(|r| r.kind == REPORT_MISSING)?.route,
        }
    }

    /// `FUN_0043c960`: a rank-0 soldier runs to the nearest free officer to report `at`.
    /// False when no officer is in reach or he sees another soldier who is already reporting.
    pub(super) fn report_to_officer(
        &mut self,
        scene: &mut Scene,
        i: usize,
        at: Vec2,
        kind: u8,
        missing: Option<usize>,
        tick: u64,
    ) -> bool {
        if self.npcs[i].role != Role::Guard || self.rank(scene, i) != 0 {
            return false;
        }
        // `0x43c995`: a man sent out reports to the officer who waits for him.
        let sender = self.officer_waiting_for(i);
        if let Some(o) = sender.filter(|&o| self.npcs[o].sub == OFFICER_WAIT_FOR_INSTRUCTED_GROUP) {
            self.run_back(scene, i, o, at, kind, tick);
            return true;
        }
        let me = self.pos(scene, i);
        let mut best: Option<(f32, usize)> = None;
        for j in (0..self.npcs.len()).filter(|&j| sender.is_none() && j != i && self.able(scene, j)) {
            let o = &self.npcs[j];
            match (self.rank(scene, j), o.sub) {
                (
                    0,
                    GIVE_ALERTING_REPORT_START..=GIVE_ALERTING_REPORT_END
                    | GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED
                    | RUNNING_TO_OFFICER
                    | RUNNING_TO_OFFICER_SEEN,
                ) if self.patrol_sees(scene, i, j) => return false, // `0x43cb8a..0x43cb9b` [bin]
                (1, _) if o.main == DEFAULT => {
                    let d = dist(me, self.pos(scene, j)) + 100.0 * self.layer(scene, j).abs_diff(self.layer(scene, i)) as f32;
                    if d < OFFICER_REACH && best.is_none_or(|b| d < b.0) {
                        best = Some((d, j));
                    }
                }
                _ => {}
            }
        }
        let Some(o) = sender.or(best.map(|b| b.1)) else { return false };
        let si = self.npcs[i].sprite;
        scene.npc_cancel_glance(si);
        self.release_seek_sprite(si);
        let route = self.report_route(i, kind, missing);
        self.radio.insert(i, Radio { link: Some(o), pos: at, kind, missing, route, since: tick, ..Default::default() });
        self.npcs[i].attend(at);
        self.attention.insert(i, attention::ORDERS);
        self.set(i, SEEKING, RUNNING_TO_OFFICER, tick + RUN_REPATH_TICKS);
        self.go(scene, i, self.pos(scene, o), true);
        true
    }

    /// `FUN_004436e0`: officer `o` takes report `r` if it weighs more than what he deals with.
    pub(super) fn take_report(&mut self, o: usize, r: &Radio, tick: u64) -> bool {
        let ro = self.radio.entry(o).or_default();
        if r.kind < REPORT_MISSING || r.kind <= ro.kind {
            return false;
        }
        (ro.pos, ro.kind, ro.route, ro.missing) = (r.pos, r.kind, r.route, r.missing);
        self.npcs[o].last_seen = r.pos;
        self.set(o, SEEKING, OFFICER_GET_ALERTING_REPORT, tick + OFFICER_REPORT_TICKS);
        true
    }

    /// `FUN_0043b1b0(at, 0)`: officer `o` gathers the rank-0 soldiers within [`GROUP_RADIUS`]. False when nobody
    /// comes.
    pub(super) fn officer_call_group(
        &mut self,
        scene: &mut Scene,
        o: usize,
        at: Vec2,
        kind: u8,
        missing: Option<usize>,
        tick: u64,
    ) -> bool {
        let op = self.pos(scene, o);
        let free = |n: &Npc| {
            matches!(n.main, DEFAULT | WONDERING)
                || n.main == SEEKING && (dispatch::GIVE_REPORT..=GIVE_ALERTING_REPORT_END).contains(&n.sub)
        };
        let mut cands: Vec<(f32, usize)> = (0..self.npcs.len())
            .filter(|&j| j != o && Some(j) != missing && self.able_indoors(scene, j) && self.same_side(scene, o, j)
                && self.rank(scene, j) == 0 && free(&self.npcs[j]))
            .map(|j| (dist(self.pos(scene, j), op), j))
            .filter(|&(d, _)| d < GROUP_RADIUS)
            .collect();
        if cands.is_empty() {
            return false;
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        cands.truncate(GROUP_MAX);
        let group: Vec<usize> = cands.iter().map(|c| c.1).collect();
        let route = self.report_route(o, kind, missing);
        let formation = if inside(&scene.sprites[self.npcs[o].sprite]) {
            let Some(f) = self.house_formation(scene, o, group.len()) else { return false };
            Some(f)
        } else {
            None
        };
        let facing = formation.as_ref().map(|f| f.dir);
        let meeting = formation.as_ref().map(|f| f.officer);
        for (k, &j) in group.iter().enumerate() {
            self.drop_task(scene, j, op);
            self.radio.insert(j, Radio {
                link: Some(o), pos: at, kind, route, missing, since: tick,
                meeting: formation.as_ref().map(|f| f.places[k]), facing: facing.map(|d| d ^ 8),
                ..Default::default()
            });
            let n = &mut self.npcs[j];
            (n.body, n.body_meter, n.head) = (None, 0.0, 0.0);
            self.attention.insert(j, attention::ORDERS);
            self.set(j, SEEKING, GROUP_CALLED_BY_OFFICER, tick + GROUP_WAIT_TICKS);
        }
        self.drop_task(scene, o, op);
        self.radio.insert(o, Radio { link: None, pos: at, kind, route, group, missing, meeting, facing, since: tick });
        self.attention.insert(o, attention::ORDERS);
        if meeting.is_some() {
            self.set(o, SEEKING, OFFICER_WAIT_INSIDE, tick + 50); // 0x43c06f..0x43c0b6
        } else {
            self.emit_radio_bark(self.npcs[o].sprite, BARK_OFFICER_CALL, BARK_FLAGS_PLAIN);
            self.set(o, SEEKING, OFFICER_WAIT_FOR_GROUP, tick + GROUP_WAIT_TICKS);
        }
        true
    }

    pub(super) fn drop_radio(&mut self, scene: &mut Scene, i: usize) {
        self.radio.remove(&i);
        self.resume(scene, i);
    }

    /// `FUN_004130b0`: `i` points at `at`, then goes on to substate `s`.
    pub(super) fn point_at(&mut self, scene: &mut Scene, i: usize, at: Vec2, s: u8, tick: u64) {
        self.face_point(scene, i, at);
        let started = scene.npc_point(self.npcs[i].sprite);
        self.set(i, SEEKING, s, if started { 0 } else { tick + POINT_TICKS });
    }

    /// The men of officer `i`'s group still with him.
    fn group_left(&self, scene: &Scene, i: usize, group: &[usize]) -> Vec<usize> {
        let mut group = group.to_vec();
        group.retain(|&j| {
            self.able_indoors(scene, j)
                && self.npcs[j].main == SEEKING
                && (GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED).contains(&self.npcs[j].sub)
                && self.radio.get(&j).and_then(|x| x.link) == Some(i)
        });
        group
    }

    /// The report-chain substates; true when `i` is in one of them.
    pub(super) fn behave_radio(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { sub: cur, until, sprite: si, .. } = self.npcs[i];
        if !radio_sub(cur) {
            if self.seek_flags.get(&si).is_some_and(|f| f & SEEK_FLAG_QUIET != 0) {
                return self.found_missing_man(scene, i, tick);
            }
            if self.radio.remove(&i).is_some_and(|r| r.kind > 1) {
                self.keep_report(i);
            }
            return false;
        }
        let Some(r) = self.radio.get(&i).cloned() else {
            self.resume(scene, i);
            return true;
        };
        let timed_out = tick >= until;
        let me = self.pos(scene, i);
        let partner = r.link.filter(|&o| o != i && self.able_indoors(scene, o));
        let listens = partner.filter(|&o| self.npcs[o].sub == OFFICER_WAIT_FOR_ALERTING_SOLDIER);
        match cur {
            RUNNING_TO_OFFICER => {
                let takes_reports = |&o: &usize| {
                    let n = &self.npcs[o];
                    n.main == DEFAULT
                        || matches!(
                            n.sub,
                            dispatch::WAIT_FOR_INSTRUCTED_SOLDIER
                                | OFFICER_WAIT_FOR_GROUP
                                | 0x82
                                | OFFICER_WAIT_FOR_INSTRUCTED_GROUP
                        )
                };
                let Some(o) = partner.filter(takes_reports) else {
                    // `0x426a1d`: another officer, else back to duty.
                    if !self.report_to_officer(scene, i, r.pos, r.kind, r.missing, tick) {
                        self.drop_radio(scene, i);
                    }
                    return true;
                };
                let op = self.pos(scene, o);
                if dist(me, op) <= REPORT_DIST {
                    self.turn_to(scene, i, op);
                    let Npc { main, sub: busy, .. } = self.npcs[o];
                    let duty = main == DEFAULT;
                    if duty
                        || matches!(busy, dispatch::WAIT_FOR_INSTRUCTED_SOLDIER | OFFICER_WAIT_FOR_INSTRUCTED_GROUP)
                    {
                        // What he already deals with weighs against the report.
                        let kind = if duty { 0 } else { self.radio.get(&o).map_or(0, |x| x.kind) };
                        self.drop_task(scene, o, me);
                        self.radio.insert(o, Radio { link: Some(i), kind, group: Vec::new(), since: tick, ..r });
                        self.attention.insert(o, attention::ORDERS);
                        self.set(o, SEEKING, OFFICER_WAIT_FOR_ALERTING_SOLDIER, tick + GROUP_WAIT_TICKS);
                    }
                    self.set(i, SEEKING, RUNNING_TO_OFFICER_SEEN, tick + 1);
                } else if timed_out || !self.moving(scene, i) {
                    self.go(scene, i, op, true);
                    self.npcs[i].until = tick + RUN_REPATH_TICKS;
                }
            }
            RUNNING_TO_OFFICER_SEEN if listens.is_some() => {
                let bark = report_start_bark(r.kind);
                if let Some(b) = bark {
                    self.emit_radio_bark(si, b, BARK_FLAGS_REPORT);
                }
                let wait = if bark.is_some() { self.speech(REPORT_TICKS) } else { REPORT_TICKS };
                self.set(i, SEEKING, GIVE_ALERTING_REPORT_START, tick + wait);
            }
            GIVE_ALERTING_REPORT_START if timed_out => {
                let mut points = true;
                if let Some(o) = listens {
                    points = points_for(r.kind, self.radio.get(&o).map_or(0, |x| x.kind));
                    if !self.take_report(o, &r, tick) {
                        // `0x429854`: he has heard him and goes back to duty.
                        self.set(o, SEEKING, dispatch::GET_REPORT, tick + dispatch::REPORT_TICKS);
                    }
                }
                if points {
                    self.emit_radio_bark(si, BARK_REPORT_THERE, BARK_FLAGS_PLAIN);
                    self.point_at(scene, i, r.pos, GIVE_ALERTING_REPORT_POINT, tick);
                } else {
                    self.set(i, SEEKING, GIVE_ALERTING_REPORT_END, tick + 30);
                }
            }
            GIVE_ALERTING_REPORT_POINT if timed_out => self.set(i, SEEKING, GIVE_ALERTING_REPORT_END, tick + 30),
            RUNNING_TO_OFFICER_SEEN | GIVE_ALERTING_REPORT_END if timed_out => self.drop_radio(scene, i),
            OFFICER_WAIT_FOR_ALERTING_SOLDIER if timed_out => {
                let reports = |&s: &usize| {
                    matches!(
                        self.npcs[s].sub,
                        RUNNING_TO_OFFICER_SEEN | GIVE_ALERTING_REPORT_START..=GIVE_ALERTING_REPORT_END
                    )
                };
                if partner.is_some_and(|s| reports(&s)) {
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            OFFICER_GET_ALERTING_REPORT | OFFICER_CALL_GROUP if timed_out => {
                if !self.officer_call_group(scene, i, r.pos, r.kind, r.missing, tick) {
                    self.drop_radio(scene, i);
                }
            }
            OFFICER_WAIT_INSIDE if timed_out => {
                let Some(p) = r.meeting else { self.drop_radio(scene, i); return true };
                self.set(i, SEEKING, OFFICER_LEAVING_HOUSE, tick);
                self.go(scene, i, p, false);
            }
            OFFICER_LEAVING_HOUSE if !self.moving(scene, i) => {
                if inside(&scene.sprites[si]) {
                    self.drop_radio(scene, i);
                } else {
                    if let Some(dir) = r.facing {
                        self.face(scene, i, dir);
                    }
                    self.set(i, SEEKING, OFFICER_WAIT_FOR_GROUP, tick + 1); // 0x42904f, 0x429032
                }
            }
            // No time limit in the game: checked on the timer and on each arrival (`0x28`).
            OFFICER_WAIT_FOR_GROUP if timed_out => {
                let group = self.group_left(scene, i, &r.group);
                if group.is_empty() {
                    self.drop_radio(scene, i);
                    return true;
                }
                let coming = group.iter().any(|&j| self.npcs[j].sub != GROUP_GET_INSTRUCTED);
                self.radio.insert(i, Radio { group, ..r });
                if coming && tick.saturating_sub(r.since) < GATHER_MAX_TICKS {
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.set(i, SEEKING, OFFICER_INSTRUCT_GROUP, tick + 10);
                }
            }
            OFFICER_INSTRUCT_GROUP if timed_out => {
                self.emit_radio_bark(si, officer_instruct_bark(r.kind), BARK_FLAGS_PLAIN);
                self.point_at(scene, i, r.pos, OFFICER_INSTRUCT_GROUP_POINTING, tick);
            }
            // `0x428caa..0x428e13` [bin]: the points of the missing man's route, else one place, where only the
            // first man looks at the point itself.
            OFFICER_INSTRUCT_GROUP_POINTING if timed_out => {
                let members = self.group_left(scene, i, &r.group);
                let missing = r.kind == REPORT_MISSING;
                let path = r.route.filter(|_| missing).and_then(|p| self.rails.get(p)).filter(|p| !p.is_empty());
                let spread = path.map(|pts| spread_route_targets(pts, members.len()));
                self.radio.insert(i, Radio { group: members.clone(), ..r });
                for (k, j) in members.into_iter().enumerate() {
                    let mut flags = GROUP_SEARCH_FLAGS | if missing { GROUP_MISSING_FLAG } else { 0 };
                    if spread.is_some() || k == 0 && dist(me, r.pos) > GROUP_LOOK_DIST {
                        flags |= SEEK_FLAG_LOOK_DIRECTED;
                    }
                    let at = spread.as_ref().map_or(r.pos, |v| v[k]);
                    self.radio.entry(j).or_default().meeting = Some(me);
                    self.npcs[j].last_seen = at;
                    self.start_seek_search_with_flags(scene, j, at, GROUP_SEARCH_RADIUS, flags, tick);
                }
                self.set(i, SEEKING, OFFICER_WAIT_FOR_INSTRUCTED_GROUP, tick + 30);
            }
            OFFICER_WAIT_FOR_INSTRUCTED_GROUP if timed_out => {
                let mut group = r.group;
                group.retain(|&j| {
                    self.able_indoors(scene, j) && self.npcs[j].main == SEEKING && group_member_busy(self.npcs[j].sub)
                });
                // 0x428f95..0x428fe4 tests this man separately from the search party.
                let returning = r.kind == REPORT_MISSING && r.missing.and_then(|j| self.npcs.get(j))
                    .is_some_and(|n| matches!(n.sub, CHARLY_SENT | CHARLY_RETURNING));
                if group.is_empty() && !returning {
                    self.drop_radio(scene, i);
                } else {
                    self.radio.entry(i).or_default().group = group;
                    self.npcs[i].until = tick + OFFICER_REPORT_TICKS;
                }
            }
            GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED => {
                let gathers = |&o: &usize| {
                    let n = &self.npcs[o];
                    n.main == SEEKING
                        && (OFFICER_WAIT_FOR_GROUP..=OFFICER_INSTRUCT_GROUP_POINTING).contains(&n.sub)
                };
                let Some(o) = r.link.filter(|&o| self.able_indoors(scene, o)).filter(gathers) else {
                    self.drop_radio(scene, i);
                    return true;
                };
                let op = r.meeting.unwrap_or_else(|| self.pos(scene, o));
                let near = dist(me, op) <= if r.meeting.is_some() { 3.0 } else { REPORT_DIST };
                let called = cur == GROUP_CALLED_BY_OFFICER && timed_out;
                if called && (near || !self.go(scene, i, op, true))
                    || cur == GROUP_GO_TO_OFFICER && (near || !self.moving(scene, i))
                {
                    self.turn_to(scene, i, op);
                    if let Some(dir) = r.facing {
                        self.face(scene, i, dir);
                    }
                    self.set(i, SEEKING, GROUP_GET_INSTRUCTED, u64::MAX);
                } else if called {
                    self.set(i, SEEKING, GROUP_GO_TO_OFFICER, u64::MAX);
                }
            }
            SEND_CHARLY..=OFFICER_LECTURE_POINT | CHARLY_ANSWER => {
                self.behave_charly(scene, i, &r, tick);
            }
            _ => {}
        }
        true
    }

    /// A member who finds the missing soldier stops his search, calls and points him
    /// back to the officer (0x444ceb..0x444da9, 0x429ce5) [bin].
    fn found_missing_man(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Some(r) = self.radio.get(&i) else { return false };
        let Some(j) = r.missing.filter(|&j| j < self.npcs.len()) else { return false };
        if !self.perception || self.rank(scene, j) != 0 || !self.able_indoors(scene, j)
            || self.visibility(scene, i, self.npcs[j].sprite) <= 0.0
        {
            return false;
        }
        if matches!(self.npcs[j].sub, CHARLY_SENT..=CHARLY_LISTENING | CHARLY_ANSWER) {
            self.drop_radio(scene, i);
        } else if self.npcs[j].main == DEFAULT {
            self.drop_task(scene, i, self.pos(scene, j));
            self.emit_radio_bark(self.npcs[i].sprite, 0x17, 0x100);
            self.set(i, SEEKING, SEND_CHARLY, tick + self.speech(GROUP_WAIT_TICKS));
        } else {
            return false;
        }
        true
    }

    /// The missing man's return and the officer's lecture. Speech lengths:
    /// [`Self::speech`]; calls and timers at 0x42d66f, 0x429d60..0x42a278 [bin].
    fn behave_charly(&mut self, scene: &mut Scene, i: usize, r: &Radio, tick: u64) {
        let Npc { sub, sprite: si, until, .. } = self.npcs[i];
        let Some(j) = r.link.filter(|&j| j < self.npcs.len() && self.able_indoors(scene, j)) else {
            self.drop_radio(scene, i);
            return;
        };
        let other = self.npcs[j].sub;
        let at = self.pos(scene, j);
        let due = tick >= until;
        match sub {
            SEND_CHARLY if due => {
                if let Some(m) = r.missing.filter(|&m| self.able_indoors(scene, m) && self.npcs[m].main == DEFAULT)
                    && self.allow(m, Some(self.npcs[j].sprite), 0x2a)
                {
                    self.drop_task(scene, m, self.pos(scene, i));
                    self.radio.insert(m, Radio { link: Some(j), ..Default::default() });
                    self.set(m, SEEKING, CHARLY_SENT, tick + 30);
                    self.emit_radio_bark(si, 0x18, 0x200);
                    self.point_at(scene, i, r.meeting.unwrap_or(at), LOOKING_AT_CHARLY, tick);
                } else {
                    self.drop_radio(scene, i);
                }
            }
            LOOKING_AT_CHARLY if due => self.drop_radio(scene, i),
            CHARLY_SENT if due => {
                self.set(i, SEEKING, CHARLY_RETURNING, tick + 10);
                self.go(scene, i, at, false);
            }
            CHARLY_RETURNING if due => {
                if self.visibility(scene, i, self.npcs[j].sprite) <= 0.0 {
                    if self.moving(scene, i) {
                        self.npcs[i].until = tick + 10;
                    } else {
                        self.drop_radio(scene, i);
                    }
                } else if (self.npcs[j].main == DEFAULT
                    || matches!(other, dispatch::WAIT_FOR_INSTRUCTED_SOLDIER | OFFICER_WAIT_FOR_INSTRUCTED_GROUP))
                    && self.allow(j, Some(si), 0x2b)
                {
                    self.drop_task(scene, j, self.pos(scene, i));
                    self.emit_radio_bark(self.npcs[j].sprite, 0x17, 0);
                    self.radio.insert(j, Radio { link: Some(i), ..Default::default() });
                    self.set(j, SEEKING, OFFICER_WAIT_CHARLY, tick + 20);
                    self.set(i, SEEKING, CHARLY_SEEN, tick + 10);
                } else {
                    self.drop_radio(scene, i);
                }
            }
            CHARLY_SEEN if other != OFFICER_WAIT_CHARLY => self.drop_radio(scene, i),
            CHARLY_SEEN if !self.moving(scene, i) || dist(self.pos(scene, i), at) <= 40.0 => {
                self.turn_to(scene, i, at);
                self.face_point(scene, j, self.pos(scene, i));
                self.emit_radio_bark(self.npcs[j].sprite, 0x46, 0x100);
                self.set(j, SEEKING, OFFICER_LECTURE, tick + self.speech(REPORT_TICKS));
                self.set(i, SEEKING, CHARLY_LISTENING, u64::MAX);
            }
            OFFICER_WAIT_CHARLY if due => {
                if matches!(other, CHARLY_SENT..=CHARLY_SEEN) {
                    self.face_point(scene, i, at);
                    self.npcs[i].until = tick + 20;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            OFFICER_LECTURE if due && other == CHARLY_LISTENING => {
                self.emit_radio_bark(self.npcs[j].sprite, 0x14, 0x100);
                self.set(j, SEEKING, CHARLY_ANSWER, u64::MAX);
                self.npcs[i].until = tick + self.speech(REPORT_TICKS);
            }
            OFFICER_LECTURE if due && other == CHARLY_ANSWER => {
                let me = self.pos(scene, i);
                let man = &self.npcs[j];
                let post = man.path.and_then(|p| self.rails.get(p))
                    .and_then(|path| path.iter().min_by_key(|p| dist(me, p.pos) as u32))
                    .map_or(man.home.0, |p| p.pos);
                self.emit_radio_bark(si, 0x47, 0x200);
                self.point_at(scene, i, post, OFFICER_LECTURE_POINT, tick);
                self.emit_radio_bark(si, 0x40, 0x400);
            }
            OFFICER_LECTURE if due => self.drop_radio(scene, i),
            OFFICER_LECTURE_POINT if due => {
                if other == CHARLY_ANSWER {
                    self.drop_radio(scene, j);
                }
                self.drop_radio(scene, i);
            }
            CHARLY_LISTENING | CHARLY_ANSWER if !matches!(other, OFFICER_LECTURE | OFFICER_LECTURE_POINT) => {
                self.drop_radio(scene, i);
            }
            _ => {}
        }
    }

    /// The report chain and the bush memory ([`ambush`]) for the save file.
    pub fn serialize_radio(&self, w: &mut BinWriter) {
        w.put(&self.radio);
        w.put(&self.ambush);
    }

    pub fn deserialize_radio(&mut self, r: &mut BinReader<'_>) -> Result<()> {
        self.radio = r.get()?;
        self.ambush = r.get()?;
        Ok(())
    }
}
