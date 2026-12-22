//! Where a soldier stands in a fight with more than two men (`FUN_00441650`), one decision in three [bin].

use super::sub::SWORDFIGHT;
use super::*;
use crate::actions::sword;
use crate::anim::dir_vector;
use std::collections::BTreeMap;

/// Comrades count within this distance (`0x43e042`) [bin].
const COMRADES: f32 = 500.0;
/// He goes no farther than this (`0x4407fb`), and no nearer than these to an enemy (`0x440908`) and a comrade
/// (`0x440b21`) [bin].
const FARTHEST: f32 = 200.0;
const OFF_ENEMY: f32 = 20.0;
const OFF_COMRADE: f32 = 10.0;
/// Place in the battle line beside a comrade (`0x43fd53`) [bin].
const LINE_GAP: f32 = 30.0;
const LINE_BONUS: i32 = 500;
/// Behind his victim: from intelligence 71 on (`0x440fba`) [bin].
const BEHIND: (u16, i32) = (70, 5000);

/// One of the places he weighs (record of `0x40` bytes).
#[derive(Clone, Copy)]
struct Place {
    at: Vec2,
    foe: usize,
    moved: bool,
    bonus: i32,
    /// Left and right neighbour in the battle line (`+0x34`, `+0x38`).
    beside: [Option<usize>; 2],
}

/// A place in the battle line, the way the line looks, and the guards on his left and right.
type LinePlace = (Vec2, Vec2, [Option<usize>; 2]);

/// `(x, y)` on the map with the foreshortening of y undone.
fn flat(v: Vec2) -> Vec2 {
    (v.0, v.1 * Y_STRETCH)
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

fn sub2(a: Vec2, b: Vec2) -> Vec2 {
    (a.0 - b.0, a.1 - b.1)
}

impl Ai {
    /// He takes the best place there is against the enemies in sight. True if that is his decision.
    pub(super) fn take_position(&mut self, scene: &mut Scene, i: usize, h: usize, tick: u64) -> bool {
        let si = self.npcs[i].sprite;
        let foes = self.enemies_around(scene, i);
        let mates = self.comrades(scene, i);
        let fighting = foes.iter().filter(|&&f| self.fights.iter().any(|p| p.0 == f || p.1 == f)).count();
        // `0x43e485..0x43e4a6`
        if mates.is_empty() && fighting == 1 || self.next_rand() % 3 != 0 {
            return false;
        }
        let Some(best) = self.best_place(scene, i, h, &foes, &mates) else { return false };
        (0..2).for_each(|side| self.stand_beside(i, side, best.beside[side])); // `0x441bd5..0x441bf9`
        if best.foe == h && !best.moved {
            return false;
        }
        if best.foe != h {
            let n = &mut self.npcs[i];
            (n.target, n.last_seen, n.lost, n.contact) = (Some(best.foe), scene.feet_of(best.foe), 0, false);
            self.fights.retain(|&p| p != (h, si));
            self.fights.insert((best.foe, si));
        }
        if best.moved && self.go_direct(scene, i, best.at, false) {
            self.npcs[i].placing = if best.foe == h { TO_PLACE } else { TO_NEW_FOE };
        }
        self.npcs[i].next_act = tick + SWORDFIGHT_INTERVAL_TICKS;
        true
    }

    /// Who stands sword in hand, with his first opponent (`+0x264`).
    pub(crate) fn sword_pairs(&self, scene: &Scene) -> BTreeMap<usize, usize> {
        let npcs = self.npcs.iter().filter(|n| n.main == ATTACKING && n.sub == SWORDFIGHT);
        npcs.filter_map(|n| Some((n.sprite, n.target.filter(|&t| !scene.is_down(t))?)))
            .chain(scene.actions.heroes.keys().filter_map(|&h| Some((h, self.first_opponent(scene, h)?))))
            .collect()
    }

    /// Who may move sword in hand, and his enemy.
    pub(crate) fn facing_walks(&self) -> impl Iterator<Item = (usize, usize)> {
        self.npcs.iter()
            .filter(|n| n.main == ATTACKING && matches!(n.sub, SWORDFIGHT | super::sub::STEP_BACK | super::sub::OBSERVE_AND_MOVE))
            .filter_map(|n| n.target.map(|t| (n.sprite, t)))
    }

    /// Living enemies he can see, whichever way he looks (`0x43e131..0x43e1fb`) [bin].
    fn enemies_around(&self, scene: &Scene, i: usize) -> Vec<usize> {
        let side = self.sheriff_side(scene, i);
        let npcs = self.npcs.iter().filter(|o| o.role != Role::Civilian).map(|o| o.sprite);
        let all = scene.actions.heroes.keys().copied().chain(npcs);
        all.filter(|&o| {
            self.side_of(scene, o) != side && !scene.sprites[o].hidden && !scene.is_down(o) && self.sees_around(scene, i, o)
        })
        .collect()
    }

    /// The other fighters of his side within 500 px (`0x43dfde..0x43e079`) [bin].
    fn comrades(&self, scene: &Scene, i: usize) -> Vec<usize> {
        let side = self.sheriff_side(scene, i);
        let at = self.pos(scene, i);
        let near = |o: &&Npc| {
            o.sprite != self.npcs[i].sprite
                && o.role != Role::Civilian
                && self.side_of(scene, o.sprite) == side
                && !scene.sprites[o.sprite].hidden
                && !scene.npc_disabled(o.sprite)
                && { let d = flat(sub2(scene.feet_of(o.sprite), at)); d.0.hypot(d.1) < COMRADES }
        };
        self.npcs.iter().filter(near).map(|o| o.sprite).collect()
    }

    fn best_place(&self, scene: &Scene, i: usize, h: usize, foes: &[usize], mates: &[usize]) -> Option<Place> {
        let si = self.npcs[i].sprite;
        let m = scene.sprites[si].motion.as_deref()?;
        let (nav, me) = (scene.nav.as_ref()?, m.pos);
        let area = &nav.areas[m.area?];
        let sword = scene.sword_of(si)?;
        let free = |p: Vec2| area.segment_free(me, p, nav.half);
        let own = Place { at: me, foe: h, moved: false, bonus: 0, beside: [None; 2] };
        let mut places = vec![own];
        let line = self.line_place(scene, i, mates);
        if let Some((at, ahead, beside)) = line.filter(|l| free(l.0)) {
            // `FUN_00440040`
            let moved = dist(at, me) > 3.0;
            places.extend(foes.iter().copied().filter(|&f| {
                let v = sub2(scene.feet_of(f), at);
                v.0.hypot(v.1) < f32::from(sword.dist[3]) && dot(ahead, flat(v)) > 0.0
            }).map(|foe| Place { at, foe, moved, bonus: LINE_BONUS, beside }));
        }
        if line.is_none() {
            // `FUN_0043ec80`: a ring of 16 places, but only his own place against another opponent of his.
            // Across a low jump there is one place for him (`0x43ed8f..0x43f0c5`).
            let across = self.strike_line(scene, si, h).is_some();
            for &foe in foes {
                if foe != h && self.fights.contains(&(foe, si)) {
                    places.push(Place { foe, ..own });
                    continue;
                }
                if across && let Some(at) = self.strike_line(scene, si, foe) {
                    places.push(Place { at, foe, moved: dist(at, me) > 3.0, ..own });
                    continue;
                }
                let c = scene.feet_of(foe);
                for s in (0..16).filter(|&s| s != facing(&scene.sprites[si])) {
                    let u = dir_vector(s);
                    let r = f32::from(sword.dist[1]);
                    let at = (c.0 - u.0 * r, c.1 - u.1 * r);
                    if free(at) {
                        places.push(Place { at, foe, moved: true, ..own });
                    }
                }
            }
        }
        // `FUN_004406d0`: he does not leave a man whom nobody else holds.
        let held = self.fights.iter().filter(|p| p.0 == h).count() > 1;
        let fit = |p: &Place| -> Option<i32> {
            if !held && p.foe != h || dist(p.at, me) > FARTHEST || p.moved && !self.may_attack(scene, i, p.foe) {
                return None;
            }
            let mut bonus = p.bonus;
            for &f in foes {
                let d = dist(scene.feet_of(f), p.at);
                if d < OFF_ENEMY {
                    return None;
                }
                if f != p.foe && scene.sword_of(f).is_some_and(|w| d < f32::from(w.dist[2])) {
                    bonus -= 20;
                }
            }
            mates.iter().all(|&c| dist(scene.feet_of(c), p.at) >= OFF_COMRADE).then_some(bonus)
        };
        let unheld: Vec<usize> = foes.iter().copied().filter(|&f| !self.fights.iter().any(|p| p.0 == f && p.1 != si)).collect();
        // `FUN_004411a0`; what the comrades and enemies are worth is the same for every place.
        let mut best: Option<(i32, Place)> = None;
        for (k, p) in places.into_iter().enumerate() {
            let bonus = match fit(&p) {
                Some(b) => b,
                None if k == 0 => p.bonus - 1000,
                None => continue,
            };
            let walk = if p.moved { 0.1 * dist(p.at, me) } else { 0.0 };
            let value = ((self.place_value(scene, i, &p) + bonus) as f32 - walk) as i32;
            let score = 3 * value - 2000 * unheld.iter().filter(|&&f| f != p.foe).count() as i32;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, p));
            }
        }
        best.map(|b| b.1)
    }

    /// Mean worth of his nine blows from there, more behind the enemy's back (`FUN_00440cf0`) [bin].
    fn place_value(&self, scene: &Scene, i: usize, p: &Place) -> i32 {
        let si = self.npcs[i].sprite;
        let (Some(ap), Some(vp)) = (scene.sword_of(si), scene.sword_of(p.foe)) else { return 0 };
        let c = scene.feet_of(p.foe);
        let v = flat(sub2(c, p.at));
        let d2 = dot(v, v);
        if f32::from(ap.dist[2]).powi(2) < d2 {
            return 0;
        }
        let me = self.pos(scene, i);
        let from = dir_from_vector(me.0 - c.0, me.1 - c.1);
        let mut sum = 0;
        for k in 0..9 {
            let (lo, hi) = ap.reach(k);
            if lo * lo < d2 && d2 < hi * hi {
                let damage = i32::from(sword::strike_damage(ap, k, scene.strike_skill(si)));
                let parry = i32::from(vp.parry_chance(from, facing(&scene.sprites[p.foe]), ap.side(k), false));
                let ko = i32::from(ap.strikes[k].ko) * (100 - i32::from(vp.ko_resist)) / 100;
                sum += damage * (100 - parry) / 100 + ko;
            }
        }
        // Who fights him turns with him (`0x44126e..0x4412c1`).
        let watched = match self.npc_of(p.foe) {
            Some(j) => self.npcs[j].target == Some(si),
            None => self.first_opponent(scene, p.foe) == Some(si),
        };
        let behind = !watched && dot(flat(dir_vector(facing(&scene.sprites[p.foe]))), v) > 0.0;
        sum / 9 + if behind && scene.soldier_intel(si) > BEHIND.0 { BEHIND.1 } else { 0 }
    }

    /// The guards' battle line (`0x4404a1..0x44051a`): between the nearest guards who look the same way, or 30 px
    /// beside one. The place, the way the line looks and the two guards [bin].
    pub(super) fn line_place(&self, scene: &Scene, i: usize, mates: &[usize]) -> Option<LinePlace> {
        let si = self.npcs[i].sprite;
        let guard = |s: usize| scene.actions.line_guards.contains(&s);
        if !guard(si) || self.rank(scene, i) != 0 || mates.len() < 2 {
            return None;
        }
        let me = self.pos(scene, i);
        let ahead = |s: usize| flat(dir_vector(facing(&scene.sprites[s])));
        let mine = ahead(si);
        let right_of = |f: Vec2| (-f.1, f.0);
        // `FUN_0043f340`, `FUN_0043f540`: ordinary soldiers of any kind; the neighbour he has comes first
        // (`0x43f74e..0x43f773`, `0x43f8df..0x43f8f9`).
        let fits = |c: usize, on_right: bool| {
            self.npc_of(c).is_some_and(|j| self.rank(scene, j) == 0) && !scene.is_down(c) && dot(mine, ahead(c)) >= 0.0
                && (dot(right_of(mine), flat(sub2(scene.feet_of(c), me))) >= 0.0) == on_right
        };
        let nearest = |on_right: bool| {
            if let Some(c) = self.npcs[i].beside[usize::from(on_right)].filter(|&c| fits(c, on_right)) {
                return Some(c);
            }
            mates.iter().copied()
                .filter(|&c| fits(c, on_right))
                .min_by(|&a, &b| dist(scene.feet_of(a), me).total_cmp(&dist(scene.feet_of(b), me)))
        };
        let layer = |s: usize| layer_of(&scene.sprites[s]);
        let beside_him = |c, side: f32| if side > 0.0 { [Some(c), None] } else { [None, Some(c)] };
        let beside = |c: usize, side: f32| {
            let r = right_of(ahead(c));
            let p = scene.feet_of(c);
            (layer(c) == layer(si))
                .then(|| ((p.0 + side * LINE_GAP * r.0, p.1 + side * LINE_GAP * r.1 / Y_STRETCH), ahead(c), beside_him(c, side)))
        };
        match (nearest(false), nearest(true)) {
            (Some(l), Some(r)) if layer(l) == layer(si) && layer(r) == layer(si) => {
                let (a, b) = (scene.feet_of(l), scene.feet_of(r));
                let along = flat(sub2(b, a));
                Some((((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0), (along.1, -along.0), [Some(l), Some(r)]))
            }
            (Some(_), Some(_)) | (None, None) => None,
            (Some(l), None) => beside(l, 1.0),
            (None, Some(r)) => beside(r, -1.0),
        }
    }

    /// `0x4a55b0`, `0x4a5610` [bin]: `other` becomes his neighbour on the left (0) or right (1), and he that one's.
    pub(super) fn stand_beside(&mut self, i: usize, side: usize, other: Option<usize>) {
        let si = self.npcs[i].sprite;
        if let Some(j) = self.npcs[i].beside[side].and_then(|o| self.npc_of(o)) {
            self.npcs[j].beside[1 - side] = None;
        }
        self.npcs[i].beside[side] = other;
        if let Some(j) = other.and_then(|o| self.npc_of(o)) {
            if let Some(k) = self.npcs[j].beside[1 - side].and_then(|o| self.npc_of(o)) {
                self.npcs[k].beside[side] = None;
            }
            self.npcs[j].beside[1 - side] = Some(si);
        }
    }

    /// Whoever begins or ends a fight stands in no line (`0x42feed`, `0x42cf5d`) [bin].
    pub(super) fn leave_line(&mut self, i: usize) {
        (0..2).for_each(|side| self.stand_beside(i, side, None));
    }

    /// On his way to a place in the fight (`(4, 0xac)`, `(4, 0xad)`). At its end he decides at once, unless he
    /// went for another enemy (`0x42ab62..0x42abc6`) [bin].
    pub(super) fn placing(&mut self, scene: &Scene, i: usize, tick: u64) -> bool {
        if self.npcs[i].placing == 0 {
            return false;
        }
        if self.npcs[i].goal.is_some() && self.moving(scene, i) {
            return true;
        }
        let n = &mut self.npcs[i];
        let wait = if n.placing == TO_NEW_FOE { SWORDFIGHT_INTERVAL_TICKS } else { 0 };
        (n.goal, n.placing, n.next_act) = (None, 0, tick + wait);
        false
    }

    /// Event 0x39: his reaction to a blow is over, he breaks off what he does and decides anew (`0x42dfaf`) [bin].
    pub(super) fn recovered(&mut self, i: usize, tick: u64) {
        let n = &mut self.npcs[i];
        if n.main == ATTACKING && n.sub == SWORDFIGHT && !n.script_locked() {
            n.next_act = tick;
        }
    }
}

/// [`Npc::placing`]: walking to a place against the same enemy, `(4, 0xad)`, or against another, `(4, 0xac)`.
const TO_PLACE: u8 = 1;
const TO_NEW_FOE: u8 = 2;
