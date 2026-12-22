//! The animated icons over a soldier's head: the suspicion indicator and the `?` / `!` / weather
//! markers (`notes/ai.md`, head markers).
//!
//! Game.exe keeps one marker per NPC (`+0x260`), set by `0x419fb0(kind)` (until replaced) or
//! `0x419fd0(kind, ticks)` next to a `SetState` call, and by `#228 SetEmoticon`. `0x419e40` picks what
//! is drawn: that marker, or the suspicion indicator while a sight meter is filling.

use super::*;

/// Marker kinds (`0x5c5156`). 1 is the suspicion indicator and is never stored.
pub const SUSPICION: u8 = 1;
pub const QUESTION: u8 = 2;
pub const EXCLAMATION: u8 = 3;
pub const RAIN_CLOUD: u8 = 5;
pub const SUN: u8 = 6;
const STORM_CLOUD: u8 = 7;
const TORNADO: u8 = 8;

/// A marker and when it goes (`u64::MAX`: when replaced).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marker {
    pub kind: u8,
    pub until: u64,
    /// `main << 8 | sub` already applied.
    pub state: u16,
}

/// What entering state `(main, sub)` from `(from_main, from_sub)` does to the marker:
/// `Some((kind, ticks))` sets it (kind 0 removes it, ticks 0 = until replaced), `None` leaves it
/// [bin: the calls beside `SetState`]. The rain cloud and the sun after looting follow no state
/// entry; `behave_*` set them.
fn on_enter(main: u8, sub: u8, from: (u8, u8)) -> Option<(u8, u64)> {
    Some(match (main, sub) {
        // `0x48b510`, the reset when he goes down.
        (0, 1) => (0, 0),
        (1, 0x12)
        | (2, 0x1d | 0x1e | 0x29 | 0x2d | 0x35 | 0x3e | 0x42 | 0x43)
        | (3, 0x47 | 0x49 | 0x52 | 0x6d | 0x7c | 0x7e | 0xf8 | 0xfc) => (QUESTION, 0),
        (3, 0x5b | 0x6a | 0x7b | 0x93) => (QUESTION, 20),
        (3, 0x8c) => (QUESTION, 10),
        // Running at an enemy (`0x432f9d` → `0x432ff5`).
        (3, 0x63 | 0x71) | (4, 0x9b | 0x9c | 0xa1 | 0xa6) => (EXCLAMATION, 0),
        // The fight itself has none (`0x42ff4e`); drawn into one out of the blue, event `0x17`
        // shows it for 30 ticks (`0x42e88d`).
        (4, 0xa0) if from.0 == 4 => (0, 0),
        (4, 0xa0) => (EXCLAMATION, 30),
        // Raising the shield (`0x447342..0x44736a`).
        (4, 0xb7) if from == (4, 0xb8) => (0, 0),
        (4, 0xb7) => (EXCLAMATION, 30),
        // Off for arrows (`0x433731`).
        (6, 0xdf) => (EXCLAMATION, 100),
        (3, 0x56 | 0x64 | 0x89) | (4, 0xbd) => (EXCLAMATION, 20),
        (2, 0x2a | 0x36) => (SUN, 20),
        (2, 0x24 | 0x26 | 0x2e | 0x31 | 0x38 | 0x40) => (STORM_CLOUD, 0),
        (2, 0x30 | 0x3f | 0x41) | (3, 0x84 | 0x85 | 0x8a) | (4, 0xa5 | 0xa7 | 0xb2 | 0xc0 | 0xd4) => (0, 0),
        _ => return None,
    })
}

/// `DEFAULT.RES` `PICC` and lift above the head point of marker `kind` (`0x5c2885..0x5c2a1c`,
/// `0x5c51ef..0x5c52c3`). Kind 4, the sleeping Z, is drawn with the other titbits.
pub fn marker_art(kind: u8) -> Option<(u32, f32)> {
    Some(match kind {
        SUSPICION => (0x36, 12.0),
        QUESTION => (0x37, 12.0),
        EXCLAMATION => (0x38, 12.0),
        RAIN_CLOUD => (0x78, 25.0),
        SUN => (0x7a, 15.0),
        STORM_CLOUD => (0x77, 25.0),
        TORNADO => (0x79, 15.0),
        _ => return None,
    })
}

/// Sizes of the suspicion indicator, 8 frames each in `PICC 0x36`.
pub const SUSPICION_LEVELS: u8 = 16;

/// What stands over a soldier's head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadIcon {
    Marker(u8),
    /// Size `0..SUSPICION_LEVELS`.
    Suspicion(u8),
}

impl Npc {
    /// `0x419e40` [bin]: the suspicion indicator (size `min(meter * 0.016, 15)`) replaces the marker
    /// while he is calm, only for an object while wondering, not for a person while seeking, never while attacking. The meters are those
    /// of sighted people, bodies and objects (`+0x648`, kinds 0..=2); `+0x64c` is the lowest kind
    /// that has risen since all were empty, so any person in the meter counts as a person.
    pub fn head_icon(&self, tick: u64) -> Option<HeadIcon> {
        let marker = (self.marker.kind != 0 && tick < self.marker.until).then_some(self.marker.kind);
        let meter = self.meter.max(self.body_meter).max(self.object_meter);
        if meter >= 1.0 {
            let no_person = self.meter == 0.0;
            let shows = match (marker, self.main) {
                (None, _) | (_, 0 | 1) => true,
                (_, 2) => no_person && self.body_meter == 0.0,
                (_, 3 | 5 | 6) => no_person,
                _ => false,
            };
            if shows {
                let level = (meter * 0.016).min(f32::from(SUSPICION_LEVELS - 1));
                return Some(HeadIcon::Suspicion(level as u8));
            }
        }
        marker.map(HeadIcon::Marker)
    }
}

impl Ai {
    /// Applies the marker of every state entered since the last tick.
    pub(super) fn step_markers(&mut self, tick: u64) {
        self.marker_tick = tick;
        for n in self.npcs.iter_mut().filter(|n| n.role == Role::Guard) {
            let state = u16::from(n.main) << 8 | u16::from(n.sub);
            if state == n.marker.state {
                continue;
            }
            let [from_main, from_sub] = std::mem::replace(&mut n.marker.state, state).to_be_bytes();
            if let Some((kind, ticks)) = on_enter(n.main, n.sub, (from_main, from_sub)) {
                (n.marker.kind, n.marker.until) = (kind, if ticks == 0 { u64::MAX } else { tick + ticks });
            }
        }
    }

    /// `#228 SetEmoticon(npc, kind, ticks)` (`0x57aed0` → `0x419fd0`).
    pub fn set_marker(&mut self, sprite: usize, kind: u8, ticks: u64) {
        let tick = self.marker_tick;
        if let Some(n) = self.npcs.iter_mut().find(|n| n.sprite == sprite) {
            (n.marker.kind, n.marker.until) = (kind, tick.saturating_add(ticks));
        }
    }
}
