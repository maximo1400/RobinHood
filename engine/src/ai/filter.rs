//! Script event filter (`FilterAIEvent`) hook of the AI.
//!
//! Game.exe asks the NPC's script class before the AI handles an event:
//!
//! - **AI events** (`FUN_00410620`, the event entry of every AI): when the character has a script
//!   (`actor +0x100`) and scripts run (`DAT_006c0691`), `FUN_004032a0` calls
//!   `FilterAIEvent(P0, P1)` with the NPC as context actor (`DAT_006c100c`) **before** any other
//!   test (locks, net / wasp pre-filters). P1 is the internal event id remapped by the switch at
//!   `0x410620` ([`script_code`]); P0 is the source actor when the event's source kind
//!   (event `+0x1c`) is 3, else 0. A return of 0 drops the event (`FUN_00422b70(1, 0)` at
//!   `0x4108bc`) **[bin]**.
//! - **Main-state changes** (`FUN_0040dcb0`, the `vfunc +0x10(main, sub)` setter, and its soldier
//!   copy around `0x434fc7`): `FilterAIEvent(P0, 100 + main)` on every call, *before* the new
//!   state is stored, with P0 = the NPC itself for mains 0–3 and its target (`+0x64`) for 4–6. The
//!   return value is ignored **[bin]**.
//!
//! The engine AI is not event-queue driven, so each reaction point that stands for one of these
//! events asks [`super::Ai::allow`] first (sprites in [`super::Ai::filtered`] only); the
//! [`EventFilter`] in [`super::Ai::filter`] is installed by the script runtime around the scene
//! step (`ScriptRuntime::step_scene`) and runs the handler synchronously, as Game.exe does **[eng]**.

use std::any::Any;

/// Internal AI event ids (`ai::names::EVENTS`, `FUN_0041c130`).
pub mod event {
    pub const VIEW: u8 = 0x00;
    pub const HEAR: u8 = 0x02;
    pub const SEESBODY: u8 = 0x09;
    pub const SEESOBJECT: u8 = 0x0a;
    /// Named and remapped (script code 11; S03 `Hunter01` tests it) but never posted by Game.exe,
    /// and ignored by the soldier and civilian routers [bin], so the engine never raises it.
    pub const SEESFRIENDINTROUBLE: u8 = 0x0c;
    pub const GOTHIT: u8 = 0x0e;
    pub const LOSE_CONSCIOUSNESS: u8 = 0x0f;
    pub const ENTER_SWORDFIGHT: u8 = 0x17;
    pub const QUIT_SWORDFIGHT: u8 = 0x18;
    pub const APPLE: u8 = 0x1c;
    /// Posted by a flying arrow to the human it hits (`0x4a69d9`: event `+0x20` = 0x20, source
    /// kind 2, so P0 = 0) **[bin]**.
    pub const GET_ARROW: u8 = 0x20;
    /// Sent by somebody who comes to report (`ai::informer`).
    pub const CALL_ALERT: u8 = 0x22;
    pub const CALL_COMBAT_ALERT: u8 = 0x23;
    pub const CALL_LOOKTHERE: u8 = 0x27;
    pub const SEES_SHADOW: u8 = 0x35;
    /// From a hero about to punch or strangle him (`FUN_0046bea0`); past the remap
    /// table, so filters get −2, with P0 = 0 **[bin]**.
    pub const STOP: u8 = 0x46;
}

/// Script code of internal AI event `ev`: the switch at `0x410620` **[bin]**. 0–7 keep their id,
/// 8 (`PC-SHOT-AT-ME`) and anything past 0x35 give −2, 0x09–0x23 and 0x31–0x35 shift down by one,
/// 0x24 stays, 0x25–0x2d move up by two, 0x2e/0x2f → 0x25/0x26, 0x30 → 0x23.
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

/// Code of a main-state change notification (`FUN_0040dcb0`: `100 + main`) **[bin]**.
pub fn state_code(main: u8) -> i32 {
    100 + i32::from(main)
}

/// The script side of `FilterAIEvent`: `npc` and `src` are sprite indices.
pub trait EventFilter: Any {
    /// Run `FilterAIEvent(src, code)` for `npc`; `false` drops the event.
    fn filter(&mut self, npc: usize, src: Option<usize>, code: i32) -> bool;
    /// Hand the filter back to its owner after the step.
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

/// Holder of the installed filter (transient: not cloned, not saved).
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
        // Codes the shipped scripts test: VIEW 0, HEAR 2, SEESBODY 8, FRIEND-IN-TROUBLE 11,
        // GOTHIT 13, LOSE-CONSCIOUSNESS 14, ENTER/QUIT-SWORDFIGHT 22/23, GET-ARROW 31,
        // CALL-ALERT 33, CALL-COMBAT-ALERT 34, SEES-SHADOW 52.
        let pairs = [
            (event::VIEW, 0),
            (event::HEAR, 2),
            (8, -2),
            (event::SEESBODY, 8),
            (event::SEESFRIENDINTROUBLE, 11),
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
        ];
        for (ev, code) in pairs {
            assert_eq!(script_code(ev), code, "event {ev:#x}");
        }
    }
}
