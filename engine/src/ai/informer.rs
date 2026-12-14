//! Civilians on the sheriff's side (tax collectors, rich men and women; [`Scene::is_sheriff_civilian`]):
//! whoever of them sees a hero runs to a soldier, tells him where, and hides. Addresses: Game.exe.
//!
//! - Side **[bin]**: vfunc `+0x130`, civilians `0x470460`: 1 when the profile field `+0x34` is 0. They see
//!   with the soldiers' formula (`FUN_00488f60`, hero visibility × 2), notice bodies (other civilians never
//!   do: kinds 1..5 give 0 for side 0), but only heroes are their enemies, not allied soldiers (`0x48c700`).
//! - A sighting counts once, until the hero was out of sight (`FUN_00488b80`, flag `+8` of the list entry).
//!   Meter 1000 in main states 0..2, at once above (`FUN_004887a0`).
//! - EVENT-VIEW (`0x40d440`, main 1 and 2) **[bin]**: a hero in a sword fight: away at once. Inside a
//!   building: speech 0x53, away, not knowing where from. Else he notes the place, `(2, 0x3c)`, looks at it
//!   for 30 ticks. In main 3 only the place he will report changes; in main 6 he runs anew ([`super::flee`]).
//! - EVENT-SEESBODY (`0x40d800`, main 1 and 2) **[bin]**: the same with `(2, 0x3d)`, speech 0x4e, 60 ticks.
//! - EVENT-HEAR (`0x40d690`, main 0..3) **[bin]**: only a victim's cry (type 7): straight to a soldier,
//!   without a place to report; without a soldier he runs away.
//! - Choice of the soldier `FUN_0040e290` **[bin]**: of his side, conscious, AI free. If one of them who is
//!   fighting is within sight range with a free line, he does not bother and flees. Else the nearest one in
//!   DEFAULT, +250 on another layer, no distance limit, that he can get to: `(3, 0x8e)`, run to within 70 px.
//! - `0x8e` **[bin]**: the first soldier he sees on the way (EVENT-SEES-SOLDIER 0xb, `0x40ccac`) or the one he
//!   reaches gets CALL-ALERT 0x22. Taken: `(3, 0x8f)`, he runs up to him. Not taken (the soldier is not in
//!   DEFAULT, his script refuses): he flees, not knowing where from. If the soldier he runs to has got
//!   something else to do on his arrival, he looks for another, else goes back to what he was doing.
//! - `0x8f` → `0x90` (10 ticks) → `0x91`: report 0x29 with the place, speech 0x51, he points (anim 206) →
//!   `0x92` looks at the soldier, 30 ticks → flees (8 runs) from the place he had seen the hero at.
//! - The soldier (`FUN_0042c9c0`, `FUN_00424d50`) **[bin]**: 0x22 only in DEFAULT: `(3, 0x93)`, faces him,
//!   waits while he is in 0x8f..0x92 (timer 20). Report kind ≥ 2 (`0x443850`): `(3, 0x95)` 30 ticks,
//!   `(3, 0xfd)` looks there 30 ticks, then by rank: a soldier with the quick search (or without a free
//!   officer) searches within 300 px, another one runs to an officer; an officer calls his men, or with the
//!   quick search looks himself; a knight searches. Kind 0 (he only heard a cry): `(3, 0x94)` 30 ticks, duty.
//!
//! He keeps soldier, place and kind in the report table of [`super::radio`], so saves need nothing new.

use super::radio::{BARK_FLAGS_PLAIN, GROUP_WAIT_TICKS, POINT_TICKS, REPORT_DIST, REPORT_ENEMY, Radio};
use super::{
    ATTACKING, Ai, DEFAULT, FLEEING, METER_VIEW, Role, SEEK_FLAG_LOOK_DIRECTED, SEEK_FLAG_QUICK, SEEK_QUICK_SKILL_MIN,
    SEEKING, Vec2, WONDERING, Y_STRETCH, attention, dist, filter, flee, sub,
};
use crate::scene::{Scene, SpriteKind};

/// Reaction times before he runs: hero `0x40d67a`, body `0x40d8fd` [bin].
const ENEMY_TICKS: u64 = 30;
const BODY_TICKS: u64 = 60;
/// Timer of `0x8f` (`0x40cdd2`), pause before the report (`0x40c676`), and after it (`0x40c7a8`) [bin].
const FOLLOW_TICKS: u64 = 20;
const START_TICKS: u64 = 10;
const END_TICKS: u64 = 30;
/// The soldier's looks at the civilian and at the place (`0x95`, `0xfd`, `0x94`) [bin].
const SOLDIER_LOOK_TICKS: u64 = 30;
/// Extra distance of a soldier on another layer (`0x40e290`: `+ 0xfa`) [bin].
const OTHER_LAYER: f32 = 250.0;
/// Search radius of the soldier (`0x42c0af`: 300) [bin].
const SEARCH_RADIUS: f32 = 300.0;
/// Report kind of a body seen by a civilian (`0x40d89c`) [bin]; a hero is [`REPORT_ENEMY`].
const REPORT_CIVILIAN_BODY: u8 = 2;
/// Speeches: "guard!", "over there", "help!", child coming to a whistle (`0x40c33b`) [bin].
const BARK_CALL: u8 = 0x50;
const BARK_THERE: u8 = 0x51;
const BARK_HELP: u8 = 0x53;
const BARK_CHILD_WHISTLE: u8 = 0x5e;
/// Child whistle timers and arrival stop distance (`0x40d740`: 0x46, `0x40c358`: 0x32, `0x40c384`: 0x64) [bin].
const CHILD_WHISTLE_LOOK_TICKS: u64 = 70;
const CHILD_WHISTLE_WAIT_TICKS: u64 = 100;
const CHILD_WHISTLE_DIST: f32 = 50.0;

impl Ai {
    /// Side of NPC `i` (vfunc `+0x130`): true for the sheriff's.
    pub(crate) fn sheriff_side(&self, scene: &Scene, i: usize) -> bool {
        match self.npcs[i].role {
            Role::Guard => true,
            Role::Friendly => false,
            Role::Civilian => scene.actors.get(self.npcs[i].actor).is_some_and(|a| a.sheriff_civilian),
        }
    }

    pub(crate) fn is_informer(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].role == Role::Civilian && self.sheriff_side(scene, i)
    }

    /// Child civilian (`0x470cc0`: profile `+0x30 == 3`, `CVCH`) [bin].
    pub(crate) fn is_child(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].role == Role::Civilian
            && scene.actors.get(self.npcs[i].actor).is_some_and(|a| a.civilian_kind == 3)
    }

    /// Sight of heroes: `seen` are those with a value this tick, `input` is its sum. [`super::Npc::known`]
    /// holds the ones whose sighting was already told.
    pub(super) fn informer_sight(&mut self, scene: &mut Scene, i: usize, seen: &[usize], input: f32, tick: u64) {
        let hero = |s: usize| scene.sprites.get(s).is_some_and(|s| s.kind == SpriteKind::Hero);
        let n = &mut self.npcs[i];
        n.known.retain(|&k| !hero(k) || seen.contains(&k));
        if seen.is_empty() {
            if tick.is_multiple_of(20) {
                n.meter = (n.meter - 1.0).max(0.0);
            }
            return;
        }
        n.meter += input;
        if n.meter < METER_VIEW && n.main < SEEKING {
            return;
        }
        n.meter = 0.0;
        for &h in seen {
            if !self.npcs[i].known.contains(&h) {
                self.npcs[i].known.push(h);
                self.on_view(scene, i, h, tick);
            }
        }
    }

    /// EVENT-VIEW of hero `h` (`0x40d150` case 0, `0x40d440`).
    pub(super) fn informer_view(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) {
        let at = scene.feet_of(h);
        match self.npcs[i].main {
            DEFAULT | WONDERING => {
                if self.has_opponents(scene, h) {
                    self.flee_from(scene, i, Some(at), flee::RUNS, tick);
                } else if !self.outdoors(scene, i) {
                    self.informer_help(i);
                    self.flee_from(scene, i, None, flee::RUNS, tick);
                } else {
                    self.note_report(i, at, REPORT_ENEMY, tick);
                    self.informer_look(scene, i, at, sub::CIVILIAN_ENEMY_REACTIONTIME, tick + ENEMY_TICKS);
                }
            }
            SEEKING => self.note_report(i, at, REPORT_ENEMY, tick),
            FLEEING => self.scare(scene, i, at, tick),
            _ => {}
        }
    }

    /// EVENT-SEESBODY at `at` (`0x40d800`).
    pub(super) fn informer_body(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        if !matches!(self.npcs[i].main, DEFAULT | WONDERING) {
            return;
        }
        self.note_report(i, at, REPORT_CIVILIAN_BODY, tick);
        self.informer_look(scene, i, at, sub::CIVILIAN_BODY_REACTIONTIME, tick + BODY_TICKS);
    }

    /// A victim's cry at `at` (`0x40d690` type 7, both sides).
    pub(super) fn civilian_hears_cry(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.npcs[i].last_seen = at;
        if !self.is_informer(scene, i) || !self.run_to_soldier(scene, i, tick) {
            self.flee_from(scene, i, Some(at), flee::RUNS, tick);
        }
    }

    /// A child (`0x470cc0`) hears a whistle (`0x40d690` type 10): stops, faces the whistle for
    /// 70 ticks (`(2, 0x43)`), barks `0x5e`, runs to within 50 px (`(2, 0x44)`), waits 100 ticks
    /// (`(1, 0x1a)`), then returns to duty [bin].
    pub(super) fn child_hears_whistle(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.npcs[i].last_seen = at;
        self.set(i, WONDERING, sub::WATCHING_WHISTLING, tick + CHILD_WHISTLE_LOOK_TICKS);
    }

    /// What he will report (`+0x26c`, kind `+0x27c`): a body does not replace a hero.
    fn note_report(&mut self, i: usize, at: Vec2, kind: u8, tick: u64) {
        // Left over from an earlier errand: the duty function had cleared it (`0x411a7c`).
        if self.npcs[i].main == DEFAULT {
            self.radio.remove(&i);
        }
        let r = self.radio.entry(i).or_insert_with(|| Radio { since: tick, ..Radio::default() });
        if kind >= r.kind {
            (r.pos, r.kind) = (at, kind);
        }
    }

    fn informer_look(&mut self, scene: &mut Scene, i: usize, at: Vec2, s: u8, until: u64) {
        self.npcs[i].last_seen = at;
        self.npcs[i].head = 0.0;
        self.halt(scene, i);
        self.face_point(scene, i, at);
        self.set(i, WONDERING, s, until);
    }

    fn informer_help(&mut self, i: usize) {
        self.emit_radio_bark(self.npcs[i].sprite, BARK_HELP, BARK_FLAGS_PLAIN);
    }

    /// Soldiers he thinks of (`0x4a5460`, AI not locked): conscious, free, in main state 1..3, or 4 unless
    /// he is just being hit. Those inside houses are left out **[eng]**.
    fn callable(&self, scene: &Scene, j: usize) -> bool {
        let o = &self.npcs[j];
        self.able(scene, j)
            && o.sub != sub::UNDER_NET
            && (matches!(o.main, DEFAULT..=SEEKING) || o.main == ATTACKING && !(0xa9..=0xab).contains(&o.sub))
    }

    /// `FUN_0040e290`: choose a soldier and run to him; false when there is none, or one who fights is near.
    fn run_to_soldier(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let me = self.point3(scene, self.npcs[i].sprite);
        let layer = |s: usize| scene.sprites[s].motion.as_deref().map_or(0, |m| m.layer);
        let mut men: Vec<(f32, usize)> = Vec::new();
        for j in (0..self.npcs.len()).filter(|&j| self.callable(scene, j)) {
            if self.npcs[j].main == ATTACKING && self.patrol_sees(scene, i, j) {
                return false;
            }
            if self.npcs[j].main == DEFAULT {
                let p = self.point3(scene, self.npcs[j].sprite);
                let d = [p[0] - me[0], (p[1] - me[1]) * Y_STRETCH, p[2] - me[2]];
                let far = if layer(self.npcs[j].sprite) == layer(self.npcs[i].sprite) { 0.0 } else { OTHER_LAYER };
                men.push(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() + far, j));
            }
        }
        men.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, j) in men {
            let at = self.pos(scene, j);
            if !self.go_on_layer(scene, i, j, at) {
                continue;
            }
            self.radio.entry(i).or_insert_with(|| Radio { since: tick, ..Radio::default() }).link = Some(j);
            self.set(i, SEEKING, sub::CIVILIAN_RUNNING_TO_SOLDIER, u64::MAX);
            self.informer_help(i);
            return true;
        }
        false
    }

    /// Run to soldier `j` at `at`.
    fn go_on_layer(&mut self, scene: &mut Scene, i: usize, j: usize, at: Vec2) -> bool {
        let layer = scene.sprites[self.npcs[j].sprite].motion.as_deref().map(|m| m.layer);
        self.go_to(scene, i, at, layer, true)
    }

    /// CALL-ALERT 0x22 from civilian `i` to soldier `j` (`FUN_0042c9c0`): whether he listens.
    fn call_soldier(&mut self, scene: &mut Scene, i: usize, j: usize, tick: u64) -> bool {
        let si = self.npcs[i].sprite;
        if !self.allow(j, Some(si), filter::event::CALL_ALERT) || self.npcs[j].main != DEFAULT {
            return false;
        }
        let sj = self.npcs[j].sprite;
        scene.npc_cancel_glance(sj);
        self.release_seek_sprite(sj);
        self.halt(scene, j);
        self.face_point(scene, j, self.pos(scene, i));
        self.radio.insert(j, Radio { link: Some(i), since: tick, ..Radio::default() });
        let n = &mut self.npcs[j];
        (n.body, n.body_meter, n.head) = (None, 0.0, 0.0);
        self.attention.insert(j, attention::ORDERS);
        self.set(j, SEEKING, sub::WAIT_FOR_ALERTING_CIVILIAN, tick + GROUP_WAIT_TICKS);
        true
    }

    /// Report 0x29 from civilian `i` to soldier `j` (`0x443850`).
    fn tell_soldier(&mut self, scene: &mut Scene, i: usize, j: usize, tick: u64) {
        if !self.waits_for(scene, j) {
            return;
        }
        let (at, kind) = self.radio.get(&i).map_or(((0.0, 0.0), 0), |r| (r.pos, r.kind));
        self.face_point(scene, j, self.pos(scene, i));
        let next = if kind >= REPORT_CIVILIAN_BODY {
            let r = self.radio.entry(j).or_default();
            (r.pos, r.kind) = (at, kind);
            self.npcs[j].last_seen = at;
            sub::GET_ALERTING_REPORT_FROM_CIVILIAN
        } else {
            sub::GET_REPORT_FROM_CIVILIAN
        };
        self.set(j, SEEKING, next, tick + SOLDIER_LOOK_TICKS);
    }

    /// Soldier `j` stands waiting for a civilian's report.
    fn waits_for(&self, scene: &Scene, j: usize) -> bool {
        self.able(scene, j) && self.npcs[j].main == SEEKING && self.npcs[j].sub == sub::WAIT_FOR_ALERTING_CIVILIAN
    }

    /// `(3, 0x8e)`: a soldier he meets or reaches is called.
    fn running_to_soldier(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let link = self.radio.get(&i).and_then(|r| r.link);
        // EVENT-SEES-SOLDIER: the nearest of those in his view cone.
        let me = self.pos(scene, i);
        let met = (0..self.npcs.len())
            .filter(|&j| self.callable(scene, j) && self.visibility(scene, i, self.npcs[j].sprite) > 0.0)
            .map(|j| (dist(self.pos(scene, j), me), j))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1);
        if let Some(j) = met {
            if !self.call_soldier(scene, i, j, tick) {
                self.flee_from(scene, i, None, flee::RUNS, tick);
                return;
            }
            self.follow_soldier(i, j, tick);
            self.emit_radio_bark(self.npcs[i].sprite, BARK_CALL, BARK_FLAGS_PLAIN);
            let at = self.pos(scene, j);
            self.go_on_layer(scene, i, j, at);
            return;
        }
        if !self.informer_arrived(scene, i) {
            return;
        }
        self.halt(scene, i);
        let Some(j) = link.filter(|&j| self.npcs[j].main == DEFAULT && self.able(scene, j)) else {
            if !self.run_to_soldier(scene, i, tick) {
                self.drop_radio(scene, i);
            }
            return;
        };
        let at = self.pos(scene, j);
        if dist(me, at) > REPORT_DIST {
            // He has walked on: after him. A way that leads nowhere nearer ends the errand [eng].
            if !self.go_on_layer(scene, i, j, at) || !self.moving(scene, i) {
                self.drop_radio(scene, i);
            }
        } else if self.call_soldier(scene, i, j, tick) {
            self.follow_soldier(i, j, tick);
            self.start_report(i, tick);
        } else {
            self.flee_from(scene, i, None, flee::RUNS, tick);
        }
    }

    fn follow_soldier(&mut self, i: usize, j: usize, tick: u64) {
        self.radio.entry(i).or_default().link = Some(j);
        self.set(i, SEEKING, sub::CIVILIAN_RUNNING_TO_SOLDIER_SEEN, tick + FOLLOW_TICKS);
    }

    fn start_report(&mut self, i: usize, tick: u64) {
        self.set(i, SEEKING, sub::CIVILIAN_REPORT_START, tick + START_TICKS);
    }

    /// He stands, or is within 70 px of where he is running to (`FUN_00412cf0(…, 0x46, 1)`).
    fn informer_arrived(&self, scene: &Scene, i: usize) -> bool {
        !self.moving(scene, i) || self.npcs[i].goal.is_some_and(|g| dist(g, self.pos(scene, i)) <= REPORT_DIST)
    }

    /// The substates of this module in `behave`; true when handled.
    pub(super) fn behave_informer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let timed_out = tick >= self.npcs[i].until;
        let link = self.radio.get(&i).and_then(|r| r.link);
        match self.npcs[i].sub {
            sub::CIVILIAN_ENEMY_REACTIONTIME | sub::CIVILIAN_BODY_REACTIONTIME => {
                if timed_out && !self.run_to_soldier(scene, i, tick) {
                    self.informer_help(i);
                    self.flee(scene, i, tick);
                }
            }
            sub::WATCHING_WHISTLING if self.npcs[i].role == Role::Civilian && timed_out => {
                let (si, at) = (self.npcs[i].sprite, self.npcs[i].last_seen);
                self.emit_radio_bark(si, BARK_CHILD_WHISTLE, BARK_FLAGS_PLAIN);
                self.set(i, WONDERING, sub::CHILD_APPROACHING_WHISTLING, 0);
                if dist(self.pos(scene, i), at) > CHILD_WHISTLE_DIST {
                    self.go(scene, i, at, true);
                }
            }
            sub::CHILD_APPROACHING_WHISTLING if self.npcs[i].role == Role::Civilian => {
                let at = self.npcs[i].last_seen;
                if !self.moving(scene, i) || dist(self.pos(scene, i), at) <= CHILD_WHISTLE_DIST {
                    self.halt(scene, i);
                    self.set(i, DEFAULT, sub::CHILD_APPROACHED_WHISTLING, tick + CHILD_WHISTLE_WAIT_TICKS);
                }
            }
            sub::CHILD_APPROACHED_WHISTLING if self.npcs[i].role == Role::Civilian && timed_out => {
                self.resume(scene, i);
            }
            sub::CIVILIAN_RUNNING_TO_SOLDIER => self.running_to_soldier(scene, i, tick),
            sub::CIVILIAN_RUNNING_TO_SOLDIER_SEEN => {
                let waits = link.is_some_and(|j| self.waits_for(scene, j));
                if self.informer_arrived(scene, i) {
                    self.halt(scene, i);
                    if waits {
                        self.start_report(i, tick);
                    } else {
                        self.drop_radio(scene, i);
                    }
                } else if timed_out {
                    if waits {
                        self.npcs[i].until = tick + FOLLOW_TICKS;
                    } else {
                        self.drop_radio(scene, i);
                    }
                }
            }
            sub::WATCHING_WHISTLING | sub::CHILD_APPROACHED_WHISTLING if self.npcs[i].role == Role::Civilian => {}
            sub::CIVILIAN_REPORT_START if timed_out => {
                if let Some(j) = link {
                    self.tell_soldier(scene, i, j, tick);
                }
                let (si, at) = (self.npcs[i].sprite, self.npcs[i].last_seen);
                self.emit_radio_bark(si, BARK_THERE, BARK_FLAGS_PLAIN);
                self.face_point(scene, i, at);
                let started = scene.npc_point(si);
                self.set(i, SEEKING, sub::CIVILIAN_REPORT_POINT, if started { 0 } else { tick + POINT_TICKS });
            }
            sub::CIVILIAN_REPORT_POINT if timed_out => {
                if let Some(j) = link {
                    self.face_point(scene, i, self.pos(scene, j));
                }
                self.set(i, SEEKING, sub::CIVILIAN_REPORT_END, tick + END_TICKS);
            }
            sub::CIVILIAN_REPORT_END if timed_out => self.flee(scene, i, tick),
            sub::WAIT_FOR_ALERTING_CIVILIAN if timed_out => {
                let on = link.filter(|&c| {
                    let c = &self.npcs[c];
                    (sub::CIVILIAN_RUNNING_TO_SOLDIER_SEEN..=sub::CIVILIAN_REPORT_END).contains(&c.sub) && !scene.npc_disabled(c.sprite)
                });
                if let Some(c) = on {
                    self.face_point(scene, i, self.pos(scene, c));
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            sub::GET_REPORT_FROM_CIVILIAN if timed_out => self.drop_radio(scene, i),
            sub::GET_ALERTING_REPORT_FROM_CIVILIAN if timed_out => {
                let at = self.npcs[i].last_seen;
                self.face_point(scene, i, at);
                self.set(i, SEEKING, sub::GET_ALERTING_REPORT_LOOK, tick + SOLDIER_LOOK_TICKS);
            }
            sub::GET_ALERTING_REPORT_LOOK if timed_out => self.act_on_report(scene, i, tick),
            sub::WATCHING_WHISTLING | sub::CHILD_APPROACHED_WHISTLING if self.npcs[i].role == Role::Civilian => {}
            sub::CIVILIAN_REPORT_START
            | sub::CIVILIAN_REPORT_POINT
            | sub::CIVILIAN_REPORT_END
            | sub::WAIT_FOR_ALERTING_CIVILIAN
            | sub::GET_REPORT_FROM_CIVILIAN
            | sub::GET_ALERTING_REPORT_FROM_CIVILIAN
            | sub::GET_ALERTING_REPORT_LOOK => {}
            _ => return false,
        }
        true
    }

    /// `FUN_00424d50` case 0xf9: what the soldier does, by rank.
    fn act_on_report(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Some(r) = self.radio.remove(&i) else {
            self.resume(scene, i);
            return;
        };
        let quick = scene.soldier_quick_skill(self.npcs[i].sprite) >= SEEK_QUICK_SKILL_MIN;
        let (radius, flags) = match (self.rank(scene, i), quick) {
            (0, true) => (SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUICK),
            (0, false) => {
                if self.report_to_officer(scene, i, r.pos, r.kind, tick) {
                    return;
                }
                (SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED)
            }
            (1, true) => (0.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUICK),
            (1, false) => {
                if !self.officer_call_group(scene, i, r.pos, r.kind, tick) {
                    self.resume(scene, i);
                }
                return;
            }
            _ => (SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED),
        };
        self.start_seek_search_with_flags(scene, i, r.pos, radius, flags, tick);
    }

    /// EVENT-REGAIN-CONSCIOUSNESS 0xd of a civilian (`0x40d0ac`): back to duty, the lists are emptied [bin].
    pub(super) fn civilian_out_cold(&mut self, scene: &Scene, i: usize) {
        self.radio.remove(&i);
        let n = &mut self.npcs[i];
        n.known.retain(|&k| scene.sprites.get(k).is_none_or(|s| s.kind != SpriteKind::Hero));
        n.meter = 0.0;
        if n.main != DEFAULT {
            // `step` sends a man in this state back to his route.
            (n.main, n.sub, n.lost, n.goal) = (DEFAULT, sub::SCRIPT_DRIVEN, 0, None);
        }
    }
}
