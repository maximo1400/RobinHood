//! `FilterAIEvent` hook of the AI (`notes/script-runtime.md`): the NPC's script class is asked before he handles an
//! event (`FUN_00410620`, 0 drops it) and told about each change of his main state (`FUN_0040dcb0`) [bin].
//!
//! The script runtime installs the [`EventFilter`] around the scene step; each reaction that stands for an event
//! asks [`super::Ai::allow`] first [eng].

use std::any::Any;

/// Internal AI event ids (names in `notes/ai.md`).
pub mod event {
    pub const VIEW: u8 = 0x00;
    pub const LOST_VIEW: u8 = 0x01;
    pub const HEAR: u8 = 0x02;
    pub const SEESBODY: u8 = 0x09;
    pub const SEESOBJECT: u8 = 0x0a;
    pub const GOTHIT: u8 = 0x0e;
    pub const LOSE_CONSCIOUSNESS: u8 = 0x0f;
    pub const SEES_CHARLY: u8 = 0x12;
    pub const ENTER_SWORDFIGHT: u8 = 0x17;
    pub const QUIT_SWORDFIGHT: u8 = 0x18;
    pub const APPLE: u8 = 0x1c;
    pub const GET_ARROW: u8 = 0x20;
    pub const CALL_ALERT: u8 = 0x22;
    pub const CALL_COMBAT_ALERT: u8 = 0x23;
    pub const CALL_LOOKTHERE: u8 = 0x27;
    pub const SEES_SHADOW: u8 = 0x35;
    /// From a hero about to punch or strangle him (`FUN_0046bea0`) [bin].
    pub const STOP: u8 = 0x46;
}

/// Script code of AI event `ev`: the switch at `0x410620` [bin].
pub fn script_code(ev: u8) -> i32 {
    match ev {
        0..=7 => i32::from(ev),
        0x09..=0x23 | 0x31..=0x35 => i32::from(ev) - 1,
        0x24 => 0x24,
        0x25..=0x2d => i32::from(ev) + 2,
        0x2e => 0x25,
        0x2f => 0x26,
        0x30 => 0x23,
        _ => -2,
    }
}

/// Code of a main-state change (`FUN_0040dcb0`) [bin].
pub fn state_code(main: u8) -> i32 {
    100 + i32::from(main)
}

/// `npc` and `src` are sprite indices.
pub trait EventFilter: Any {
    /// `false` drops the event.
    fn filter(&mut self, npc: usize, src: Option<usize>, code: i32) -> bool;
    /// Back to its owner after the step.
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

/// The installed filter: not cloned, not saved.
#[derive(Default)]
pub struct FilterSlot(pub Option<Box<dyn EventFilter>>);

impl Clone for FilterSlot {
    fn clone(&self) -> Self {
        FilterSlot(None)
    }
}

impl std::fmt::Debug for FilterSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "FilterSlot(installed)" } else { "FilterSlot(none)" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_codes_follow_0x410620() {
        for (ev, code) in [
            (event::VIEW, 0),
            (event::HEAR, 2),
            (8, -2),
            (event::SEESBODY, 8),
            (0x0c, 11),
            (event::GOTHIT, 13),
            (event::LOSE_CONSCIOUSNESS, 14),
            (event::ENTER_SWORDFIGHT, 22),
            (event::QUIT_SWORDFIGHT, 23),
            (event::GET_ARROW, 31),
            (event::CALL_ALERT, 33),
            (event::CALL_COMBAT_ALERT, 34),
            (0x24, 36),
            (event::CALL_LOOKTHERE, 41),
            (0x2e, 37),
            (0x30, 35),
            (event::SEES_SHADOW, 52),
            (event::STOP, -2),
        ] {
            assert_eq!(script_code(ev), code, "event {ev:#x}");
        }
    }
}
