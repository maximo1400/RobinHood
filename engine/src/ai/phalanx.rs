//! Soldier shields and the phalanx: attack substates 0xb7–0xbc (`notes/ai.md`, "Round 33") [bin].
//!
//! A shield soldier raises his shield against archers (`FUN_00447070`), joins the nearest line if he can
//! (`FUN_004477c0`), and covers an archer behind him (`FUN_004303e0` code 0xe). The head of a line leads it
//! (`FUN_00447e50`).
//!
//! [inf]: who bears a shield (the profile byte `+0x17` is not parsed), the period of the decision while running to
//! an enemy (the game decides on AI events), the sides of the line's rotation, a line splits where a member leaves
//! it, and a 0xbc member without any target breaks it.

use super::*;
use crate::actions::shield::SHIELD_RAISE;
use crate::actions::sword::HitPosture;
use anyhow::Result;
use std::collections::BTreeSet;

/// An enemy closer than this breaks the line (`FUN_00447070`, `FUN_00447e50`) [bin].
const SHIELD_MIN_FOE: f32 = 100.0;
/// A hero in the bow stance at least this far away (`FUN_00447070`) [bin].
const SHIELD_BOW_MIN: f32 = 150.0;
/// Radius of the cover count and the bearer search (`FUN_00449170`, `FUN_004474e0`) [bin].
const COVER_RADIUS: f32 = 500.0;
/// Gap between two members of a line, and the step of an advancing one [bin].
const LINE_GAP: f32 = 25.0;
const ADVANCE_STEP: f32 = 70.0;
/// Archer's cover point behind the bearer (`FUN_00447640`); this close to it he shoots (`FUN_004303e0`) [bin].
pub const ARCHER_BEHIND: f32 = 30.0;
pub const ARCHER_SLACK: f32 = 25.0;
/// 0xb8 closes to this distance (`FUN_00412cf0(…, 0x4b, 1)`) [bin].
const ADVANCE_REACH: f32 = 75.0;
/// Barks: shield up against a bow, join a line, archer to cover [bin].
const BARK_SHIELD: u8 = 0x34;
const BARK_PHALANX: u8 = 0x35;
const BARK_COVER: u8 = 0x36;
/// Time of the lowering anim (173) [inf: the game waits for DONE].
const LOWER_TICKS: u64 = 10;
/// Period of the decision while running to an enemy [inf].
const TRY_PERIOD: u64 = 4;

/// Phalanx links and pairs, by NPC index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Phalanx {
    /// Neighbour toward the head of the line (`+0x33c`) and toward the tail (`+0x340`).
    pub prev: BTreeMap<usize, usize>,
    pub next: BTreeMap<usize, usize>,
    /// 0xbc slot point and heading (`+0xd0`, `+0x22c`); for an archer in 0xb9 his cover point.
    pub slot: BTreeMap<usize, (Vec2, u8)>,
    /// Archer → covering bearer (`+0x228`).
    pub bearer_of: BTreeMap<usize, usize>,
    /// Never joins a line again (`+0x22e`, set when the line breaks).
    pub retired: BTreeSet<usize>,
    /// 0xb8 closed in (the arrival timer runs).
    pub advanced: BTreeSet<usize>,
}

impl Phalanx {
    pub fn serialize(&self, w: &mut BinWriter) {
        let pairs = |w: &mut BinWriter, m: &_| w.btree_map(m, |w, &a| w.usize(a), |w, &b| w.usize(b));
        pairs(w, &self.prev);
        pairs(w, &self.next);
        w.btree_map(
            &self.slot,
            |w, &k| w.usize(k),
            |w, &(p, d)| {
                w.f32_pair(p);
                w.u8(d);
            },
        );
        pairs(w, &self.bearer_of);
        w.btree_set(&self.retired, |w, &k| w.usize(k));
        w.btree_set(&self.advanced, |w, &k| w.usize(k));
    }

    pub fn restore(r: &mut BinReader<'_>) -> Result<Phalanx> {
        let pairs = |r: &mut BinReader<'_>| r.btree_map(|r| r.usize(), |r| r.usize());
        Ok(Phalanx {
            prev: pairs(r)?,
            next: pairs(r)?,
            slot: r.btree_map(|r| r.usize(), |r| Ok((r.f32_pair()?, r.u8()?)))?,
            bearer_of: pairs(r)?,
            retired: r.btree_set(|r| r.usize())?,
            advanced: r.btree_set(|r| r.usize())?,
        })
    }

    /// Bearer `b`'s archer (`+0x224`).
    pub fn archer_of(&self, b: usize) -> Option<usize> {
        self.bearer_of.iter().find(|&(_, &x)| x == b).map(|(&a, _)| a)
    }

    /// The whole line through `i`, head first.
    pub fn line(&self, i: usize) -> Vec<usize> {
        let mut head = i;
        for _ in 0..=64 {
            let Some(&p) = self.prev.get(&head) else { break };
            head = p;
        }
        let mut v = vec![head];
        while let Some(&n) = self.next.get(v.last().unwrap()) {
            if v.contains(&n) || v.len() > 64 {
                break;
            }
            v.push(n);
        }
        v
    }

    fn link(&mut self, a: usize, b: usize) {
        self.next.insert(a, b);
        self.prev.insert(b, a);
    }

    fn linked(&self, i: usize) -> bool {
        self.prev.contains_key(&i) || self.next.contains_key(&i)
    }

    /// Takes `i` out of its line, which splits there [inf].
    pub fn unlink(&mut self, i: usize) {
        if let Some(p) = self.prev.remove(&i) {
            self.next.remove(&p);
        }
        if let Some(n) = self.next.remove(&i) {
            self.prev.remove(&n);
        }
    }
}

/// Ground-space unit vector of facing `dir` (0 = up, clockwise).
pub(super) fn ground(dir: u8) -> Vec2 {
    let a = (dir & 15) as f32 * std::f32::consts::TAU / 16.0;
    (a.sin(), -a.cos())
}

/// Screen point `p` moved `len` px along ground vector `g` (y squashed by `0.57357645`).
pub(super) fn offset(p: Vec2, g: Vec2, len: f32) -> Vec2 {
    (p.0 + g.0 * len, p.1 + g.1 * len * crate::anim::ISO_Y)
}

/// `g` turned a quarter clockwise (`side` true) or counter-clockwise.
fn quarter(g: Vec2, side: bool) -> Vec2 {
    if side { (-g.1, g.0) } else { (g.1, -g.0) }
}

/// Substates that hold a place in a line.
fn holds(s: u8) -> bool {
    matches!(s, sub::PROTECTING_WITH_SHIELD | sub::PHALANX | sub::RUNNING_TO_PHALANX)
}

/// PC in the bow stance (`+0x144` 4..6) [inf: from the current anim].
fn bow_stance(scene: &Scene, h: usize) -> bool {
    !scene.crouched(h) && HitPosture::from_anim(scene.sprites[h].anim, false) == HitPosture::Bow
}

/// A hero in play, with his distance and whether the soldier sees him.
struct Foe {
    sprite: usize,
    dist: f32,
    seen: bool,
}

impl Ai {
    pub(super) fn can_bear_shield(&self, scene: &Scene, i: usize) -> bool {
        let n = &self.npcs[i];
        n.role == Role::Guard && !n.ranged && AnimTable::new(scene.sprites[n.sprite].object()).has(SHIELD_RAISE)
    }

    /// Soldier `j` is up and in play.
    fn comrade_ok(&self, scene: &Scene, j: usize) -> bool {
        let si = self.npcs[j].sprite;
        self.npcs[j].role == Role::Guard && !scene.sprites[si].hidden && !scene.npc_disabled(si) && !scene.is_down(si)
    }

    fn foes(&self, scene: &Scene, i: usize) -> Vec<Foe> {
        let me = self.pos(scene, i);
        (0..scene.sprites.len())
            .filter(|&h| scene.sprites[h].kind == SpriteKind::Hero && hero_up(scene, h))
            .map(|h| Foe {
                sprite: h,
                dist: dist(me, scene.feet_of(h)),
                seen: self.visibility(scene, i, h) > 0.0,
            })
            .collect()
    }

    /// `FUN_00449170`: archers around `i` that still lack a shield, minus the free bearers.
    fn archers_needing_cover(&self, scene: &Scene, i: usize) -> i32 {
        let me = self.pos(scene, i);
        let mut count = 0;
        for (j, n) in self.npcs.iter().enumerate() {
            if !self.comrade_ok(scene, j)
                || !(WONDERING..=ATTACKING).contains(&n.main)
                || dist(me, self.pos(scene, j)) >= COVER_RADIUS
            {
                continue;
            }
            if n.ranged {
                count += i32::from(!self.phalanx.bearer_of.contains_key(&j));
            } else if j != i
                && self.can_bear_shield(scene, j)
                && self.phalanx.archer_of(j).is_none()
                && (holds(n.sub) || n.sub == sub::ADVANCING_WITH_SHIELD)
            {
                count -= 1;
            }
        }
        count
    }

    /// `FUN_004474e0`: the nearest soldier who holds a shield, for an archer one who covers nobody else.
    fn nearest_bearer(&self, scene: &Scene, i: usize) -> Option<usize> {
        let me = self.pos(scene, i);
        let archer = !self.can_bear_shield(scene, i);
        (0..self.npcs.len())
            .filter(|&j| j != i && self.comrade_ok(scene, j) && self.can_bear_shield(scene, j))
            .filter(|&j| holds(self.npcs[j].sub) && (!archer || self.phalanx.archer_of(j).is_none_or(|a| a == i)))
            .map(|j| (dist(me, self.pos(scene, j)), j))
            .filter(|&(d, _)| d < COVER_RADIUS)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, j)| j)
    }

    /// `FUN_00447da0`: where member `j` stands and faces (his 0xbc slot while running there).
    fn anchor(&self, scene: &Scene, j: usize) -> (Vec2, u8) {
        let Npc { sub: s, sprite: si, .. } = self.npcs[j];
        match self.phalanx.slot.get(&j) {
            Some(&slot) if s == sub::RUNNING_TO_PHALANX => slot,
            _ => (self.pos(scene, j), scene.shield_dir(si).unwrap_or_else(|| facing(&scene.sprites[si]))),
        }
    }

    /// `FUN_004f9170`: the segment `from → to` stays inside `i`'s walk area.
    pub(super) fn walk_ok(&self, scene: &Scene, i: usize, from: Vec2, to: Vec2) -> bool {
        let Some(nav) = scene.nav.as_ref() else { return false };
        let s = &scene.sprites[self.npcs[i].sprite];
        let area = s.motion.as_deref().and_then(|m| m.area).or_else(|| nav.locate(from, layer_of(s)));
        area.and_then(|a| nav.areas.get(a)).is_some_and(|a| a.contains(to) && a.segment_free(from, to, nav.half))
    }

    /// `FUN_004477c0`: a slot at the closer end of the nearest line: point, heading and the link `(front, behind)`.
    pub fn phalanx_slot(&self, scene: &Scene, i: usize) -> Option<(Vec2, u8, (usize, usize))> {
        if self.phalanx.retired.contains(&i) {
            return None;
        }
        let line = self.phalanx.line(self.nearest_bearer(scene, i)?);
        let (head, tail) = (line[0], *line.last().unwrap());
        let me = self.pos(scene, i);
        // `i` may still be linked at an end (before `prune_phalanx` ran this tick) [eng].
        [(head, false, (i, head)), (tail, true, (tail, i))]
            .into_iter()
            .filter(|&(end, ..)| end != i)
            .filter_map(|(end, side, link)| {
                let (p, d) = self.anchor(scene, end);
                let at = offset(p, quarter(ground(d), side), LINE_GAP);
                self.walk_ok(scene, i, p, at).then_some((at, d, link))
            })
            .min_by(|a, b| dist(me, a.0).total_cmp(&dist(me, b.0)))
    }

    /// `FUN_00447070`: shield up (alone or in a line) against archers. True when `i` took it.
    fn try_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        if !self.can_bear_shield(scene, i) || self.npcs[i].main != ATTACKING {
            return false;
        }
        let foes = self.foes(scene, i);
        let Some(near) = foes.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)) else { return false };
        if near.dist < SHIELD_MIN_FOE {
            return false;
        }
        let bow = foes.iter().find(|f| f.seen && f.dist >= SHIELD_BOW_MIN && bow_stance(scene, f.sprite));
        let target = match bow {
            Some(f) => f.sprite,
            None if self.archers_needing_cover(scene, i) > 0 => near.sprite,
            None => return false,
        };
        let tp = scene.feet_of(target);
        let n = &mut self.npcs[i];
        (n.target, n.last_seen, n.lost, n.contact) = (Some(target), tp, 0, false);
        let si = n.sprite;
        self.face_point(scene, i, tp);
        if let Some((at, dir, (front, behind))) = self.phalanx_slot(scene, i) {
            self.emit_radio_bark(si, BARK_PHALANX, 0);
            self.phalanx.unlink(i);
            self.phalanx.link(front, behind);
            self.instruct(scene, i, at, dir);
            return true;
        }
        self.halt(scene, i);
        let _ = scene.npc_raise_shield(si, tp);
        if bow.is_some() && self.npcs[i].sub != sub::ADVANCING_WITH_SHIELD {
            self.emit_radio_bark(si, BARK_SHIELD, 0);
        }
        self.phalanx.advanced.remove(&i);
        self.set(i, ATTACKING, sub::PROTECTING_WITH_SHIELD, tick + 10);
        true
    }

    /// Raise decision from the melee chase (`0x4424a9`, `0x42efd9`).
    pub(super) fn chase_try_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        tick.is_multiple_of(TRY_PERIOD)
            && matches!(self.npcs[i].sub, sub::RUNNING_TO_ENEMY | sub::SWORDFIGHT)
            && self.try_shield(scene, i, tick)
    }

    /// `FUN_00430300`: shield down and back to the melee chase.
    pub(super) fn quit_shield(&mut self, scene: &mut Scene, i: usize) {
        self.phalanx.unlink(i);
        self.phalanx.slot.remove(&i);
        self.phalanx.advanced.remove(&i);
        self.phalanx.bearer_of.retain(|_, b| *b != i);
        scene.npc_lower_shield(self.npcs[i].sprite);
        self.set(i, ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX);
        self.npcs[i].next_repath = 0;
    }

    /// `FUN_00449940(1, 1)`: breaks the whole line through `i`; its members never join one again.
    fn break_phalanx(&mut self, scene: &mut Scene, i: usize) {
        for m in self.phalanx.line(i) {
            self.phalanx.retired.insert(m);
            self.quit_shield(scene, m);
        }
    }

    /// CALL-INSTRUCTION (0x26) to member `j`: run to `at`, face `dir`.
    fn instruct(&mut self, scene: &mut Scene, j: usize, at: Vec2, dir: u8) {
        self.phalanx.slot.insert(j, (at, dir));
        self.set(j, ATTACKING, sub::RUNNING_TO_PHALANX, u64::MAX);
        if !self.go(scene, j, at, true) {
            self.halt(scene, j);
        }
    }

    /// `FUN_00447e50`. True when it took over this timer.
    fn lead_phalanx(&mut self, scene: &mut Scene, i: usize) -> bool {
        let mut foes = self.foes(scene, i);
        foes.retain(|f| f.seen);
        if foes.iter().any(|f| f.dist < SHIELD_MIN_FOE) {
            self.break_phalanx(scene, i);
            return true;
        }
        if self.phalanx.prev.contains_key(&i) {
            return false;
        }
        let cur = foes.iter().find(|f| self.npcs[i].target == Some(f.sprite));
        let Some(target) = cur.or_else(|| foes.iter().min_by(|a, b| a.dist.total_cmp(&b.dist))) else {
            self.quit_shield(scene, i);
            return true;
        };
        let tp = scene.feet_of(target.sprite);
        let line = self.phalanx.line(i);
        for &m in &line {
            let n = &mut self.npcs[m];
            (n.target, n.last_seen, n.lost) = (Some(target.sprite), tp, 0);
        }
        if line.iter().any(|&m| self.npcs[m].sub != sub::PHALANX) || line.len() == 1 {
            return false;
        }
        let mid = line[line.len() / 2];
        let mp = self.pos(scene, mid);
        let toward = |p: Vec2| dir_from_vector(p.0 - mp.0, p.1 - mp.1);
        let (_, fdir) = self.anchor(scene, i);
        let tdir = toward(tp);
        let turn = tdir.wrapping_sub(fdir) & 15;
        if matches!(turn, 0 | 1 | 15) {
            // `FUN_00449810`: an enemy outside ±3 dirs of the facing breaks the line.
            let off = |f: &Foe| fdir.wrapping_sub(toward(scene.feet_of(f.sprite))) & 15;
            if foes.iter().any(|f| (4..=12).contains(&off(f))) {
                self.break_phalanx(scene, i);
                return true;
            }
            // `FUN_00449ac0`: an archer behind any member holds the line.
            if line.iter().any(|&m| self.phalanx.archer_of(m).is_some()) || self.next_rand() % 3 != 0 {
                return false;
            }
            let step = |&m: &usize| (m, offset(self.pos(scene, m), ground(fdir), ADVANCE_STEP));
            let dests: Vec<(usize, Vec2)> = line.iter().map(step).collect();
            if !dests.iter().all(|&(m, at)| self.walk_ok(scene, m, self.pos(scene, m), at)) {
                return false;
            }
            for (m, at) in dests {
                self.instruct(scene, m, at, fdir);
            }
            return true;
        }
        // Re-form around the middle member, facing the target; a turn of 2..8 reverses the order.
        let axis = quarter(ground(tdir), true);
        let reversed = (2..=8).contains(&turn);
        let half = (line.len() / 2) as f32;
        let place = |(k, &m): (usize, &usize)| {
            let idx = if reversed { line.len() - 1 - k } else { k } as f32;
            (m, offset(mp, axis, (idx - half) * LINE_GAP))
        };
        let dests: Vec<(usize, Vec2)> = line.iter().enumerate().map(place).collect();
        if !dests.iter().any(|&(_, at)| self.walk_ok(scene, mid, mp, at)) {
            self.break_phalanx(scene, i);
            return true;
        }
        if reversed {
            for m in &line {
                let (prev, next) = (self.phalanx.prev.remove(m), self.phalanx.next.remove(m));
                self.phalanx.next.extend(prev.map(|p| (*m, p)));
                self.phalanx.prev.extend(next.map(|n| (*m, n)));
            }
        }
        for (m, at) in dests {
            self.instruct(scene, m, at, tdir);
        }
        true
    }

    /// `FUN_004303e0` code 0xe: an archer runs behind a shield bearer before he shoots. True when he is on his way.
    pub(super) fn archer_take_cover(&mut self, scene: &mut Scene, i: usize, h: usize, range: f32) -> bool {
        if self.npcs[i].role != Role::Guard {
            return false;
        }
        let paired = self.phalanx.bearer_of.get(&i).copied();
        let paired = paired.filter(|&b| self.comrade_ok(scene, b) && holds(self.npcs[b].sub));
        let Some(b) = paired.or_else(|| self.nearest_bearer(scene, i)) else {
            self.phalanx.bearer_of.remove(&i);
            return false;
        };
        // `FUN_00447490`: one archer per bearer.
        self.phalanx.bearer_of.retain(|&a, &mut x| a == i || x != b);
        self.phalanx.bearer_of.insert(i, b);
        let target = self.npcs[b].target.filter(|&t| hero_up(scene, t)).unwrap_or(h);
        self.npcs[i].target = Some(target);
        let (bp, bd) = self.anchor(scene, b);
        let at = offset(bp, ground(bd), -ARCHER_BEHIND);
        if !self.walk_ok(scene, b, bp, at) || dist(at, scene.feet_of(target)) >= range {
            self.phalanx.bearer_of.remove(&i);
            return false;
        }
        if dist(self.pos(scene, i), at) < ARCHER_SLACK {
            return false;
        }
        if self.npcs[i].sub != sub::BOW_RUNNING_BEHIND_SHIELD_BEARER {
            self.emit_radio_bark(self.npcs[i].sprite, BARK_COVER, 0);
        }
        self.phalanx.slot.insert(i, (at, bd));
        self.set(i, ATTACKING, sub::BOW_RUNNING_BEHIND_SHIELD_BEARER, u64::MAX);
        if !self.go(scene, i, at, true) {
            self.phalanx.bearer_of.remove(&i);
            self.phalanx.slot.remove(&i);
            self.npcs[i].sub = sub::BOW_AIMING;
            return false;
        }
        true
    }

    /// Per step: drops the links of soldiers out of play or out of the shield substates and puts their shields away.
    pub(super) fn prune_phalanx(&mut self, scene: &mut Scene) {
        for i in 0..self.npcs.len() {
            let ok = self.comrade_ok(scene, i);
            let Npc { sub: s, sprite: si, role, .. } = self.npcs[i];
            let in_line = ok && holds(s);
            if s != sub::ADVANCING_WITH_SHIELD {
                self.phalanx.advanced.remove(&i);
            }
            if in_line {
                continue;
            }
            self.phalanx.unlink(i);
            if !matches!(s, sub::BOW_RUNNING_BEHIND_SHIELD_BEARER | sub::ADVANCING_WITH_SHIELD) {
                self.phalanx.slot.remove(&i);
            }
            self.phalanx.bearer_of.retain(|&a, &mut b| b != i && (ok || a != i));
            if ok && role == Role::Guard && scene.shield_raised(si) && scene.actions.npcs.contains_key(&si) {
                scene.npc_lower_shield(si);
            }
        }
    }

    /// The shield substates.
    pub(super) fn behave_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let Npc { sub: cur, target, until, goal, ranged, sprite: si, .. } = self.npcs[i];
        let Some(t) = target.filter(|&t| hero_up(scene, t) && !scene.is_down(t)) else {
            if ranged {
                self.npcs[i].sub = sub::RUNNING_TO_ENEMY;
            } else if !matches!(cur, sub::PHALANX | sub::RUNNING_TO_PHALANX)
                || !self.lead_phalanx(scene, i) && self.npcs[i].target.is_none()
            {
                self.quit_shield(scene, i);
            }
            return;
        };
        let tp = scene.feet_of(t);
        let far = dist(self.pos(scene, i), tp) > ADVANCE_REACH;
        let timed_out = tick >= until;
        let moving = self.moving(scene, i);
        match cur {
            sub::PROTECTING_WITH_SHIELD | sub::PHALANX if !timed_out => {}
            sub::PROTECTING_WITH_SHIELD | sub::PHALANX if !scene.shield_raised(si) => {
                let _ = scene.npc_raise_shield(si, tp);
                self.npcs[i].until = tick + 20;
            }
            sub::PROTECTING_WITH_SHIELD if self.phalanx.linked(i) => {
                self.face_point(scene, i, tp);
                self.set(i, ATTACKING, sub::PHALANX, tick + 5);
            }
            sub::PROTECTING_WITH_SHIELD if self.phalanx.archer_of(i).is_some() => {
                self.hold_shield(scene, i, tp, tick + 30);
            }
            sub::PROTECTING_WITH_SHIELD if !bow_stance(scene, t) => self.quit_shield(scene, i),
            sub::PROTECTING_WITH_SHIELD if self.next_rand() & 3 != 0 => self.npcs[i].until = tick + 10,
            sub::PROTECTING_WITH_SHIELD => {
                scene.npc_lower_shield(si);
                self.phalanx.advanced.remove(&i);
                self.set(i, ATTACKING, sub::ADVANCING_WITH_SHIELD, tick + LOWER_TICKS);
            }
            sub::ADVANCING_WITH_SHIELD if goal.is_some() => {
                if !far || !moving {
                    self.halt(scene, i);
                    self.phalanx.advanced.insert(i);
                    self.npcs[i].until = tick + 10;
                }
            }
            sub::ADVANCING_WITH_SHIELD if !timed_out => {}
            sub::ADVANCING_WITH_SHIELD if self.phalanx.advanced.contains(&i) => {
                self.phalanx.advanced.remove(&i);
                if !self.try_shield(scene, i, tick) {
                    self.quit_shield(scene, i);
                }
            }
            sub::ADVANCING_WITH_SHIELD => {
                if far && self.go(scene, i, tp, true) {
                    self.npcs[i].until = u64::MAX;
                } else {
                    self.phalanx.advanced.insert(i);
                    self.npcs[i].until = tick + 10;
                }
            }
            sub::RUNNING_TO_PHALANX if !moving => {
                if let Some((_, d)) = self.phalanx.slot.remove(&i) {
                    self.face(scene, i, d);
                }
                // A neighbour's target, else his own.
                let neighbours = [self.phalanx.prev.get(&i), self.phalanx.next.get(&i)];
                let theirs = neighbours.into_iter().flatten().find_map(|&j| self.npcs[j].target);
                let target = theirs.filter(|&x| hero_up(scene, x)).unwrap_or(t);
                self.npcs[i].target = Some(target);
                self.set(i, ATTACKING, sub::PHALANX, tick + 20);
                let p = scene.feet_of(target);
                let _ = scene.npc_raise_shield(si, p);
                self.face_point(scene, i, p);
            }
            sub::PHALANX => {
                if !self.lead_phalanx(scene, i) {
                    let p = scene.feet_of(self.npcs[i].target.unwrap_or(t));
                    self.hold_shield(scene, i, p, tick + 20);
                }
            }
            sub::BOW_RUNNING_BEHIND_SHIELD_BEARER if !moving => {
                self.face_point(scene, i, tp);
                self.phalanx.slot.remove(&i);
                self.npcs[i].sub = sub::BOW_AIMING;
            }
            _ => {}
        }
    }

    fn hold_shield(&mut self, scene: &mut Scene, i: usize, at: Vec2, until: u64) {
        self.face_point(scene, i, at);
        let _ = scene.npc_raise_shield(self.npcs[i].sprite, at);
        self.npcs[i].until = until;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_links_unlink_and_save() {
        let mut p = Phalanx::default();
        for (a, b) in [(1, 2), (2, 3)] {
            p.next.insert(a, b);
            p.prev.insert(b, a);
        }
        p.slot.insert(3, ((10.0, 20.0), 5));
        p.bearer_of.insert(7, 2);
        p.retired.insert(9);
        p.advanced.insert(4);
        assert_eq!(p.line(2), vec![1, 2, 3]);
        assert_eq!(p.archer_of(2), Some(7));
        let mut w = BinWriter::default();
        p.serialize(&mut w);
        let bytes = w.into_bytes();
        assert_eq!(Phalanx::restore(&mut BinReader::new(&bytes)).unwrap(), p);
        p.unlink(2);
        assert_eq!(p.line(1), vec![1]);
        assert_eq!(p.line(3), vec![3]);
        assert!(p.prev.is_empty() && p.next.is_empty());
    }

    #[test]
    fn slot_offsets_are_perpendicular_and_iso_squashed() {
        // Facing up (dir 0): the line runs left / right, 25 px each side, no y offset.
        let g = ground(0);
        let r = offset((100.0, 100.0), quarter(g, true), LINE_GAP);
        let l = offset((100.0, 100.0), quarter(g, false), LINE_GAP);
        assert!((r.0 - 125.0).abs() < 1e-3 && (r.1 - 100.0).abs() < 1e-3, "{r:?}");
        assert!((l.0 - 75.0).abs() < 1e-3 && (l.1 - 100.0).abs() < 1e-3, "{l:?}");
        // Facing right (dir 4): 30 px behind is to the left; the side slots move in y × ISO_Y.
        let b = offset((100.0, 100.0), ground(4), -ARCHER_BEHIND);
        assert!((b.0 - 70.0).abs() < 1e-3, "{b:?}");
        let s = offset((100.0, 100.0), quarter(ground(4), true), LINE_GAP);
        assert!((s.1 - (100.0 + LINE_GAP * crate::anim::ISO_Y)).abs() < 1e-3, "{s:?}");
    }
}
