//! Illustrated mission loading screen (`RHloadingscreen.cpp`, `0x5229a0..0x5239ab`).
//!
//! Decoded from `Game.exe` **[bin]**:
//! - `DATA/Interface/Loading.pak` (`0x52389a..0x52391a`) holds three `1024×768` bzip2 `Image565`
//!   frames:
//!   - frame 0 (`+0x24`): base artwork with the empty/dark progress bar (`(193, 611)..(830, 622)`);
//!   - frame 1 (`+0x28`): artwork with the lit/filled progress bar;
//!   - frame 2 (`0x522e40..0x52310a`): grayscale progress mask converted via
//!     `luma = (39*r8 + 50*g8 + 11*b8) / 100` and normalized linearly over `[min..=max]` to `0..=255`.
//! - Progress update (`0x523387..0x5233a7`, `0x523253..0x523269`):
//!   `q = 1.0 - progress`, `threshold = trunc(q * q * 256.0)`. Each pixel where `mask[i] > threshold`
//!   takes frame 1 (lit), otherwise frame 0 (unlit). Because the mask gradient runs high→low from
//!   left to right (`248..8` across `x = 193..793`), decreasing `threshold` reveals the bar from
//!   left to right with a quadratic ease-out curve.
//! - Step labels live in `DEFAULT.RES TEXT 0x25` (`0x5233e5`), e.g. `[7]` `"Loading map"`,
//!   `[9]` `"Loading actors"`, `[20]` `"Loading scripts"`, `[26]` `"Loading sound"`,
//!   `[28]` `"Loading bonus items"`; fallback `"Please wait a moment…"` is `Level.res TEXT 0xf443b[262]`.
//! - Fonts (`0x522c6e..0x522d78`, `manager.cfg`): `"Loading"` (`Dialog.fnt`) and `"Version"`
//!   (`tooltips.bfn`).

use crate::formats::backdrop::{Image565, read_images};
use crate::gamedata::GameData;
use crate::text::{TextRenderer, TextSystem};
use crate::ui::assets::menu_text;
use anyhow::{Context, Result, anyhow, bail};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{Canvas, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};

/// `DEFAULT.RES` `TEXT` resource containing loading-stage labels (`0x5233e5`) **[bin]**.
pub const TEXT_LOADING_STEPS: u32 = 0x25;

/// Loading stage indices in `DEFAULT.RES TEXT 0x25` (`RHloadingscreen.cpp` / `0x4c0bea..`) **[bin]**.
pub const STEP_MAP: usize = 7;
pub const STEP_ACTORS: usize = 9;
pub const STEP_ELEMENTS: usize = 12;
pub const STEP_SCRIPTS: usize = 20;
pub const STEP_SOUND: usize = 26;
pub const STEP_BONUSES: usize = 28;

/// Fallback text index in `Level.res TEXT 0xf443b`: `"Please wait a moment…"` **[data]**.
const MENU_PLEASE_WAIT: usize = 262;

/// Decoded `Loading.pak` assets and reusable progressive composite buffer.
pub struct LoadingScreen {
    base: Image565,
    filled: Image565,
    /// Normalized 0..=255 reveal mask built from frame 2 (`0x522e40..0x52310a`) **[bin]**.
    mask: Vec<u8>,
    /// Pixel indices where `base` and `filled` differ (progress bar region) for fast updates.
    diff_indices: Vec<usize>,
    /// Current composited RGB565 frame.
    composed: Image565,
    last_threshold: Option<u32>,
}

/// Reusable streaming RGB565 texture for drawing [`LoadingScreen`] without reallocating per step.
pub struct LoadingTexture<'tc> {
    tex: Option<(u32, u32, Texture<'tc>)>,
}

impl<'tc> LoadingTexture<'tc> {
    pub fn new() -> Self {
        Self { tex: None }
    }

    /// Upload `img` and draw it aspect-preserved on a black background inside `canvas`.
    /// Returns the destination rectangle on screen.
    pub fn draw<T: RenderTarget<Context = C>, C>(
        &mut self,
        canvas: &mut Canvas<T>,
        creator: &'tc TextureCreator<C>,
        img: &Image565,
    ) -> Result<FRect> {
        let (vw, vh) = canvas.output_size().map_err(|e| anyhow!("{e}"))?;
        let recreate = self
            .tex
            .as_ref()
            .is_none_or(|(w, h, _)| *w != img.width || *h != img.height);
        if recreate {
            let mut t = creator
                .create_texture_streaming(PixelFormat::RGB565, img.width.max(1), img.height.max(1))
                .map_err(|e| anyhow!("{e}"))?;
            t.set_scale_mode(ScaleMode::Linear);
            self.tex = Some((img.width, img.height, t));
        }
        let (_, _, tex) = self.tex.as_mut().expect("texture created above");
        if img.width > 0 && img.height > 0 {
            let bytes = img.as_le_bytes();
            tex.update(None, &bytes, img.width as usize * 2)
                .map_err(|e| anyhow!("{e}"))?;
        }
        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();
        let dst = fit_rect(img.width, img.height, vw, vh);
        canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
        Ok(dst)
    }
}

impl Default for LoadingTexture<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// Compute the aspect-preserving centred rectangle fitting `(src_w, src_h)` into `(dst_w, dst_h)`.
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
#[inline]
pub fn rgb565_luma(p: u16) -> u8 {
    let r8 = ((p >> 8) & 0xf8) as u32;
    let g8 = ((p >> 3) & 0xfc) as u32;
    let b8 = ((p & 0x1f) << 3) as u32;
    ((39 * r8 + 50 * g8 + 11 * b8) / 100) as u8
}

/// Exact threshold from `RHloadingscreen.cpp` (`0x523387..0x5233a2`) **[bin]**:
/// `trunc((1.0 - p)^2 * 256.0)`.
#[inline]
pub fn progress_threshold(progress: f32) -> u32 {
    let q = 1.0 - progress.clamp(0.0, 1.0);
    (q * q * 256.0) as u32
}

/// Build the normalized `0..=255` reveal mask from `Loading.pak` frame 2 (`0x522f2d..0x52310a`) **[bin]**.
fn build_mask(mask_img: &Image565) -> Vec<u8> {
    let mut raw = Vec::with_capacity(mask_img.pixels.len());
    let mut min_l = 256u32;
    let mut max_l = 0u32;
    for &p in &mask_img.pixels {
        let l = u32::from(rgb565_luma(p));
        if l > max_l {
            max_l = l;
        }
        if l < min_l {
            min_l = l;
        }
        raw.push(l as u8);
    }
    let span = max_l.saturating_sub(min_l);
    if span > 0 {
        let scale = 255.0f32 / span as f32;
        for b in &mut raw {
            let v = ((u32::from(*b) - min_l) as f32 * scale) as u32;
            *b = v.min(255) as u8;
        }
    }
    raw
}

impl LoadingScreen {
    /// Load `DATA/Interface/Loading.pak` and precompute the normalized progress mask.
    pub fn load(gd: &GameData) -> Result<Self> {
        let path = gd
            .find(&["DATA", "Interface", "Loading.pak"])
            .context("DATA/Interface/Loading.pak not found")?;
        let bytes = std::fs::read(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Self::from_pak_bytes(&bytes)
    }

    /// Decode a `Loading.pak` byte buffer (three equal-sized `Image565` frames).
    pub fn from_pak_bytes(bytes: &[u8]) -> Result<Self> {
        let mut imgs = read_images(bytes).context("decoding Loading.pak")?;
        if imgs.len() < 3 {
            bail!("Loading.pak expected 3 images, got {}", imgs.len());
        }
        let mask_img = imgs.remove(2);
        let filled = imgs.remove(1);
        let base = imgs.remove(0);
        if base.width != filled.width
            || base.height != filled.height
            || base.width != mask_img.width
            || base.height != mask_img.height
        {
            bail!(
                "Loading.pak frame size mismatch: {}x{}, {}x{}, {}x{}",
                base.width,
                base.height,
                filled.width,
                filled.height,
                mask_img.width,
                mask_img.height
            );
        }
        let mask = build_mask(&mask_img);
        let diff_indices: Vec<usize> = base
            .pixels
            .iter()
            .zip(&filled.pixels)
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i))
            .collect();
        let composed = base.clone();
        Ok(Self {
            base,
            filled,
            mask,
            diff_indices,
            composed,
            last_threshold: Some(256),
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.base.width, self.base.height)
    }

    /// Update and return the composited RGB565 frame at `progress` (`0.0..=1.0`).
    pub fn composite(&mut self, progress: f32) -> &Image565 {
        let threshold = progress_threshold(progress);
        if self.last_threshold != Some(threshold) {
            for &i in &self.diff_indices {
                self.composed.pixels[i] = if u32::from(self.mask[i]) > threshold {
                    self.filled.pixels[i]
                } else {
                    self.base.pixels[i]
                };
            }
            self.last_threshold = Some(threshold);
        }
        &self.composed
    }

    /// Resolve a loading-stage label from `DEFAULT.RES TEXT 0x25` (`0x5233e5`), falling back to
    /// `Level.res TEXT 0xf443b[262]` (`"Please wait a moment…"`).
    pub fn step_label<'a>(sys: &'a TextSystem, step_id: usize) -> &'a str {
        if let Some(s) = sys.default_res.text(TEXT_LOADING_STEPS).and_then(|v| v.get(step_id))
            && !s.trim().is_empty()
        {
            return s.as_str();
        }
        let fallback = menu_text(sys, MENU_PLEASE_WAIT);
        if !fallback.is_empty() {
            fallback
        } else {
            "Loading..."
        }
    }

    /// Render the loading screen at `progress` (`0.0..=1.0`) with an optional mission title and
    /// stage label from `DEFAULT.RES TEXT 0x25[step_id]`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw<'tc, T: RenderTarget<Context = C>, C>(
        &mut self,
        canvas: &mut Canvas<T>,
        creator: &'tc TextureCreator<C>,
        cache: &mut LoadingTexture<'tc>,
        tr: &mut TextRenderer<'_, C>,
        sys: &TextSystem,
        progress: f32,
        step_id: usize,
        mission_title: Option<&str>,
    ) -> Result<()> {
        let img = self.composite(progress);
        let dst = cache.draw(canvas, creator, img)?;

        // Mission title centred just above the progress bar (bar sits at y = 611..622 in 1024x768) [eng].
        if let Some(title) = mission_title.filter(|t| !t.trim().is_empty())
            && let Some(font) = sys
                .font("MissionTitle")
                .or_else(|| sys.font("MenuButtonEnabled"))
                .or_else(|| sys.font("Loading"))
        {
            let tw = font.measure_line(title);
            let tx = (dst.x + (dst.w - tw as f32) * 0.5).round() as i32;
            let ty = (dst.y + dst.h * (560.0 / 768.0)).round() as i32;
            tr.draw_line(canvas, font, title, tx, ty)?;
        }

        // Loading step label centred below the progress bar [bin: TEXT 0x25; eng: placement].
        let label = Self::step_label(sys, step_id);
        if !label.is_empty()
            && let Some(font) = sys
                .font("Version")
                .or_else(|| sys.font("Loading"))
                .or_else(|| sys.font("Tooltips"))
        {
            let lw = font.measure_line(label);
            let lx = (dst.x + (dst.w - lw as f32) * 0.5).round() as i32;
            let ly = (dst.y + dst.h * (642.0 / 768.0)).round() as i32;
            tr.draw_line(canvas, font, label, lx, ly)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::text::write_rgba_png;
    use sdl3::surface::Surface;

    #[test]
    fn loading_pak_decodes_and_reveals_progressively() {
        let Some(gd) = test_game_data() else { return };
        let mut ls = LoadingScreen::load(&gd).unwrap();
        assert_eq!(ls.dimensions(), (1024, 768));
        assert!(!ls.diff_indices.is_empty(), "expected differing progress-bar pixels");

        // At 0%: threshold 256 -> identical to base frame.
        let p0 = ls.composite(0.0).pixels.clone();
        assert_eq!(p0, ls.base.pixels);

        // At 50%: threshold 64 -> partial reveal (some filled, some still base).
        let p50 = ls.composite(0.5).pixels.clone();
        let filled_at_50 = ls
            .diff_indices
            .iter()
            .filter(|&&i| p50[i] == ls.filled.pixels[i])
            .count();
        assert!(
            filled_at_50 > 0 && filled_at_50 < ls.diff_indices.len(),
            "expected partial bar reveal at 50%, got {filled_at_50}/{}",
            ls.diff_indices.len()
        );

        // At 100%: threshold 0 -> strictly more pixels revealed than at 50%.
        let p100 = ls.composite(1.0).pixels.clone();
        let filled_at_100 = ls
            .diff_indices
            .iter()
            .filter(|&&i| p100[i] == ls.filled.pixels[i])
            .count();
        assert!(
            filled_at_100 > filled_at_50,
            "expected more filled pixels at 100% ({filled_at_100}) than 50% ({filled_at_50})"
        );
    }

    #[test]
    fn headless_loading_screen_renders_to_png() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let mut ls = LoadingScreen::load(&gd).unwrap();
        assert_eq!(LoadingScreen::step_label(&sys, STEP_MAP), "Loading map");
        assert_eq!(LoadingScreen::step_label(&sys, STEP_SCRIPTS), "Loading scripts");

        let surf = Surface::new(1024, 768, PixelFormat::ABGR8888).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        let tc = canvas.texture_creator();
        let mut cache = LoadingTexture::new();
        let mut tr = TextRenderer::new(&tc);

        ls.draw(
            &mut canvas,
            &tc,
            &mut cache,
            &mut tr,
            &sys,
            0.6,
            STEP_SCRIPTS,
            Some("Lincoln"),
        )
        .unwrap();

        let shot = canvas.read_pixels(None).unwrap();
        let shot = shot.convert_format(PixelFormat::RGBA32).unwrap();
        let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
        let rgba: Vec<u8> = shot.with_lock(|px| {
            (0..h as usize)
                .flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec())
                .collect()
        });
        assert!(rgba.chunks_exact(4).any(|p| p[0] > 20 || p[1] > 20 || p[2] > 20));
        let png = std::env::temp_dir().join("rh_test_loading.png");
        write_rgba_png(&png, w, h, &rgba).unwrap();
        assert!(std::fs::metadata(&png).unwrap().len() > 10_000);
        let _ = std::fs::remove_file(&png);
    }
}
