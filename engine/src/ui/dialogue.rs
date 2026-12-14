//! Dialogue menu controls (`RHMenuDialogue.cpp`, `Game.exe` `0x52a6e0..0x52bfd0`).
//!
//! `ShowDialogBox` (#17, `0x5714a0` → `FUN_0052b070`) opens one modal `RHMenuDialogue` for a whole
//! `.red` dialogue (all of its lines):
//! - Constructor `FUN_0052a6e0`: background `DEFAULT.RES PIC 0x93` (`496×463`), dialogue record
//!   from `FUN_0052b2e0` (`0x18`-byte entries), then `FUN_005a99b0` turns audio ducking on.
//! - Layout `FUN_0052a9a0` **[bin]**: two icon buttons, `BTTN 0x91` (green check) at `+0x240`
//!   with tooltip `Level.res TEXT 0xf443b[338]` "Skip to next line" and `BTTN 0x92` (red seal) at
//!   `+0x140` with tooltip `[339]` "End of dialogue", appended in that order to a row placed at
//!   `y = 384` with an 8 px gap (`FUN_005fc060(0, 384.0)`, `FUN_005449e0(list, 8)`); text box
//!   `(50, 50)..(450, 350)` in the `"PopupScroll"` font; speaker portrait `(330, 50)..(450, 210)`.
//! - Message handler `FUN_0052a660`: click on `+0x240` → `FUN_0052b510` → next line
//!   (`FUN_0052b560`); click on `+0x140` → `FUN_0052b520` → close the menu (`FUN_00544b30`);
//!   the per-frame message `0x1000` → `FUN_0052b530`: when the spoken line has ended
//!   (`FUN_005a9bf0`, end-callback flag `+0x278`) it advances to the next line, otherwise it
//!   updates the lip-sync mouth frame (`FUN_0052b760`).
//! - Next line `FUN_0052b560`: stops the previous voice (`FUN_005a9c10`), shows the next sentence
//!   and portrait (speaker clamped to `0..=15`, table `0x6b0b6c`), plays its `DLG_*.wav`
//!   (`FUN_005a99d0`); past the last line it closes the menu.
//! - Destructor `FUN_0052a830`: stops the voice and turns ducking off (`FUN_005a99c0`).
//! - `TEXT [340]` "Stop dialogue" is not referenced by `RHMenuDialogue` (no `push 0x154` in
//!   `0x52a6e0..0x52bfd0`) **[unk]**.
//!
//! Engine **[eng]**: the engine keeps its auto-sized parchment popup (`text::render`) and adds the
//! two retail icon buttons as a centred row at its bottom (retail row centring is **[inf]**).
//! `Return` / `Space` skip the line and `Escape` ends the dialogue.

//!
//! The portraits are `PICC` strips of five mouths; [`Mouth`] picks the frame from the loudness of the voice.

use anyhow::Result;
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

use super::assets::{RectI, UiTextures, WidgetState, menu_text};
use crate::text::{TextRenderer, TextSystem};

/// "Skip to next line" icon button (`FUN_0052a9a0`, element `0x91`).
pub const BTTN_DIALOGUE_NEXT: u32 = 0x91;
/// "End of dialogue" icon button (`FUN_0052a9a0`, element `0x92`).
pub const BTTN_DIALOGUE_END: u32 = 0x92;
/// Mouth of the speaker's portrait (`FUN_0052b760`, shown frame and the counter `+0x554`) **[bin]**.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mouth {
    pub frame: usize,
    same: u8,
}

impl Mouth {
    /// One frame of the menu with the voice at loudness `level` (`0..=1`). A mouth that did not change three
    /// times in a row is set to 0 or 1, as `random` says.
    pub fn step(&mut self, level: f32, random: bool) {
        let frame = [0.01, 0.02, 0.15, 0.3].iter().filter(|&&t| level >= t).count();
        self.same = if frame == self.frame { self.same + 1 } else { 0 };
        self.frame = frame;
        if self.same >= 3 {
            *self = Mouth { frame: usize::from(random), same: 0 };
        }
    }
}

/// `Level.res TEXT 0xf443b` tooltip indices.
pub const TEXT_SKIP_LINE: usize = 338;
pub const TEXT_END_DIALOGUE: usize = 339;
/// "Stop dialogue": present in the table but unused by `RHMenuDialogue` **[unk]**.
pub const TEXT_STOP_DIALOGUE: usize = 340;
/// Native `BTTN 0x91` / `0x92` size.
pub const BUTTON_W: i32 = 41;
pub const BUTTON_H: i32 = 44;
/// Gap between the buttons (`FUN_005449e0(list, 8)`) **[bin]**.
pub const BUTTON_GAP: i32 = 8;
/// Extra popup height reserved for the button row **[eng]**.
pub const BUTTON_ROW_RESERVE: i32 = BUTTON_H + 4;
/// Popup bottom padding in `TextRenderer::draw_popups_reserving`.
const POPUP_PAD: i32 = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogueButton {
    /// Stop the current voice and show the next line (closes after the last one).
    SkipLine,
    /// Close the whole dialogue.
    End,
}

impl DialogueButton {
    pub const ALL: [DialogueButton; 2] = [DialogueButton::SkipLine, DialogueButton::End];

    pub fn bttn(self) -> u32 {
        match self {
            DialogueButton::SkipLine => BTTN_DIALOGUE_NEXT,
            DialogueButton::End => BTTN_DIALOGUE_END,
        }
    }

    pub fn text_index(self) -> usize {
        match self {
            DialogueButton::SkipLine => TEXT_SKIP_LINE,
            DialogueButton::End => TEXT_END_DIALOGUE,
        }
    }

    fn fallback(self) -> &'static str {
        match self {
            DialogueButton::SkipLine => "Skip to next line",
            DialogueButton::End => "End of dialogue",
        }
    }

    pub fn tooltip(self, sys: &TextSystem) -> String {
        let s = menu_text(sys, self.text_index());
        if s.is_empty() { self.fallback() } else { s }.to_string()
    }
}

/// Button rectangles for the popup box `popup` (as drawn with [`BUTTON_ROW_RESERVE`]).
pub fn button_rects(popup: RectI) -> [(DialogueButton, RectI); 2] {
    let row_w = BUTTON_W * 2 + BUTTON_GAP;
    let x0 = popup.x + (popup.w - row_w) / 2;
    let y = popup.y + popup.h - POPUP_PAD - BUTTON_ROW_RESERVE + (BUTTON_ROW_RESERVE - BUTTON_H) + 8;
    [
        (DialogueButton::SkipLine, RectI::new(x0, y, BUTTON_W, BUTTON_H)),
        (DialogueButton::End, RectI::new(x0 + BUTTON_W + BUTTON_GAP, y, BUTTON_W, BUTTON_H)),
    ]
}

/// The button under `(x, y)`, if any.
pub fn hit(popup: RectI, x: f32, y: f32) -> Option<DialogueButton> {
    button_rects(popup).into_iter().find(|(_, r)| r.contains(x, y)).map(|(b, _)| b)
}

/// Draw the two buttons on `popup` and the hovered one's tooltip above the row.
#[allow(clippy::too_many_arguments)]
pub fn draw<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    popup: RectI,
    hover: Option<DialogueButton>,
    pressed: bool,
) -> Result<()> {
    for (b, r) in button_rects(popup) {
        let state = match hover {
            Some(h) if h == b && pressed => WidgetState::Pressed,
            Some(h) if h == b => WidgetState::Hover,
            _ => WidgetState::Normal,
        };
        if tex.draw_bttn(canvas, sys, b.bttn(), state, r.x, r.y)?.is_none() {
            canvas.set_blend_mode(BlendMode::Blend);
            canvas.set_draw_color(Color::RGBA(60, 45, 25, 220));
            canvas.fill_rect(FRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32))?;
        }
    }
    let Some(h) = hover else { return Ok(()) };
    let Some(font) = sys.font("Tooltips").or_else(|| sys.font("PopupScroll")) else { return Ok(()) };
    let text = h.tooltip(sys);
    let r = button_rects(popup).into_iter().find(|(b, _)| *b == h).map(|(_, r)| r).unwrap_or(popup);
    let bw = font.measure_line(&text) + 16;
    let bh = font.height as i32 + 8;
    let bx = (r.x + r.w / 2 - bw / 2).max(0);
    let by = (r.y - bh - 4).max(0);
    canvas.set_blend_mode(BlendMode::Blend);
    canvas.set_draw_color(Color::RGBA(20, 17, 12, 220));
    canvas.fill_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32))?;
    canvas.set_draw_color(Color::RGBA(156, 128, 72, 220));
    canvas.draw_rect(FRect::new(bx as f32, by as f32, bw as f32, bh as f32))?;
    tr.draw_line(canvas, font, &text, bx + 8, by + 4)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_sit_inside_the_popup_in_retail_order() {
        let popup = RectI::new(392, 18, 496, 250);
        let [(a, ra), (b, rb)] = button_rects(popup);
        assert_eq!((a, b), (DialogueButton::SkipLine, DialogueButton::End));
        assert_eq!(rb.x - (ra.x + ra.w), BUTTON_GAP);
        assert!(ra.y >= popup.y && ra.y + ra.h <= popup.y + popup.h);
        // Centred row.
        assert_eq!(ra.x - popup.x, popup.x + popup.w - (rb.x + rb.w));
        assert_eq!(hit(popup, (ra.x + 5) as f32, (ra.y + 5) as f32), Some(DialogueButton::SkipLine));
        assert_eq!(hit(popup, (rb.x + 5) as f32, (rb.y + 5) as f32), Some(DialogueButton::End));
        assert_eq!(hit(popup, popup.x as f32 + 2.0, popup.y as f32 + 2.0), None);
    }

    /// `FUN_0052b760`.
    #[test]
    fn mouth_follows_the_voice_and_does_not_freeze() {
        let mut m = Mouth::default();
        for (level, frame) in [(0.5, 4), (0.2, 3), (0.1, 2), (0.015, 1), (0.0, 0), (0.5, 4), (0.5, 4), (0.5, 4)] {
            m.step(level, true);
            assert_eq!(m.frame, frame, "{level}");
        }
        m.step(0.5, true);
        assert_eq!(m, Mouth { frame: 1, same: 0 });
    }

    #[test]
    fn every_speaker_has_five_mouths_of_one_size() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        for id in crate::formats::red::SPEAKER_PORTRAITS {
            let frames = sys.default_res.picc(id).unwrap();
            assert_eq!(frames.len(), 5, "{id:#x}");
            assert!(frames.iter().all(|f| (f.width, f.height) == (frames[0].width, frames[0].height)), "{id:#x}");
        }
    }

    #[test]
    fn tooltips_come_from_level_res() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        assert_eq!(DialogueButton::SkipLine.tooltip(&sys), "Skip to next line");
        assert_eq!(DialogueButton::End.tooltip(&sys), "End of dialogue");
        assert_eq!(menu_text(&sys, TEXT_STOP_DIALOGUE), "Stop dialogue");
        for b in DialogueButton::ALL {
            assert!(sys.default_res.get(b.bttn()).is_some(), "BTTN {:#x}", b.bttn());
        }
    }
}
