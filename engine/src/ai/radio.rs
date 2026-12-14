//! Reports to officers: how an alarm spreads beyond the squad (`notes/ai.md` "Round 26: officer
//! reports"). The game has no horn or bell for guards: a soldier runs to the nearest free officer
//! and reports, and the officer gathers the soldiers around him and sends them to search.
//!
//! Decoded from Game.exe **[C]** unless tagged:
//! * Profile section 4 `+0x58` is the rank: 0 soldier, 1 officer, 2 lone (knight).
//! * `FUN_0043c960(pos, …)` — a soldier decides to report: it looks through its side's soldier
//!   list (`DAT_006c0a88 + 0x4d0c + side·0x20`). If another rank-0 soldier is already in a report
//!   substate (`0x5b..0x62`, `0x6a..0x6c`, `0x79`, `0x7a`) and `FUN_0048a130` holds for it, it does
//!   not report. Otherwise it picks the nearest officer that is alive (vfunc `+0x11c`), in main
//!   state DEFAULT and not busy (`+0x660 == 0`), by `FUN_0041a0b0` distance plus 100 per layer of
//!   difference, below 1400 (`0x578`). It then enters `(3, 0x79 RUNNING-TO-OFFICER)`, notes the
//!   officer (`+0x90`, seen list 3) and runs to within 70 px of him (`FUN_00412cf0(…, 0x46, 1)`),
//!   re-pathing every 50 ticks.
//! * Callers: the body search `0x43ccc0` (report kind 4, unless the quick search applies),
//!   `0x43cec0` after a missing comrade (kind 3, from the guard's own spot), `0x43a080` (kind 5), and
//!   the combat tactic 0xc of `FUN_004303e0` (a soldier that runs for help instead of fighting).
//!   Officers call `FUN_0043b1b0` instead.
//! * Round 29 [bin]: the report start `0x60` (case `0x5c`) ends on event `0x3b` — the end of the
//!   report bark, posted with flags `0x102` on entering `0x60` — or its 150-tick timer. It sends
//!   the report (`0x29`) to the officer and, unless the officer already deals with something as
//!   important ([`points_for`]), enters `0x61` and posts event `0x3e` to itself; `0x61` (case `0x5d`) then
//!   barks `0x11` and runs `FUN_004130b0(point)`: a turn (element `0x1a`) and element `0x77`, which
//!   every soldier turns into order / anim **206** (`FUN_0048d1b0`: `0xce`), the pointing anim.
//!   The anim's DONE (event 5) goes to `0x62` (30 ticks). The officer's `0x67` → `0x68` (case
//!   `99`) runs the same `FUN_004130b0` and `0x68` (case `100`) acts on that DONE. `0x64` (case
//!   `0x60`) has no time limit: it re-checks on the timer and on each member's arrival (`0x28`).
//! * `FUN_00424d50` (case labels = substate − 4):
//!   - `0x79` on reaching the point: if the officer is in DEFAULT (or `0x58`, `0x69`, `0x82`) and
//!     within 70 px (`4900.0` squared), the soldier sends CALL-ALERT `0x22` and goes `(3, 0x7a)`.
//!   - The officer's `0x22` handler (`FUN_0042c9c0` `0x42d423`): main DEFAULT (or `0x58` / `0x69`)
//!     → halt, face the soldier, `(3, 0x7b WAIT-FOR-ALERTING-SOLDIER)`, timer 20.
//!   - `0x7a` → `(3, 0x60 GIVE-ALERTING-REPORT-START)`, a bark by report kind (`0xf` for 0/1, `0xd`
//!     for 2/4, `0x10` for 3, `0xe` for 5), timer 150 (left early on the officer's message `0x3b`).
//!   - `0x60` → `0x61 …-POINT` (anim `0x3e`, pointing) → `0x62 …-END` (30 ticks) → back to duty.
//!   - The officer takes the report with `FUN_004436e0` (event `0x29`) when its kind is ≥ 3 and
//!     above his own: `(3, 0x5a GET-ALERTING-REPORT)`, the report point in `+0xd0`, timer 30. On the
//!     timer he calls `FUN_0043b1b0(point, 0)`; if no one comes, he goes back to duty.
//! * `FUN_0043b1b0(point, flags)` — the officer gathers a group: every rank-0 soldier of his side
//!   that is alive (vfunc `+0x120`), free (`FUN_0044dc80`) and within 500 px, at most 20, gets
//!   CALL-ALERT `0x22`. A soldier accepts in DEFAULT or WONDERING, or in SEEKING `0x5f..0x62`: it
//!   faces the officer and enters `(3, 0x6a GROUP-CALLED-BY-OFFICER)`, timer 20, then walks to him
//!   (`0x6b`, within 70 px) and waits (`0x6c`). With nobody accepting, the call fails (returns 0).
//!   The officer barks `0x43` and waits `(3, 0x64)`, timer 20.
//! * `0x64` — members no longer in `0x6a..0x6c` are dropped; when none is still coming, the
//!   officer goes `(3, 0x67 INSTRUCT-GROUP)` (timer 10), then `(3, 0x68 …-POINTING)` (bark `0x44`,
//!   or `0x45` for a missing comrade) facing the point.
//! * `0x68` on its anim end: each member gets CALL `0x26` with the point and flags `0x10` (no
//!   "nothing found" bark), plus `2` (a look at the point) when the officer stands more than
//!   100 px from it, kept only by the first member (`0x428e13`). A member in `0x6c` then searches: `FUN_0043a220(point, 300, flags, 666)`.
//!   The officer waits `(3, 0x69)` 30 ticks and goes back to duty. For a missing comrade (kind 3)
//!   Round 62 [bin]: he waits on, 30 ticks at a time (`0x428f03`), while a member still searches, looks at a
//!   body or reports ([`group_member_busy`]). A member whose search is over runs back to him (`0x5e`,
//!   `ai::dispatch`); one who found a body while a missing comrade is searched for brings a new report.
//!   Another soldier's report is taken in `0x69` and `0x58` too (`0x42d423`), if it weighs more than his own.
//!   Not modelled: after a search for a missing comrade he also waits while that man walks back
//!   (`0x85` / `0x86`, `0x428fcc`). For a missing comrade (kind 3)
//!   flag `0x40` is set and, when the missing man has a route, every member gets flag 2 and point
//!   `(k * step) % n` of it, `step = (n - 1) / (count - 1)` ([`spread_route_targets`], `0x428d1b`).
//!
//! Engine choices **[inf]**: distances are straight lines (not `FUN_0041a0b0`'s path length);
//! `FUN_0048a130` is read as "the other reporter is still on his way"; radio/officer barks
//! (`0x0d..=0x11`, `0x43..=0x45`) are emitted into [`Ai::radio_barks`] for `audio::triggers`; with
//! audio attached (`Ai::bark_end_feedback`) `0x60` waits for the bark end (event `0x3b`, via
//! `Ai::radio_bark_ended`) or [`REPORT_BARK_TIMEOUT`] like `Game.exe`, while headless runs use the
//! fixed [`REPORT_TICKS`] **[eng]**. The bark end is a sim tick (start tick + WAV length / 40 ms),
//! applied to the reporter's timer the frame the bark starts, so AI timing never follows mixer
//! playback and the mission save's timer already holds it; a bark that does not start ends at
//! once **[eng]**; a sprite without anim
//! 206 points for [`POINT_TICKS`]; the missing man's route (`+0x2a4` → `+0x4cc`) is looked up as
//! his `RAIL` (`missing_comrade_route`); a group that never gathers is
//! released after [`GATHER_MAX_TICKS`] (a safety net Game.exe lacks).

use super::*;
use crate::save::codec::{BinReader, BinWriter};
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
pub const OFFICER_INSTRUCT_GROUP: u8 = 0x67;
pub const OFFICER_INSTRUCT_GROUP_POINTING: u8 = 0x68;
pub const OFFICER_WAIT_FOR_INSTRUCTED_GROUP: u8 = 0x69;
pub const RUNNING_TO_OFFICER: u8 = 0x79;
pub const RUNNING_TO_OFFICER_SEEN: u8 = 0x7a;
pub const OFFICER_WAIT_FOR_ALERTING_SOLDIER: u8 = 0x7b;

/// Report kinds (`+0x27c`): 3 missing comrade (`0x43cec0`), 4 body (`0x43ccc0`), 5 look there
/// (`0x43a080`), 6 the officer's own group call (`FUN_004439a0(…, 6)`) [C].
pub const REPORT_MISSING: u8 = 3;
pub const REPORT_BODY: u8 = 4;
pub const REPORT_ENEMY: u8 = 5;
pub const REPORT_GROUP: u8 = 6;

/// Radio / officer bark global NPC remark IDs (`FUN_00418c40` callers in `FUN_00424d50` /
/// `FUN_0043b1b0`) [bin]: `0x60` report start `0x4295fb..0x42961d` (jump table `0x42c64c`),
/// `0x61` point `0x42977f`, officer group call `0x43bf61`, officer instruction `0x428bd2`/`0x428bd6`.
pub const BARK_REPORT_BODY: u8 = 0x0d;
pub const BARK_REPORT_ENEMY: u8 = 0x0e;
pub const BARK_REPORT_PROBLEM: u8 = 0x0f;
pub const BARK_REPORT_MISSING: u8 = 0x10;
pub const BARK_REPORT_THERE: u8 = 0x11;
pub const BARK_OFFICER_CALL: u8 = 0x43;
pub const BARK_OFFICER_SEARCH: u8 = 0x44;
pub const BARK_OFFICER_FIND_MISSING: u8 = 0x45;
/// `0x60` report bark flags (`push 0x102`) [bin]: `0x02` interrupt, `0x100` = post bark-end event
/// `0x3b` to the speaker ([`Ai::radio_bark_ended`]).
pub const BARK_FLAGS_REPORT: u16 = 0x102;
/// Flags of the `0x11` / `0x43` / `0x44` / `0x45` barks (`push 0`) [bin].
pub const BARK_FLAGS_PLAIN: u16 = 0;

/// Report-start (`0x60`) bark ID for report kind (`+0x27c`) [bin]: jump table `0x42c64c` maps kinds
/// 0/1 → `0x0f`, 2/4 → `0x0d`, 3 → `0x10`, 5 → `0x0e`; kinds above 5 (6 = the officer's own call)
/// skip the bark (`ja 0x429622`).
pub fn report_start_bark(kind: u8) -> Option<u8> {
    match kind {
        0 | 1 => Some(BARK_REPORT_PROBLEM),
        2 | REPORT_BODY => Some(BARK_REPORT_BODY),
        REPORT_MISSING => Some(BARK_REPORT_MISSING),
        REPORT_ENEMY => Some(BARK_REPORT_ENEMY),
        _ => None,
    }
}

/// Officer instruction (`0x68`) bark ID (`0x45` for missing comrade, else `0x44`; `0x428bcd`) [bin].
pub fn officer_instruct_bark(kind: u8) -> u8 {
    if kind == REPORT_MISSING {
        BARK_OFFICER_FIND_MISSING
    } else {
        BARK_OFFICER_SEARCH
    }
}

/// A radio / officer voice bark emitted on a report-chain transition for `audio::triggers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadioBark {
    /// Sprite index of the speaking soldier or officer.
    pub sprite: usize,
    /// Global NPC remark ID (`0x0d..=0x11` or `0x43..=0x45`).
    pub bark: u8,
    /// `FUN_00418c40` flag bitmask.
    pub flags: u16,
}
/// Farthest officer a soldier runs to (`0x578`, distance + 100 per layer) [C].
pub const OFFICER_REACH: f32 = 1400.0;
/// Report distance (`4900.0` = 70², `FUN_00412cf0(…, 0x46, …)`) [C].
pub const REPORT_DIST: f32 = 70.0;
/// Re-path period of the runner (`FUN_00416710(0x32)`) [C].
pub const RUN_REPATH_TICKS: u64 = 50;
/// Radius and size of an officer's group (`FUN_0043b1b0`: `< 500.0`, `+300 < 0x14`) [C].
pub const GROUP_RADIUS: f32 = 500.0;
pub const GROUP_MAX: usize = 20;
/// Officer's wait for the report (`FUN_004436e0`: timer 30) and group waits (20 / 10 / 30) [C].
pub const OFFICER_REPORT_TICKS: u64 = 30;
pub const GROUP_WAIT_TICKS: u64 = 20;
/// Report start: stands for the report bark (event `0x3b`, at most 150 ticks) **[inf]**.
pub const REPORT_TICKS: u64 = 30;
/// `0x60` timer when the report bark plays (`push 0x96` at `0x429625`): the state ends on the bark
/// end (`0x3b`) or after 150 ticks [bin].
pub const REPORT_BARK_TIMEOUT: u64 = 150;
/// Pointing anim (element `0x77` → order `0xce`, `FUN_0048d1b0`) [bin].
pub const POINT_ANIM: u16 = 206;
/// Pointing time for a sprite without [`POINT_ANIM`] **[inf]** (Game.exe waits for its DONE).
pub const POINT_TICKS: u64 = 40;
/// Longest wait for the group to gather before the officer gives up **[inf: no limit in Game.exe]**.
pub const GATHER_MAX_TICKS: u64 = 400;
/// The group search: radius 300, flag `0x10` (no "nothing found" bark), `+2` look at the point
/// when the officer is more than 100 px away (`0x428d3d..0x428d6b`), `+0x40` for kind 3 [C].
pub const GROUP_SEARCH_RADIUS: f32 = 300.0;
pub const GROUP_SEARCH_FLAGS: u16 = 0x10;
pub const GROUP_MISSING_FLAG: u16 = 0x40;
pub const GROUP_LOOK_DIST: f32 = 100.0;

/// One link of the report chain (the original keeps it in `+0x90` / `+0xd0` / `+0x27c` / the
/// officer's group list `+0x12c`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Radio {
    /// NPC index: the officer (for a runner or a group member) or the runner (for an officer).
    pub link: Option<usize>,
    /// Reported point (`+0xd0`).
    pub pos: Vec2,
    pub kind: u8,
    /// Missing comrade's `RAIL` index for kind-3 (`REPORT_MISSING`) route spread (`+0x2a4` is the
    /// missing man; using his `RAIL` for `+0x4cc` is **[inf]**).
    pub route: Option<usize>,
    /// An officer's group (NPC indices).
    pub group: Vec<usize>,
    /// Tick the officer started gathering.
    pub since: u64,
}

/// Kind-3 search points along the missing comrade's route (`0x428d41..0x428e0c`) [bin]: with
/// `n` route points (`FUN_0042c730` on the missing man's `+0x4cc` list) and `count` members, member
/// `k` gets point `(k * step) % n` (accumulated as `idx = (idx + step) % n`), where
/// `step = (n - 1) / (count - 1)` (0 for a single member). Reading `+0x4cc` as the man's `RAIL`
/// points (`FUN_0042c830`: short x/y `+0x64/+0x66`, area `+0x68`, layer `+0x6c`) is **[inf]**.
pub(super) fn spread_route_targets(pts: &[RailPoint], count: usize) -> Vec<Vec2> {
    let n = pts.len();
    if count == 0 || n == 0 {
        return Vec::new();
    }
    let step = if count > 1 { (n - 1) / (count - 1) } else { 0 };
    let mut idx = 0usize;
    (0..count)
        .map(|_| {
            let p = pts[idx].pos;
            idx = (idx + step) % n;
            p
        })
        .collect()
}

/// Does the reporter point at the place (`0x429647`, table `0x42c664`)? `officer` is the kind the officer
/// already deals with (his own `+0x27c`, 0 on duty) [bin].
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
            | GIVE_ALERTING_REPORT_START..=OFFICER_CALL_GROUP
            | OFFICER_WAIT_FOR_GROUP
            | OFFICER_INSTRUCT_GROUP..=GROUP_GET_INSTRUCTED
            | RUNNING_TO_OFFICER..=OFFICER_WAIT_FOR_ALERTING_SOLDIER
    )
}

impl Ai {
    pub(super) fn able(&self, scene: &Scene, j: usize) -> bool {
        let o = &self.npcs[j];
        o.role == Role::Guard && !o.locked && !scene.npc_disabled(o.sprite) && !scene.sprites[o.sprite].hidden
    }

    pub(super) fn rank(&self, scene: &Scene, j: usize) -> u32 {
        scene.soldier_ai_role(self.npcs[j].sprite)
    }

    fn layer_of(&self, scene: &Scene, j: usize) -> u16 {
        scene.sprites[self.npcs[j].sprite].motion.as_deref().map_or(0, |m| m.layer)
    }

    pub(super) fn emit_radio_bark(&mut self, sprite: usize, bark: u8, flags: u16) {
        self.radio_barks.push(RadioBark { sprite, bark, flags });
    }

    /// Event `0x3b` (end of a [`BARK_FLAGS_REPORT`] bark) for `sprite`: a reporter still in `0x60`
    /// moves on at the next step (`0x42963e`) [bin].
    pub fn radio_bark_ended(&mut self, sprite: usize, tick: u64) {
        if let Some(i) = self.npc_of(sprite)
            && self.npcs[i].main == SEEKING
            && self.npcs[i].sub == GIVE_ALERTING_REPORT_START
        {
            self.npcs[i].until = self.npcs[i].until.min(tick);
        }
    }

    /// `FUN_0043c960`: a rank-0 soldier runs to the nearest free officer to report `at`. False when
    /// no officer is in reach or another soldier is already reporting.
    pub(super) fn report_to_officer(&mut self, scene: &mut Scene, i: usize, at: Vec2, kind: u8, tick: u64) -> bool {
        self.report_to_officer_with_route(scene, i, at, kind, None, tick)
    }

    /// [`Self::report_to_officer`] carrying an optional missing-comrade `RAIL` index for kind-3
    /// route spread.
    pub(super) fn report_to_officer_with_route(
        &mut self,
        scene: &mut Scene,
        i: usize,
        at: Vec2,
        kind: u8,
        route: Option<usize>,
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
        let my_layer = self.layer_of(scene, i);
        let mut best: Option<(f32, usize)> = None;
        for j in (0..self.npcs.len()).filter(|_| sender.is_none()) {
            if j == i || !self.able(scene, j) {
                continue;
            }
            let o = &self.npcs[j];
            match self.rank(scene, j) {
                0 if radio_sub(o.sub)
                    && matches!(
                        o.sub,
                        0x5b..=GIVE_ALERTING_REPORT_END | GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED | RUNNING_TO_OFFICER | RUNNING_TO_OFFICER_SEEN
                    ) =>
                {
                    return false;
                }
                1 if o.main == DEFAULT => {
                    let d = dist(me, self.pos(scene, j))
                        + 100.0 * (i32::from(self.layer_of(scene, j)) - i32::from(my_layer)).unsigned_abs() as f32;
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
        self.radio.insert(i, Radio { link: Some(o), pos: at, kind, route, group: Vec::new(), since: tick });
        let n = &mut self.npcs[i];
        (n.last_seen, n.body, n.body_meter, n.head) = (at, None, 0.0, 0.0);
        self.attention.insert(i, attention::ORDERS);
        self.set(i, SEEKING, RUNNING_TO_OFFICER, tick + RUN_REPATH_TICKS);
        let op = self.pos(scene, o);
        self.go(scene, i, op, true);
        true
    }

    /// `FUN_004436e0`: officer `o` takes report `r` if it weighs more than what he deals with. False when not.
    pub(super) fn take_report(&mut self, o: usize, r: &Radio, tick: u64) -> bool {
        let ro = self.radio.entry(o).or_default();
        if r.kind < REPORT_MISSING || r.kind <= ro.kind {
            return false;
        }
        (ro.pos, ro.kind, ro.route) = (r.pos, r.kind, r.route);
        self.npcs[o].last_seen = r.pos;
        self.set(o, SEEKING, OFFICER_GET_ALERTING_REPORT, tick + OFFICER_REPORT_TICKS);
        true
    }

    /// `FUN_0043b1b0(at, 0)`: officer `o` gathers the rank-0 soldiers within [`GROUP_RADIUS`].
    /// False when nobody comes.
    pub(super) fn officer_call_group(&mut self, scene: &mut Scene, o: usize, at: Vec2, kind: u8, tick: u64) -> bool {
        self.officer_call_group_with_route(scene, o, at, kind, None, tick)
    }

    /// [`Self::officer_call_group`] carrying an optional missing-comrade `RAIL` index for kind-3
    /// route spread.
    pub(super) fn officer_call_group_with_route(
        &mut self,
        scene: &mut Scene,
        o: usize,
        at: Vec2,
        kind: u8,
        route: Option<usize>,
        tick: u64,
    ) -> bool {
        let op = self.pos(scene, o);
        let mut cands: Vec<(f32, usize)> = (0..self.npcs.len())
            .filter(|&j| j != o && self.able(scene, j) && self.rank(scene, j) == 0)
            .filter(|&j| {
                let n = &self.npcs[j];
                n.main == DEFAULT
                    || n.main == WONDERING
                    || (n.main == SEEKING && (0x5f..=GIVE_ALERTING_REPORT_END).contains(&n.sub))
            })
            .map(|j| (dist(self.pos(scene, j), op), j))
            .filter(|&(d, _)| d < GROUP_RADIUS)
            .collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        cands.truncate(GROUP_MAX);
        if cands.is_empty() {
            return false;
        }
        let group: Vec<usize> = cands.iter().map(|c| c.1).collect();
        for &j in &group {
            let sj = self.npcs[j].sprite;
            scene.npc_cancel_glance(sj);
            self.release_seek_sprite(sj);
            self.halt(scene, j);
            self.face_point(scene, j, op);
            self.radio.insert(j, Radio { link: Some(o), pos: at, kind, route, group: Vec::new(), since: tick });
            let n = &mut self.npcs[j];
            (n.body, n.body_meter, n.head) = (None, 0.0, 0.0);
            self.attention.insert(j, attention::ORDERS);
            self.set(j, SEEKING, GROUP_CALLED_BY_OFFICER, tick + GROUP_WAIT_TICKS);
        }
        let so = self.npcs[o].sprite;
        scene.npc_cancel_glance(so);
        self.release_seek_sprite(so);
        self.halt(scene, o);
        self.radio.insert(o, Radio { link: None, pos: at, kind, route, group, since: tick });
        self.emit_radio_bark(so, BARK_OFFICER_CALL, BARK_FLAGS_PLAIN);
        self.attention.insert(o, attention::ORDERS);
        self.set(o, SEEKING, OFFICER_WAIT_FOR_GROUP, tick + GROUP_WAIT_TICKS);
        true
    }

    fn officer_gathering(&self, o: usize) -> bool {
        (OFFICER_WAIT_FOR_GROUP..=OFFICER_INSTRUCT_GROUP_POINTING).contains(&self.npcs[o].sub) && self.npcs[o].main == SEEKING
    }

    pub(super) fn drop_radio(&mut self, scene: &mut Scene, i: usize) {
        self.radio.remove(&i);
        let n = &mut self.npcs[i];
        (n.head, n.tracking, n.target) = (0.0, false, None);
        self.resume(scene, i);
    }

    /// The report-chain substates (see the module docs); true when `i` is in one of them.
    pub(super) fn behave_radio(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let n = &self.npcs[i];
        if !radio_sub(n.sub) {
            self.radio.remove(&i);
            return false;
        }
        let Some(r) = self.radio.get(&i).cloned() else {
            // State without its link (should not happen): back to duty.
            self.resume(scene, i);
            return true;
        };
        let timed_out = tick >= n.until;
        let me = self.pos(scene, i);
        let cur = n.sub;
        match cur {
            RUNNING_TO_OFFICER => {
                let o = r.link.unwrap_or(i);
                let o_ok = o != i
                    && self.able(scene, o)
                    && (self.npcs[o].main == DEFAULT
                        || matches!(self.npcs[o].sub, 0x58 | OFFICER_WAIT_FOR_GROUP | 0x82 | OFFICER_WAIT_FOR_INSTRUCTED_GROUP));
                if !o_ok {
                    // `0x426a1d`: try another officer, else back to duty.
                    self.radio.remove(&i);
                    if !self.report_to_officer_with_route(scene, i, r.pos, r.kind, r.route, tick) {
                        self.resume(scene, i);
                    }
                    return true;
                }
                let op = self.pos(scene, o);
                if dist(me, op) <= REPORT_DIST {
                    self.halt(scene, i);
                    self.face_point(scene, i, op);
                    let duty = self.npcs[o].main == DEFAULT;
                    if duty || matches!(self.npcs[o].sub, dispatch::WAIT_FOR_INSTRUCTED_SOLDIER | OFFICER_WAIT_FOR_INSTRUCTED_GROUP) {
                        // What he already deals with weighs against the report.
                        let kind = if duty { 0 } else { self.radio.get(&o).map_or(0, |x| x.kind) };
                        // CALL-ALERT 0x22 → officer `(3, 0x7b)`, facing the runner.
                        let so = self.npcs[o].sprite;
                        scene.npc_cancel_glance(so);
                        self.release_seek_sprite(so);
                        self.halt(scene, o);
                        self.face_point(scene, o, me);
                        self.radio.insert(
                            o,
                            Radio { link: Some(i), pos: r.pos, kind, route: r.route, group: Vec::new(), since: tick },
                        );
                        self.attention.insert(o, attention::ORDERS);
                        self.set(o, SEEKING, OFFICER_WAIT_FOR_ALERTING_SOLDIER, tick + GROUP_WAIT_TICKS);
                    }
                    self.set(i, SEEKING, RUNNING_TO_OFFICER_SEEN, tick + 1);
                } else if timed_out || !self.moving(scene, i) {
                    self.go(scene, i, op, true);
                    self.npcs[i].until = tick + RUN_REPATH_TICKS;
                }
            }
            RUNNING_TO_OFFICER_SEEN => {
                let o = r.link.unwrap_or(i);
                if o != i && self.able(scene, o) && self.npcs[o].sub == OFFICER_WAIT_FOR_ALERTING_SOLDIER {
                    let mut wait = REPORT_TICKS;
                    if let Some(b) = report_start_bark(r.kind) {
                        self.emit_radio_bark(self.npcs[i].sprite, b, BARK_FLAGS_REPORT);
                        if self.bark_end_feedback {
                            wait = REPORT_BARK_TIMEOUT;
                        }
                    }
                    self.set(i, SEEKING, GIVE_ALERTING_REPORT_START, tick + wait);
                } else if timed_out {
                    self.drop_radio(scene, i);
                }
            }
            GIVE_ALERTING_REPORT_START => {
                if timed_out {
                    let o = r.link.unwrap_or(i);
                    let mut points = true;
                    if o != i && self.able(scene, o) && self.npcs[o].sub == OFFICER_WAIT_FOR_ALERTING_SOLDIER {
                        points = points_for(r.kind, self.radio.get(&o).map_or(0, |x| x.kind));
                        if !self.take_report(o, &r, tick) {
                            // `0x429854`: he has heard him and goes back to duty.
                            self.set(o, SEEKING, dispatch::GET_REPORT, tick + dispatch::REPORT_TICKS);
                        }
                    }
                    if !points {
                        self.set(i, SEEKING, GIVE_ALERTING_REPORT_END, tick + 30);
                        return true;
                    }
                    // `FUN_004130b0(point)`: bark `0x11`, turn, then anim 206; DONE ends `0x61`.
                    self.face_point(scene, i, r.pos);
                    self.emit_radio_bark(self.npcs[i].sprite, BARK_REPORT_THERE, BARK_FLAGS_PLAIN);
                    let started = scene.npc_point(self.npcs[i].sprite);
                    self.set(i, SEEKING, GIVE_ALERTING_REPORT_POINT, if started { 0 } else { tick + POINT_TICKS });
                }
            }
            GIVE_ALERTING_REPORT_POINT => {
                if timed_out {
                    self.set(i, SEEKING, GIVE_ALERTING_REPORT_END, tick + 30);
                }
            }
            GIVE_ALERTING_REPORT_END => {
                if timed_out {
                    self.drop_radio(scene, i);
                }
            }
            OFFICER_WAIT_FOR_ALERTING_SOLDIER => {
                let reporter_on = r.link.is_some_and(|s| {
                    self.able(scene, s)
                        && matches!(self.npcs[s].sub, RUNNING_TO_OFFICER_SEEN | GIVE_ALERTING_REPORT_START..=GIVE_ALERTING_REPORT_END)
                });
                if timed_out {
                    if reporter_on {
                        self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                    } else {
                        self.drop_radio(scene, i);
                    }
                }
            }
            OFFICER_GET_ALERTING_REPORT => {
                if timed_out {
                    self.radio.remove(&i);
                    if !self.officer_call_group_with_route(scene, i, r.pos, r.kind, r.route, tick) {
                        self.resume(scene, i);
                    }
                }
            }
            OFFICER_CALL_GROUP => {
                if timed_out {
                    self.radio.remove(&i);
                    if !self.officer_call_group_with_route(scene, i, r.pos, r.kind, r.route, tick) {
                        self.resume(scene, i);
                    }
                }
            }
            OFFICER_WAIT_FOR_GROUP => {
                if timed_out {
                    let group: Vec<usize> = r
                        .group
                        .iter()
                        .copied()
                        .filter(|&j| {
                            self.able(scene, j)
                                && self.npcs[j].main == SEEKING
                                && (GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED).contains(&self.npcs[j].sub)
                                && self.radio.get(&j).and_then(|x| x.link) == Some(i)
                        })
                        .collect();
                    let coming = group.iter().any(|&j| self.npcs[j].sub != GROUP_GET_INSTRUCTED);
                    if group.is_empty() {
                        self.drop_radio(scene, i);
                        return true;
                    }
                    if let Some(x) = self.radio.get_mut(&i) {
                        x.group = group;
                    }
                    if coming && tick.saturating_sub(r.since) < GATHER_MAX_TICKS {
                        self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                    } else {
                        self.set(i, SEEKING, OFFICER_INSTRUCT_GROUP, tick + 10);
                    }
                }
            }
            OFFICER_INSTRUCT_GROUP => {
                if timed_out {
                    self.face_point(scene, i, r.pos);
                    self.emit_radio_bark(self.npcs[i].sprite, officer_instruct_bark(r.kind), BARK_FLAGS_PLAIN);
                    let started = scene.npc_point(self.npcs[i].sprite);
                    self.set(i, SEEKING, OFFICER_INSTRUCT_GROUP_POINTING, if started { 0 } else { tick + POINT_TICKS });
                }
            }
            OFFICER_INSTRUCT_GROUP_POINTING => {
                if timed_out {
                    let members: Vec<usize> = r
                        .group
                        .iter()
                        .copied()
                        .filter(|&j| {
                            self.able(scene, j)
                                && self.npcs[j].main == SEEKING
                                && (GROUP_CALLED_BY_OFFICER..=GROUP_GET_INSTRUCTED).contains(&self.npcs[j].sub)
                                && self.radio.get(&j).and_then(|x| x.link) == Some(i)
                        })
                        .collect();
                    // `0x428caa..0x428e13` [bin]: flag 2 when the officer stands > 100 px from the
                    // point; kind 3 adds `0x40` and, when the missing man has a route (`+0x50c`),
                    // forces flag 2 and hands out route points. Without a route only the first
                    // member keeps flag 2 (`and 0xfffd` for members after the first).
                    let mut flags = GROUP_SEARCH_FLAGS;
                    if dist(me, r.pos) > GROUP_LOOK_DIST {
                        flags |= SEEK_FLAG_LOOK_DIRECTED;
                    }
                    let spread = if r.kind == REPORT_MISSING {
                        flags |= GROUP_MISSING_FLAG;
                        r.route
                            .and_then(|p| self.rails.get(p))
                            .filter(|pts| !pts.is_empty() && !members.is_empty())
                            .map(|pts| spread_route_targets(pts, members.len()))
                    } else {
                        None
                    };
                    if spread.is_some() {
                        flags |= SEEK_FLAG_LOOK_DIRECTED;
                    }
                    self.radio.entry(i).or_default().group = members.clone();
                    for (idx, &j) in members.iter().enumerate() {
                        let target_pos = spread.as_ref().map_or(r.pos, |v| v[idx]);
                        if spread.is_none() && idx > 0 {
                            flags &= !SEEK_FLAG_LOOK_DIRECTED;
                        }
                        self.radio.remove(&j);
                        self.npcs[j].last_seen = target_pos;
                        self.start_seek_search_with_flags(scene, j, target_pos, GROUP_SEARCH_RADIUS, flags, tick);
                    }
                    self.set(i, SEEKING, OFFICER_WAIT_FOR_INSTRUCTED_GROUP, tick + 30);
                }
            }
            OFFICER_WAIT_FOR_INSTRUCTED_GROUP => {
                if timed_out {
                    let mut group = r.group;
                    group.retain(|&j| self.able(scene, j) && self.npcs[j].main == SEEKING && group_member_busy(self.npcs[j].sub));
                    if group.is_empty() {
                        self.drop_radio(scene, i);
                    } else {
                        self.radio.entry(i).or_default().group = group;
                        self.npcs[i].until = tick + OFFICER_REPORT_TICKS;
                    }
                }
            }
            GROUP_CALLED_BY_OFFICER | GROUP_GO_TO_OFFICER | GROUP_GET_INSTRUCTED => {
                let o = r.link.unwrap_or(i);
                if o == i || !self.able(scene, o) || !self.officer_gathering(o) {
                    self.drop_radio(scene, i);
                    return true;
                }
                let op = self.pos(scene, o);
                match cur {
                    GROUP_CALLED_BY_OFFICER if timed_out => {
                        if dist(me, op) <= REPORT_DIST || !self.go(scene, i, op, true) {
                            self.halt(scene, i);
                            self.face_point(scene, i, op);
                            self.set(i, SEEKING, GROUP_GET_INSTRUCTED, u64::MAX);
                        } else {
                            self.set(i, SEEKING, GROUP_GO_TO_OFFICER, u64::MAX);
                        }
                    }
                    GROUP_GO_TO_OFFICER if dist(me, op) <= REPORT_DIST || !self.moving(scene, i) => {
                        self.halt(scene, i);
                        self.face_point(scene, i, op);
                        self.set(i, SEEKING, GROUP_GET_INSTRUCTED, u64::MAX);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        true
    }

    /// Report-chain state for the save file.
    pub fn serialize_radio(&self, w: &mut BinWriter) {
        let entries: Vec<(&usize, &Radio)> = self.radio.iter().collect();
        w.vec(&entries, |w, (k, r)| {
            w.usize(**k);
            w.opt(r.link.as_ref(), |w, &l| w.usize(l));
            w.f32_pair(r.pos);
            w.u8(r.kind);
            w.opt(r.route.as_ref(), |w, &p| w.usize(p));
            w.vec(&r.group, |w, &g| w.usize(g));
            w.u64(r.since);
        });
        let amb: Vec<(&usize, &BTreeMap<usize, u8>)> = self.ambush.iter().collect();
        w.vec(&amb, |w, (k, m)| {
            w.usize(**k);
            let e: Vec<(&usize, &u8)> = m.iter().collect();
            w.vec(&e, |w, (b, s)| {
                w.usize(**b);
                w.u8(**s);
            });
        });
    }

    pub fn deserialize_radio(&mut self, r: &mut BinReader<'_>) -> Result<()> {
        let entries = r.vec(|r| {
            let k = r.usize()?;
            let link = r.opt(|r| r.usize())?;
            let pos = r.f32_pair()?;
            let kind = r.u8()?;
            let route = r.opt(|r| r.usize())?;
            let group = r.vec(|r| r.usize())?;
            let since = r.u64()?;
            Ok((k, Radio { link, pos, kind, route, group, since }))
        })?;
        self.radio = entries.into_iter().collect();
        let amb = r.vec(|r| {
            let k = r.usize()?;
            let m = r.vec(|r| Ok((r.usize()?, r.u8()?)))?;
            Ok((k, m.into_iter().collect::<BTreeMap<usize, u8>>()))
        })?;
        self.ambush = amb.into_iter().collect();
        Ok(())
    }
}
