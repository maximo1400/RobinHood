//! RHMenuDialogue.cpp 0x52a6e0..0x52bfd0 [bin]. ShowDialogBox #17 (0x5714a0 → FUN_0052b070)
//! opens one modal per .red dialogue. FUN_0052a6e0 reads 0x18-byte entries (FUN_0052b2e0)
//! and ducks audio (FUN_005a99b0). Destructor FUN_0052a830 stops voice and unducks (FUN_005a99c0).
//! Layout FUN_0052a9a0 on PIC 0x93, row y=384 (FUN_005fc060), gap 8 (FUN_005449e0).
//! FUN_0052a660 dispatches +0x240 skip (FUN_0052b510 → FUN_0052b560), +0x140 end
//! (FUN_0052b520 → FUN_00544b30), 0x1000 frame (FUN_0052b530). Voice end (+0x278,
//! FUN_005a9bf0) advances, else update mouth (FUN_0052b760). Next line stops old voice
//! (FUN_005a9c10), clamps speaker to 0..=15 (0x6b0b6c), starts DLG WAV (FUN_005a99d0).
//! Level.res TEXT 0xf443b[340] "Stop dialogue" is unused here [unk]. Auto-sized popup [eng], row centring [inf].
//!
//! The portraits are `PICC` strips of five mouths; [`Mouth`] picks the frame from the loudness of the voice.
//! The two buttons also answer the "leave now?" question ([`super::leave_prompt`]).

use super::assets::{RectI, WidgetState};
use super::paint::Ui;
use anyhow::Result;
use sdl3::render::RenderTarget;

/// Mouth of the speaker's portrait (`FUN_0052b760`, shown frame and the counter `+0x554`) **[bin]**.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mouth {
    pub frame: usize,
    same: u8,
}

impl Mouth {
    pub fn step(&mut self, level: f32, random: bool) {
        let frame = [0.01, 0.02, 0.15, 0.3].iter().filter(|&&t| level >= t).count();
        self.same = if frame == self.frame { self.same + 1 } else { 0 };
        self.frame = frame;
        if self.same >= 3 {
            *self = Mouth { frame: usize::from(random), same: 0 };
        }
    }
}

/// Size of the icon buttons `BTTN 0x91` "skip to next line" and `0x92` "end" (`FUN_0052a9a0`).
const BUTTON_W: i32 = 41;
const BUTTON_H: i32 = 44;
/// Gap between the buttons (`FUN_005449e0(list, 8)`) **[bin]**.
const BUTTON_GAP: i32 = 8;
/// Extra popup height reserved for the button row **[eng]**.
pub const BUTTON_ROW_RESERVE: i32 = BUTTON_H + 4;

/// Tooltips of the two buttons: `Level.res TEXT 0xf443b` index and English text.
pub type Labels = [(usize, &'static str); 2];
pub const LABELS: Labels = [(338, "Skip to next line"), (339, "End of dialogue")];

/// The first button ("skip", "yes") and the second one ("end", "no") in the bottom padding of `popup`.
pub fn button_rects(popup: RectI) -> [RectI; 2] {
    let x = popup.x + (popup.w - BUTTON_W * 2 - BUTTON_GAP) / 2;
    let y = popup.y + popup.h - 78;
    [0, 1].map(|i| RectI::new(x + i * (BUTTON_W + BUTTON_GAP), y, BUTTON_W, BUTTON_H))
}

/// Index of the button at `(x, y)`.
pub fn hit(popup: RectI, x: f32, y: f32) -> Option<usize> {
    button_rects(popup).iter().position(|r| r.contains(x, y))
}

pub fn draw<T: RenderTarget>(ui: &mut Ui<T>, popup: RectI, labels: &Labels, hover: Option<usize>, pressed: bool) -> Result<()> {
    let rects = button_rects(popup);
    for (i, r) in rects.into_iter().enumerate() {
        ui.bttn(0x91 + i as u32, WidgetState::of(hover == Some(i), pressed), r.x, r.y)?;
    }
    let Some(i) = hover else { return Ok(()) };
    ui.tooltip_above(super::assets::menu_text_or(ui.sys, labels[i].0, labels[i].1), rects[i])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextSystem;
    use crate::ui::{assets::menu_text, leave_prompt};

    #[test]
    fn buttons_sit_inside_the_popup_in_retail_order() {
        let popup = RectI::new(392, 18, 496, 250);
        let [a, b] = button_rects(popup);
        assert_eq!(b.x - (a.x + a.w), BUTTON_GAP);
        assert!(a.y >= popup.y && a.y + a.h <= popup.y + popup.h);
        assert_eq!(a.x - popup.x, popup.x + popup.w - (b.x + b.w));
        let hit = |r: RectI| hit(popup, r.x as f32 + 5.0, r.y as f32 + 5.0);
        assert_eq!([a, b, popup].map(hit), [Some(0), Some(1), None]);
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
    fn button_texts_come_from_level_res() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let (i, question) = leave_prompt::QUESTION;
        assert_eq!(menu_text(&sys, i), question);
        for (i, text) in [LABELS, leave_prompt::LABELS].concat() {
            assert_eq!(menu_text(&sys, i), text);
        }
        for id in [0x91, 0x92, 0x119] {
            assert!(sys.default_res.get(id).is_some(), "BTTN {id:#x}");
        }
    }
}
