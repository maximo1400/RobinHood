//! The decision a soldier takes before a fight (`FUN_004303e0`): does he dare to (`FUN_00432d30`), does he leave
//! the enemy to lesser men (`FUN_0044a090`), or keep his distance because enough others go for him
//! (`FUN_00442470`) [bin].

use super::main_state::{ATTACKING, DEFAULT};
use super::sub::{
    APPROACH_TO_OBSERVE, ATTACKING_REACTIONTIME, OBSERVE, OBSERVE_AND_MOVE, OFFICER_GIVING_ORDERS_WAITING, OVERVIEW,
    PROUD, PROUD_APPROACH, PROUD_OVERVIEW, PROUD_RETIRE, PROUD_RETIRE_TURN, RUNNING_TO_ENEMY, STEP_BACK, SWORDFIGHT,
};
use super::*;
use crate::anim::dir_vector;
use std::collections::BTreeMap;

/// `FUN_00430300` to the next decision (`0x42a668..0x42a691`) [bin].
const OVERVIEW_TICKS: u64 = 10;
/// Between two looks of a proud man, an observer's first, and his others (`0x431ae8`, `0x42aa49`, `0x443472`) [bin].
const PROUD_TICKS: u64 = 20;
const OBSERVE_TICKS: u64 = 50;
const OBSERVE_AGAIN_TICKS: u64 = 20;
/// Distances of a proud man: nearer he goes back to the second (at least the first), farther than the third he
/// comes up to the second (`0x4311b7`, `0x43120c`, `0x431986`, `0x4319cb`) [bin].
const PROUD_GAP: (f32, f32, f32) = (100.0, 150.0, 200.0);
/// An observer heeds whom he sees this near (`0x442584`, `0x4426d9`) [bin].
const OBSERVER_SIGHT: f32 = 500.0;
/// Slack of the ring he observes from, and his step along it (`0x442d5c`, `0x442eb2`, `0x4430e9`) [bin].
const RING_SLACK: f32 = 50.0;
const RING_STEP: f32 = 50.0;
/// Observers count within this, sideways (`0x44365a`) [bin].
const CROWD: f32 = 200.0;
/// So near he attacks anyway (`0x442adb`) [bin].
const TOO_NEAR: f32 = 30.0;
/// Distance a comrade already at that enemy adds for the choice of the next (`0x43d823..0x43d847`) [bin].
const SPREAD: f32 = 100.0;
const SPREAD_WIDE: f32 = 10_000.0;
/// What he shouts as he gives way (`0x432081..0x43209b`) [bin].
const BARKS_RETREAT: [u8; 2] = [0x2e, 0x0b];

/// Goes for his enemy or is at him (`0x432bdd`: also 0x9c, 0x9d, 0xa1, 0xa2, 0xac, 0xad, which the engine has as
/// parts of these).
fn at_enemy(sub: u8) -> bool {
    matches!(sub, RUNNING_TO_ENEMY | SWORDFIGHT | STEP_BACK)
}

/// `(x, y)` on the map with the foreshortening of y undone, and back.
fn flat(a: Vec2, b: Vec2) -> Vec2 {
    (b.0 - a.0, (b.1 - a.1) * Y_STRETCH)
}

fn step(from: Vec2, along: Vec2, len: f32) -> Vec2 {
    let l = along.0.hypot(along.1).max(0.001);
    (from.0 + along.0 / l * len, from.1 + along.1 / l * len / Y_STRETCH)
}

struct Situation {
    /// Enemies in sight, and those his fighting comrades have.
    enemies: Vec<usize>,
    /// Comrades (index) in sight who are awake.
    friends: Vec<usize>,
    /// Heroes among his friends.
    heroes: usize,
    /// Comrades at each enemy (human `+0x200`).
    attackers: BTreeMap<usize, u16>,
    /// Fighting comrades who are not at an enemy yet, but nearer to his than he is.
    closer: u16,
}

impl Ai {
    /// First half of `FUN_004303e0` (`0x43047d..0x430b2b`) [bin].
    fn situation(&self, scene: &Scene, i: usize) -> Situation {
        let si = self.npcs[i].sprite;
        let side = self.sheriff_side(scene, i);
        let able = |o: usize| !scene.sprites[o].hidden && !scene.is_down(o) && !scene.npc_disabled(o);
        let mut enemies: Vec<usize> = self.people(scene)
            .filter(|&o| self.side_of(scene, o) != side && able(o) && self.visibility(scene, i, o) > 0.0)
            .collect();
        let first = self.nearest_enemy(scene, i, &enemies, &BTreeMap::new(), 0.0);
        let friends: Vec<usize> = (0..self.npcs.len())
            .filter(|&j| {
                let o = &self.npcs[j];
                j != i && o.role != Role::Civilian && (DEFAULT..=ATTACKING).contains(&o.main) && !o.napping()
                    && self.side_of(scene, o.sprite) == side && able(o.sprite) && self.patrol_sees(scene, i, j)
            })
            .collect();
        let heroes = scene.actions.heroes.keys()
            .filter(|&&h| h != si && self.side_of(scene, h) == side && able(h) && self.sees_around(scene, i, h))
            .count();
        let mut attackers = BTreeMap::new();
        let mut closer = 0;
        for o in friends.iter().map(|&j| &self.npcs[j]).filter(|o| o.main == ATTACKING) {
            let Some(t) = o.target.filter(|&t| able(t)) else { continue };
            if !enemies.contains(&t) {
                enemies.push(t);
            }
            if at_enemy(o.sub) {
                *attackers.entry(t).or_insert(0) += 1;
            } else if first.is_some_and(|f| {
                let at = scene.feet_of(f);
                dist(scene.feet_of(o.sprite), at) < dist(self.pos(scene, i), at)
            }) {
                closer += 1;
            }
        }
        for &e in &enemies {
            if self.fights.iter().any(|f| f.0 == e || f.1 == e) {
                attackers.entry(e).or_insert(1); // `0x4309c6..0x4309e1`
            }
        }
        Situation { enemies, friends, heroes, attackers, closer }
    }

    fn people<'a>(&'a self, scene: &'a Scene) -> impl Iterator<Item = usize> + 'a {
        let npcs = self.npcs.iter().filter(|o| o.role != Role::Civilian).map(|o| o.sprite);
        scene.actions.heroes.keys().copied().chain(npcs)
    }

    /// `FUN_0043d780` with flag 4: the nearest enemy [bin].
    fn nearest_of_all(&self, scene: &Scene, i: usize, enemies: &[usize]) -> Option<usize> {
        let cost = |e: usize| dist(self.pos(scene, i), scene.feet_of(e));
        enemies.iter().copied().min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
    }

    /// `FUN_0043d780`: the nearest enemy he may attack, every comrade at him counting for `spread` px [bin].
    fn nearest_enemy(
        &self,
        scene: &Scene,
        i: usize,
        enemies: &[usize],
        attackers: &BTreeMap<usize, u16>,
        spread: f32,
    ) -> Option<usize> {
        let me = self.pos(scene, i);
        let cost = |e: usize| dist(me, scene.feet_of(e)) + spread * f32::from(attackers.get(&e).copied().unwrap_or(0));
        enemies.iter().copied().filter(|&e| self.may_attack(scene, i, e)).min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
    }

    /// `FUN_00432d30`: he has not the courage for this fight [bin]. Numbers, his wounds and, for an ordinary
    /// soldier, an officer at his side count against it; then he rolls.
    fn loses_heart(&mut self, scene: &Scene, i: usize, s: &Situation) -> bool {
        let si = self.npcs[i].sprite;
        let worth = |j: usize| 100 + i32::from(scene.soldier_worth(self.npcs[j].sprite));
        let own = worth(i) + s.friends.iter().map(|&j| worth(j)).sum::<i32>() + 100 * s.heroes as i32;
        let odds = 100 * own / (100 * s.enemies.len() as i32 + 1);
        let mut heart = if odds >= 100 { ((odds - 100) * 50 / 200 + 50).min(100) } else { ((odds - 20) * 50 / 80).max(0) };
        if let Some(n) = scene.actions.npcs.get(&si) {
            let (now, full) = (i32::from(n.health), i32::from(n.max_health));
            if now < full {
                heart = heart * now / full;
            }
        }
        if self.rank(scene, i) == 0 && s.friends.iter().any(|&j| self.rank(scene, j) == 1) {
            heart *= 30;
        }
        let courage = i32::from(scene.soldier_courage(si));
        heart < 50 - courage / 2 && i32::from(self.next_rand() % 100) > courage
    }

    /// `FUN_0044a090`: with weaker men around he does not soil his hands, unless the enemy comes to him [bin].
    fn too_proud(&self, scene: &Scene, i: usize, s: &Situation) -> bool {
        let si = self.npcs[i].sprite;
        let worth = scene.soldier_worth(si);
        let lesser = |&&j: &&usize| scene.soldier_worth(self.npcs[j].sprite) < worth;
        if worth == 0 || !s.friends.iter().any(|j| lesser(&j)) {
            return false;
        }
        let Some(t) = self.nearest_enemy(scene, i, &s.enemies, &s.attackers, SPREAD_WIDE) else { return false };
        let fought = self.fights.iter().any(|f| f.0 == t || f.1 == t);
        let reach = scene.sword_of(si).map_or(CONTACT, |p| f32::from(p.dist[2]));
        if !fought && dist(self.pos(scene, i), scene.feet_of(t)) <= reach {
            return false;
        }
        fought
            || matches!(self.npcs[i].sub, ATTACKING_REACTIONTIME | OFFICER_GIVING_ORDERS_WAITING)
            || s.friends.iter().filter(lesser).any(|&j| match self.npcs[j].sub {
                x if at_enemy(x) => self.npcs[j].target == Some(t),
                APPROACH_TO_OBSERVE | OBSERVE | OBSERVE_AND_MOVE => self.sees_before_or_near(scene, j, t),
                _ => false,
            })
    }

    fn take_target(&mut self, scene: &Scene, i: usize, t: usize) {
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.contact) = (Some(t), scene.feet_of(t), 0, false);
    }

    /// `FUN_004303e0` without the tactics nobody ever sets (`+0x32c`, `+0x338`, `+0x350`, `+0x351` stay zero) [bin].
    pub(super) fn decide(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        let s = self.situation(scene, i);
        let Some(near) = self.nearest_of_all(scene, i, &s.enemies) else {
            // Nobody left: the chase takes up the search (`0x432455`).
            self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
            self.npcs[i].next_repath = 0;
            self.chase(scene, i, tick);
            return;
        };
        let trainer = scene.actions.invulnerable.contains(&self.npcs[i].sprite);
        if !trainer && self.loses_heart(scene, i, &s) {
            self.give_way(scene, i, near, &s, tick);
            return;
        }
        if !self.npcs[i].ranged {
            if self.give_combat_orders(scene, i, scene.feet_of(near), tick) {
                return;
            }
            if self.too_proud(scene, i, &s) {
                self.stand_aside(scene, i, near, tick);
                return;
            }
            // Code 5 (`0x430f46..0x430faf`).
            let si = self.npcs[i].sprite;
            let courage = f32::from(scene.soldier_courage(si));
            let worth = scene.soldier_worth(si);
            let enough = (courage * 0.045 + 1.0) * s.enemies.len() as f32;
            if self.sheriff_side(scene, i)
                && !s.friends.iter().any(|&j| scene.soldier_worth(self.npcs[j].sprite) < worth)
                && enough <= f32::from(s.closer)
            {
                self.hang_back(scene, i, near, tick);
                return;
            }
        }
        match self.nearest_enemy(scene, i, &s.enemies, &s.attackers, SPREAD) {
            Some(t) => self.go_for(scene, i, t, heroes, tick),
            None => self.hang_back(scene, i, near, tick), // `0x4310b6`
        }
    }

    /// Code 5 (`0x431b5d..0x431c8c`, `0x432358`) [bin].
    fn hang_back(&mut self, scene: &mut Scene, i: usize, t: usize, tick: u64) {
        self.take_target(scene, i, t);
        let at = scene.feet_of(t);
        self.set(i, ATTACKING, APPROACH_TO_OBSERVE, tick + OBSERVE_TICKS);
        if !self.go_to(scene, i, at, layer_of(&scene.sprites[t]), false) && !self.run_to_limit(scene, i, t) {
            self.turn_to(scene, i, at);
        }
    }

    /// `FUN_00432f80`: a charge, else on foot [bin].
    fn go_for(&mut self, scene: &mut Scene, i: usize, t: usize, heroes: &[HeroStimulus], tick: u64) {
        if self.npcs[i].target != Some(t) {
            self.take_target(scene, i, t);
        }
        if !self.start_charge(scene, i, heroes, tick) {
            self.set(i, ATTACKING, RUNNING_TO_ENEMY, u64::MAX);
            self.npcs[i].next_repath = 0;
            self.chase(scene, i, tick);
        }
    }

    /// Codes 3, 8 and 0xc (`0x43210b`, `0x431682`, `0x431586`) [bin]: an ordinary soldier runs once for an officer, if
    /// there is one and nobody else is on his way, an officer to a house full of soldiers; the rest flee.
    fn give_way(&mut self, scene: &mut Scene, i: usize, from: usize, s: &Situation, tick: u64) {
        let (si, at) = (self.npcs[i].sprite, scene.feet_of(from));
        self.take_target(scene, i, from);
        let bark = BARKS_RETREAT[usize::from(self.next_rand() & 1)];
        let hero_there = s.enemies.iter().any(|e| scene.actions.heroes.contains_key(e));
        if self.rank(scene, i) == 0 && hero_there && self.npcs[i].idle_ticks & GAVE_ORDERS == 0 {
            self.npcs[i].idle_ticks |= GAVE_ORDERS;
            let reporting = s.friends.iter().any(|&j| self.npcs[j].sub == radio::RUNNING_TO_OFFICER);
            if !reporting
                && self.sheriff_side(scene, i)
                && self.report_to_officer(scene, i, at, radio::REPORT_ENEMY, None, tick)
            {
                self.npcs[i].target = None;
                self.emit_radio_bark(si, bark, 0);
                return;
            }
        }
        if self.rank(scene, i) == 1 && hero_there && self.npcs[i].idle_ticks & GAVE_ORDERS == 0 {
            self.npcs[i].idle_ticks |= GAVE_ORDERS;
            if self.run_for_house_guards(scene, i) {
                self.emit_radio_bark(si, bark, 0);
                return;
            }
        }
        if self.is_forest_merry_man(scene, i) && self.start_leave_map(scene, i, tick) {
            return;
        }
        self.emit_radio_bark(si, bark, 0);
        self.flee_from(scene, i, Some(at), flee::RUNS, tick);
    }

    /// An archer decides anew after each shot and each look at an enemy out of range (`0x42b01e`, `0x42af18`)
    /// [bin]. True when he gives way.
    pub(super) fn archer_loses_heart(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        let s = self.situation(scene, i);
        let Some(near) = self.nearest_of_all(scene, i, &s.enemies) else { return false };
        let lost = self.loses_heart(scene, i, &s);
        if lost {
            self.give_way(scene, i, near, &s, tick);
        }
        lost
    }

    /// Code 0xf (`0x4310ee..0x431af0`) [bin].
    fn stand_aside(&mut self, scene: &mut Scene, i: usize, t: usize, tick: u64) {
        self.take_target(scene, i, t);
        let (me, at) = (self.pos(scene, i), scene.feet_of(t));
        let v = flat(me, at);
        let gap = v.0.hypot(v.1);
        let (near, keep, far) = PROUD_GAP;
        if gap < near {
            let room = self.room_from(scene, i, at, keep, near).filter(|&to| self.go_direct(scene, i, to, false));
            if room.is_some() {
                self.set(i, ATTACKING, PROUD_RETIRE, u64::MAX);
            } else {
                self.go_for(scene, i, t, &[], tick); // `0x431219`
            }
            return;
        }
        if gap > far && self.go_to(scene, i, at, layer_of(&scene.sprites[t]), false) {
            self.set(i, ATTACKING, PROUD_APPROACH, u64::MAX);
            return;
        }
        self.turn_to(scene, i, at);
        self.set(i, ATTACKING, PROUD, tick + PROUD_TICKS);
    }

    /// `FUN_00430300(0)`: he looks for another enemy [bin].
    pub(super) fn look_for_another(&mut self, i: usize, tick: u64) {
        self.set(i, ATTACKING, OVERVIEW, tick + OVERVIEW_TICKS);
    }

    /// Decides at once if he sees his enemy (`0x42beb5..0x42bec8`) [bin].
    fn decide_in_sight(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        if self.npcs[i].target.is_some_and(|t| self.sees_before_or_near(scene, i, t)) {
            self.decide(scene, i, heroes, tick);
        } else {
            self.look_for_another(i, tick);
        }
    }

    /// Those who watch a fight.
    pub(super) fn behave_aside(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        let Npc { sub, until, target, .. } = self.npcs[i];
        let (timed_out, arrived) = (tick >= until, !self.moving(scene, i));
        let at = target.map(|t| scene.feet_of(t));
        let gap = at.map_or(0.0, |at| {
            let v = flat(self.pos(scene, i), at);
            v.0.hypot(v.1)
        });
        match sub {
            // One time in 16 he looks to both sides instead (`0x42a797..0x42a7c8`), then turns back and waits 5 ticks more
            // (`0x42a848`) [bin].
            PROUD if timed_out => {
                let until = if self.next_rand() & 15 == 0 { self.glance(scene, i, true, false, tick) } else { tick + PROUD_TICKS };
                self.set(i, ATTACKING, PROUD_OVERVIEW, until);
            }
            PROUD_OVERVIEW if until == 0 => {
                self.npcs[i].head = 0.0;
                if let Some(at) = at {
                    self.turn_to(scene, i, at);
                }
                self.npcs[i].until = tick + 5;
            }
            OVERVIEW | PROUD_OVERVIEW if timed_out => self.decide(scene, i, heroes, tick),
            PROUD_RETIRE if arrived => {
                if let Some(at) = at {
                    self.turn_to(scene, i, at);
                }
                self.set(i, ATTACKING, PROUD_RETIRE_TURN, u64::MAX);
            }
            PROUD_RETIRE_TURN if self.turn_left(scene, i) == 0 => self.decide_in_sight(scene, i, heroes, tick),
            PROUD_APPROACH if arrived || gap <= PROUD_GAP.1 => {
                self.halt(scene, i);
                self.decide_in_sight(scene, i, heroes, tick);
            }
            APPROACH_TO_OBSERVE if timed_out => {
                if let Some(at) = at {
                    self.turn_to(scene, i, at);
                }
                self.set(i, ATTACKING, OBSERVE, tick + OBSERVE_TICKS);
            }
            APPROACH_TO_OBSERVE if !arrived && gap <= self.ring(scene, i) => self.halt(scene, i),
            OBSERVE if timed_out => self.observe(scene, i, heroes, tick),
            OBSERVE_AND_MOVE if arrived => self.observe(scene, i, heroes, tick),
            _ => {}
        }
    }

    /// How far he keeps: 200 px without courage, 100 with all of it (`0x442bc0`, `0x431c01`) [bin].
    fn ring(&self, scene: &Scene, i: usize) -> f32 {
        200.0 - f32::from(scene.soldier_courage(self.npcs[i].sprite).min(100))
    }

    /// `FUN_00442470`: he waits for his chance [bin]. The morale test in there has no effect, every way out of the
    /// function sets another state (`0x44293a`).
    pub(super) fn observe(&mut self, scene: &mut Scene, i: usize, heroes: &[HeroStimulus], tick: u64) {
        if self.try_shield(scene, i, tick) {
            return;
        }
        let si = self.npcs[i].sprite;
        let (me, side) = (self.pos(scene, i), self.sheriff_side(scene, i));
        let enemies: Vec<usize> = self.people(scene)
            .filter(|&o| {
                self.side_of(scene, o) != side && !scene.is_down(o) && !scene.npc_disabled(o)
                    && dist(me, scene.feet_of(o)) < OBSERVER_SIGHT && self.sees_before_or_near(scene, i, o)
            })
            .collect();
        let mates: Vec<&Npc> = self.npcs.iter()
            .filter(|o| {
                o.sprite != si && o.main == ATTACKING && o.role != Role::Civilian && self.side_of(scene, o.sprite) == side
                    && !scene.npc_disabled(o.sprite) && dist(me, scene.feet_of(o.sprite)) < OBSERVER_SIGHT
            })
            .collect();
        let mut attackers = BTreeMap::new();
        for o in mates.iter().filter(|o| at_enemy(o.sub)) {
            *attackers.entry(o.target.unwrap_or(usize::MAX)).or_insert(0) += 1;
        }
        let Some(t) = self.nearest_enemy(scene, i, &enemies, &attackers, SPREAD_WIDE) else {
            self.look_for_another(i, tick);
            return;
        };
        let at = scene.feet_of(t);
        let to_him = flat(me, at);
        let gap = to_him.0.hypot(to_him.1);
        let ahead = dir_vector(facing(&scene.sprites[t]));
        let looks_away = ahead.0 * to_him.0 + ahead.1 * Y_STRETCH * to_him.1 > 0.0;
        let first = match self.npc_of(t) {
            Some(_) => self.fights.iter().find(|f| f.0 == t || f.1 == t).map(|f| if f.0 == t { f.1 } else { f.0 }),
            None => self.first_opponent(scene, t),
        };
        let pressed = |g: usize| self.fights.iter().filter(|f| f.0 == g || f.1 == g).count() >= 3;
        let chance = looks_away || first.is_none_or(pressed) || gap < TOO_NEAR;
        let someone_runs = mates.iter().any(|o| o.target == Some(t) && o.sub == RUNNING_TO_ENEMY);
        // Observers beside him push him to the other side (`FUN_00443500`).
        let f = dir_vector(facing(&scene.sprites[si]));
        let f = (f.0, f.1 * Y_STRETCH);
        let crowd: f32 = mates.iter()
            .filter(|o| matches!(o.sub, OBSERVE | OBSERVE_AND_MOVE | BOW_SHOOTING..=0xb4 | PROTECTING_WITH_SHIELD..=0xbc))
            .map(|o| {
                let v = flat(me, scene.feet_of(o.sprite));
                let side = v.0 * f.1 - v.1 * f.0;
                if side.abs() > CROWD { 0.0 } else if side > 0.0 { CROWD - side } else { -CROWD - side }
            })
            .sum();
        if chance && !someone_runs {
            self.go_for(scene, i, t, heroes, tick);
            return;
        }
        self.take_target(scene, i, t);
        // The ring lies around the enemy, or his opponent if that one is nearer.
        let (mut centre, mut gap) = (at, gap);
        if let Some(o) = first.filter(|&o| o != si) {
            let v = flat(me, scene.feet_of(o));
            if v.0.hypot(v.1) < gap {
                (centre, gap) = (scene.feet_of(o), v.0.hypot(v.1));
            }
        }
        let ring = self.ring(scene, i);
        let line = |a: Vec2, b: Vec2| {
            scene.nav.as_ref().zip(scene.sprites[si].motion.as_deref().and_then(|m| m.area))
                .is_some_and(|(nav, a0)| nav.areas[a0].segment_free(a, b, nav.half))
        };
        let inward = flat(me, centre);
        let mut to = None;
        if gap < ring - RING_SLACK {
            to = Some(step(me, (-inward.0, -inward.1), ring - gap)).filter(|&p| line(me, p));
        } else if gap > ring + RING_SLACK {
            to = Some(step(me, inward, gap - ring)).filter(|&p| line(me, p));
        }
        if to.is_none() && self.next_rand() & 1 == 0 {
            let right = crowd > 0.0;
            to = [right, !right].into_iter()
                .map(|r| if r { (-inward.1, inward.0) } else { (inward.1, -inward.0) })
                .map(|side| step(me, side, RING_STEP))
                .find(|&p| line(me, p) && line(me, centre) && line(p, centre));
        }
        if to.is_some_and(|p| self.go_direct(scene, i, p, false)) {
            self.set(i, ATTACKING, OBSERVE_AND_MOVE, u64::MAX);
        } else {
            self.turn_to(scene, i, at);
            self.set(i, ATTACKING, OBSERVE, tick + OBSERVE_AGAIN_TICKS);
        }
    }
}
