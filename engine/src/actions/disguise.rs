//! Stuteley's beggar disguise (18) and Marian's spy action (15). See notes/actions.md.
//! Disguise and coins — [bin] FUN_004e09d0 0x494920 0x496510 FUN_0046bcf0 FUN_004a06e0 0x678410 0x489b30
//!   FUN_0048c620 FUN_0048c700
//! Detection — FUN_004dce20 FUN_00485990 0x427ed8..0x4280d0 0x4271cd
//! Idle and sight — [inf] FUN_00488f60 0x494ab7 0x49ab05 FUN_004a0670 0x48912f..0x48917c
//! Listening — FUN_004e0bf0 [unk] FUN_004a05f0 FUN_004bc3d0

use super::*;
use crate::save::codec::{BinReader, BinWriter};
use legup::Goal;
use std::collections::{BTreeMap, BTreeSet};

/// [bin + data]
pub const ITEM_BEGGAR: u32 = 18;
/// [bin + data]
pub const ITEM_SPY: u32 = 15;

/// [bin + data]
pub mod anims {
    /// Sit down as a beggar (order 0xf6, element 0x61; 16 ticks).
    pub const DISGUISE_ON: u16 = 246;
    /// Get up out of the disguise (order 0xf7, element 0x62; 12 ticks).
    pub const DISGUISE_OFF: u16 = 247;
    /// 0x494ab7 0x49ab05 FUN_004a0670
    pub const BEG: u16 = 242;
    /// Kneel to listen (order 0xfb; 11 ticks).
    pub const LISTEN_DOWN: u16 = 251;
    pub const LISTEN: u16 = 252;
    /// Stand up (order 0xfd, element 100; 11 ticks).
    pub const LISTEN_UP: u16 = 253;
}

/// Listen time before the scan (`+0x14c` = 0x19 at element 99) [bin].
pub const LISTEN_TICKS: u64 = 25;
/// FUN_004a05f0 [bin]
pub const LISTEN_RANGE: f32 = 750.0;
/// 0x4280cb [bin]
pub const IDENTIFY_DISGUISED_TICKS: u64 = 100;
/// FUN_004a06e0 0x67755c [bin]
pub const BEGGAR_COIN_RADIUS: f32 = 100.0;
/// Minimum purse (`+0x4f0`) a passer-by needs to give alms (`FUN_0048e670`: `0xc8`) [bin].
pub const ALMS_MIN_MONEY: i32 = 200;
/// FUN_0048e870 [bin]
pub const ALMS_AMOUNT: i32 = 10;
/// FUN_0048e670 0x41a00000 [bin]
pub const ALMS_LOOKAHEAD: f32 = 20.0;
/// FUN_0048e670 0x677df0 [bin]
pub const ALMS_RANGE: f32 = 70.0;
/// FUN_0048e870 0x40a00000 [bin]
pub const ALMS_THROW_OFFSET: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisguisePhase {
    On,
    Held,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisguiseState {
    pub phase: DisguisePhase,
    pub since: u64,
    pub after: Option<Goal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpyPhase {
    Down,
    Listen,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpyState {
    pub phase: SpyPhase,
    pub since: u64,
    pub after: Option<Goal>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Disguises {
    pub heroes: BTreeMap<usize, DisguiseState>,
    /// FUN_00488f60
    pub witnesses: BTreeSet<(usize, usize)>,
    pub spies: BTreeMap<usize, SpyState>,
    /// Heroes whose listen fired since the script runtime last looked: it unblips actors within
    /// [`LISTEN_RANGE`] of them ([`Scene::take_spy_reveals`]).
    pub reveals: Vec<usize>,
    /// FUN_0048e670 FUN_0048e870 [bin]
    pub alms_given: BTreeSet<usize>,
}

fn write_goal(w: &mut BinWriter, g: &Option<Goal>) {
    w.opt(g.as_ref(), |w, g| {
        w.usize(g.area);
        w.f32_pair(g.pos);
        w.bool(g.run);
    });
}

fn read_goal(r: &mut BinReader<'_>) -> anyhow::Result<Option<Goal>> {
    r.opt(|r| Ok(Goal { area: r.usize()?, pos: r.f32_pair()?, run: r.bool()? }))
}

impl Disguises {
    pub fn serialize(&self, w: &mut BinWriter) {
        let v: Vec<_> = self.heroes.iter().collect();
        w.vec(&v, |w, (h, s)| {
            w.usize(**h);
            w.u8(s.phase as u8);
            w.u64(s.since);
            write_goal(w, &s.after);
        });
        let v: Vec<_> = self.witnesses.iter().collect();
        w.vec(&v, |w, &&(o, h)| {
            w.usize(o);
            w.usize(h);
        });
        let v: Vec<_> = self.spies.iter().collect();
        w.vec(&v, |w, (h, s)| {
            w.usize(**h);
            w.u8(s.phase as u8);
            w.u64(s.since);
            write_goal(w, &s.after);
        });
        w.vec(&self.reveals, |w, &h| w.usize(h));
        let v: Vec<_> = self.alms_given.iter().copied().collect();
        w.vec(&v, |w, &n| w.usize(n));
    }

    pub fn restore(&mut self, r: &mut BinReader<'_>) -> anyhow::Result<()> {
        let heroes = r.vec(|r| {
            let h = r.usize()?;
            let phase = match r.u8()? {
                0 => DisguisePhase::On,
                1 => DisguisePhase::Held,
                2 => DisguisePhase::Off,
                t => anyhow::bail!("unknown disguise phase {t}"),
            };
            Ok((h, DisguiseState { phase, since: r.u64()?, after: read_goal(r)? }))
        })?;
        let witnesses = r.vec(|r| Ok((r.usize()?, r.usize()?)))?;
        let spies = r.vec(|r| {
            let h = r.usize()?;
            let phase = match r.u8()? {
                0 => SpyPhase::Down,
                1 => SpyPhase::Listen,
                2 => SpyPhase::Up,
                t => anyhow::bail!("unknown spy phase {t}"),
            };
            Ok((h, SpyState { phase, since: r.u64()?, after: read_goal(r)? }))
        })?;
        self.heroes = heroes.into_iter().collect();
        self.witnesses = witnesses.into_iter().collect();
        self.spies = spies.into_iter().collect();
        self.reveals = r.vec(|r| r.usize())?;
        self.alms_given = r.vec(|r| r.usize())?.into_iter().collect();
        Ok(())
    }
}

impl Scene {
    /// FUN_00485990
    pub fn is_disguised(&self, h: usize) -> bool {
        self.actions.disguise.heroes.get(&h).is_some_and(|d| d.phase == DisguisePhase::Held)
    }

    pub fn disguise_changing(&self, h: usize) -> bool {
        self.actions.disguise.heroes.get(&h).is_some_and(|d| d.phase != DisguisePhase::Held)
    }

    pub fn disguise_witnessed(&self, o: usize, h: usize) -> bool {
        self.actions.disguise.witnesses.contains(&(o, h))
    }

    pub fn note_disguise_witness(&mut self, o: usize, h: usize) {
        self.actions.disguise.witnesses.insert((o, h));
    }

    pub fn is_spying(&self, h: usize) -> bool {
        self.actions.disguise.spies.contains_key(&h)
    }

    pub fn hero_transitioning(&self, h: usize) -> bool {
        self.disguise_changing(h) || self.is_spying(h) || self.legup_transitioning(h)
    }

    /// Heroes whose listen scan fired since the last call (drained by the script runtime).
    pub fn take_spy_reveals(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.actions.disguise.reveals)
    }

    fn can_self_item(&self, h: usize, item: u32, anim: u16) -> Result<(), &'static str> {
        let hero = self.standing_hero(h)?;
        if !hero.stats.as_ref().is_some_and(|st| st.slots.contains(&item)) {
            return Err("no such item");
        }
        if hero.carrying.is_some() {
            return Err("carrying a body");
        }
        if !AnimTable::new(self.sprites[h].object()).has(anim) {
            return Err("no anim");
        }
        if self.legup_of(h).is_some() {
            return Err("busy");
        }
        Ok(())
    }

    pub fn can_disguise(&self, h: usize) -> Result<(), &'static str> {
        self.can_self_item(h, ITEM_BEGGAR, anims::DISGUISE_ON)?;
        if self.is_spying(h) {
            return Err("busy");
        }
        match self.actions.disguise.heroes.get(&h).map(|d| d.phase) {
            None | Some(DisguisePhase::Held) => Ok(()),
            Some(_) => Err("busy"),
        }
    }

    /// FUN_004e09d0
    pub fn order_disguise(&mut self, h: usize) -> Result<(), &'static str> {
        self.can_disguise(h)?;
        let now = self.actions.now;
        if self.is_disguised(h) {
            self.disguise_off(h, None);
            return Ok(());
        }
        self.begin_self_item(h)?;
        let dir = sprite_dir(&self.sprites[h]);
        self.play(h, anims::DISGUISE_ON, dir, true);
        self.actions.disguise.heroes.insert(h, DisguiseState { phase: DisguisePhase::On, since: now, after: None });
        Ok(())
    }

    pub fn can_spy(&self, h: usize) -> Result<(), &'static str> {
        self.can_self_item(h, ITEM_SPY, anims::LISTEN_DOWN)?;
        if self.actions.disguise.heroes.contains_key(&h) {
            return Err("busy");
        }
        match self.actions.disguise.spies.get(&h).map(|s| s.phase) {
            None | Some(SpyPhase::Listen) => Ok(()),
            Some(_) => Err("busy"),
        }
    }

    /// FUN_004e0bf0
    pub fn order_spy(&mut self, h: usize) -> Result<(), &'static str> {
        self.can_spy(h)?;
        if self.actions.disguise.spies.contains_key(&h) {
            self.spy_up(h, None);
            return Ok(());
        }
        self.begin_self_item(h)?;
        let dir = sprite_dir(&self.sprites[h]);
        self.play(h, anims::LISTEN_DOWN, dir, true);
        let now = self.actions.now;
        self.actions.disguise.spies.insert(h, SpyState { phase: SpyPhase::Down, since: now, after: None });
        Ok(())
    }

    pub(super) fn begin_self_item(&mut self, h: usize) -> Result<(), &'static str> {
        self.cancel_actions(&[h]);
        self.order_stop(&[h]);
        if let Some(m) = self.sprites[h].motion.as_deref_mut() {
            if m.is_moving() {
                return Err("crossing");
            }
            m.crouched = false;
        }
        // [inf]
        self.drop_shield(h);
        Ok(())
    }

    fn disguise_off(&mut self, h: usize, after: Option<Goal>) {
        let dir = sprite_dir(&self.sprites[h]);
        self.play(h, anims::DISGUISE_OFF, dir, true);
        let now = self.actions.now;
        self.actions.disguise.heroes.insert(h, DisguiseState { phase: DisguisePhase::Off, since: now, after });
    }

    fn spy_up(&mut self, h: usize, after: Option<Goal>) {
        let dir = sprite_dir(&self.sprites[h]);
        self.play(h, anims::LISTEN_UP, dir, true);
        let now = self.actions.now;
        self.actions.disguise.spies.insert(h, SpyState { phase: SpyPhase::Up, since: now, after });
    }

    pub(crate) fn disguise_take_moves(&mut self, who: &[usize], area: usize, goal: (f32, f32), run: bool) -> (usize, Vec<usize>) {
        let mut rest = Vec::with_capacity(who.len());
        let mut taken = 0;
        for &i in who {
            if self.hero_down(i) || self.hero_netted(i) {
                rest.push(i);
                continue;
            }
            let g = Some(Goal { area, pos: goal, run });
            if let Some(d) = self.actions.disguise.heroes.get(&i).copied() {
                match d.phase {
                    DisguisePhase::Held => self.disguise_off(i, g),
                    _ => {
                        self.actions.disguise.heroes.insert(i, DisguiseState { after: g, ..d });
                    }
                }
                taken += 1;
            } else if let Some(s) = self.actions.disguise.spies.get(&i).copied() {
                match s.phase {
                    SpyPhase::Up => {
                        self.actions.disguise.spies.insert(i, SpyState { after: g, ..s });
                    }
                    _ => self.spy_up(i, g),
                }
                taken += 1;
            } else {
                rest.push(i);
            }
        }
        (taken, rest)
    }

    fn self_item_len(&self, i: usize) -> u64 {
        let s = &self.sprites[i];
        s.object().groups.get(s.group).map_or(0, crate::anim::group_ticks)
    }

    /// 0x496510
    fn spy_scan(&mut self, h: usize) {
        let hp = self.ai.point3(self, h);
        let mut fired = Vec::new();
        for (k, t) in self.world.targets.targets.iter().enumerate() {
            let tp = match t.sprite {
                Some(s) => self.ai.point3(self, s),
                None => [f32::from(t.x), f32::from(t.y), 0.0],
            };
            if crate::ai::perception::within_listen(hp, tp, LISTEN_RANGE) {
                fired.push(k);
            }
        }
        for k in fired {
            self.world.targets.on_listen(k, h);
        }
        self.actions.disguise.reveals.push(h);
    }

    /// FUN_004a06e0 0x5fc700 [bin]
    pub(crate) fn set_beggar_coins(&mut self, beggar: usize, ignored: bool) {
        let bp = self.feet_of(beggar);
        for c in &mut self.actions.items.coins {
            if (c.pos.0 - bp.0).abs().max((c.pos.1 - bp.1).abs()) < BEGGAR_COIN_RADIUS {
                c.beggar_ignored = ignored;
            }
        }
        let now = self.actions.now;
        for p in &mut self.actions.projectiles {
            if p.kind == Missile::Coin {
                let (x, y, _) = Self::arrow_at(p, now);
                if (x - bp.0).abs().max((y - bp.1).abs()) < BEGGAR_COIN_RADIUS {
                    p.beggar_ignored = ignored;
                }
            }
        }
    }

    /// `FUN_0048e670(passer, beggar)`: whether civilian `npc_sp` gives alms to disguised `beggar`
    /// on this tick [bin].
    fn can_give_alms(&self, npc_sp: usize, beggar: usize) -> bool {
        if self.actions.disguise.alms_given.contains(&npc_sp) {
            return false;
        }
        let Some(npc) = self.actions.npcs.get(&npc_sp) else { return false };
        if !npc.is_civilian
            || npc.down()
            || npc.netted.is_some()
            || npc.money < ALMS_MIN_MONEY
            || self.sprites.get(npc_sp).is_none_or(|s| s.hidden)
        {
            return false;
        }
        if let Some(ni) = self.ai.npc_of(npc_sp)
            && self.ai.npcs[ni].main != crate::ai::main_state::DEFAULT
        {
            return false;
        }
        // Must be walking (`pos != dest` at `0x48e6d4..0x48e6fc`).
        let sp = &self.sprites[npc_sp];
        if !sp.motion.as_deref().is_some_and(|m| m.is_moving()) {
            return false;
        }
        // Must not have witnessed the disguise change (`+0x7e4 == 0`).
        if self.disguise_witnessed(npc_sp, beggar) {
            return false;
        }
        // Same walk area (`[sprite+0xe0]`).
        let beggar_area = self.sprites[beggar].motion.as_deref().and_then(|m| m.area);
        let passer_area = sp.motion.as_deref().and_then(|m| m.area);
        if beggar_area.is_none() || beggar_area != passer_area {
            return false;
        }
        // 0x5fc700
        let p_pos = self.feet_of(npc_sp);
        let p_dir = sprite_dir(sp);
        let b_pos = self.feet_of(beggar);
        let b_dir = sprite_dir(&self.sprites[beggar]);
        let ahead = items::dir_offset(p_dir, ALMS_LOOKAHEAD);
        let v = ((p_pos.0 + ahead.0) - b_pos.0, (p_pos.1 + ahead.1) - b_pos.1);
        if v.0.abs().max(v.1.abs()) > ALMS_RANGE {
            return false;
        }
        let d = dir_from_vector(v.0, v.1);
        let diff = (d + 16 - (b_dir & 15)) & 15;
        diff <= 1 || diff == 15
    }

    /// FUN_004a0670 FUN_0048e870 [bin]
    fn step_beggar_alms(&mut self, beggar: usize) {
        let giver = (0..self.sprites.len()).find(|&si| self.can_give_alms(si, beggar));
        let Some(npc_sp) = giver else { return };
        self.actions.disguise.alms_given.insert(npc_sp);
        if let Some(npc) = self.actions.npcs.get_mut(&npc_sp)
            && npc.money >= ALMS_AMOUNT
        {
            npc.money -= ALMS_AMOUNT;
            self.actions.npc_money_deltas.push((npc_sp, -ALMS_AMOUNT));
        }
        let p_pos = self.feet_of(npc_sp);
        let p_dir = sprite_dir(&self.sprites[npc_sp]);
        let b_pos = self.feet_of(beggar);
        let beggar_layer = self.sprites[beggar].motion.as_deref().map(|m| m.layer);
        let off = items::dir_offset(p_dir, ALMS_THROW_OFFSET);
        let start = (p_pos.0 + off.0, p_pos.1 + off.1);
        let mid = (start.0 + 0.5 * (b_pos.0 - start.0), start.1 + 0.5 * (b_pos.1 - start.1));
        let target = if self
            .nav
            .as_ref()
            .is_some_and(|nav| nav.resolve(mid, beggar_layer, 8).is_some())
        {
            mid
        } else {
            start
        };
        self.launch_alms_coin(npc_sp, (start.0, start.1, 0.0), target);
    }

    /// One tick of every disguise and listen (called after `step_legup`).
    pub(crate) fn step_disguise(&mut self, tick: u64) {
        let who: Vec<usize> = self.actions.disguise.heroes.keys().copied().collect();
        for h in who {
            let Some(d) = self.actions.disguise.heroes.get(&h).copied() else { continue };
            let anim = self.sprites[h].anim;
            let own = match d.phase {
                DisguisePhase::On => anim == anims::DISGUISE_ON,
                DisguisePhase::Held => anim == anims::BEG || anim == anims::DISGUISE_ON,
                DisguisePhase::Off => anim == anims::DISGUISE_OFF,
            };
            let broken = !self.actions.heroes.contains_key(&h)
                || self.hero_down(h)
                || self.hero_netted(h)
                || !own
                || self.actions.heroes.get(&h).is_some_and(|x| x.busy());
            if broken {
                self.actions.disguise.heroes.remove(&h);
                if d.phase != DisguisePhase::On {
                    self.set_beggar_coins(h, false);
                }
                continue;
            }
            match d.phase {
                DisguisePhase::On => {
                    if tick.saturating_sub(d.since) < self.self_item_len(h) {
                        continue;
                    }
                    self.actions.disguise.heroes.insert(h, DisguiseState { phase: DisguisePhase::Held, since: tick, after: None });
                    if let Some(g) = d.after {
                        self.disguise_off(h, Some(g));
                    } else {
                        self.set_beggar_coins(h, true);
                        if AnimTable::new(self.sprites[h].object()).has(anims::BEG) {
                            // [bin]
                            let dir = sprite_dir(&self.sprites[h]);
                            self.play(h, anims::BEG, dir, false);
                        }
                    }
                }
                DisguisePhase::Held => {
                    self.step_beggar_alms(h);
                }
                DisguisePhase::Off => {
                    if tick.saturating_sub(d.since) < self.self_item_len(h) {
                        continue;
                    }
                    self.actions.disguise.heroes.remove(&h);
                    self.set_beggar_coins(h, false);
                    self.hero_idle(h);
                    if let Some(g) = d.after {
                        self.order_move_into(&[h], g.area, g.pos, g.run);
                    }
                }
            }
        }
        let who: Vec<usize> = self.actions.disguise.spies.keys().copied().collect();
        for h in who {
            let Some(s) = self.actions.disguise.spies.get(&h).copied() else { continue };
            let own = match s.phase {
                SpyPhase::Down => anims::LISTEN_DOWN,
                SpyPhase::Listen => anims::LISTEN,
                SpyPhase::Up => anims::LISTEN_UP,
            };
            let broken = !self.actions.heroes.contains_key(&h)
                || self.hero_down(h)
                || self.hero_netted(h)
                || self.sprites[h].anim != own
                || self.actions.heroes.get(&h).is_some_and(|x| x.busy());
            if broken {
                self.actions.disguise.spies.remove(&h);
                continue;
            }
            match s.phase {
                SpyPhase::Down if tick.saturating_sub(s.since) >= self.self_item_len(h) => {
                    if let Some(g) = s.after {
                        self.spy_up(h, Some(g));
                        continue;
                    }
                    let dir = sprite_dir(&self.sprites[h]);
                    self.play(h, anims::LISTEN, dir, false);
                    self.actions.disguise.spies.insert(h, SpyState { phase: SpyPhase::Listen, since: tick, after: None });
                }
                SpyPhase::Listen if tick.saturating_sub(s.since) >= LISTEN_TICKS => {
                    self.spy_scan(h);
                    self.spy_up(h, None);
                }
                SpyPhase::Up if tick.saturating_sub(s.since) >= self.self_item_len(h) => {
                    self.actions.disguise.spies.remove(&h);
                    self.hero_idle(h);
                    if let Some(g) = s.after {
                        self.order_move_into(&[h], g.area, g.pos, g.run);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
