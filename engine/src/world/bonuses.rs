//! Bonus pickups (`ZORG`, `RHElementBonus.cpp`): drawing and hero collection.

use crate::anim::AnimTable;
use crate::formats::mission::{Bonus, Mission};
use crate::formats::rhs::Rhs;
use crate::gamedata::GameData;
use crate::scene::{Sprite, SpriteKind};
use std::collections::HashMap;
use std::sync::Arc;

/// Distance (ground pixels) within which a hero can pick up a bonus item.
pub const BONUS_PICKUP_REACH: f32 = 48.0;
/// Base animation id on `Characters/BONUS_*.rhs` and `Characters/RELIC_*.rhs`.
pub const BONUS_BASE_ANIM: u16 = 190;
/// Dropped coins (purse, alms): +10 money (`0x497a07`) [bin].
pub const COIN_BONUS_KIND: u16 = 9;
/// Coat of arms (subtype `0x12`): `WinBlazon` / `WINNER` add its value to campaign value 3 (`0x5795c0`,
/// `0x45d4eb`) [bin].
pub const SHIELD_BONUS_KIND: u16 = 11;
/// No clover pickup while the band holds this many (`0x4a78c0`) [bin].
pub const CLOVER_CAP: i32 = 10;

/// Items per Sherwood reserve pile: `0x580b70` lays `min(5, left)` on each `#200` point [bin].
pub const RESERVE_STACK: u16 = 5;
/// Hidden pile sprites per kind `0..=8` in the HQ [data]; the mission save needs a fixed sprite list [eng].
const RESERVE_POOL: [usize; 9] = [10, 5, 5, 5, 5, 7, 3, 3, 5];

/// `BonusItem::area` of a reserve pile or trophy laid by the camp; other dynamic bonuses use `-1` [eng].
pub const RESERVE_AREA: i16 = -2;

/// `RELIC_Ampulla`..`RELIC_Sword`, kinds `12..=18`, subtypes `0x1a..=0x20` [data].
pub const RELIC_COUNT: usize = 7;
/// First `ZORG` bonus kind of a relic (`RELIC_Ampulla`); relic `r` is kind `RELIC_BASE_KIND + r`.
pub const RELIC_BASE_KIND: u16 = 12;

/// Relic index `0..=6` of a `ZORG` bonus kind, if it is one.
pub fn relic_of_kind(kind: u16) -> Option<u16> {
    (RELIC_BASE_KIND..RELIC_BASE_KIND + RELIC_COUNT as u16).contains(&kind).then(|| kind - RELIC_BASE_KIND)
}

/// Bonus kind of the pile for production `item_id` (`0x580b70`), inverse of [`bonus_effect`]'s `AddItem` [bin].
pub fn reserve_bonus_kind(item_id: u32) -> Option<u16> {
    Some(match item_id {
        1 => 0,
        5 => 1,
        11 => 2,
        12 => 3,
        13 => 4,
        16 => 5,
        17 => 6,
        19 => 7,
        4 => 8,
        _ => return None,
    })
}

/// A sector's reserve: bonus `kind`, `stock`, and its #200 points `(pos, layer)` in script order.
#[derive(Debug, Clone, PartialEq)]
pub struct ReservePile {
    pub kind: u16,
    pub stock: u16,
    pub points: Vec<((f32, f32), u16)>,
}

/// Character `.rhs` stem for a `ZORG` bonus `kind` (`0..=18`, `Game.exe` `0x4a7389` / `0x4e2aa6`).
pub fn bonus_rhs_stem(kind: u16) -> Option<&'static str> {
    Some(match kind {
        0 => "BONUS_Arrows",
        1 => "BONUS_Stones",
        2 => "BONUS_Apples",
        3 => "BONUS_Ale",
        4 => "BONUS_LegOfLamb",
        5 => "BONUS_Plants",
        6 => "BONUS_Nets",
        7 => "BONUS_WaspsNest",
        8 => "BONUS_MoneyBag",
        9 => "BONUS_GoldBagsRansom",
        10 => "BONUS_FourLeavedClover",
        11 => "BONUS_Shield",
        12 => "RELIC_Ampulla",
        13 => "RELIC_Spoon",
        14 => "RELIC_Crown",
        15 => "RELIC_Stamp",
        16 => "RELIC_Sceptre",
        17 => "RELIC_Book",
        18 => "RELIC_Sword",
        _ => return None,
    })
}

/// Object subtype (`actor+0xb0`) of a bonus kind (`0x4a7389`).
pub fn bonus_subtype(kind: u16) -> u16 {
    match kind {
        0 => 0x11,
        1 => 0x18,
        2 => 0x10,
        3 => 0x0f,
        4 => 0x13,
        5 => 0x15,
        6 => 0x14,
        7 => 0x19,
        8 => 0x16,
        9 => 0x17,
        10 => 0x0e,
        11 => 0x12,
        12 => 0x1a,
        13 => 0x1b,
        14 => 0x1c,
        15 => 0x1d,
        16 => 0x1e,
        17 => 0x1f,
        18 => 0x20,
        other => other,
    }
}

/// Effect of picking up a `ZORG` bonus (`0x4a7240`, `0x4a7b30`, `0x49795b..0x497b15`, `0x49fbf0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BonusEffect {
    /// Item ids: 1 arrows, 4 money pouch, 5 stones, 11 apples, 12 ale, 13 meat, 16 plants, 17 nets, 19 wasps.
    AddItem { item_id: u32, amount: u16 },
    /// Credit gold to the mission/campaign purse (`FUN_00450b60(1, amount)`): `BONUS_GoldBagsRansom`.
    AddMoney(i32),
    /// Campaign counter 0 (`0x497989`), refused at [`CLOVER_CAP`]; turns a lethal blow on a named hero into a KO
    /// (`0x49fa20`).
    Clover,
    /// Shield (`BONUS_Shield`, `kind == 11`).
    Shield,
    /// Special relic (`kind 12..=18` → relic index `0..=6`, `RELIC_Ampulla`..`RELIC_Sword`).
    Relic(u16),
}

/// Kind 8 adds pouch item 4 (`0x4a7288`); kind 9 adds gold by value 1..=5: 100, 500, 1000, 2500, 5000
/// (`0x4a7b30`).
pub fn bonus_effect(kind: u16, value: u16) -> Option<BonusEffect> {
    Some(match kind {
        0 => BonusEffect::AddItem { item_id: 1, amount: value },
        1 => BonusEffect::AddItem { item_id: 5, amount: value },
        2 => BonusEffect::AddItem { item_id: 11, amount: value },
        3 => BonusEffect::AddItem { item_id: 12, amount: value },
        4 => BonusEffect::AddItem { item_id: 13, amount: value },
        5 => BonusEffect::AddItem { item_id: 16, amount: value },
        6 => BonusEffect::AddItem { item_id: 17, amount: value },
        7 => BonusEffect::AddItem { item_id: 19, amount: value },
        8 => BonusEffect::AddItem { item_id: 4, amount: value },
        9 => {
            let gold = match value {
                1 => 100,
                2 => 500,
                3 => 1000,
                4 => 2500,
                5 => 5000,
                v => v as i32,
            };
            BonusEffect::AddMoney(gold)
        }
        10 => BonusEffect::Clover,
        11 => BonusEffect::Shield,
        12..=18 => BonusEffect::Relic(kind - 12),
        _ => return None,
    })
}

/// One placed `ZORG` bonus pickup in the scene.
#[derive(Debug, Clone)]
pub struct BonusItem {
    pub index: usize,
    pub kind: u16,
    pub value: u16,
    pub x: u16,
    pub y: u16,
    pub facing: u8,
    pub layer: u16,
    pub area: i16,
    pub collected: bool,
    pub sprite: Option<usize>,
}

/// Event emitted when a hero picks up a bonus item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BonusEvent {
    Collected {
        bonus: usize,
        hero: usize,
        kind: u16,
        value: u16,
    },
}

/// Manages all `ZORG` bonus pickups of a mission.
#[derive(Debug, Clone, Default)]
pub struct BonusSystem {
    pub bonuses: Vec<BonusItem>,
    /// Static `ZORG` bonuses lead [`Self::bonuses`]; the rest are dynamic drops.
    base_count: usize,
    /// `(hero_sprite_idx, bonus_idx)` of the in-flight walk-to-collect orders, one per hero: each PC owns its walk
    /// and take elements, as for scrolls (`0x4b26a0`) [bin].
    pub pending: Vec<(usize, usize)>,
    /// Script-facing collection queue (drained by `ScriptRuntime::bonuses_taken`).
    pub events: Vec<BonusEvent>,
    /// Pickup effects for the inventories, separate so script polling cannot take them.
    pending_action_effects: Vec<BonusEvent>,
    /// Campaign counter 0 (`+0x94`) [bin].
    pub clovers: i32,
    /// `(hero, bonus)` walks that arrived this tick (`Scene::pick_up_bonus`).
    arrived: Vec<(usize, usize)>,
    /// Heroes saved by a clover (`0x49f510`): KO meter held at 300 to mission end [bin].
    pub lucky: std::collections::BTreeSet<usize>,
    /// Sherwood only: hidden pile sprites `(kind, sprite)` and one trophy sprite per relic kind.
    reserve_pool: Vec<(u16, usize)>,
    /// Art for Easy clovers revealed by beggars (0x4ba5d0).
    beggar_clover: Option<Arc<Rhs>>,
}

impl BonusSystem {
    /// Spawn `ZORG` bonus sprites into `sprites`.
    pub fn attach(
        gd: &GameData,
        mission: &Mission,
        sprites: &mut Vec<Sprite>,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut cache: HashMap<&'static str, Option<Arc<Rhs>>> = HashMap::new();
        let mut bonuses = Vec::with_capacity(mission.bonuses.len());
        for (index, rec) in mission.bonuses.iter().enumerate() {
            let sprite = bonus_rhs_stem(rec.kind).and_then(|stem| {
                let rhs = cache.entry(stem).or_insert_with(|| {
                    let loaded = gd
                        .character_path(stem)
                        .and_then(|p| Rhs::load_shared(&p).ok());
                    if loaded.is_none() {
                        warnings.push(format!("missing character {stem}.rhs for ZORG bonus"));
                    }
                    loaded
                });
                rhs.as_ref()
                    .and_then(|r| spawn_bonus_sprite(r, rec, index, sprites))
            });
            bonuses.push(BonusItem {
                index,
                kind: rec.kind,
                value: rec.value,
                x: rec.x,
                y: rec.y,
                facing: (rec.dir & 15) as u8,
                layer: rec.layer,
                area: rec.area,
                collected: false,
                sprite,
            });
        }
        let beggar_clover = if mission.scrolls.iter().any(|s| s.enabled[0] == 0) {
            let stem = bonus_rhs_stem(10).unwrap();
            cache.entry(stem).or_insert_with(|| {
                gd.character_path(stem).and_then(|p| Rhs::load_shared(&p).ok())
            }).clone()
        } else {
            None
        };
        let base_count = bonuses.len();
        let mut reserve_pool = Vec::new();
        if mission.level.eq_ignore_ascii_case(crate::campaign::HQ_FILE) {
            let piles = RESERVE_POOL.iter().enumerate().map(|(k, &n)| (k as u16, n, "Sherwood reserve piles"));
            // Royal treasure display (sector 12, 0x580e80) [eng].
            let trophies = (0..RELIC_COUNT as u16).map(|r| (RELIC_BASE_KIND + r, 1, "the Sherwood trophies"));
            for (kind, n, purpose) in piles.chain(trophies) {
                let Some(stem) = bonus_rhs_stem(kind) else { continue };
                let rhs = cache.entry(stem).or_insert_with(|| {
                    gd.character_path(stem).and_then(|p| Rhs::load_shared(&p).ok())
                });
                let Some(rhs) = rhs.clone() else {
                    warnings.push(format!("missing character {stem}.rhs for {purpose}"));
                    continue;
                };
                for slot in 0..n {
                    if let Some(si) = spawn_pile_sprite(&rhs, kind, slot, sprites) {
                        reserve_pool.push((kind, si));
                    }
                }
            }
        }
        Self {
            bonuses,
            base_count,
            pending: Vec::new(),
            events: Vec::new(),
            pending_action_effects: Vec::new(),
            clovers: 0,
            arrived: Vec::new(),
            lucky: Default::default(),
            reserve_pool,
            beggar_clover,
        }
    }

    /// 0x4ba5d0 creates bonus kind 10 at the scroll. Reuse its hidden sprite slot so the
    /// sprite count and all other indices stay stable across mission saves [eng].
    pub fn reveal_clover(&mut self, scroll: &mut super::Scroll, sprites: &mut [Sprite]) {
        let Some(si) = scroll.sprite.take() else { return };
        self.spawn_item_drop(10, si, (scroll.x as f32, scroll.y as f32), scroll.layer);
        self.bind_clover(&mut sprites[si]);
        sprites[si].hidden = false;
    }

    fn bind_clover(&self, sp: &mut Sprite) {
        let Some(rhs) = &self.beggar_clover else { return };
        let obj = &rhs.objects[0];
        sp.kind = SpriteKind::Bonus;
        sp.rhs = rhs.clone();
        sp.group = AnimTable::new(obj).group(obj, BONUS_BASE_ANIM, 0).unwrap_or(0);
        sp.anim = obj.groups[sp.group].anim_id;
        sp.origin = (sp.pos.0 - obj.anchor.0 as i32, sp.pos.1 - obj.anchor.1 as i32);
    }

    /// Sprite art is mission data, omitted from saves. Reapply the Easy substitution on load.
    pub(crate) fn restore_clovers(&self, sprites: &mut [Sprite]) {
        for b in &self.bonuses[self.base_count..] {
            if b.kind == 10 && let Some(sp) = b.sprite.and_then(|i| sprites.get_mut(i)) {
                self.bind_clover(sp);
            }
        }
    }

    /// Re-bind `BonusItem::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        for b in self.bonuses.iter_mut().take(self.base_count) {
            let label = bonus_label(b.index);
            b.sprite = sprites
                .iter()
                .position(|sp| sp.kind == SpriteKind::Bonus && sp.label == label);
        }
        let mut slots = [0usize; 19];
        for (kind, si) in &mut self.reserve_pool {
            let slot = slots.get_mut(usize::from(*kind)).map_or(0, |n| {
                *n += 1;
                *n - 1
            });
            let label = pile_label(*kind, slot);
            if let Some(i) = sprites.iter().position(|sp| sp.kind == SpriteKind::Bonus && sp.label == label) {
                *si = i;
            }
        }
    }

    /// Piles / trophies already laid ([`RESERVE_AREA`]); older saves used area `-1` on a pool sprite.
    pub fn reserve_spawned(&self) -> bool {
        self.bonuses[self.base_count..].iter().any(|b| self.is_reserve(b))
    }

    fn is_reserve(&self, b: &BonusItem) -> bool {
        b.area == RESERVE_AREA
            || (b.area == -1
                && b.kind != COIN_BONUS_KIND
                && b.sprite.is_some_and(|si| self.reserve_pool.iter().any(|&(_, p)| p == si)))
    }

    /// `0x580b70` [bin]: lay piles of `min(5, left)` on the #200 points in order until the stock is used up;
    /// points beyond the pool get none [eng].
    pub fn spawn_reserve(&mut self, piles: &[ReservePile], sprites: &mut [Sprite]) {
        let mut used = vec![false; self.reserve_pool.len()];
        for pile in piles {
            let mut left = pile.stock;
            for &(pos, layer) in &pile.points {
                if left == 0 {
                    break;
                }
                let Some(pi) = (0..self.reserve_pool.len()).find(|&i| !used[i] && self.reserve_pool[i].0 == pile.kind) else {
                    break;
                };
                used[pi] = true;
                let si = self.reserve_pool[pi].1;
                let n = left.min(RESERVE_STACK);
                left -= n;
                self.place_pile(sprites, si, pile.kind, n, pos, layer);
            }
        }
    }

    /// `0x580e80` [bin]: lay the collected relics, one per point, in order; a relic listed twice shows once [eng].
    pub fn spawn_trophies(&mut self, relics: &[u16], points: &[((f32, f32), u16)], sprites: &mut [Sprite]) {
        let mut laid: Vec<u16> = Vec::new();
        let mut points = points.iter();
        for &relic in relics {
            if laid.contains(&relic) {
                continue;
            }
            let kind = RELIC_BASE_KIND + relic;
            let Some(&(_, si)) = self.reserve_pool.iter().find(|(k, _)| *k == kind) else { continue };
            let Some(&(pos, layer)) = points.next() else { break };
            laid.push(relic);
            self.place_pile(sprites, si, kind, 1, pos, layer);
        }
    }

    fn place_pile(&mut self, sprites: &mut [Sprite], si: usize, kind: u16, value: u16, pos: (f32, f32), layer: u16) {
        let (x, y) = (pos.0.round().clamp(0.0, u16::MAX as f32) as u16, pos.1.round().clamp(0.0, u16::MAX as f32) as u16);
        if let Some(sp) = sprites.get_mut(si) {
            let anchor = sp.rhs.objects[sp.object].anchor;
            sp.pos = (i32::from(x), i32::from(y));
            sp.origin = (sp.pos.0 - anchor.0 as i32, sp.pos.1 - anchor.1 as i32);
            sp.sort_y = sp.pos.1;
            sp.hidden = false;
        }
        let index = self.bonuses.len();
        self.bonuses.push(BonusItem {
            index,
            kind,
            value,
            x,
            y,
            facing: 0,
            layer,
            area: RESERVE_AREA,
            collected: false,
            sprite: Some(si),
        });
    }

    /// Trophies are display only [eng]: picking one up would append it to `campaign+0x84` again (`0x456af0`)
    /// [bin].
    pub fn is_trophy(&self, bonus_idx: usize) -> bool {
        bonus_idx >= self.base_count && self.bonuses.get(bonus_idx).is_some_and(|b| relic_of_kind(b.kind).is_some())
    }

    /// `(bonus, relic 0..=6)` of collected static relics (`0x497ade`) [bin].
    pub fn relics_collected(&self) -> Vec<(usize, u16)> {
        self.bonuses[..self.base_count]
            .iter()
            .filter(|b| b.collected)
            .filter_map(|b| Some((b.index, relic_of_kind(b.kind)?)))
            .collect()
    }

    /// `0x580430` [bin]: stock = sum of the piles still on the ground, per kind `0..=8`; arrows stuck in the
    /// ground are not kept here [eng].
    pub fn reserve_left(&self) -> [u16; 9] {
        let mut left = [0u16; 9];
        for b in &self.bonuses[self.base_count..] {
            if !b.collected && self.is_reserve(b) && let Some(n) = left.get_mut(usize::from(b.kind)) {
                *n = n.saturating_add(b.value);
            }
        }
        left
    }

    /// Number of static `ZORG` bonuses loaded from the mission file.
    pub fn base_count(&self) -> usize {
        self.base_count
    }

    /// True if `bonus_idx` is a dynamically spawned coin drop rather than a static `ZORG` bonus.
    pub fn is_dynamic(&self, bonus_idx: usize) -> bool {
        bonus_idx >= self.base_count
    }

    /// A dropped coin sprite as a pickup (`0x497a07`) [bin].
    pub fn spawn_coin_drop(&mut self, sprite: usize, pos: (f32, f32), layer: u16, value: u16) -> usize {
        self.spawn_drop(COIN_BONUS_KIND, value, sprite, pos, layer)
    }

    /// Register a net or ale lying on the map as a pickup of one charge (bonus kind `kind`) [bin].
    pub fn spawn_item_drop(&mut self, kind: u16, sprite: usize, pos: (f32, f32), layer: u16) -> usize {
        self.spawn_drop(kind, 1, sprite, pos, layer)
    }

    fn spawn_drop(&mut self, kind: u16, value: u16, sprite: usize, pos: (f32, f32), layer: u16) -> usize {
        self.remove_coin_drop(sprite);
        let index = self.bonuses.len();
        self.bonuses.push(BonusItem {
            index,
            kind,
            value,
            x: pos.0.round().clamp(0.0, u16::MAX as f32) as u16,
            y: pos.1.round().clamp(0.0, u16::MAX as f32) as u16,
            facing: 0,
            layer,
            area: -1,
            collected: false,
            sprite: Some(sprite),
        });
        index
    }

    /// Mark any uncollected dynamic drop (coin, net, ale) bound to `sprite` as gone (e.g. a guard picked it up).
    pub fn remove_coin_drop(&mut self, sprite: usize) {
        for b in self.bonuses.iter_mut().skip(self.base_count) {
            if !b.collected && b.sprite == Some(sprite) {
                b.collected = true;
                b.sprite = None;
                self.pending.retain(|&(_, bi)| bi != b.index);
            }
        }
    }

    /// Replace dynamic coin drop bonuses (`base_count..`) when restoring a mission save.
    pub fn restore_dynamic_bonuses(&mut self, mut extra: Vec<BonusItem>) {
        self.bonuses.truncate(self.base_count);
        for (offset, b) in extra.iter_mut().enumerate() {
            b.index = self.base_count + offset;
        }
        self.bonuses.extend(extra);
    }

    /// Whether the mouse finds it. Not a coat of arms: the level's script awards it (`0x4a7897`) [bin].
    pub fn is_pickable(&self, b: &BonusItem) -> bool {
        !b.collected && b.kind != SHIELD_BONUS_KIND && !self.is_trophy(b.index)
    }

    /// Visible uncollected bonus item whose rendered frame covers `p`.
    pub fn bonus_at(
        &self,
        p: (f32, f32),
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        bank: Option<&crate::formats::bank::SpriteBank>,
        tick: u64,
    ) -> Option<usize> {
        self.bonuses
            .iter()
            .filter(|b| self.is_pickable(b))
            .filter_map(|b| {
                let i = b.sprite?;
                let sp = sprites.get(i)?;
                (!sp.hidden && crate::scene::pickup_hit(sp, frame_sizes, bank, p, tick))
                    .then_some((sp.sort_y_at(tick), i, b.index))
            })
            .max_by_key(|&(depth, sprite, _)| (depth, sprite))
            .map(|(_, _, bonus)| bonus)
    }

    /// Mark a bonus taken whose effect the caller applied.
    pub fn collect_applied(&mut self, hero: usize, bonus_idx: usize, sprites: &mut [Sprite]) -> Option<BonusEvent> {
        let ev = self.collect_now(hero, bonus_idx, sprites)?;
        if self.pending_action_effects.last() == Some(&ev) {
            self.pending_action_effects.pop();
        }
        Some(ev)
    }

    /// Only part was taken: `rest` stays on the ground (`0x49fbf0`) [bin].
    pub fn leave_rest(&mut self, bonus_idx: usize, rest: u16) {
        if let Some(b) = self.bonuses.get_mut(bonus_idx) {
            b.value = rest;
        }
        self.pending.retain(|&(_, bi)| bi != bonus_idx);
    }

    /// Drop `hero`'s walk-to-collect order.
    pub fn cancel_pending(&mut self, hero: usize) {
        self.pending.retain(|&(h, _)| h != hero);
    }

    /// `hero` walks to take `bonus`; replaces his previous order and nobody else's.
    pub fn order_pickup(&mut self, hero: usize, bonus: usize) {
        self.cancel_pending(hero);
        self.pending.push((hero, bonus));
    }

    /// `hero`'s walk-to-collect order, if any.
    pub fn pending_of(&self, hero: usize) -> Option<usize> {
        self.pending.iter().find(|&&(h, _)| h == hero).map(|&(_, b)| b)
    }

    /// Walk-to-collect orders that arrived since the last call.
    pub fn take_arrivals(&mut self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.arrived)
    }

    /// Pick up bonus `bonus_idx` immediately with `hero`.
    pub fn collect_now(
        &mut self,
        hero: usize,
        bonus_idx: usize,
        sprites: &mut [Sprite],
    ) -> Option<BonusEvent> {
        let b = self.bonuses.get_mut(bonus_idx)?;
        if b.collected || (bonus_idx >= self.base_count && relic_of_kind(b.kind).is_some()) {
            return None;
        }
        b.collected = true;
        if let Some(si) = b.sprite
            && let Some(sp) = sprites.get_mut(si)
        {
            sp.hidden = true;
        }
        if bonus_idx >= self.base_count {
            b.sprite = None;
        }
        self.pending.retain(|&(h, bi)| !(h == hero && bi == bonus_idx));
        let ev = BonusEvent::Collected {
            bonus: bonus_idx,
            hero,
            kind: b.kind,
            value: b.value,
        };
        self.events.push(ev.clone());
        self.pending_action_effects.push(ev.clone());
        Some(ev)
    }

    /// Advance the heroes' walk-to-collect orders, each on its own.
    pub fn step(&mut self, sprites: &mut [Sprite]) {
        let mut pending = std::mem::take(&mut self.pending);
        pending.retain(|&(hero, bonus_idx)| {
            let Some(b) = self.bonuses.get(bonus_idx).filter(|b| !b.collected) else { return false };
            let Some(hs) = sprites.get(hero).filter(|hs| !hs.hidden) else { return false };
            let (hx, hy, moving, here) = hs
                .motion
                .as_deref()
                .map_or((hs.pos.0 as f32, hs.pos.1 as f32, false, true), |m| (m.pos.0, m.pos.1, m.is_moving(), m.layer == b.layer));
            if here && crate::actions::ground_dist((hx, hy), (b.x as f32, b.y as f32)) <= BONUS_PICKUP_REACH {
                self.arrived.push((hero, bonus_idx));
                return false;
            }
            moving
        });
        self.pending = pending;
    }

    pub fn drain_events(&mut self) -> Vec<BonusEvent> {
        std::mem::take(&mut self.events)
    }

    /// Collected events for the inventories, independent of [`Self::drain_events`] (the script's).
    pub fn drain_action_effects(&mut self) -> Vec<BonusEvent> {
        std::mem::take(&mut self.pending_action_effects)
    }

    /// Snapshot pending gameplay bonus effects for mission save determinism.
    pub fn pending_action_effects(&self) -> &[BonusEvent] {
        &self.pending_action_effects
    }

    /// Restore pending gameplay bonus effects from a mission save.
    pub fn restore_pending_action_effects(&mut self, effects: Vec<BonusEvent>) {
        self.pending_action_effects = effects;
    }
}

fn bonus_label(index: usize) -> String {
    format!("bonus_{index}")
}

fn pile_label(kind: u16, slot: usize) -> String {
    format!("reserve_{kind}_{slot}")
}

/// A hidden Sherwood reserve pile sprite (placed by [`BonusSystem::spawn_reserve`]).
fn spawn_pile_sprite(rhs: &Arc<Rhs>, kind: u16, slot: usize, sprites: &mut Vec<Sprite>) -> Option<usize> {
    let obj = rhs.objects.first()?;
    let table = AnimTable::new(obj);
    let gi = table.group(obj, BONUS_BASE_ANIM, 0).or((!obj.groups.is_empty()).then_some(0))?;
    let idx = sprites.len();
    sprites.push(Sprite {
        kind: SpriteKind::Bonus,
        label: pile_label(kind, slot),
        rhs: rhs.clone(),
        object: 0,
        group: gi,
        pos: (0, 0),
        origin: (0, 0),
        sort_y: 0,
        anim: obj.groups[gi].anim_id,
        walk: None,
        hidden: true,
        anim_start: 0,
        anim_hold: false,
        motion: None,
    });
    Some(idx)
}

fn spawn_bonus_sprite(
    rhs: &Arc<Rhs>,
    rec: &Bonus,
    index: usize,
    sprites: &mut Vec<Sprite>,
) -> Option<usize> {
    let obj = rhs.objects.first()?;
    let facing = (rec.dir & 15) as u8;
    let table = AnimTable::new(obj);
    let gi = table
        .group(obj, BONUS_BASE_ANIM, facing)
        .or_else(|| table.group(obj, BONUS_BASE_ANIM, 0))
        .or((!obj.groups.is_empty()).then_some(0))?;
    let pos = (rec.x as i32, rec.y as i32);
    let origin = (pos.0 - obj.anchor.0 as i32, pos.1 - obj.anchor.1 as i32);
    let idx = sprites.len();
    sprites.push(Sprite {
        kind: SpriteKind::Bonus,
        label: bonus_label(index),
        rhs: rhs.clone(),
        object: 0,
        group: gi,
        pos,
        origin,
        sort_y: pos.1,
        anim: obj.groups[gi].anim_id,
        walk: None,
        hidden: false,
        anim_start: 0,
        anim_hold: false,
        motion: None,
    });
    Some(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bonus_effect_matches_game_exe_tables() {
        assert_eq!(bonus_effect(0, 5), Some(BonusEffect::AddItem { item_id: 1, amount: 5 }));
        assert_eq!(bonus_effect(1, 3), Some(BonusEffect::AddItem { item_id: 5, amount: 3 }));
        assert_eq!(bonus_effect(2, 2), Some(BonusEffect::AddItem { item_id: 11, amount: 2 }));
        assert_eq!(bonus_effect(3, 1), Some(BonusEffect::AddItem { item_id: 12, amount: 1 }));
        assert_eq!(bonus_effect(4, 2), Some(BonusEffect::AddItem { item_id: 13, amount: 2 }));
        assert_eq!(bonus_effect(5, 4), Some(BonusEffect::AddItem { item_id: 16, amount: 4 }));
        assert_eq!(bonus_effect(6, 1), Some(BonusEffect::AddItem { item_id: 17, amount: 1 }));
        assert_eq!(bonus_effect(7, 2), Some(BonusEffect::AddItem { item_id: 19, amount: 2 }));
        // MoneyBag (kind 8) is throwable pouch item 4, NOT purse gold.
        assert_eq!(bonus_effect(8, 3), Some(BonusEffect::AddItem { item_id: 4, amount: 3 }));
        // GoldBagsRansom (kind 9) maps tiers 1..=5 via 0x4a7b30.
        assert_eq!(bonus_effect(9, 1), Some(BonusEffect::AddMoney(100)));
        assert_eq!(bonus_effect(9, 2), Some(BonusEffect::AddMoney(500)));
        assert_eq!(bonus_effect(9, 3), Some(BonusEffect::AddMoney(1000)));
        assert_eq!(bonus_effect(9, 4), Some(BonusEffect::AddMoney(2500)));
        assert_eq!(bonus_effect(9, 5), Some(BonusEffect::AddMoney(5000)));
        assert_eq!(bonus_effect(9, 250), Some(BonusEffect::AddMoney(250)));
        assert_eq!(bonus_effect(10, 1), Some(BonusEffect::Clover));
        assert_eq!(bonus_effect(11, 2), Some(BonusEffect::Shield));
        for k in 12..=18 {
            assert_eq!(bonus_effect(k, 1), Some(BonusEffect::Relic(k - 12)));
        }
        assert_eq!(bonus_effect(19, 1), None);
    }

    /// Only a camp-laid bonus marks the reserve as laid.
    #[test]
    fn only_camp_laid_bonuses_mark_the_reserve() {
        let mut b = BonusSystem::default();
        let stray = |area| BonusItem { index: 0, kind: 0, value: 4, x: 0, y: 0, facing: 0, layer: 0, area, collected: false, sprite: None };
        b.bonuses.push(stray(-1));
        assert!(!b.reserve_spawned());
        assert_eq!(b.reserve_left()[0], 0);
        b.bonuses.push(BonusItem { index: 1, ..stray(RESERVE_AREA) });
        assert!(b.reserve_spawned());
        assert_eq!(b.reserve_left()[0], 4);
        assert_eq!(relic_of_kind(12), Some(0));
        assert_eq!(relic_of_kind(18), Some(6));
        assert_eq!(relic_of_kind(11), None);
    }
}
