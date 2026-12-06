//! Beggars who sell information (civilian kind 4, `OILE` lists read by `FUN_00470a10`).
//!
//! A named hero with at least [`BEGGAR_PRICE`] in the purse right-clicks a beggar (cursor `0x67`,
//! `0x68` when the purse is short, `FUN_00470f70`) [obs]. The beggar's action vfunc
//! (`FUN_00470e50`) posts element `0x71` with a 36 px approach; the PC accept function
//! (`FUN_00494920`) turns it into order `0x7d` = 125 [obs]. The hero plays anim 125 facing the
//! beggar; at its end the beggar gets element `0x76` and the purse loses 50 (`FUN_00450b60(1, -50)`,
//! case `0x11` of `FUN_00496510`) [obs]. The beggar plays order `0x109` (anim 265) and at its key
//! frame `FUN_00471090` reveals the scrolls of list `paid` (`+0x704`) and barks [obs]
//! (element `0x76` → order `0x109` [inf]).
//!
//! `FUN_00471090`: after ten payments the beggar barks `0x66`. Otherwise list `paid` is checked
//! for scrolls still on the map and not taken (`FUN_004ba4c0`: `+0x12 && +0x164 == 0`); each one
//! gets status 1 (`FUN_004ba7a0(1)`) or, when an NPC carries it, status 2 (`FUN_004ba550`), and a
//! minimap blink (`FUN_0054a440`, 25 ticks) [obs]. The bark is 99 when a later list still holds
//! such a scroll (`FUN_00470310`), else 101; with nothing to reveal it is 100 / 102 [obs: ids;
//! inf: the 100 / 102 split mirrors 99 / 101]. Then `paid += 1` [obs].
//!
//! A beggar holding a scroll (`AttachScrollToNPC`, `+0x500`) is not paid: the click falls back to
//! taking that scroll (`FUN_0048be40`, element `0xaf`) [obs]; here that branch is refused [unk:
//! the take-scroll order is not implemented].

use crate::formats::actors::Actor;

/// Price of one piece of information (`FUN_00470f70` / `FUN_00470e50` purse test) [obs].
pub const BEGGAR_PRICE: i32 = 50;
/// Approach distance of the give-money element `0x71` (`0x24`) [obs].
pub const BEGGAR_REACH: f32 = 36.0;
/// Hero order / animation 125 (`0x7d`) [obs].
pub const GIVE_MONEY_ANIM: u16 = 125;
/// Beggar order / animation 265 (`0x109`) [obs].
pub const BEGGAR_THANKS_ANIM: u16 = 265;
/// Payments a beggar accepts (`+0x704 == 10`) [obs].
pub const BEGGAR_MAX_PAYMENTS: usize = 10;
/// Bark: scrolls revealed, more to come later [obs].
pub const BARK_REVEALED_MORE: u16 = 99;
/// Bark: nothing to reveal now, more later [inf].
pub const BARK_NOTHING_MORE: u16 = 100;
/// Bark: scrolls revealed, the last of them [obs].
pub const BARK_REVEALED_LAST: u16 = 101;
/// Bark: nothing to reveal, nothing left [inf].
pub const BARK_NOTHING_LAST: u16 = 102;
/// Bark: already paid ten times (`0x66`) [obs].
pub const BARK_PAID_OUT: u16 = 102;

/// One beggar of the mission.
#[derive(Debug, Clone)]
pub struct Beggar {
    /// Sprite index of the beggar.
    pub sprite: usize,
    /// Mission actor index.
    pub actor: usize,
    /// Ten lists of `SKRO` scroll indices (`+0x700`).
    pub info: Vec<Vec<u16>>,
    /// Payments received (`+0x704`).
    pub paid: usize,
}

/// Something a beggar did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeggarEvent {
    /// `hero` paid `beggar` (sprite) [`BEGGAR_PRICE`]; `revealed` scrolls got shown on the map
    /// (minimap blink) and the beggar barked `bark` (civilian situation `bark - 0x4e` [inf]).
    Paid {
        hero: usize,
        beggar: usize,
        revealed: Vec<usize>,
        bark: u16,
    },
}

/// All beggars of the mission.
#[derive(Debug, Clone, Default)]
pub struct BeggarSystem {
    pub beggars: Vec<Beggar>,
    /// Scroll indices currently carried by an NPC (synced by `crate::script`).
    pub carried_scrolls: Vec<usize>,
    /// Beggar sprites holding a scroll (`AttachScrollToNPC`), synced by `crate::script`.
    pub holding: Vec<usize>,
    pub events: Vec<BeggarEvent>,
    /// Scroll status changes for the script mirror (`GetScrollStatus`), drained by `crate::script`.
    pub script_sync: Vec<(usize, u8)>,
}

impl BeggarSystem {
    /// Beggars from the mission actors (`sprite_actor[sprite] = actor index`).
    pub fn from_actors(actors: &[Actor], sprite_actor: &[Option<usize>]) -> Self {
        let beggars = sprite_actor
            .iter()
            .enumerate()
            .filter_map(|(sprite, a)| {
                let actor = (*a)?;
                let info = &actors.get(actor)?.beggar_info;
                (!info.is_empty()).then(|| Beggar {
                    sprite,
                    actor,
                    info: info.clone(),
                    paid: 0,
                })
            })
            .collect();
        Self {
            beggars,
            ..Self::default()
        }
    }

    /// Beggar record of sprite `sprite`.
    pub fn of_sprite(&self, sprite: usize) -> Option<&Beggar> {
        self.beggars.iter().find(|b| b.sprite == sprite)
    }

    /// True if `sprite` is a beggar.
    pub fn is_beggar(&self, sprite: usize) -> bool {
        self.of_sprite(sprite).is_some()
    }

    /// True if beggar `sprite` holds a scroll (`+0x500 != 0`).
    pub fn is_holding(&self, sprite: usize) -> bool {
        self.holding.contains(&sprite)
    }

    /// `FUN_00471090`: beggar `sprite` was paid. `available(scroll)` tells whether a scroll is
    /// still on the map and not taken. Returns the scrolls to reveal (with their new status)
    /// and the bark, and counts the payment.
    pub fn sell_info(
        &mut self,
        sprite: usize,
        available: impl Fn(usize) -> bool,
    ) -> Option<(Vec<(usize, u8)>, u16)> {
        let carried = self.carried_scrolls.clone();
        let b = self.beggars.iter_mut().find(|b| b.sprite == sprite)?;
        if b.paid >= BEGGAR_MAX_PAYMENTS {
            return Some((Vec::new(), BARK_PAID_OUT));
        }
        let live = |list: &Vec<u16>| -> Vec<usize> {
            list.iter()
                .map(|&s| s as usize)
                .filter(|&s| available(s))
                .collect()
        };
        let now = b.info.get(b.paid).map(&live).unwrap_or_default();
        let later = b.info.iter().skip(b.paid + 1).any(|l| !live(l).is_empty());
        let bark = match (now.is_empty(), later) {
            (false, true) => BARK_REVEALED_MORE,
            (false, false) => BARK_REVEALED_LAST,
            (true, true) => BARK_NOTHING_MORE,
            (true, false) => BARK_NOTHING_LAST,
        };
        b.paid += 1;
        let reveal = now
            .into_iter()
            .map(|s| (s, if carried.contains(&s) { 2 } else { 1 }))
            .collect();
        Some((reveal, bark))
    }

    pub fn drain_events(&mut self) -> Vec<BeggarEvent> {
        std::mem::take(&mut self.events)
    }

    /// Payment counters for mission saves (one per beggar, in order).
    pub fn paid_counts(&self) -> Vec<usize> {
        self.beggars.iter().map(|b| b.paid).collect()
    }

    /// Restore payment counters from [`Self::paid_counts`].
    pub fn set_paid_counts(&mut self, counts: &[usize]) {
        for (b, &n) in self.beggars.iter_mut().zip(counts) {
            b.paid = n.min(BEGGAR_MAX_PAYMENTS);
        }
    }
}
