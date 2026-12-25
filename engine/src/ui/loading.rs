//! RHloadingscreen.cpp 0x5229a0..0x5239ab [bin]. Loading.pak (0x52389a..0x52391a)
//! contains unlit and lit frames (+0x24, +0x28) and a normalized luma mask (0x522e40..0x52310a).
//! The mask decreases left to right, so a falling quadratic threshold reveals the bar
//! with ease-out (0x523387..0x5233a7, 0x523253..0x523269). Labels use DEFAULT.RES TEXT 0x25
//! (0x5233e5), fallback Level.res TEXT 0xf443b[262]. Font roles 0x522c6e..0x522d78.

use super::assets::menu_text_or;
use super::paint::Ui;
use crate::formats::backdrop::{Image565, load_images};
use crate::gamedata::GameData;
use crate::text::TextSystem;
use crate::hdinterface::{self, opaque_rgba};
use anyhow::{Context, Result, ensure};
use sdl3::render::{FRect, RenderTarget};
use std::cell::OnceCell;

/// Loading stage indices in `DEFAULT.RES TEXT 0x25` (`RHloadingscreen.cpp` / `0x4c0bea..`) **[bin]**.
pub const STEP_MAP: usize = 7;
pub const STEP_ELEMENTS: usize = 12;
pub const STEP_SCRIPTS: usize = 20;
pub const STEP_SOUND: usize = 26;
pub const STEP_BONUSES: usize = 28;

pub struct LoadingScreen {
    base: Image565,
    filled: Image565,
    /// Twice as fine versions of `base` and `filled`, looked up at the first draw with the HD interface on **[eng]**.
    hd: OnceCell<Option<(Vec<u8>, Vec<u8>)>>,
    /// Progress bar pixels: index, reveal mask 0..=255 (frame 2, `0x522e40..0x52310a`), lit colour **[bin]**.
    bar: Vec<(usize, u8, u16)>,
}

/// Largest centred rectangle of the shape `src_w` x `src_h` inside `dst_w` x `dst_h`.
pub fn fit_rect(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> FRect {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return FRect::new(0.0, 0.0, dst_w as f32, dst_h as f32);
    }
    let scale = (dst_w as f32 / src_w as f32).min(dst_h as f32 / src_h as f32);
    let w = (src_w as f32 * scale).round();
    let h = (src_h as f32 * scale).round();
    FRect::new((dst_w as f32 - w) * 0.5, (dst_h as f32 - h) * 0.5, w, h)
}

/// Exact RGB565 luminance formula from `RHloadingscreen.cpp` (`0x522f4f..0x522f93`) **[bin]**.
fn rgb565_luma(p: u16) -> u8 {
    let r8 = ((p >> 8) & 0xf8) as u32;
    let g8 = ((p >> 3) & 0xfc) as u32;
    let b8 = ((p & 0x1f) << 3) as u32;
    ((39 * r8 + 50 * g8 + 11 * b8) / 100) as u8
}

/// Exact threshold from `RHloadingscreen.cpp` (`0x523387..0x5233a2`) **[bin]**:
/// `trunc((1.0 - p)^2 * 256.0)`.
fn progress_threshold(progress: f32) -> u32 {
    let q = 1.0 - progress.clamp(0.0, 1.0);
    (q * q * 256.0) as u32
}

/// The luminance of `pixels` stretched to `0..=255` (`0x522f2d..0x52310a`) **[bin]**.
fn build_mask(pixels: &[u16]) -> Vec<u8> {
    let raw: Vec<u8> = pixels.iter().map(|&p| rgb565_luma(p)).collect();
    let (min, max) = (raw.iter().copied().min().unwrap_or(0), raw.iter().copied().max().unwrap_or(0));
    if min == max {
        return raw;
    }
    let scale = 255.0f32 / f32::from(max - min);
    raw.into_iter().map(|l| (f32::from(l - min) * scale) as u8).collect()
}

/// Label of a loading stage (`DEFAULT.RES TEXT 0x25`), else "Please wait a moment…".
fn step_label(sys: &TextSystem, step: usize) -> &str {
    let label = sys.default_res.text(0x25).and_then(|v| v.get(step)).filter(|s| !s.trim().is_empty());
    label.map_or_else(|| menu_text_or(sys, 262, "Loading..."), |s| s)
}

impl LoadingScreen {
    pub fn load(gd: &GameData) -> Result<Self> {
        let images = load_images(&gd.require(&["DATA", "Interface", "Loading.pak"])?).context("decoding Loading.pak")?;
        let [base, filled, mask, ..] = &images[..] else { anyhow::bail!("Loading.pak expected 3 images, got {}", images.len()) };
        let same_size = |i: &Image565| (i.width, i.height) == (base.width, base.height);
        ensure!(same_size(filled) && same_size(mask), "Loading.pak frame size mismatch");
        let pixels = filled.pixels.iter().zip(build_mask(&mask.pixels)).enumerate();
        let bar = pixels.filter(|&(i, (&lit, _))| base.pixels[i] != lit).map(|(i, (&lit, mask))| (i, mask, lit)).collect();
        Ok(Self { base: base.clone(), filled: filled.clone(), hd: OnceCell::new(), bar })
    }

    /// The picture with the bar at `progress`.
    fn composite(&self, progress: f32) -> Image565 {
        let threshold = progress_threshold(progress);
        let mut img = self.base.clone();
        for &(i, _, lit) in self.bar.iter().filter(|(_, mask, _)| u32::from(*mask) > threshold) {
            img.pixels[i] = lit;
        }
        img
    }

    /// [`Self::composite`] from the HD pictures: each lit pixel is 2x2.
    fn composite_hd(&self, (base, filled): &(Vec<u8>, Vec<u8>), progress: f32) -> Vec<u8> {
        let threshold = progress_threshold(progress);
        let (mut img, w) = (base.clone(), self.base.width as usize);
        for &(i, _, _) in self.bar.iter().filter(|(_, mask, _)| u32::from(*mask) > threshold) {
            for row in [0, 1] {
                let at = 4 * ((2 * (i / w) + row) * 2 * w + 2 * (i % w));
                img[at..at + 8].copy_from_slice(&filled[at..at + 8]);
            }
        }
        img
    }

    pub fn draw<T: RenderTarget>(&self, ui: &mut Ui<T>, progress: f32, step: usize, mission_title: Option<&str>) -> Result<()> {
        let (w, h) = (self.base.width, self.base.height);
        let hd = ui.tex.hd_root().and_then(|root| {
            let find = |img: &Image565| hdinterface::load(root, w, h, &opaque_rgba(&img.pixels));
            self.hd.get_or_init(|| find(&self.base).zip(find(&self.filled))).as_ref()
        });
        let dst = match hd {
            Some(hd) => ui.fit_changing("loading", (w, h), (2 * w, 2 * h), &self.composite_hd(hd, progress))?,
            None => ui.fit_changing("loading", (w, h), (w, h), &opaque_rgba(&self.composite(progress).pixels))?,
        };
        // The bar is at y = 611..622 of 768: the title goes above it, the step below it [eng: placement].
        let title = mission_title.unwrap_or("");
        for (text, role, y) in [(title, "MissionTitle", 560.0), (step_label(ui.sys, step), "Version", 642.0)] {
            let font = ui.sys.font(role);
            let w = font.measure_line(text);
            if w == 0 {
                continue;
            }
            let x = dst.x + (dst.w - w as f32) * 0.5;
            let y = dst.y + dst.h * (y / 768.0);
            // A dark plate, so the text reads over the artwork [eng]. Game.exe writes only its version
            // string on this screen (`0x523406..0x5234c7`).
            ui.fill(FRect::new(x - 12.0, y - 4.0, w as f32 + 24.0, font.height as f32 + 8.0), (0, 0, 0, 170))?;
            ui.text(font, text, x.round() as i32, y.round() as i32)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::ui::paint::headless;

    #[test]
    fn loading_pak_decodes_and_reveals_progressively() {
        let Some(gd) = test_game_data() else { return };
        let ls = LoadingScreen::load(&gd).unwrap();
        assert_eq!((ls.base.width, ls.base.height), (1024, 768));
        let lit = |progress| {
            let img = ls.composite(progress);
            ls.bar.iter().filter(|&&(i, _, lit)| img.pixels[i] == lit).count()
        };
        assert!(ls.composite(0.0).pixels == ls.base.pixels);
        assert!(0 < lit(0.5) && lit(0.5) < lit(1.0));
    }

    #[test]
    fn loading_screen_shows_title_and_step() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let ls = LoadingScreen::load(&gd).unwrap();
        assert_eq!(step_label(&sys, STEP_MAP), "Loading map");
        assert_eq!(step_label(&sys, STEP_SCRIPTS), "Loading scripts");
        let shot = |title| headless(&sys, (1024, 768), |ui| ls.draw(ui, 0.6, STEP_SCRIPTS, title)).1;
        assert!(shot(None).chunks(4).any(|p| p[..3].iter().any(|&c| c > 20)));
        assert!(shot(None) != shot(Some("Lincoln")));
    }
}
