//! Bonus pickups (`ZORG`, `RHElementBonus.cpp`): drawing and hero collection.

use crate::anim::AnimTable;
use crate::formats::mission::{Bonus, Mission};
use crate::formats::rhs::Rhs;
use crate::gamedata::GameData;
use crate::scene::{PICK_TOLERANCE, Sprite, SpriteKind, sprite_contains_point};
use std::collections::HashMap;
use std::rc::Rc;

/// Distance (ground pixels) within which a hero can pick up a bonus item.
pub const BONUS_PICKUP_REACH: f32 = 48.0;
/// Base animation id on `Characters/BONUS_*.rhs` and `Characters/RELIC_*.rhs`.
pub const BONUS_BASE_ANIM: u16 = 190;
/// `ZORG` bonus kind used for dynamically dropped coins (thrown purse / beggar alms; `bonus_effect(9, 10)`
/// returns `BonusEffect::AddMoney(10)`, matching `Game.exe` `Coin` `+0xb0 == 8` pickup at `0x497a07`) [bin].
pub const COIN_BONUS_KIND: u16 = 9;
/// `ZORG` bonus kind of a coat of arms (`BONUS_Shield`, subtype `0x12`): `WinBlazon` / `WINNER`
/// add its value to campaign value 3 (`0x5795c0`, `0x45d4eb`) [bin].
pub const SHIELD_BONUS_KIND: u16 = 11;
/// A four-leaved clover cannot be picked up while the band holds this many (`FUN_004a78c0`: subtype
/// 0xe refused when campaign counter 0 `> 9`) [bin].
pub const CLOVER_CAP: i32 = 10;

/// Items per Sherwood reserve pile: `0x580b70` lays `min(5, left)` on each `#200` point [bin].
pub const RESERVE_STACK: u16 = 5;
/// Hidden pile sprites allocated per item bonus kind `0..=8` in the HQ (the shipped
/// `InitializeProductionZones` point counts, `ProductionKind::default_spawn_points`) [data]; the
/// mission save needs a fixed sprite list, so piles cannot be created later [eng].
const RESERVE_POOL: [usize; 9] = [10, 5, 5, 5, 5, 7, 3, 3, 5];

/// `BonusItem::area` of a Sherwood reserve pile or trophy (`spawn_reserve` / `spawn_trophies`): the
/// explicit "laid by the camp" mark, carried by the mission save's dynamic bonuses (review R33 L7)
/// [eng]. Other dynamic bonuses (coin drops) use `-1`.
pub const RESERVE_AREA: i16 = -2;

/// Number of royal treasures (`RELIC_Ampulla`..`RELIC_Sword`, `ZORG` kinds `12..=18`, object
/// subtypes `0x1a..=0x20`). One lies in each of S05, S04, H10, H09, H03, H04 and H07 [data].
pub const RELIC_COUNT: usize = 7;
/// First `ZORG` bonus kind of a relic (`RELIC_Ampulla`); relic `r` is kind `RELIC_BASE_KIND + r`.
pub const RELIC_BASE_KIND: u16 = 12;

/// Relic index `0..=6` of a `ZORG` bonus kind, if it is one.
pub fn relic_of_kind(kind: u16) -> Option<u16> {
    (RELIC_BASE_KIND..RELIC_BASE_KIND + RELIC_COUNT as u16).contains(&kind).then(|| kind - RELIC_BASE_KIND)
}

/// `ZORG` bonus kind of the pile Sherwood lays out for production `item_id` (`0x580b70` →
/// `FUN_004a70c0(item, 0, n)`, the same bonus object as a mission `ZORG` record; inverse of
/// [`bonus_effect`]'s `AddItem`) [bin].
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

/// One Sherwood production sector's reserve to lay out: bonus `kind`, `stock`, and its `#200`
/// spawn points `(pos, layer)` in script order.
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

/// Engine object subtype (`actor+0xb0`) for a `ZORG` bonus `kind` (`0x4a7389`); relics `12..=18`
/// map to `0x1a..=0x20` for `GetSpecialItem` (#215).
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

/// Concrete gameplay effect of picking up a `ZORG` bonus (`Game.exe` `0x4a7240`, `0x4a7b30`,
/// `0x49795b..0x497b15`, `0x49fbf0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BonusEffect {
    /// Add `amount` units of inventory item `item_id` (1=arrows, 4=throwable money bag,
    /// 5=stones, 11=apples, 12=ale, 13=leg of lamb, 16=plants, 17=nets, 19=wasps' nest).
    AddItem { item_id: u32, amount: u16 },
    /// Credit gold to the mission/campaign purse (`FUN_00450b60(1, amount)`): `BONUS_GoldBagsRansom`.
    AddMoney(i32),
    /// Four-leaved clover (`BONUS_FourLeavedClover`): adds `value` to campaign counter 0
    /// (`0x497989`: `FUN_00450b60(0, value)`); refused at [`CLOVER_CAP`]. A clover turns a lethal
    /// blow on a named hero into a knock-out (`0x49fa20`, see `Scene::clover_saves`).
    Clover,
    /// Shield (`BONUS_Shield`, `kind == 11`).
    Shield,
    /// Special relic (`kind 12..=18` → relic index `0..=6`, `RELIC_Ampulla`..`RELIC_Sword`).
    Relic(u16),
}

/// Map a `ZORG` bonus `(kind, value)` to its gameplay effect (`Game.exe` `0x4a7240` / `0x4a7b30` /
/// `0x49795b..0x497b15`).
///
/// Notable distinction verified in `Game.exe`:
/// - `kind == 8` (`BONUS_MoneyBag`, subtype `0x16`) adds throwable money-pouch item `4` (`0x4a7288`).
/// - `kind == 9` (`BONUS_GoldBagsRansom`, subtype `0x17`) credits campaign purse gold (`0x4a7b30`:
///   `1 => 100`, `2 => 500`, `3 => 1000`, `4 => 2500`, `5 => 5000`, other => `value as i32`).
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
    /// Number of static `ZORG` mission bonuses at the head of [`Self::bonuses`]; entries at
    /// `base_count..` are dynamically spawned coin drops (purse scatter / beggar alms).
    base_count: usize,
    /// `(hero_sprite_idx, bonus_idx)` of an in-flight walk-to-collect order.
    pub pending: Option<(usize, usize)>,
    /// Script-facing collection queue (drained by `ScriptRuntime::bonuses_taken`).
    pub events: Vec<BonusEvent>,
    /// Gameplay/inventory-facing collection queue (drained by `actions` / Phase 3 via
    /// [`Self::drain_action_effects`]) so script polling never steals pickup effects from hero
    /// inventories.
    pending_action_effects: Vec<BonusEvent>,
    /// Four-leaved clovers the band holds (campaign counter 0, `+0x94` of the campaign object; read by
    /// `FUN_00452030(0)`) [bin].
    pub clovers: i32,
    /// `(hero, bonus)` walk-to-collect orders that reached their bonus this tick; the scene decides
    /// what the hero can take (`Scene::pick_up_bonus`).
    arrived: Vec<(usize, usize)>,
    /// Heroes saved by a clover (`+0x600` → `+0x16`, `FUN_0049f510`): knocked out with the KO meter
    /// held at 300 until the end of the mission [bin].
    pub lucky: std::collections::BTreeSet<usize>,
    /// Sherwood only: hidden pile sprites `(kind, sprite)` for [`Self::spawn_reserve`], and one
    /// trophy sprite per relic kind `12..=18` for [`Self::spawn_trophies`].
    reserve_pool: Vec<(u16, usize)>,
}

impl BonusSystem {
    /// Spawn `ZORG` bonus sprites into `sprites`.
    pub fn attach(
        gd: &GameData,
        mission: &Mission,
        sprites: &mut Vec<Sprite>,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut cache: HashMap<&'static str, Option<Rc<Rhs>>> = HashMap::new();
        let mut bonuses = Vec::with_capacity(mission.bonuses.len());
        for (index, rec) in mission.bonuses.iter().enumerate() {
            let sprite = bonus_rhs_stem(rec.kind).and_then(|stem| {
                let rhs = cache.entry(stem).or_insert_with(|| {
                    let loaded = gd
                        .character_path(stem)
                        .and_then(|p| std::fs::read(&p).ok())
                        .and_then(|d| Rhs::parse(&d).ok())
                        .map(Rc::new);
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
        let base_count = bonuses.len();
        let mut reserve_pool = Vec::new();
        if mission.level.eq_ignore_ascii_case(crate::campaign::HQ_FILE) {
            for (kind, &n) in RESERVE_POOL.iter().enumerate() {
                let kind = kind as u16;
                let Some(stem) = bonus_rhs_stem(kind) else { continue };
                let rhs = cache.entry(stem).or_insert_with(|| {
                    gd.character_path(stem).and_then(|p| std::fs::read(&p).ok()).and_then(|d| Rhs::parse(&d).ok()).map(Rc::new)
                });
                let Some(rhs) = rhs.clone() else {
                    warnings.push(format!("missing character {stem}.rhs for Sherwood reserve piles"));
                    continue;
                };
                for slot in 0..n {
                    if let Some(si) = spawn_pile_sprite(&rhs, kind, slot, sprites) {
                        reserve_pool.push((kind, si));
                    }
                }
            }
            // Royal treasure display (sector 12, `0x580e80`): one hidden sprite per relic [eng].
            for relic in 0..RELIC_COUNT as u16 {
                let kind = RELIC_BASE_KIND + relic;
                let Some(stem) = bonus_rhs_stem(kind) else { continue };
                let rhs = cache.entry(stem).or_insert_with(|| {
                    gd.character_path(stem).and_then(|p| std::fs::read(&p).ok()).and_then(|d| Rhs::parse(&d).ok()).map(Rc::new)
                });
                let Some(rhs) = rhs.clone() else {
                    warnings.push(format!("missing character {stem}.rhs for the Sherwood trophies"));
                    continue;
                };
                if let Some(si) = spawn_pile_sprite(&rhs, kind, 0, sprites) {
                    reserve_pool.push((kind, si));
                }
            }
        }
        Self {
            bonuses,
            base_count,
            pending: None,
            events: Vec::new(),
            pending_action_effects: Vec::new(),
            clovers: 0,
            arrived: Vec::new(),
            lucky: Default::default(),
            reserve_pool,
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

    /// Sherwood reserve piles / trophies were laid out this visit (a dynamic bonus marked
    /// [`RESERVE_AREA`]; the state is carried by the saved dynamic bonuses). Saves from before the
    /// mark laid piles with area `-1`: a non-coin one still on a pool sprite counts too.
    pub fn reserve_spawned(&self) -> bool {
        self.bonuses[self.base_count..].iter().any(|b| self.is_reserve(b))
    }

    fn is_reserve(&self, b: &BonusItem) -> bool {
        b.area == RESERVE_AREA
            || (b.area == -1
                && b.kind != COIN_BONUS_KIND
                && b.sprite.is_some_and(|si| self.reserve_pool.iter().any(|&(_, p)| p == si)))
    }

    /// `FUN_00580b70` (`RHSectorProduction`, run by `ApplyProduction` on entering Sherwood) **[bin]**:
    /// walk the sector's `#200` points in order, laying a bonus pile of `min(5, left)` items of the
    /// sector's item on each (`FUN_004a70c0(item, 0, n)`, point layer → `element+0xde`, registered with
    /// `FUN_004d8460(.., 0, 1)`) until the stock is used up. Points beyond the allocated sprite pool
    /// get no pile [eng]. Piles are ordinary bonus pickups: heroes take them into their inventory.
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
                    kind: pile.kind,
                    value: n,
                    x,
                    y,
                    facing: 0,
                    layer,
                    area: RESERVE_AREA,
                    collected: false,
                    sprite: Some(si),
                });
            }
        }
    }

    /// `FUN_00580e80` (sector 12, "Royal treasures", run with the piles on entering Sherwood)
    /// **[bin]**: walk the sector's `#200` points in order and lay the campaign's collected relic
    /// list (`campaign+0x84`, collection order) one per point (`FUN_004a71d0(subtype, 0, 1)`, point
    /// layer → `element+0xde`, `FUN_004d8460(.., 1, 1)`) until either runs out. The engine has one
    /// trophy sprite per relic, so a relic listed twice is shown once [eng]; trophies are display
    /// only (see [`Self::is_trophy`]).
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
                value: 1,
                x,
                y,
                facing: 0,
                layer,
                area: RESERVE_AREA,
                collected: false,
                sprite: Some(si),
            });
        }
    }

    /// A relic laid out in Sherwood by [`Self::spawn_trophies`]. Display only [eng]: Game.exe lays an
    /// ordinary bonus, and picking it up would push the relic onto `campaign+0x84` again
    /// (`0x497ade` → `FUN_00456af0` has no duplicate check) [bin], so each camp visit could double
    /// the list towards the epilogue's 7.
    pub fn is_trophy(&self, bonus_idx: usize) -> bool {
        bonus_idx >= self.base_count && self.bonuses.get(bonus_idx).is_some_and(|b| relic_of_kind(b.kind).is_some())
    }

    /// Mission relics the heroes picked up: `(bonus index, relic 0..=6)` of the collected static
    /// `ZORG` relics (`0x497ade`: `FUN_00456af0` pushes `+0xb0` onto `campaign+0x84`) **[bin]**.
    pub fn relics_collected(&self) -> Vec<(usize, u16)> {
        self.bonuses[..self.base_count]
            .iter()
            .filter(|b| b.collected)
            .filter_map(|b| Some((b.index, relic_of_kind(b.kind)?)))
            .collect()
    }

    /// `FUN_00580430` (on leaving Sherwood, `0x5804e0`) **[bin]**: a sector's stock becomes the sum
    /// of its piles still lying on the ground (`+0xae` of every live bonus of its item). Returned
    /// per bonus kind `0..=8`. Arrows also count arrows stuck in the ground (type 7, `+0xb0 == 5`),
    /// which the engine does not keep [eng].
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

    /// Register a dropped coin sprite (thrown purse or beggar alms, `Game.exe` `Coin` `+0xb0 == 8`,
    /// PC pickup `0x497a07`: `+10` money) as a collectible bonus pickup [bin].
    pub fn spawn_coin_drop(&mut self, sprite: usize, pos: (f32, f32), value: u16) -> usize {
        self.spawn_drop(COIN_BONUS_KIND, value, sprite, pos)
    }

    /// Register a net or ale lying on the map as a pickup of one charge (bonus kind `kind`) [bin].
    pub fn spawn_item_drop(&mut self, kind: u16, sprite: usize, pos: (f32, f32)) -> usize {
        self.spawn_drop(kind, 1, sprite, pos)
    }

    fn spawn_drop(&mut self, kind: u16, value: u16, sprite: usize, pos: (f32, f32)) -> usize {
        self.remove_coin_drop(sprite);
        let index = self.bonuses.len();
        self.bonuses.push(BonusItem {
            index,
            kind,
            value,
            x: pos.0.round().clamp(0.0, u16::MAX as f32) as u16,
            y: pos.1.round().clamp(0.0, u16::MAX as f32) as u16,
            facing: 0,
            layer: 0,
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
                if self.pending.is_some_and(|(_, bi)| bi == b.index) {
                    self.pending = None;
                }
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

    /// Visible uncollected bonus item whose rendered frame covers `p`.
    pub fn bonus_at(
        &self,
        p: (f32, f32),
        sprites: &[Sprite],
        frame_sizes: &[(u16, u16)],
        tick: u64,
    ) -> Option<usize> {
        self.bonuses
            .iter()
            .filter(|b| !b.collected && !self.is_trophy(b.index))
            .filter_map(|b| {
                let i = b.sprite?;
                let sp = sprites.get(i)?;
                (!sp.hidden
                    && sprite_contains_point(sp, frame_sizes, p, tick, PICK_TOLERANCE))
                .then_some((sp.sort_y_at(tick), i, b.index))
            })
            .max_by_key(|&(depth, sprite, _)| (depth, sprite))
            .map(|(_, _, bonus)| bonus)
    }

    /// Mark bonus `bonus_idx` taken by `hero` whose effect the caller already applied (no
    /// [`Self::drain_action_effects`] entry; the script event is still queued).
    pub fn collect_applied(&mut self, hero: usize, bonus_idx: usize, sprites: &mut [Sprite]) -> Option<BonusEvent> {
        let ev = self.collect_now(hero, bonus_idx, sprites)?;
        if self.pending_action_effects.last() == Some(&ev) {
            self.pending_action_effects.pop();
        }
        Some(ev)
    }

    /// The hero took only part of the bonus: `rest` units stay on the ground (`FUN_0049fbf0`: vfunc
    /// `+0x70(amount − room)`, the element is not removed) [bin].
    pub fn leave_rest(&mut self, bonus_idx: usize, rest: u16) {
        if let Some(b) = self.bonuses.get_mut(bonus_idx) {
            b.value = rest;
        }
        self.pending = None;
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
        if self
            .pending
            .is_some_and(|(h, bi)| h == hero && bi == bonus_idx)
        {
            self.pending = None;
        }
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

    /// Advance pending hero walk-to-collect orders.
    pub fn step(&mut self, sprites: &mut [Sprite]) {
        let Some((hero, bonus_idx)) = self.pending else {
            return;
        };
        let Some(b) = self.bonuses.get(bonus_idx) else {
            self.pending = None;
            return;
        };
        if b.collected {
            self.pending = None;
            return;
        }
        let Some(hs) = sprites.get(hero) else {
            self.pending = None;
            return;
        };
        if hs.hidden {
            self.pending = None;
            return;
        }
        let (hx, hy, moving) = hs
            .motion
            .as_deref()
            .map_or((hs.pos.0 as f32, hs.pos.1 as f32, false), |m| {
                (m.pos.0, m.pos.1, m.is_moving())
            });
        let dist = crate::actions::ground_dist((hx, hy), (b.x as f32, b.y as f32));
        if dist <= BONUS_PICKUP_REACH {
            self.pending = None;
            self.arrived.push((hero, bonus_idx));
        } else if !moving {
            self.pending = None;
        }
    }

    pub fn drain_events(&mut self) -> Vec<BonusEvent> {
        std::mem::take(&mut self.events)
    }

    /// Drain collected bonus events for the gameplay/inventory layer (`actions` / hero items)
    /// independently of [`Self::drain_events`] (which [`crate::script::ScriptRuntime`] drains).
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
fn spawn_pile_sprite(rhs: &Rc<Rhs>, kind: u16, slot: usize, sprites: &mut Vec<Sprite>) -> Option<usize> {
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
    rhs: &Rc<Rhs>,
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

    /// Review R33 L7: only a bonus the camp laid ([`RESERVE_AREA`]) marks the reserve as laid out;
    /// another dynamic bonus (here a stray arrow bundle) neither blocks the laying nor counts as stock.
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
