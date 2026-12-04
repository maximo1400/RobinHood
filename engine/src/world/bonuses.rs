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
    /// `(hero_sprite_idx, bonus_idx)` of an in-flight walk-to-collect order.
    pub pending: Option<(usize, usize)>,
    pub events: Vec<BonusEvent>,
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
        Self {
            bonuses,
            pending: None,
            events: Vec::new(),
        }
    }

    /// Re-bind `BonusItem::sprite` indices after `Scene::sprites` is sorted by `sort_y`.
    pub fn rebind_sprites(&mut self, sprites: &[Sprite]) {
        for b in &mut self.bonuses {
            let label = bonus_label(b.index);
            b.sprite = sprites
                .iter()
                .position(|sp| sp.kind == SpriteKind::Bonus && sp.label == label);
        }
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
            .filter(|b| !b.collected)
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

    /// Pick up bonus `bonus_idx` immediately with `hero`.
    pub fn collect_now(
        &mut self,
        hero: usize,
        bonus_idx: usize,
        sprites: &mut [Sprite],
    ) -> Option<BonusEvent> {
        let b = self.bonuses.get_mut(bonus_idx)?;
        if b.collected {
            return None;
        }
        b.collected = true;
        if let Some(si) = b.sprite
            && let Some(sp) = sprites.get_mut(si)
        {
            sp.hidden = true;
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
            self.collect_now(hero, bonus_idx, sprites);
        } else if !moving {
            self.pending = None;
        }
    }

    pub fn drain_events(&mut self) -> Vec<BonusEvent> {
        std::mem::take(&mut self.events)
    }
}

fn bonus_label(index: usize) -> String {
    format!("bonus_{index}")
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
