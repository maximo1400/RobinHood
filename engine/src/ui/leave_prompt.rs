//! "You've won the mission. Do you want to leave now?" (`Level.res TEXT 0xf443b[0xeb]`).
//!
//! Game.exe **[bin]**: the level tick (`0x4c6fbe`) or the HUD's leave button (`+0x27d0`,
//! `0x510ac9`) opens a popup (`FUN_0050ea80(text, 0x2a, 1)`, class `FUN_00535a30`) bound to the
//! leave button (`popup+0xc0 = 1`, `+0xc4 = +0x27d0`). Its confirm posts game message `0x2a` →
//! `FUN_004e3260` (`0x4dcd0a`, the end tally); closing it re-enables the leave button
//! (`0x5367de` / `0x536975`). See `script::host::VictoryGate`.
//!
//! Engine **[eng]**: the popup uses the dialogue menu's look (parchment + icon row,
//! [`super::dialogue`]): green check `BTTN 0x91` = leave, red seal `BTTN 0x92` = keep playing.
//! Retail tooltips come from `RHMenuYesNo` (`0x545220`, opened by `0x5368d0` on `PIC 0xed`):
//! `BTTN 0x91` uses `TEXT 0xf443b[330]` (`0x14a` `"Yes"`, `0x5454e6`) and `BTTN 0x92` uses
//! `TEXT 0xf443b[331]` (`0x14b` `"No"`, `0x5454a9`) **[bin]**. `Return` / `Y` answer yes,
//! `Escape` / `N` no.

use super::assets::menu_text_or;
use super::dialogue::Labels;
use crate::text::TextSystem;

/// `TEXT 0xf443b` index of the question and its English text.
pub const QUESTION: (usize, &str) = (0xeb, "You've won the mission. Do you want to leave now?");
/// The buttons, "yes" first (`RHMenuYesNo` `0x5454e6` / `0x5454a9`) **[bin]**.
pub const LABELS: Labels = [(330, "Yes"), (331, "No")];

pub fn question(sys: &TextSystem) -> String {
    menu_text_or(sys, QUESTION.0, QUESTION.1).to_string()
}
