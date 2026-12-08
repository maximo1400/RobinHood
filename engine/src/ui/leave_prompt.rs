//! "You've won the mission. Do you want to leave now?" (`Level.res TEXT 0xf443b[0xeb]`).
//!
//! Game.exe **[bin]**: the level tick (`0x4c6fbe`) or the HUD's leave button (`+0x27d0`,
//! `0x510ac9`) opens a popup (`FUN_0050ea80(text, 0x2a, 1)`, class `FUN_00535a30`) bound to the
//! leave button (`popup+0xc0 = 1`, `+0xc4 = +0x27d0`). Its confirm posts game message `0x2a` →
//! `FUN_004e3260` (`0x4dcd0a`, the end tally); closing it re-enables the leave button
//! (`0x5367de` / `0x536975`). See `script::host::VictoryGate`.
//!
//! Engine **[eng]**: the popup uses the dialogue menu's look (parchment + icon row,
//! [`super::dialogue`]): green check `BTTN 0x91` = leave, red seal `BTTN 0x92` = keep playing,
//! with tooltips `[236]` "Quit" / `[237]` "Continue" (the entries right after the question; their
//! use as the popup's button labels is **[inf]**). `Return` / `Y` answer yes, `Escape` / `N` no.

use anyhow::Result;

use super::assets::{RectI, UiTextures, WidgetState, menu_text};
use super::dialogue::{BTTN_DIALOGUE_END, BTTN_DIALOGUE_NEXT, DialogueButton, button_rects};
use crate::text::{TextRenderer, TextSystem};
use sdl3::pixels::Color;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget};

/// `Level.res TEXT 0xf443b[0xeb]`.
pub const TEXT_LEAVE_NOW: usize = 0xeb;
/// `[236]` "Quit" / `[237]` "Continue" **[obs; inf: use]**.
pub const TEXT_QUIT: usize = 236;
pub const TEXT_CONTINUE: usize = 237;

/// The question, with an English fallback.
pub fn question(sys: &TextSystem) -> String {
    let s = menu_text(sys, TEXT_LEAVE_NOW);
    if s.is_empty() { "You've won the mission. Do you want to leave now?" } else { s }.to_string()
}

/// `Some(true)` = leave, `Some(false)` = keep playing.
pub fn hit(popup: RectI, x: f32, y: f32) -> Option<bool> {
    button_rects(popup)
        .into_iter()
        .find(|(_, r)| r.contains(x, y))
        .map(|(b, _)| b == DialogueButton::SkipLine)
}

fn tooltip(sys: &TextSystem, yes: bool) -> String {
    let (i, fb) = if yes { (TEXT_QUIT, "Quit") } else { (TEXT_CONTINUE, "Continue") };
    let s = menu_text(sys, i);
    if s.is_empty() { fb } else { s }.to_string()
}

/// Draw the two answer buttons on `popup` and the hovered one's tooltip.
pub fn draw<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tex: &mut UiTextures<'_, C>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    popup: RectI,
    hover: Option<bool>,
    pressed: bool,
) -> Result<()> {
    for (b, r) in button_rects(popup) {
        let yes = b == DialogueButton::SkipLine;
        let state = match hover {
            Some(h) if h == yes && pressed => WidgetState::Pressed,
            Some(h) if h == yes => WidgetState::Hover,
            _ => WidgetState::Normal,
        };
        let id = if yes { BTTN_DIALOGUE_NEXT } else { BTTN_DIALOGUE_END };
        if tex.draw_bttn(canvas, sys, id, state, r.x, r.y)?.is_none() {
            canvas.set_blend_mode(BlendMode::Blend);
            canvas.set_draw_color(if yes { Color::RGBA(40, 110, 40, 220) } else { Color::RGBA(120, 30, 30, 220) });
            canvas.fill_rect(FRect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32))?;
        }
    }
    let Some(h) = hover else { return Ok(()) };
    let Some(font) = sys.font("Tooltips").or_else(|| sys.font("PopupScroll")) else { return Ok(()) };
    let text = tooltip(sys, h);
    let r = button_rects(popup)[usize::from(!h)].1;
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
    fn leave_prompt_texts_come_from_level_res() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        assert_eq!(question(&sys), "You've won the mission. Do you want to leave now?");
        assert_eq!(tooltip(&sys, true), "Quit");
        assert_eq!(tooltip(&sys, false), "Continue");
        assert!(sys.default_res.get(crate::ui::assets::BTN_LEAVE_MISSION).is_some());
    }

    #[test]
    fn check_is_yes_and_seal_is_no() {
        let popup = RectI::new(100, 50, 496, 250);
        let [(_, a), (_, b)] = button_rects(popup);
        assert_eq!(hit(popup, (a.x + 3) as f32, (a.y + 3) as f32), Some(true));
        assert_eq!(hit(popup, (b.x + 3) as f32, (b.y + 3) as f32), Some(false));
        assert_eq!(hit(popup, 101.0, 51.0), None);
    }
}
