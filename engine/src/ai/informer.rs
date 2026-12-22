//! Civilians on the sheriff's side: whoever of them sees a hero runs to a soldier, tells him where, and hides
//! (`notes/ai.md`).
//!
//! `0x8e` runs to a soldier (`FUN_0040e290`) → `0x8f` is expected → `0x90` → points `0x91` → `0x92` → flees. The
//! soldier: `0x93` waits → `0x95`, `0xfd` looks there → acts by rank; `0x94` when there was only a cry.
//!
//! Soldier, place and kind are kept in the report table of [`radio`].

use super::radio::{BARK_FLAGS_PLAIN, GROUP_WAIT_TICKS, REPORT_DIST, REPORT_ENEMY, Radio};
use super::*;

/// Reaction times before he runs: hero `0x40d67a`, body `0x40d8fd` [bin].
const ENEMY_TICKS: u64 = 30;
const BODY_TICKS: u64 = 60;
/// Timer of `0x8f` (`0x40cdd2`), pause before the report (`0x40c676`), and after it (`0x40c7a8`) [bin].
const FOLLOW_TICKS: u64 = 20;
const START_TICKS: u64 = 10;
const END_TICKS: u64 = 30;
/// The soldier's looks at the civilian and at the place (`0x95`, `0xfd`, `0x94`) [bin].
const SOLDIER_LOOK_TICKS: u64 = 30;
/// Extra distance of a soldier on another layer (`0x40e3ee`) [bin].
const OTHER_LAYER: f32 = 1000.0;
/// Search radius of the soldier (`0x42c0af`: 300) [bin].
const SEARCH_RADIUS: f32 = 300.0;
/// Report kind of a body seen by a civilian (`0x40d89c`) [bin]; a hero is [`REPORT_ENEMY`].
const REPORT_CIVILIAN_BODY: u8 = 2;
/// Speeches: "guard!", "over there", "help!", child coming to a whistle (`0x40c33b`) [bin].
const BARK_CALL: u8 = 0x50;
const BARK_THERE: u8 = 0x51;
const BARK_HELP: u8 = 0x53;
const BARK_CHILD_WHISTLE: u8 = 0x5e;
/// A child called by a whistle (`0x40d740`, `0x40c384`, `0x40c358`) [bin].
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

    /// The same for any character, by sprite.
    pub(super) fn side_of(&self, scene: &Scene, sprite: usize) -> bool {
        self.npc_of(sprite).map_or_else(|| scene.sheriff_side(sprite), |j| self.sheriff_side(scene, j))
    }

    pub(crate) fn is_informer(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].role == Role::Civilian && self.sheriff_side(scene, i)
    }

    /// Child civilian (`0x470cc0`: profile `+0x30 == 3`, `CVCH`) [bin].
    pub(crate) fn is_child(&self, scene: &Scene, i: usize) -> bool {
        self.npcs[i].role == Role::Civilian
            && scene.actors.get(self.npcs[i].actor).is_some_and(|a| a.civilian_kind == 3)
    }

    /// Heroes `seen` this tick, with the sum of their values. [`Npc::known`] holds those already told of.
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
                    self.informer_look(scene, i, at, CIVILIAN_ENEMY_REACTIONTIME, tick + ENEMY_TICKS);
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
        self.informer_look(scene, i, at, CIVILIAN_BODY_REACTIONTIME, tick + BODY_TICKS);
    }

    /// A victim's cry at `at` (`0x40d690` type 7, both sides).
    pub(super) fn civilian_hears_cry(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.npcs[i].last_seen = at;
        if !self.is_informer(scene, i) || !self.run_to_soldier(scene, i, tick) {
            self.flee_from(scene, i, Some(at), flee::RUNS, tick);
        }
    }

    /// `0x40d690` type 10: a child looks at the whistle, runs there, waits and returns to duty [bin].
    pub(super) fn child_hears_whistle(&mut self, scene: &mut Scene, i: usize, at: Vec2, tick: u64) {
        self.turn_to(scene, i, at);
        self.npcs[i].last_seen = at;
        self.set(i, WONDERING, WATCHING_WHISTLING, tick + CHILD_WHISTLE_LOOK_TICKS);
    }

    /// What he will report (`+0x26c`, kind `+0x27c`): a body does not replace a hero.
    fn note_report(&mut self, i: usize, at: Vec2, kind: u8, tick: u64) {
        // Left over from an earlier errand: the duty function had cleared it (`0x411a7c`).
        if self.npcs[i].main == DEFAULT {
            self.radio.remove(&i);
        }
        let r = self.errand(i, tick);
        if kind >= r.kind {
            (r.pos, r.kind) = (at, kind);
        }
    }

    fn errand(&mut self, i: usize, tick: u64) -> &mut Radio {
        self.radio.entry(i).or_insert_with(|| Radio { since: tick, ..Radio::default() })
    }

    fn informer_look(&mut self, scene: &mut Scene, i: usize, at: Vec2, s: u8, until: u64) {
        (self.npcs[i].last_seen, self.npcs[i].head) = (at, 0.0);
        self.turn_to(scene, i, at);
        self.set(i, WONDERING, s, until);
    }

    fn informer_help(&mut self, i: usize) {
        self.emit_radio_bark(self.npcs[i].sprite, BARK_HELP, BARK_FLAGS_PLAIN);
    }

    /// Soldiers he thinks of (`0x4a5460`): conscious, free, not just being hit; also those inside houses [bin].
    fn callable(&self, scene: &Scene, j: usize) -> bool {
        let o = &self.npcs[j];
        self.able_indoors(scene, j)
            && o.sub != UNDER_NET
            && (matches!(o.main, DEFAULT..=SEEKING) || o.main == ATTACKING && !(0xa9..=0xab).contains(&o.sub))
    }

    /// `FUN_0040e290`: choose a soldier and run to him; false when there is none, or one who fights is near.
    fn run_to_soldier(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let me = self.point3(scene, self.npcs[i].sprite);
        let mut men: Vec<(f32, usize)> = Vec::new();
        for j in (0..self.npcs.len()).filter(|&j| self.callable(scene, j)) {
            if self.npcs[j].main == ATTACKING && self.patrol_sees(scene, i, j) {
                return false;
            }
            if self.npcs[j].main == DEFAULT {
                let p = self.point3(scene, self.npcs[j].sprite);
                let far = if self.layer(scene, j) == self.layer(scene, i) { 0.0 } else { OTHER_LAYER };
                men.push((perception::dist3(me, p) + far, j));
            }
        }
        men.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, j) in men {
            if !self.run_after(scene, i, j) {
                continue;
            }
            self.errand(i, tick).link = Some(j);
            self.set(i, SEEKING, CIVILIAN_RUNNING_TO_SOLDIER, u64::MAX);
            self.informer_help(i);
            return true;
        }
        false
    }

    fn run_after(&mut self, scene: &mut Scene, i: usize, j: usize) -> bool {
        let sp = &scene.sprites[self.npcs[j].sprite];
        let layer = layer_of(sp);
        let house = sp.motion.as_deref().filter(|m| m.climb.inside).and_then(|m| m.area);
        self.go_into(scene, i, self.pos(scene, j), layer, house, true)
    }

    /// CALL-ALERT 0x22 from civilian `i` to soldier `j` (`FUN_0042c9c0`): whether he listens.
    fn call_soldier(&mut self, scene: &mut Scene, i: usize, j: usize, tick: u64) -> bool {
        let si = self.npcs[i].sprite;
        if !self.allow(j, Some(si), filter::event::CALL_ALERT) || self.npcs[j].main != DEFAULT {
            return false;
        }
        self.drop_task(scene, j, self.pos(scene, i));
        self.radio.insert(j, Radio { link: Some(i), since: tick, ..Radio::default() });
        let n = &mut self.npcs[j];
        (n.body, n.body_meter, n.head) = (None, 0.0, 0.0);
        self.attention.insert(j, attention::ORDERS);
        self.set(j, SEEKING, WAIT_FOR_ALERTING_CIVILIAN, tick + GROUP_WAIT_TICKS);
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
            GET_ALERTING_REPORT_FROM_CIVILIAN
        } else {
            GET_REPORT_FROM_CIVILIAN
        };
        self.set(j, SEEKING, next, tick + SOLDIER_LOOK_TICKS);
    }

    /// Soldier `j` stands waiting for a civilian's report.
    fn waits_for(&self, scene: &Scene, j: usize) -> bool {
        self.able_indoors(scene, j) && self.npcs[j].main == SEEKING && self.npcs[j].sub == WAIT_FOR_ALERTING_CIVILIAN
    }

    /// `(3, 0x8e)`: a soldier he meets or reaches is called.
    fn running_to_soldier(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let link = self.radio.get(&i).and_then(|r| r.link);
        // EVENT-SEES-SOLDIER: the nearest of those in his view cone.
        let me = self.pos(scene, i);
        let d = |&j: &usize| dist(self.pos(scene, j), me);
        let met = (0..self.npcs.len())
            .filter(|&j| self.callable(scene, j) && self.visibility(scene, i, self.npcs[j].sprite) > 0.0)
            .min_by(|a, b| d(a).total_cmp(&d(b)));
        if let Some(j) = met {
            if !self.call_soldier(scene, i, j, tick) {
                self.flee_from(scene, i, None, flee::RUNS, tick);
                return;
            }
            self.follow_soldier(i, j, tick);
            self.emit_radio_bark(self.npcs[i].sprite, BARK_CALL, BARK_FLAGS_PLAIN);
            self.run_after(scene, i, j);
            return;
        }
        if !self.informer_arrived(scene, i) {
            return;
        }
        self.halt(scene, i);
        let Some(j) = link.filter(|&j| self.npcs[j].main == DEFAULT && self.able_indoors(scene, j)) else {
            if !self.run_to_soldier(scene, i, tick) {
                self.drop_radio(scene, i);
            }
            return;
        };
        if dist(me, self.pos(scene, j)) > REPORT_DIST {
            // A way that leads nowhere nearer ends the errand [eng], or he would stand there for good.
            if !self.run_after(scene, i, j) || !self.moving(scene, i) {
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
        self.set(i, SEEKING, CIVILIAN_RUNNING_TO_SOLDIER_SEEN, tick + FOLLOW_TICKS);
    }

    fn start_report(&mut self, i: usize, tick: u64) {
        self.set(i, SEEKING, CIVILIAN_REPORT_START, tick + START_TICKS);
    }

    /// He stands, or is within 70 px of where he is running to (`FUN_00412cf0(…, 0x46, 1)`).
    fn informer_arrived(&self, scene: &Scene, i: usize) -> bool {
        !self.moving(scene, i) || self.npcs[i].goal.is_some_and(|g| dist(g, self.pos(scene, i)) <= REPORT_DIST)
    }

    /// The substates of this module in `behave`; true when handled.
    pub(super) fn behave_informer(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let Npc { sub: cur, role, until, sprite: si, last_seen: at, .. } = self.npcs[i];
        let ours = match cur {
            WATCHING_WHISTLING | CHILD_APPROACHING_WHISTLING | CHILD_APPROACHED_WHISTLING => {
                role == Role::Civilian
            }
            _ => matches!(
                cur,
                CIVILIAN_ENEMY_REACTIONTIME
                    | CIVILIAN_BODY_REACTIONTIME
                    | CIVILIAN_RUNNING_TO_SOLDIER..=GET_ALERTING_REPORT_FROM_CIVILIAN
                    | GET_ALERTING_REPORT_LOOK
            ),
        };
        if !ours {
            return false;
        }
        let timed_out = tick >= until;
        let link = self.radio.get(&i).and_then(|r| r.link);
        match cur {
            CIVILIAN_ENEMY_REACTIONTIME | CIVILIAN_BODY_REACTIONTIME if timed_out => {
                if !self.run_to_soldier(scene, i, tick) {
                    self.informer_help(i);
                    self.flee(scene, i, tick);
                }
            }
            WATCHING_WHISTLING if timed_out => {
                self.emit_radio_bark(si, BARK_CHILD_WHISTLE, BARK_FLAGS_PLAIN);
                self.set(i, WONDERING, CHILD_APPROACHING_WHISTLING, 0);
                if dist(self.pos(scene, i), at) > CHILD_WHISTLE_DIST {
                    self.go(scene, i, at, true);
                }
            }
            CHILD_APPROACHING_WHISTLING => {
                if !self.moving(scene, i) || dist(self.pos(scene, i), at) <= CHILD_WHISTLE_DIST {
                    self.halt(scene, i);
                    self.set(i, DEFAULT, CHILD_APPROACHED_WHISTLING, tick + CHILD_WHISTLE_WAIT_TICKS);
                }
            }
            CHILD_APPROACHED_WHISTLING if timed_out => self.resume(scene, i),
            CIVILIAN_RUNNING_TO_SOLDIER => self.running_to_soldier(scene, i, tick),
            CIVILIAN_RUNNING_TO_SOLDIER_SEEN => {
                let waits = link.is_some_and(|j| self.waits_for(scene, j));
                let arrived = self.informer_arrived(scene, i);
                if arrived {
                    self.halt(scene, i);
                }
                match (arrived, timed_out) {
                    (false, false) => {}
                    _ if !waits => self.drop_radio(scene, i),
                    (true, _) => self.start_report(i, tick),
                    _ => self.npcs[i].until = tick + FOLLOW_TICKS,
                }
            }
            CIVILIAN_REPORT_START if timed_out => {
                if let Some(j) = link {
                    self.tell_soldier(scene, i, j, tick);
                }
                self.emit_radio_bark(si, BARK_THERE, BARK_FLAGS_PLAIN);
                self.point_at(scene, i, at, CIVILIAN_REPORT_POINT, tick);
            }
            CIVILIAN_REPORT_POINT if timed_out => {
                if let Some(j) = link {
                    self.face_point(scene, i, self.pos(scene, j));
                }
                self.set(i, SEEKING, CIVILIAN_REPORT_END, tick + END_TICKS);
            }
            CIVILIAN_REPORT_END if timed_out => self.flee(scene, i, tick),
            WAIT_FOR_ALERTING_CIVILIAN if timed_out => {
                let comes = |c: &usize| {
                    let c = &self.npcs[*c];
                    (CIVILIAN_RUNNING_TO_SOLDIER_SEEN..=CIVILIAN_REPORT_END).contains(&c.sub)
                        && !scene.npc_disabled(c.sprite)
                };
                if let Some(c) = link.filter(comes) {
                    self.face_point(scene, i, self.pos(scene, c));
                    self.npcs[i].until = tick + GROUP_WAIT_TICKS;
                } else {
                    self.drop_radio(scene, i);
                }
            }
            GET_REPORT_FROM_CIVILIAN if timed_out => self.drop_radio(scene, i),
            GET_ALERTING_REPORT_FROM_CIVILIAN if timed_out => {
                self.face_point(scene, i, at);
                self.set(i, SEEKING, GET_ALERTING_REPORT_LOOK, tick + SOLDIER_LOOK_TICKS);
            }
            GET_ALERTING_REPORT_LOOK if timed_out => self.act_on_report(scene, i, tick),
            _ => {}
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
            (0, false) if self.report_to_officer(scene, i, r.pos, r.kind, None, tick) => return,
            (1, true) => (0.0, SEEK_FLAG_LOOK_DIRECTED | SEEK_FLAG_QUICK),
            (1, false) => {
                if !self.officer_call_group(scene, i, r.pos, r.kind, None, tick) {
                    self.resume(scene, i);
                }
                return;
            }
            _ => (SEARCH_RADIUS, SEEK_FLAG_LOOK_DIRECTED),
        };
        self.start_seek_search_with_flags(scene, i, r.pos, radius, flags, tick);
    }

    /// A civilian comes to (`0x40d0ac`): back to duty, the lists are emptied [bin].
    pub(super) fn civilian_out_cold(&mut self, scene: &Scene, i: usize) {
        self.radio.remove(&i);
        let n = &mut self.npcs[i];
        n.known.retain(|&k| scene.sprites.get(k).is_none_or(|s| s.kind != SpriteKind::Hero));
        n.meter = 0.0;
        if n.main != DEFAULT {
            // `step` sends a man in this state back to his route.
            (n.main, n.sub, n.lost, n.goal) = (DEFAULT, SCRIPT_DRIVEN, 0, None);
        }
    }
}
