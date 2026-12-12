//! Soldier shields and the phalanx: the attack substates 0xb7–0xbc of the soldier AI
//! (`FUN_00424d50`, case label = substate − 4) [bin].
//!
//! Decoded in Game.exe:
//! - **Raise decision** `FUN_00447070(param)`, tried from the melee decisions (`0x4424a9`,
//!   `0x42efd9`, `0x434bc8`) and the 0xb8 timer: a shield soldier (sword profile `+0x17` and the
//!   shield anims) whose nearest enemy (`FUN_0043d780(4)`) is at least 100 px away (`10000.0` =
//!   100²) shields himself when a **visible** PC in the bow stance (`+0x144` 4..6) is at least
//!   150 px away (`22500.0`), or when the archers around still lack cover (`FUN_00449170` > 0).
//!   He first tries to join a phalanx (`FUN_004477c0`: run to a slot, 0xbc, bark 0x35), else
//!   stops, raises the shield toward the target (element 0x6a, point `+0x1a`) and enters 0xb7
//!   PROTECTING-WITH-SHIELD with a 10-tick timer (bark 0x34 for a bow target) [bin].
//! - **Cover count** `FUN_00449170`: same-side soldiers within 500 px (`250000.0`) in main states
//!   2..4: +1 per archer (`+0x258` set) without a bearer (`+0x910`), −1 per other shield soldier
//!   in 0xb7 / 0xb8 / 0xbb / 0xbc without an archer (`+0x90c`) [bin].
//! - **Nearest bearer** `FUN_004474e0`: same-side shield soldier within 500 px in 0xb7 / 0xbb /
//!   0xbc; an archer skips bearers that already cover one [bin].
//! - **Phalanx slot** `FUN_004477c0` (never after `+0x22e`): from the nearest bearer, walk the
//!   line to its head (`vfunc +0x138`, `+0x33c`) and tail (`+0x13c`, `+0x340`); a slot 25 px
//!   (`25.0f`) beside each end, perpendicular to the end's facing (`FUN_00447da0`: its position
//!   and dir, or its 0xbc slot), y squashed by `0.57357645`; a slot whose segment from the end
//!   leaves the walk area (`FUN_004f9170`) is dropped; with two the closer one wins [bin].
//! - **0xb7 PROTECTING-WITH-SHIELD** (TIMER): not shielded → raise again, timer 20; neighbours
//!   linked → 0xbb, timer 5; covering an archer (`+0x224`) → face the target, timer 30; target in
//!   the bow stance → ¾ wait 10 ticks, ¼ lower the shield (element 0x6b) and 0xb8; otherwise back
//!   to melee (`FUN_00430300(0)`) [bin].
//! - **0xb8 ADVANCING-WITH-SHIELD**: after the lower (DONE) close to 75 px (`FUN_00412cf0(…, 0x4b,
//!   1)`), timer 10; on the timer `FUN_00447070(0)` again, else melee (`FUN_00430300(1)`) [bin].
//! - **0xbc RUNNING-TO-PHALANX**: REACHPOINT → turn to the slot heading (`+0x22c`); DONE → target
//!   = a neighbour's target (`+0x33c` / `+0x340`) or the nearest enemy, 0xbb, raise toward it,
//!   face it, timer 20 [bin].
//! - **0xbb PHALANX** (TIMER): not shielded → raise, timer 20; else the line logic `FUN_00447e50`;
//!   else face the target, timer 20. CALL-INSTRUCTION (0x26) → 0xbc to the given point / heading
//!   (`+0x13c` / `+0x14c`) and CALL-COORDINATE (0x28) to the covered archer [bin].
//! - **Line logic** `FUN_00447e50` (head of the line only, `+0x33c == 0`): an enemy within 100 px
//!   breaks the whole line (`FUN_00449940(1, 1)`: unlink, `+0x22e = 1`, re-decide); no visible
//!   enemy → melee; members not all in 0xbb or a single member → nothing. Facing the target
//!   within ±1 dir: a visible enemy more than 3 dirs off the facing (`FUN_00449810`) breaks the
//!   line; an archer behind any member (`FUN_00449ac0`) holds it; else one time in three the line
//!   advances 70 px (`70.0f`). Otherwise the line re-forms around its middle member facing the
//!   target (25 px apart, order reversed for a turn of 2..8 dirs); with no walkable slot it
//!   breaks. Each member gets CALL-INSTRUCTION with its point [bin].
//! - **Archer** (`FUN_004303e0` code 0xe, `0x43137f`): pair with the bearer (`FUN_00447490`:
//!   archer `+0x228` ↔ bearer `+0x90c`), take its target, cover point 30 px behind it
//!   (`FUN_00447640`, walk-area checked); within bow range (`DAT+0x4cc0`) of the target → 0xb9
//!   BOW-RUNNING-BEHIND-SHIELD-BEARER, run there, bark 0x36; within 25 px of it → shoot (code 0xa)
//!   [bin]. 0xb9: REACHPOINT faces the target, DONE timer 5, TIMER re-decides [bin].
//!
//! Engine choices: the shield capability is "has anim 170 and is not ranged" — the profile byte
//! `+0x17` is not in the parsed sword data **[inf]**; the raise decision is tried every 4 ticks
//! while running to an enemy **[inf: the game tries it on AI events]**; the left / right sides of
//! the rotation (`FUN_005fc880(0|1, 1.0)`) **[inf]**; a member leaving the line splits it **[inf]**;
//! a 0xbc member without any target breaks the line (`LAB_0042bec6` not traced) **[inf]**.

use super::*;
use crate::actions::shield::SHIELD_RAISE;
use crate::save::codec::{BinReader, BinWriter};
use anyhow::Result;
use std::collections::BTreeSet;

/// `FUN_00447070` / `FUN_00447e50`: nearest enemy at least / break the line under 100 px [bin].
pub const SHIELD_MIN_FOE: f32 = 100.0;
/// `FUN_00447070`: a PC in the bow stance at least 150 px away [bin].
pub const SHIELD_BOW_MIN: f32 = 150.0;
/// `FUN_00449170` / `FUN_004474e0`: radius of the cover count and of the bearer search [bin].
pub const COVER_RADIUS: f32 = 500.0;
/// Gap between two members of a line (`25.0f`, `FUN_004477c0` / `FUN_00447e50`) [bin].
pub const LINE_GAP: f32 = 25.0;
/// Step of an advancing line (`70.0f`, `FUN_00447e50`) [bin].
pub const ADVANCE_STEP: f32 = 70.0;
/// Archer cover point behind the bearer (`30.0f`, `FUN_00447640`) [bin].
pub const ARCHER_BEHIND: f32 = 30.0;
/// An archer this close to the cover point shoots (`25.0`, `FUN_004303e0`) [bin].
pub const ARCHER_SLACK: f32 = 25.0;
/// 0xb8 closes to this distance (`FUN_00412cf0(…, 0x4b, 1)`) [bin].
pub const ADVANCE_REACH: f32 = 75.0;
/// Barks (`FUN_00418c40`): shield up against a bow (0x34), join a line (0x35), archer to cover
/// (0x36) [bin].
pub const BARK_SHIELD: u8 = 0x34;
pub const BARK_PHALANX: u8 = 0x35;
pub const BARK_COVER: u8 = 0x36;
/// Wait for the lowering anim (173) before 0xb8 walks **[inf: the game waits for DONE]**.
const LOWER_TICKS: u64 = 10;
/// Raise decision period while running to an enemy **[inf]**.
const TRY_PERIOD: u64 = 4;

const SHIELD_SUBS: [u8; 4] = [sub::PROTECTING_WITH_SHIELD, sub::ADVANCING_WITH_SHIELD, sub::PHALANX, sub::RUNNING_TO_PHALANX];

/// Phalanx links and pairs, by NPC index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Phalanx {
    /// Neighbour toward the head of the line (`+0x33c`, `vfunc +0x138`).
    pub prev: BTreeMap<usize, usize>,
    /// Neighbour toward the tail (`+0x340`, `vfunc +0x13c`).
    pub next: BTreeMap<usize, usize>,
    /// 0xbc slot point and heading (`+0xd0`, `+0x22c`); for an archer in 0xb9 its cover point.
    pub slot: BTreeMap<usize, (Vec2, u8)>,
    /// Archer → covering bearer (`+0x228` / bearer `+0x224`).
    pub bearer_of: BTreeMap<usize, usize>,
    /// Never joins a line again (`+0x22e`, set when the line breaks).
    pub retired: BTreeSet<usize>,
    /// 0xb8 closed in (the arrival timer runs).
    pub advanced: BTreeSet<usize>,
}

impl Phalanx {
    pub fn serialize(&self, w: &mut BinWriter) {
        let pairs = |w: &mut BinWriter, m: &BTreeMap<usize, usize>| {
            let v: Vec<(usize, usize)> = m.iter().map(|(&a, &b)| (a, b)).collect();
            w.vec(&v, |w, &(a, b)| {
                w.usize(a);
                w.usize(b);
            });
        };
        pairs(w, &self.prev);
        pairs(w, &self.next);
        let slots: Vec<(usize, Vec2, u8)> = self.slot.iter().map(|(&k, &(p, d))| (k, p, d)).collect();
        w.vec(&slots, |w, &(k, p, d)| {
            w.usize(k);
            w.f32_pair(p);
            w.u8(d);
        });
        pairs(w, &self.bearer_of);
        let set = |w: &mut BinWriter, s: &BTreeSet<usize>| {
            let v: Vec<usize> = s.iter().copied().collect();
            w.vec(&v, |w, &k| w.usize(k));
        };
        set(w, &self.retired);
        set(w, &self.advanced);
    }

    pub fn restore(r: &mut BinReader<'_>) -> Result<Phalanx> {
        let pairs = |r: &mut BinReader<'_>| -> Result<BTreeMap<usize, usize>> {
            Ok(r.vec(|r| Ok((r.usize()?, r.usize()?)))?.into_iter().collect())
        };
        let prev = pairs(r)?;
        let next = pairs(r)?;
        let slot = r.vec(|r| Ok((r.usize()?, (r.f32_pair()?, r.u8()?))))?.into_iter().collect();
        let bearer_of = pairs(r)?;
        let retired = r.vec(|r| r.usize())?.into_iter().collect();
        let advanced = r.vec(|r| r.usize())?.into_iter().collect();
        Ok(Phalanx { prev, next, slot, bearer_of, retired, advanced })
    }

    /// Bearer `b`'s archer (`+0x224`).
    pub fn archer_of(&self, b: usize) -> Option<usize> {
        self.bearer_of.iter().find(|&(_, &x)| x == b).map(|(&a, _)| a)
    }

    /// The whole line through `i`, head first.
    pub fn line(&self, i: usize) -> Vec<usize> {
        let mut head = i;
        let mut guard = 0;
        while let Some(&p) = self.prev.get(&head) {
            head = p;
            guard += 1;
            if guard > 64 {
                break;
            }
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

    /// Take `i` out of its line: its neighbours lose the link to it (the line splits) **[inf]**.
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

/// Screen point `p` moved `len` px along ground vector `g` (y squashed by `ISO_Y`, as the game's
/// `* 0.57357645`).
pub(super) fn offset(p: Vec2, g: Vec2, len: f32) -> Vec2 {
    (p.0 + g.0 * len, p.1 + g.1 * len * crate::anim::ISO_Y)
}

/// `g` turned a quarter clockwise (`side` true) or counter-clockwise.
fn quarter(g: Vec2, side: bool) -> Vec2 {
    if side { (-g.1, g.0) } else { (g.1, -g.0) }
}

impl Ai {
    /// Shield soldier: a guard with the shield anims that is not an archer **[inf: profile `+0x17`]**.
    pub fn can_bear_shield(&self, scene: &Scene, i: usize) -> bool {
        let n = &self.npcs[i];
        n.role == Role::Guard && !n.ranged && AnimTable::new(scene.sprites[n.sprite].object()).has(SHIELD_RAISE)
    }

    /// Same-side soldier `j` is up and in play.
    fn comrade_ok(&self, scene: &Scene, j: usize) -> bool {
        let si = self.npcs[j].sprite;
        self.npcs[j].role == Role::Guard && !scene.sprites[si].hidden && !scene.npc_disabled(si) && !scene.is_down(si)
    }

    /// Enemies of `i` (heroes up and in play), with distance and visibility.
    fn foes(&self, scene: &Scene, i: usize) -> Vec<(usize, f32, bool)> {
        let me = self.pos(scene, i);
        (0..scene.sprites.len())
            .filter(|&h| scene.sprites[h].kind == SpriteKind::Hero && !scene.sprites[h].hidden && !scene.hero_down(h))
            .map(|h| (h, dist(me, scene.feet_of(h)), self.visibility(scene, i, h) > 0.0))
            .collect()
    }

    /// PC in the bow stance (`+0x144` 4..6) **[inf: from the current anim]**.
    fn bow_stance(scene: &Scene, h: usize) -> bool {
        !scene.crouched(h)
            && crate::actions::sword::HitPosture::from_anim(scene.sprites[h].anim, false)
                == crate::actions::sword::HitPosture::Bow
    }

    /// `FUN_00449170`: archers around `i` that still lack a shield, minus the free bearers.
    pub fn archers_needing_cover(&self, scene: &Scene, i: usize) -> i32 {
        let me = self.pos(scene, i);
        let mut count = 0;
        for j in 0..self.npcs.len() {
            let n = &self.npcs[j];
            if !self.comrade_ok(scene, j) || !(WONDERING..=ATTACKING).contains(&n.main) || dist(me, self.pos(scene, j)) >= COVER_RADIUS {
                continue;
            }
            if n.ranged {
                if !self.phalanx.bearer_of.contains_key(&j) {
                    count += 1;
                }
            } else if j != i
                && self.can_bear_shield(scene, j)
                && self.phalanx.archer_of(j).is_none()
                && SHIELD_SUBS.contains(&n.sub)
            {
                count -= 1;
            }
        }
        count
    }

    /// `FUN_004474e0`: nearest shield soldier within 500 px holding a shield (0xb7 / 0xbb / 0xbc).
    pub fn nearest_bearer(&self, scene: &Scene, i: usize) -> Option<usize> {
        let me = self.pos(scene, i);
        let archer = !self.can_bear_shield(scene, i);
        (0..self.npcs.len())
            .filter(|&j| j != i && self.comrade_ok(scene, j) && self.can_bear_shield(scene, j))
            .filter(|&j| matches!(self.npcs[j].sub, sub::PROTECTING_WITH_SHIELD | sub::PHALANX | sub::RUNNING_TO_PHALANX))
            .filter(|&j| !archer || self.phalanx.archer_of(j).is_none_or(|a| a == i))
            .map(|j| (dist(me, self.pos(scene, j)), j))
            .filter(|&(d, _)| d < COVER_RADIUS)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, j)| j)
    }

    /// `FUN_00447da0`: where member `j` stands and faces (its 0xbc slot while running there).
    fn anchor(&self, scene: &Scene, j: usize) -> (Vec2, u8) {
        if self.npcs[j].sub == sub::RUNNING_TO_PHALANX
            && let Some(&s) = self.phalanx.slot.get(&j)
        {
            return s;
        }
        let si = self.npcs[j].sprite;
        let dir = scene.shield_dir(si).unwrap_or_else(|| scene.sprites[si].motion.as_deref().map_or(0, |m| m.dir));
        (self.pos(scene, j), dir)
    }

    /// `FUN_004f9170`: the segment `from → to` stays inside `i`'s walk area.
    pub(super) fn walk_ok(&self, scene: &Scene, i: usize, from: Vec2, to: Vec2) -> bool {
        let Some(nav) = scene.nav.as_ref() else { return false };
        let s = &scene.sprites[self.npcs[i].sprite];
        let layer = s.motion.as_deref().map(|m| m.layer);
        let area = s.motion.as_deref().and_then(|m| m.area).or_else(|| nav.locate(from, layer));
        area.and_then(|a| nav.areas.get(a)).is_some_and(|a| a.contains(to) && a.segment_free(from, to, nav.half))
    }

    /// `FUN_004477c0`: a slot at one end of the nearest line → (point, heading, prev, next).
    pub fn phalanx_slot(&self, scene: &Scene, i: usize) -> Option<(Vec2, u8, Option<usize>, Option<usize>)> {
        if self.phalanx.retired.contains(&i) {
            return None;
        }
        let b = self.nearest_bearer(scene, i)?;
        let line = self.phalanx.line(b);
        let (head, tail) = (line[0], *line.last().unwrap());
        let me = self.pos(scene, i);
        let mut best: Option<(f32, Vec2, u8, Option<usize>, Option<usize>)> = None;
        for (end, side) in [(head, false), (tail, true)] {
            // `i` still linked at an end (before `prune_phalanx` ran this tick) must not join
            // next to itself (review R33 L5) **[eng]**.
            if end == i {
                continue;
            }
            let (p, d) = self.anchor(scene, end);
            let at = offset(p, quarter(ground(d), side), LINE_GAP);
            if !self.walk_ok(scene, i, p, at) {
                continue;
            }
            let (pv, nx) = if side { (Some(tail), None) } else { (None, Some(head)) };
            let dd = dist(me, at);
            if best.is_none_or(|b| dd < b.0) {
                best = Some((dd, at, d, pv, nx));
            }
        }
        best.map(|(_, at, d, pv, nx)| (at, d, pv, nx))
    }

    /// `FUN_00447070`: shield up (alone or in a line) against archers. True when `i` took it.
    pub fn try_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        if !self.can_bear_shield(scene, i) || self.npcs[i].main != ATTACKING {
            return false;
        }
        let foes = self.foes(scene, i);
        let Some(&(near, nd, _)) = foes.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else { return false };
        if nd < SHIELD_MIN_FOE {
            return false;
        }
        let bow = foes.iter().find(|&&(h, d, vis)| vis && d >= SHIELD_BOW_MIN && Self::bow_stance(scene, h)).map(|f| f.0);
        let target = match bow {
            Some(h) => h,
            None if self.archers_needing_cover(scene, i) > 0 => near,
            None => return false,
        };
        let tp = scene.feet_of(target);
        let si = self.npcs[i].sprite;
        {
            let n = &mut self.npcs[i];
            (n.target, n.last_seen, n.lost, n.contact) = (Some(target), tp, 0, false);
        }
        self.face_point(scene, i, tp);
        if let Some((at, dir, pv, nx)) = self.phalanx_slot(scene, i) {
            self.radio_barks.push(radio::RadioBark { sprite: si, bark: BARK_PHALANX, flags: 0 });
            self.phalanx.unlink(i);
            if let Some(p) = pv {
                self.phalanx.prev.insert(i, p);
                self.phalanx.next.insert(p, i);
            }
            if let Some(nx) = nx {
                self.phalanx.next.insert(i, nx);
                self.phalanx.prev.insert(nx, i);
            }
            self.phalanx.slot.insert(i, (at, dir));
            self.set(i, ATTACKING, sub::RUNNING_TO_PHALANX, u64::MAX);
            if !self.go(scene, i, at, true) {
                self.halt(scene, i);
            }
            return true;
        }
        self.halt(scene, i);
        let _ = scene.npc_raise_shield(si, tp);
        if bow.is_some() && self.npcs[i].sub != sub::ADVANCING_WITH_SHIELD {
            self.radio_barks.push(radio::RadioBark { sprite: si, bark: BARK_SHIELD, flags: 0 });
        }
        self.phalanx.advanced.remove(&i);
        self.set(i, ATTACKING, sub::PROTECTING_WITH_SHIELD, tick + 10);
        true
    }

    /// Raise decision from the melee chase (`0x4424a9` / `0x42efd9`), every [`TRY_PERIOD`] ticks.
    pub(super) fn chase_try_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) -> bool {
        tick.is_multiple_of(TRY_PERIOD)
            && matches!(self.npcs[i].sub, sub::RUNNING_TO_ENEMY | sub::SWORDFIGHT)
            && self.try_shield(scene, i, tick)
    }

    /// `FUN_00430300`: drop the shield business and go back to the melee chase.
    pub(super) fn quit_shield(&mut self, scene: &mut Scene, i: usize) {
        self.phalanx.unlink(i);
        self.phalanx.slot.remove(&i);
        self.phalanx.advanced.remove(&i);
        self.phalanx.bearer_of.retain(|_, b| *b != i);
        scene.npc_lower_shield(self.npcs[i].sprite);
        self.set(i, ATTACKING, sub::RUNNING_TO_ENEMY, u64::MAX);
        self.npcs[i].next_repath = 0;
    }

    /// `FUN_00449940(1, 1)`: break the whole line through `i`; nobody joins a line again.
    pub fn break_phalanx(&mut self, scene: &mut Scene, i: usize) {
        for m in self.phalanx.line(i) {
            self.phalanx.retired.insert(m);
            self.quit_shield(scene, m);
        }
    }

    /// CALL-INSTRUCTION (0x26) to member `j`: run to `at`, face `dir` (0xbb → 0xbc).
    fn instruct(&mut self, scene: &mut Scene, j: usize, at: Vec2, dir: u8) {
        self.phalanx.slot.insert(j, (at, dir));
        self.set(j, ATTACKING, sub::RUNNING_TO_PHALANX, u64::MAX);
        if !self.go(scene, j, at, true) {
            self.halt(scene, j);
        }
    }

    /// Head-of-line logic `FUN_00447e50`. True when it took over this timer.
    fn lead_phalanx(&mut self, scene: &mut Scene, i: usize) -> bool {
        let foes = self.foes(scene, i);
        if foes.iter().any(|&(_, d, vis)| vis && d < SHIELD_MIN_FOE) {
            self.break_phalanx(scene, i);
            return true;
        }
        if self.phalanx.prev.contains_key(&i) {
            return false;
        }
        let cur = self.npcs[i].target.filter(|&t| foes.iter().any(|&(h, _, vis)| h == t && vis));
        let Some(target) = cur.or_else(|| foes.iter().filter(|f| f.2).min_by(|a, b| a.1.total_cmp(&b.1)).map(|f| f.0)) else {
            self.quit_shield(scene, i);
            return true;
        };
        let tp = scene.feet_of(target);
        let line = self.phalanx.line(i);
        for &m in &line {
            let n = &mut self.npcs[m];
            (n.target, n.last_seen, n.lost) = (Some(target), tp, 0);
        }
        if line.iter().any(|&m| self.npcs[m].sub != sub::PHALANX) || line.len() == 1 {
            return false;
        }
        let mid = line[line.len() / 2];
        let mp = self.pos(scene, mid);
        let (_, fdir) = self.anchor(scene, i);
        let tdir = dir_from_vector(tp.0 - mp.0, tp.1 - mp.1);
        let turn = tdir.wrapping_sub(fdir) & 15;
        if matches!(turn, 0 | 1 | 15) {
            // `FUN_00449810`: a visible enemy outside ±3 dirs of the facing breaks the line.
            let flank = foes.iter().any(|&(h, _, vis)| {
                let p = scene.feet_of(h);
                vis && !matches!(fdir.wrapping_sub(dir_from_vector(p.0 - mp.0, p.1 - mp.1)) & 15, 0..=3 | 13..=15)
            });
            if flank {
                self.break_phalanx(scene, i);
                return true;
            }
            // `FUN_00449ac0`: an archer behind any member holds the line.
            if line.iter().any(|&m| self.phalanx.archer_of(m).is_some()) || self.next_rand() % 3 != 0 {
                return false;
            }
            let g = ground(fdir);
            let dests: Vec<(usize, Vec2)> = line.iter().map(|&m| (m, offset(self.pos(scene, m), g, ADVANCE_STEP))).collect();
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
        let dests: Vec<(usize, Vec2)> = line
            .iter()
            .enumerate()
            .map(|(k, &m)| {
                let idx = if reversed { line.len() - 1 - k } else { k } as f32;
                (m, offset(mp, axis, (idx - half) * LINE_GAP))
            })
            .collect();
        if !dests.iter().any(|&(_, at)| self.walk_ok(scene, mid, mp, at)) {
            self.break_phalanx(scene, i);
            return true;
        }
        if reversed {
            // The head becomes the tail.
            let (prev, next) = (std::mem::take(&mut self.phalanx.prev), std::mem::take(&mut self.phalanx.next));
            let members: BTreeSet<usize> = line.iter().copied().collect();
            for (k, v) in prev.iter().filter(|(k, _)| !members.contains(k)) {
                self.phalanx.prev.insert(*k, *v);
            }
            for (k, v) in next.iter().filter(|(k, _)| !members.contains(k)) {
                self.phalanx.next.insert(*k, *v);
            }
            for (k, v) in prev.iter().filter(|(k, _)| members.contains(k)) {
                self.phalanx.next.insert(*k, *v);
            }
            for (k, v) in next.iter().filter(|(k, _)| members.contains(k)) {
                self.phalanx.prev.insert(*k, *v);
            }
        }
        for (m, at) in dests {
            self.instruct(scene, m, at, tdir);
        }
        true
    }

    /// The archer side (`FUN_004303e0` code 0xe): run behind a shield bearer before shooting.
    /// True when `i` is on its way there.
    pub(super) fn archer_take_cover(&mut self, scene: &mut Scene, i: usize, h: usize, range: f32) -> bool {
        if self.npcs[i].role != Role::Guard {
            return false;
        }
        let paired = self.phalanx.bearer_of.get(&i).copied().filter(|&b| {
            self.comrade_ok(scene, b) && matches!(self.npcs[b].sub, sub::PROTECTING_WITH_SHIELD | sub::PHALANX | sub::RUNNING_TO_PHALANX)
        });
        let Some(b) = paired.or_else(|| self.nearest_bearer(scene, i)) else {
            self.phalanx.bearer_of.remove(&i);
            return false;
        };
        // `FUN_00447490`: one archer per bearer.
        self.phalanx.bearer_of.retain(|&a, &mut x| a == i || x != b);
        self.phalanx.bearer_of.insert(i, b);
        let target = self.npcs[b].target.filter(|&t| !scene.sprites[t].hidden && !scene.hero_down(t)).unwrap_or(h);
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
            self.radio_barks.push(radio::RadioBark { sprite: self.npcs[i].sprite, bark: BARK_COVER, flags: 0 });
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

    /// Per step: drop links of soldiers out of play or out of the shield substates, and put away
    /// a soldier's shield once his AI left them.
    pub(super) fn prune_phalanx(&mut self, scene: &mut Scene) {
        for i in 0..self.npcs.len() {
            let ok = self.comrade_ok(scene, i);
            let sub = self.npcs[i].sub;
            let in_line = ok && matches!(sub, sub::PROTECTING_WITH_SHIELD | sub::PHALANX | sub::RUNNING_TO_PHALANX);
            if !in_line && (self.phalanx.prev.contains_key(&i) || self.phalanx.next.contains_key(&i)) {
                self.phalanx.unlink(i);
            }
            if !in_line && sub != sub::BOW_RUNNING_BEHIND_SHIELD_BEARER && sub != sub::ADVANCING_WITH_SHIELD {
                self.phalanx.slot.remove(&i);
            }
            if sub != sub::ADVANCING_WITH_SHIELD {
                self.phalanx.advanced.remove(&i);
            }
            if !ok {
                self.phalanx.bearer_of.retain(|&a, &mut b| a != i && b != i);
            } else if !in_line {
                self.phalanx.bearer_of.retain(|_, &mut b| b != i);
            }
            let si = self.npcs[i].sprite;
            if ok && !in_line && self.npcs[i].role == Role::Guard && scene.shield_raised(si) && scene.actions.npcs.contains_key(&si) {
                scene.npc_lower_shield(si);
            }
        }
    }

    /// The shield substates (0xb7 / 0xb8 / 0xb9 / 0xbb / 0xbc).
    pub(super) fn behave_shield(&mut self, scene: &mut Scene, i: usize, tick: u64) {
        let target = self.npcs[i].target.filter(|&t| !scene.sprites[t].hidden && !scene.hero_down(t) && !scene.is_down(t));
        let Some(t) = target else {
            if self.npcs[i].ranged {
                self.npcs[i].sub = sub::RUNNING_TO_ENEMY;
            } else if self.npcs[i].sub == sub::PHALANX || self.npcs[i].sub == sub::RUNNING_TO_PHALANX {
                // Ask the head of the line (it re-targets or quits).
                if !self.lead_phalanx(scene, i) && self.npcs[i].target.is_none() {
                    self.quit_shield(scene, i);
                }
            } else {
                self.quit_shield(scene, i);
            }
            return;
        };
        let tp = scene.feet_of(t);
        let me = self.pos(scene, i);
        let si = self.npcs[i].sprite;
        let timed_out = tick >= self.npcs[i].until;
        let moving = self.moving(scene, i);
        match self.npcs[i].sub {
            sub::PROTECTING_WITH_SHIELD => {
                if !timed_out {
                    return;
                }
                if !scene.shield_raised(si) {
                    let _ = scene.npc_raise_shield(si, tp);
                    self.npcs[i].until = tick + 20;
                } else if self.phalanx.prev.contains_key(&i) || self.phalanx.next.contains_key(&i) {
                    self.face_point(scene, i, tp);
                    self.set(i, ATTACKING, sub::PHALANX, tick + 5);
                } else if self.phalanx.archer_of(i).is_some() {
                    self.face_point(scene, i, tp);
                    let _ = scene.npc_raise_shield(si, tp);
                    self.npcs[i].until = tick + 30;
                } else if Self::bow_stance(scene, t) {
                    if self.next_rand() & 3 != 0 {
                        self.npcs[i].until = tick + 10;
                    } else {
                        scene.npc_lower_shield(si);
                        self.phalanx.advanced.remove(&i);
                        self.set(i, ATTACKING, sub::ADVANCING_WITH_SHIELD, tick + LOWER_TICKS);
                    }
                } else {
                    self.quit_shield(scene, i);
                }
            }
            sub::ADVANCING_WITH_SHIELD => {
                if self.npcs[i].goal.is_some() {
                    if dist(me, tp) <= ADVANCE_REACH || !moving {
                        self.halt(scene, i);
                        self.phalanx.advanced.insert(i);
                        self.npcs[i].until = tick + 10;
                    }
                    return;
                }
                if !timed_out {
                    return;
                }
                if !self.phalanx.advanced.contains(&i) {
                    if dist(me, tp) > ADVANCE_REACH && self.go(scene, i, tp, true) {
                        self.npcs[i].until = u64::MAX;
                    } else {
                        self.phalanx.advanced.insert(i);
                        self.npcs[i].until = tick + 10;
                    }
                    return;
                }
                self.phalanx.advanced.remove(&i);
                if !self.try_shield(scene, i, tick) {
                    self.quit_shield(scene, i);
                }
            }
            sub::RUNNING_TO_PHALANX => {
                if moving {
                    return;
                }
                if let Some(&(_, d)) = self.phalanx.slot.get(&i) {
                    self.face(scene, i, d);
                }
                // DONE: a neighbour's target, else the nearest enemy in sight.
                let nb = [self.phalanx.prev.get(&i), self.phalanx.next.get(&i)]
                    .into_iter()
                    .flatten()
                    .find_map(|&j| self.npcs[j].target)
                    .filter(|&x| !scene.sprites[x].hidden && !scene.hero_down(x));
                let tgt = nb.unwrap_or(t);
                let p = scene.feet_of(tgt);
                self.npcs[i].target = Some(tgt);
                self.phalanx.slot.remove(&i);
                self.set(i, ATTACKING, sub::PHALANX, tick + 20);
                let _ = scene.npc_raise_shield(si, p);
                self.face_point(scene, i, p);
            }
            sub::PHALANX => {
                if !timed_out {
                    return;
                }
                if !scene.shield_raised(si) {
                    let _ = scene.npc_raise_shield(si, tp);
                    self.npcs[i].until = tick + 20;
                    return;
                }
                if self.lead_phalanx(scene, i) {
                    return;
                }
                let t = self.npcs[i].target.unwrap_or(t);
                let p = scene.feet_of(t);
                self.face_point(scene, i, p);
                let _ = scene.npc_raise_shield(si, p);
                self.npcs[i].until = tick + 20;
            }
            sub::BOW_RUNNING_BEHIND_SHIELD_BEARER => {
                if moving {
                    return;
                }
                // REACHPOINT: face the target; the next decision shoots from here.
                self.face_point(scene, i, tp);
                self.phalanx.slot.remove(&i);
                self.npcs[i].sub = sub::BOW_AIMING;
            }
            _ => {}
        }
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
