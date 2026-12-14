//! SDL3 bitmap font and popup overlay renderer.

use super::layout::{block_height, wrap_text};
use super::{Popups, TextSystem, WIDE_SCROLL_PARCHMENT_ID};
use crate::formats::bfn::BitmapFont;
use crate::formats::sres::ResImage;
use anyhow::{Result, anyhow};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};
use std::collections::HashMap;

/// Owns cached SDL textures for `.bfn` font glyph strips and UI `ResImage`s.
pub struct TextRenderer<'tc, C> {
    creator: &'tc TextureCreator<C>,
    font_tex: HashMap<String, Texture<'tc>>,
    font_shadow_tex: HashMap<String, Texture<'tc>>,
    pic_tex: HashMap<(u32, usize), (u16, u16, Texture<'tc>)>,
}

impl<'tc, C> TextRenderer<'tc, C> {
    pub fn new(creator: &'tc TextureCreator<C>) -> Self {
        Self {
            creator,
            font_tex: HashMap::new(),
            font_shadow_tex: HashMap::new(),
            pic_tex: HashMap::new(),
        }
    }

    fn upload_rgba(&self, w: u32, h: u32, rgba: &[u8]) -> Result<Texture<'tc>> {
        let mut tex = self.creator.create_texture_static(PixelFormat::RGBA32, w, h)?;
        tex.update(None, rgba, (w * 4) as usize)?;
        tex.set_blend_mode(BlendMode::Blend);
        tex.set_scale_mode(ScaleMode::Nearest);
        Ok(tex)
    }

    fn font_texture(&mut self, font: &BitmapFont) -> Result<&Texture<'tc>> {
        let key = format!("{}:{}:{}", font.name, font.strip_width, font.height);
        if !self.font_tex.contains_key(&key) {
            let tex = self.upload_rgba(font.strip_width, font.height, &font.strip_rgba)?;
            let shadow_rgba: Vec<u8> = font
                .strip_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|px| [0, 0, 0, px[3] / 3])
                .collect();
            let shadow = self.upload_rgba(font.strip_width, font.height, &shadow_rgba)?;
            self.font_tex.insert(key.clone(), tex);
            self.font_shadow_tex.insert(key.clone(), shadow);
        }
        Ok(&self.font_tex[&key])
    }

    fn pic_texture(&mut self, id: (u32, usize), img: &ResImage) -> Result<&(u16, u16, Texture<'tc>)> {
        if !self.pic_tex.contains_key(&id) {
            let rgba = img.decode_rgba()?;
            let tex = self.upload_rgba(img.width as u32, img.height as u32, &rgba)?;
            self.pic_tex.insert(id, (img.width, img.height, tex));
        }
        Ok(&self.pic_tex[&id])
    }

    /// Draw a single line of `text` at `(x, y)` using `font`, returning the ending pen x.
    ///
    /// Spaces (`' '`) advance without blitting strip pixels because several `.bfn` fonts alias
    /// `' '` to `'!'`'s cell in the atlas strip.
    pub fn draw_line<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        font: &BitmapFont,
        text: &str,
        x: i32,
        y: i32,
    ) -> Result<i32> {
        let _ = self.font_texture(font)?;
        let key = format!("{}:{}:{}", font.name, font.strip_width, font.height);
        let tex = &self.font_tex[&key];
        let mut pen = x;
        for ch in text.chars() {
            let Some(g) = font.glyph(ch) else { continue };
            if ch != ' ' && g.width > 0 {
                let src = Rect::new(g.x as i32, 0, g.width, font.height);
                let dst = FRect::new(
                    (pen + g.pre) as f32,
                    y as f32,
                    g.width as f32,
                    font.height as f32,
                );
                canvas.copy(tex, src, dst).map_err(|e| anyhow!("{e}"))?;
            }
            pen += font.advance_of(g);
        }
        Ok(pen)
    }

    fn draw_line_shadowed<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        font: &BitmapFont,
        text: &str,
        x: i32,
        y: i32,
    ) -> Result<()> {
        let _ = self.font_texture(font)?;
        let key = format!("{}:{}:{}", font.name, font.strip_width, font.height);
        let tex = &self.font_shadow_tex[&key];
        let mut pen = x;
        for ch in text.chars() {
            let Some(g) = font.glyph(ch) else { continue };
            if ch != ' ' && g.width > 0 {
                let src = Rect::new(g.x as i32, 0, g.width, font.height);
                let dst = FRect::new((pen + g.pre + 1) as f32, (y + 1) as f32, g.width as f32, font.height as f32);
                canvas.copy(tex, src, dst).map_err(|e| anyhow!("{e}"))?;
            }
            pen += font.advance_of(g);
        }
        self.draw_line(canvas, font, text, x, y)?;
        Ok(())
    }

    /// Word-wrap and draw `text` inside `rect = (x, y, w, h)` with `line_gap` pixels between lines.
    /// Returns the total pixel height consumed by all wrapped lines.
    pub fn draw_wrapped<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        font: &BitmapFont,
        text: &str,
        rect: (i32, i32, u32, u32),
        line_gap: i32,
    ) -> Result<i32> {
        let lines = wrap_text(font, text, rect.2 as i32);
        let step = font.height as i32 + line_gap;
        let max_y = rect.1 + rect.3 as i32;
        let mut cy = rect.1;
        for line in &lines {
            if cy + font.height as i32 > max_y {
                break;
            }
            if !line.is_empty() {
                self.draw_line(canvas, font, line, rect.0, cy)?;
            }
            cy += step;
        }
        Ok(block_height(font, lines.len(), line_gap))
    }

    fn draw_wrapped_shadowed<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        font: &BitmapFont,
        text: &str,
        rect: (i32, i32, u32, u32),
        line_gap: i32,
    ) -> Result<()> {
        let lines = wrap_text(font, text, rect.2 as i32);
        let step = font.height as i32 + line_gap;
        let max_y = rect.1 + rect.3 as i32;
        let mut cy = rect.1;
        for line in &lines {
            if cy + font.height as i32 > max_y {
                break;
            }
            if !line.is_empty() {
                self.draw_line_shadowed(canvas, font, line, rect.0, cy)?;
            }
            cy += step;
        }
        Ok(())
    }

    /// Draw a `ResImage` (e.g. portrait, scroll, cursor, or HUD piece) at `(x, y)`.
    pub fn draw_res_image<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        id: u32,
        img: &ResImage,
        x: i32,
        y: i32,
    ) -> Result<()> {
        let _ = self.pic_texture((id, 0), img)?;
        let (w, h, tex) = &self.pic_tex[&(id, 0)];
        let dst = FRect::new(x as f32, y as f32, *w as f32, *h as f32);
        canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// Draw a 3-sliced vertical parchment scroll (`PIC 0xa2`, 496x200) stretched to `total_h` >= 80.
    fn draw_scroll_box<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        x: i32,
        y: i32,
        total_h: u32,
    ) -> Result<u32> {
        let Some(scroll) = sys.pic(WIDE_SCROLL_PARCHMENT_ID) else {
            return Ok(0);
        };
        let _ = self.pic_texture((WIDE_SCROLL_PARCHMENT_ID, 0), scroll)?;
        let (sw, sh, tex) = &self.pic_tex[&(WIDE_SCROLL_PARCHMENT_ID, 0)];
        let top_h = 40u32.min(*sh as u32 / 2);
        let bot_h = 40u32.min(*sh as u32 / 2);
        let src_mid_h = (*sh as u32).saturating_sub(top_h + bot_h).max(1);
        let out_h = total_h.max(top_h + bot_h + 24);
        let mid_h = out_h - top_h - bot_h;
        let w = *sw as f32;

        // Top roll
        canvas
            .copy(
                tex,
                Rect::new(0, 0, *sw as u32, top_h),
                FRect::new(x as f32, y as f32, w, top_h as f32),
            )
            .map_err(|e| anyhow!("{e}"))?;
        // Middle parchment body
        canvas
            .copy(
                tex,
                Rect::new(0, top_h as i32, *sw as u32, src_mid_h),
                FRect::new(x as f32, (y + top_h as i32) as f32, w, mid_h as f32),
            )
            .map_err(|e| anyhow!("{e}"))?;
        // Bottom roll
        canvas
            .copy(
                tex,
                Rect::new(0, (*sh as u32 - bot_h) as i32, *sw as u32, bot_h),
                FRect::new(x as f32, (y + top_h as i32 + mid_h as i32) as f32, w, bot_h as f32),
            )
            .map_err(|e| anyhow!("{e}"))?;
        Ok(*sw as u32)
    }

    /// Render all active popups stacked from top-center of the canvas.
    pub fn draw_popups<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        popups: &Popups,
    ) -> Result<()> {
        self.draw_popups_reserving(canvas, sys, popups, 0).map(|_| ())
    }

    /// [`Self::draw_popups`], growing each box by `extra_bottom` pixels (room for the dialogue
    /// menu's button row, `ui::dialogue`). Returns every drawn box as `(x, y, w, h)`.
    pub fn draw_popups_reserving<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        popups: &Popups,
        extra_bottom: i32,
    ) -> Result<Vec<(i32, i32, u32, u32)>> {
        let mut boxes = Vec::new();
        if popups.active().is_empty() {
            return Ok(boxes);
        }
        let (vw, _vh) = canvas.output_size()?;
        let body_font = sys
            .font("PopupScroll")
            .or_else(|| sys.font("Scroll.bfn"))
            .or_else(|| sys.font("Default"));
        let header_font = sys
            .font("Debrief")
            .or_else(|| sys.font("Debrief.bfn"))
            .or(body_font);

        let has_scroll = sys.pic(WIDE_SCROLL_PARCHMENT_ID).is_some();
        let box_w: u32 = if has_scroll { 496 } else { 460.min(vw.saturating_sub(32)) };
        let pad_x: i32 = 42;
        let pad_y: i32 = 42;
        let line_gap: i32 = 3;
        let mut cursor_y: i32 = 18;

        for p in popups.active() {
            let resolved = sys.resolve_popup_entry(p);
            let Some(text) = resolved.text else { continue };
            let portrait = resolved.portrait_id.and_then(|pid| sys.portrait_frame(pid, p.portrait_frame).map(|im| ((pid, p.portrait_frame), im)));

            let (pw, ph) = portrait
                .map(|(_, im)| (im.width as i32, im.height as i32))
                .unwrap_or((0, 0));
            let portrait_gap = if pw > 0 { 14 } else { 0 };
            // Scale large portraits down slightly so text gets comfortable width inside the scroll.
            let (draw_pw, draw_ph) = if pw > 120 {
                let scale = 110.0 / pw as f32;
                (110i32, (ph as f32 * scale).round() as i32)
            } else {
                (pw, ph)
            };

            let text_w = (box_w as i32 - pad_x * 2 - draw_pw - portrait_gap).max(120);
            let header_h = match (&p.speaker, header_font) {
                (Some(_), Some(hf)) => hf.height as i32 + 6,
                _ => 0,
            };
            let body_h = match body_font {
                Some(bf) => {
                    let lines = wrap_text(bf, &text, text_w);
                    block_height(bf, lines.len(), line_gap)
                }
                None => 24,
            };
            let content_h = (header_h + body_h).max(draw_ph);
            let box_h = (content_h + pad_y * 2 + extra_bottom.max(0)) as u32;
            let box_x = ((vw as i32 - box_w as i32) / 2).max(8);

            if has_scroll {
                self.draw_scroll_box(canvas, sys, box_x, cursor_y, box_h)?;
            } else {
                canvas.set_blend_mode(BlendMode::Blend);
                canvas.set_draw_color(Color::RGBA(24, 20, 16, 220));
                canvas.fill_rect(FRect::new(box_x as f32, cursor_y as f32, box_w as f32, box_h as f32))?;
                canvas.set_draw_color(Color::RGBA(200, 165, 95, 255));
                canvas.draw_rect(FRect::new(box_x as f32, cursor_y as f32, box_w as f32, box_h as f32))?;
            }

            if let Some((pid, im)) = portrait {
                let _ = self.pic_texture(pid, im)?;
                let (_, _, tex) = &self.pic_tex[&pid];
                let dst = FRect::new(
                    (box_x + pad_x) as f32,
                    (cursor_y + pad_y) as f32,
                    draw_pw as f32,
                    draw_ph as f32,
                );
                canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
            }

            let text_x = box_x + pad_x + draw_pw + portrait_gap;
            let mut text_y = cursor_y + pad_y;
            if let Some(speaker) = &p.speaker
                && let Some(hf) = header_font
            {
                let label = format!("{speaker}:");
                self.draw_line_shadowed(canvas, hf, &label, text_x, text_y)?;
                text_y += hf.height as i32 + 6;
            }
            if let Some(bf) = body_font {
                self.draw_wrapped_shadowed(
                    canvas,
                    bf,
                    &text,
                    (text_x, text_y, text_w as u32, (box_h as i32 - pad_y).max(1) as u32),
                    line_gap,
                )?;
            }
            boxes.push((box_x, cursor_y, box_w, box_h));
            cursor_y += box_h as i32 + 10;
        }
        Ok(boxes)
    }
}
