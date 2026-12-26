//! [`Ui`]: everything the screens draw with (canvas, texture cache, fonts and DEFAULT.RES art).

use super::assets::{CUR_DEFAULT, PIC_CAMPAIGN_SCROLL, PIC_PAUSE_SCROLL, PIC_WIDE_SCROLL, RectI, SLID_OPTIONS, WidgetState, find_slot, slot_for_bttn};
use super::dagger;
use super::loading::fit_rect;
use crate::accessibility::{ColorPalette, remap_cursor_rgba};
use crate::formats::backdrop::Image565;
use crate::formats::bfn::BitmapFont;
use crate::formats::sres::{ResBody, ResImage};
use crate::hdinterface::opaque_rgba;
use crate::text::{Popup, TextSystem, block_height, wrap_text, write_rgba_png};
use anyhow::{Context, Result, ensure};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget, ScaleMode, Texture, TextureAccess, TextureCreator};
use sdl3::sys::{blendmode::SDL_BLENDMODE_BLEND_PREMULTIPLIED, render::SDL_SetTextureBlendMode};
use std::collections::HashMap;
use std::time::Instant;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

/// CPU submission time per scaled pass, including target switches but excluding presentation.
struct Profile {
    since: Instant,
    samples: Vec<u64>,
    copies: usize,
    created: usize,
}

impl Profile {
    fn record(&mut self, start: Instant) {
        self.samples.push(start.elapsed().as_nanos() as u64);
        if self.since.elapsed().as_secs() > 0 {
            self.samples.sort_unstable();
            let n = self.samples.len();
            let us = |pct: usize| self.samples[(n - 1) * pct / 100] as f64 / 1000.0;
            eprintln!("UI {n} passes p50={:.1}us p95={:.1}us textured draws={} textures created={}", us(50), us(95), self.copies, self.created);
            self.samples.clear();
            self.copies = 0;
            self.created = 0;
            self.since = Instant::now();
        }
    }
}

/// Red, green, blue, alpha.
pub type Rgba = (u8, u8, u8, u8);

/// Slot bit of pictures kept as decoded (popup portraits), without [`clean_green`].
const RAW: u8 = 0x80;
/// Id bit of `DEFAULT.RES` cursors remapped for colour-blind mode **[eng]**.
const CB_CURSOR: u32 = 1 << 30;
/// Height of one GPU texture of a tall picture, below every hardware limit.
const STRIP_H: usize = 1024;

/// New art at twice the size **[eng]** (Options → *Remade textures*, `art/remade/README.md`), with that size.
const REMADE: [(u32, (u32, u32), &[u8]); 2] = [
    (PIC_CAMPAIGN_SCROLL, (629, 480), include_bytes!("../../art/remade/astra/map.png")),
    (PIC_WIDE_SCROLL, (496, 1000), include_bytes!("../../art/remade/astra/scroll.png")),
];
/// Rows at the foot of the new scroll that hold its lower roll; what is above can be cut anywhere.
const SCROLL_FOOT: i32 = 48;
/// Pixels round a town of the new map over which its light fades.
const TOWN_RIM: i32 = 8;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    /// Resource id and slot (or frame).
    Res(u32, u8),
    /// Soft golden silhouette aura around resource `(id, slot)`, padded by `pad` pixels.
    Glow(u32, u8, u8, bool),
    /// Warm highlight mask matching the opaque silhouette of resource `(id, slot)`.
    Shine(u32, u8, bool),
    Image(String),
    /// New art that stands for a picture ([`REMADE`]).
    Remade(u32),
    /// New portrait of a speaker and its mouth (`faces.rs`).
    Face(u32, u8),
    /// New picture that stands for resource `(id, slot)` (`icons.rs`).
    Icon(u32, u8),
    /// Font name and strip size; `true` = its drop shadow.
    Font(String, u32, u32, bool),
}

impl Tex<'_> {
    fn src(&self, r: impl Into<FRect>) -> FRect {
        let (r, k) = (r.into(), f32::from(self.k));
        FRect::new(r.x * k, r.y * k, r.w * k, r.h * k)
    }
}

struct Tex<'tc> {
    w: i32,
    h: i32,
    /// Texels per pixel: 2 for HD art. `w`, `h` and every source rectangle stay in original pixels.
    k: u8,
    tex: Texture<'tc>,
    runs: Option<Box<super::glyphs::Runs>>,
}

/// UI strings are often built afresh each frame. Match by contents, including layout constraints.
struct Wrapped {
    font: String,
    metrics: (u32, u32, i32),
    text: String,
    width: i32,
    panel: Option<(i32, i32)>,
    lines: Rc<[String]>,
}

/// Transient display state, independent of the mission clock (0x5f14ec, 0x5f4790).
struct CursorAnimation {
    id: u32,
    frame: usize,
    changed: Instant,
}

impl CursorAnimation {
    fn step(&mut self, id: u32, delay: u16, frames: usize, now: Instant) -> usize {
        if id != self.id {
            self.id = id;
            self.frame = 0;
            self.changed = now;
        } else if now.duration_since(self.changed).as_millis() > 25 * u128::from(delay) {
            self.frame = (self.frame + 1) % frames.max(1);
            self.changed = now;
        }
        self.frame
    }
}

pub struct UiTextures<'tc, C> {
    cursor: CursorAnimation,
    creator: &'tc TextureCreator<C>,
    profile: Option<Profile>,
    wrapped: std::collections::VecDeque<Wrapped>,
    /// `true`: the variant for HD drawing ([`UiTextures::hd_on`]).
    cache: HashMap<(Key, bool), Tex<'tc>>,
    /// Pack root of the HD interface, when wanted and built.
    hd: Option<PathBuf>,
    /// Drawing at twice the resolution right now ([`Ui::scaled`]), where HD art shows.
    hd_on: bool,
    /// Cached scaled bitmap fonts keyed by `(font.name, scale_pct)` ([`Ui::popup`]) **[eng]**.
    scaled_fonts: HashMap<(String, u16), Rc<BitmapFont>>,
    /// Off-screen layer of the scaled UI ([`Ui::scaled`]).
    layer: Option<((u32, u32), bool, Texture<'tc>)>,
    /// Accessibility display state shared across HUD, cursors and campaign screens **[eng]**.
    pub color_palette: ColorPalette,
    pub reduced_flashes: bool,
}

impl<'tc, C> UiTextures<'tc, C> {
    pub fn new(creator: &'tc TextureCreator<C>) -> Self {
        let profile = (std::env::var("RH_UI_PROFILE").as_deref() == Ok("1")).then(|| Profile {
            since: Instant::now(), samples: Vec::new(), copies: 0, created: 0,
        });
        let cursor = CursorAnimation { id: CUR_DEFAULT, frame: 0, changed: Instant::now() };
        Self {
            creator,
            profile,
            cursor,
            wrapped: Default::default(),
            cache: HashMap::new(),
            hd: None,
            hd_on: false,
            scaled_fonts: HashMap::new(),
            layer: None,
            color_palette: ColorPalette::Standard,
            reduced_flashes: false,
        }
    }

    /// Use the interface art of `rhhdpack --interface` (under `root`, else the default) when the UI is enlarged.
    pub fn set_hd(&mut self, on: bool, root: Option<&Path>) {
        let root = root.map(Path::to_path_buf).or_else(crate::hdpack::default_root);
        let hd = root.filter(|r| on && r.join("Interface").is_dir());
        if hd != self.hd {
            self.hd = hd;
            self.cache.retain(|k, _| !k.1);
        }
    }

    /// HD pixels for the original `rgba`, while drawing at twice the resolution.
    fn hd_pixels(&self, w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
        // Some GPUs take no texture above 8192 texels.
        let root = self.hd.as_ref().filter(|_| self.hd_on && w.max(h) <= 4096)?;
        crate::hdinterface::load(root, w, h, rgba)
    }

    pub(crate) fn hd_root(&self) -> Option<&Path> {
        self.hd.as_deref()
    }

    pub(crate) fn scaled_font(&mut self, font: &BitmapFont, scale: f32) -> Rc<BitmapFont> {
        let pct = (scale * 100.0).round() as u16;
        Rc::clone(
            self.scaled_fonts
                .entry((font.name.clone(), pct))
                .or_insert_with(|| Rc::new(font.scaled(scale))),
        )
    }

    fn count_draws(&mut self, n: usize) {
        if let Some(p) = &mut self.profile {
            p.copies += n;
        }
    }

    /// Texture `key`, made from the pixels `make` returns when it is new.
    fn get(&mut self, key: Key, format: PixelFormat, w: u32, h: u32, make: impl FnOnce() -> Result<Vec<u8>>) -> Result<&mut Tex<'tc>> {
        use std::collections::hash_map::Entry;
        Ok(match self.cache.entry((key, self.hd_on)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                // SDL's software renderer rounds the blending of the two kinds differently.
                let access = match &e.key().0 {
                    Key::Res(_, slot) if slot & RAW == 0 => TextureAccess::Streaming,
                    Key::Image(_) => TextureAccess::Streaming,
                    _ => TextureAccess::Static,
                };
                if let Some(p) = &mut self.profile { p.created += 1; }
                let mut tex = self.creator.create_texture(format, access, w.max(1), h.max(1))?;
                if format != PixelFormat::RGB565 {
                    tex.set_blend_mode(BlendMode::Blend);
                }
                tex.set_scale_mode(ScaleMode::Nearest);
                if w > 0 && h > 0 {
                    let px = make()?;
                    tex.update(None, &px, px.len() / h as usize)?;
                }
                e.insert(Tex { w: w as i32, h: h as i32, k: 1, tex, runs: None })
            }
        })
    }

    /// [`Self::get`] of a picture that may have an HD version of the pixels `source` returns; `finish` changes
    /// either.
    fn art(
        &mut self, key: Key, w: u32, h: u32, source: impl Fn() -> Result<Vec<u8>>, finish: impl Fn(&mut Vec<u8>),
    ) -> Result<&mut Tex<'tc>> {
        if self.hd_on && self.hd.is_some() && !self.cache.contains_key(&(key.clone(), true)) {
            if let Some(mut px) = self.hd_pixels(w, h, &source()?) {
                finish(&mut px);
                let t = self.get(key.clone(), PixelFormat::RGBA32, 2 * w, 2 * h, || Ok(px))?;
                (t.w, t.h, t.k) = (w as i32, h as i32, 2);
                t.tex.set_scale_mode(ScaleMode::Linear);
            }
        }
        self.get(key, PixelFormat::RGBA32, w, h, || {
            let mut px = source()?;
            finish(&mut px);
            Ok(px)
        })
    }

    fn res(&mut self, id: u32, slot: u8, img: &ResImage) -> Result<&mut Tex<'tc>> {
        self.art(Key::Res(id, slot), img.width.into(), img.height.into(), || img.decode_rgba(), |rgba| {
            if slot & RAW == 0 {
                clean_green(rgba);
            }
            if id & CB_CURSOR != 0 {
                remap_cursor_rgba(rgba);
            }
        })
    }

    /// Picture `slot` of `id`, the new one if there is one and `remade` asks for it.
    fn picture(&mut self, remade: bool, id: u32, slot: u8, img: &ResImage) -> Result<&mut Tex<'tc>> {
        if remade && slot & RAW != 0 && super::faces::has(id) {
            let (frame, (w, h)) = (slot & !RAW, super::faces::SIZE);
            let t = self.get(Key::Face(id, frame), PixelFormat::RGBA32, 2 * w, 2 * h, || super::faces::pixels(id, frame.into()))?;
            (t.w, t.h, t.k) = (w as i32, h as i32, 2);
            t.tex.set_scale_mode(ScaleMode::Linear);
            return Ok(t);
        }
        let (w, h, own) = (u32::from(img.width), u32::from(img.height), id & !CB_CURSOR);
        let place = slot & !RAW;
        if remade && super::icons::has(own, place, w, h) {
            let t = self.get(Key::Icon(id, slot), PixelFormat::RGBA32, 2 * w, 2 * h, || {
                let mut px = super::icons::pixels(own, place).with_context(|| format!("new picture {own:#x} {place}"))?;
                if id & CB_CURSOR != 0 {
                    remap_cursor_rgba(&mut px);
                }
                Ok(px)
            })?;
            (t.w, t.h, t.k) = (w as i32, h as i32, 2);
            t.tex.set_scale_mode(ScaleMode::Linear);
            return Ok(t);
        }
        if remade && slot == 0 && id == PIC_CAMPAIGN_SCROLL { self.remade(id) } else { self.res(id, slot, img) }
    }

    /// The new picture that stands for `id`.
    fn remade(&mut self, id: u32) -> Result<&mut Tex<'tc>> {
        let (w, h) = REMADE.iter().find(|r| r.0 == id).context("no new picture")?.1;
        let t = self.get(Key::Remade(id), PixelFormat::RGBA32, 2 * w, 2 * h, || Ok(remade_pixels(id)?.to_vec()))?;
        (t.w, t.h, t.k) = (w as i32, h as i32, 2);
        t.tex.set_scale_mode(ScaleMode::Linear);
        Ok(t)
    }

    /// The part of the new campaign map at `at` in gold, under the soft outline of the original's town button `img`.
    fn town(&mut self, id: u32, img: &ResImage, at: (i32, i32)) -> Result<&mut Tex<'tc>> {
        let (w, h) = (i32::from(img.width) + 2 * TOWN_RIM, i32::from(img.height) + 2 * TOWN_RIM);
        let t = self.get(Key::Remade(id), PixelFormat::RGBA32, 2 * w as u32, 2 * h as u32, || {
            let (mw, mh) = REMADE.iter().find(|r| r.0 == PIC_CAMPAIGN_SCROLL).context("no new map")?.1;
            let map = remade_pixels(PIC_CAMPAIGN_SCROLL)?;
            let button = img.decode_rgba()?;
            let (bw, bh) = (i32::from(img.width), i32::from(img.height));
            let solid: Vec<f32> = (0..4 * w * h).map(|i| {
                let (x, y) = (i % (2 * w) / 2 - TOWN_RIM, i / (2 * w) / 2 - TOWN_RIM);
                let inside = (0..bw).contains(&x) && (0..bh).contains(&y);
                if inside && button[4 * (y * bw + x) as usize + 3] > 0 { 1. } else { 0. }
            }).collect();
            let soft = crate::text::lettering::blurred(&solid, 2 * w as usize, 5.);
            let mut out = Vec::with_capacity(soft.len() * 4);
            for (i, a) in soft.iter().enumerate() {
                let (x, y) = (i as i32 % (2 * w) + 2 * (at.0 - TOWN_RIM), i as i32 / (2 * w) + 2 * (at.1 - TOWN_RIM));
                let (x, y) = (x.clamp(0, 2 * mw as i32 - 1), y.clamp(0, 2 * mh as i32 - 1));
                let p = &map[4 * (y * 2 * mw as i32 + x) as usize..][..4];
                let light = (f32::from(p[0]) * 0.35 + f32::from(p[1]) * 0.5 + f32::from(p[2]) * 0.15) / 170.;
                let gold = [255., 200., 70.].map(|c: f32| c * light.powf(1.35));
                out.extend([0, 1, 2].map(|c| (0.25 * f32::from(p[c]) + 0.75 * gold[c]).min(255.) as u8));
                out.push((a * 1.4 * 255.).min(255.) as u8);
            }
            Ok(out)
        })?;
        (t.w, t.h, t.k) = (w, h, 2);
        t.tex.set_scale_mode(ScaleMode::Linear);
        Ok(t)
    }

    /// The pixels that glow and shine: those of the new picture, twice the size, if there is one.
    fn lit_pixels(remade: bool, id: u32, slot: u8, img: &ResImage) -> Result<Vec<u8>> {
        let new = remade && super::icons::has(id, slot, img.width.into(), img.height.into());
        if let Some(px) = new.then(|| super::icons::pixels(id, slot)).flatten() {
            return Ok(px);
        }
        let mut rgba = img.decode_rgba()?;
        clean_green(&mut rgba);
        Ok(rgba)
    }

    fn glow(&mut self, remade: bool, id: u32, slot: u8, img: &ResImage, pad: u8) -> Result<&mut Tex<'tc>> {
        let new = remade && super::icons::has(id, slot, img.width.into(), img.height.into());
        let k = if new { 2 } else { 1 };
        let (w, h, p) = (k * u32::from(img.width), k * u32::from(img.height), k * u32::from(pad));
        let tex = self.get(Key::Glow(id, slot, pad, new), PixelFormat::RGBA32, w + 2 * p, h + 2 * p, || {
            let rgba = Self::lit_pixels(remade, id, slot, img)?;
            Ok(silhouette_glow(&rgba, w as i32, h as i32, p as i32))
        })?;
        tex.tex.set_scale_mode(ScaleMode::Linear);
        Ok(tex)
    }

    fn shine(&mut self, remade: bool, id: u32, slot: u8, img: &ResImage) -> Result<&mut Tex<'tc>> {
        let new = remade && super::icons::has(id, slot, img.width.into(), img.height.into());
        let k = if new { 2 } else { 1 };
        let (w, h) = (k * u32::from(img.width), k * u32::from(img.height));
        let tex = self.get(Key::Shine(id, slot, new), PixelFormat::RGBA32, w, h, || {
            let mut rgba = Self::lit_pixels(remade, id, slot, img)?;
            for px in rgba.as_chunks_mut::<4>().0 {
                if px[3] > 0 {
                    // Weight by luminance so dark ink outlines stay sharp while bright walls and
                    // roofs gleam under additive blending.
                    let luma = (u32::from(px[0]) * 3 + u32::from(px[1]) * 5 + u32::from(px[2]) * 2) / 10;
                    let weight = (luma.saturating_sub(36) * 255 / 219).min(255);
                    px[0] = 255;
                    px[1] = 212;
                    px[2] = 72;
                    px[3] = ((u32::from(px[3]) * weight) / 255) as u8;
                }
            }
            Ok(rgba)
        })?;
        tex.tex.set_blend_mode(BlendMode::Add);
        Ok(tex)
    }

    fn font(&mut self, font: &BitmapFont, shadow: bool) -> Result<&mut Tex<'tc>> {
        let key = Key::Font(font.name.clone(), font.strip_width, font.height, shadow);
        let cached = self.cache.contains_key(&(key.clone(), self.hd_on));
        if let Some(mut px) = (self.hd_on && !cached).then(|| font.fine_strip(2)).flatten() {
            let (w, h) = (font.strip_width, font.height);
            if shadow {
                shade(&mut px);
            }
            let t = self.get(key, PixelFormat::RGBA32, 2 * w, 2 * h, || Ok(px))?;
            (t.w, t.h, t.k) = (w as i32, h as i32, 2);
            t.tex.set_scale_mode(ScaleMode::Linear);
            return Ok(t);
        }
        self.art(key, font.strip_width, font.height, || Ok(font.strip_rgba.clone()), |px| {
            if shadow {
                shade(px);
            }
        })
    }
}

/// The pixels of the new art that stands for `id`, unpacked once.
fn remade_pixels(id: u32) -> Result<&'static [u8]> {
    static PIXELS: [OnceLock<Option<Vec<u8>>>; REMADE.len()] = [const { OnceLock::new() }; REMADE.len()];
    let (i, &(_, (w, h), file)) = REMADE.iter().enumerate().find(|(_, r)| r.0 == id).context("no new picture")?;
    PIXELS[i].get_or_init(|| unpacked(file, w, h).ok()).as_deref().with_context(|| format!("new picture {id:#x}"))
}

/// Unpack them on another thread, see [`super::icons::load_ahead`].
pub(super) fn load_remade_ahead() {
    std::thread::spawn(|| REMADE.iter().rev().for_each(|r| _ = remade_pixels(r.0)));
}

fn unpacked(file: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(file)).read_info()?;
    let mut px = vec![0; reader.output_buffer_size().context("png too large")?];
    reader.next_frame(&mut px)?;
    ensure!(px.len() == (16 * w * h) as usize, "not {}x{} RGBA", 2 * w, 2 * h);
    Ok(px)
}

/// Lettering turned into its drop shadow.
fn shade(rgba: &mut [u8]) {
    rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [0, 0, 0, p[3] / 3]);
}

/// Remove stray near-pure-green anti-aliased key pixels (corners of compressed pictures).
fn clean_green(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        if px[1] >= 160 && px[0] <= 16 && px[2] <= 16 {
            px[3] = 0;
        }
    }
}

/// Build a soft golden aura `(w + 2*pad) × (h + 2*pad)` around the opaque silhouette of `rgba` **[eng]**.
fn silhouette_glow(rgba: &[u8], w: i32, h: i32, pad: i32) -> Vec<u8> {
    let (ow, oh) = (w + 2 * pad, h + 2 * pad);
    let opaque = |x: i32, y: i32| {
        x >= 0 && y >= 0 && x < w && y < h && rgba[((y * w + x) * 4 + 3) as usize] > 48
    };
    let mut d2 = vec![i32::MAX; (ow * oh) as usize];
    for y in 0..h {
        for x in 0..w {
            if !opaque(x, y) {
                continue;
            }
            let edge = !opaque(x - 1, y) || !opaque(x + 1, y) || !opaque(x, y - 1) || !opaque(x, y + 1);
            if !edge {
                d2[((y + pad) * ow + x + pad) as usize] = 0;
                continue;
            }
            for dy in -pad..=pad {
                for dx in -pad..=pad {
                    let dist2 = dx * dx + dy * dy;
                    if dist2 <= pad * pad {
                        let i = ((y + dy + pad) * ow + (x + dx + pad)) as usize;
                        d2[i] = d2[i].min(dist2);
                    }
                }
            }
        }
    }
    let pf = pad.max(1) as f32;
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for (i, &dist2) in d2.iter().enumerate() {
        if dist2 == i32::MAX {
            continue;
        }
        let t = (1.0 - (dist2 as f32).sqrt() / pf).clamp(0.0, 1.0);
        let a = (t * t * 235.0).round() as u8;
        out[i * 4..i * 4 + 4].copy_from_slice(&[255, 218, 76, a]);
    }
    out
}

pub struct Ui<'a, 'tc, T: RenderTarget> {
    pub canvas: &'a mut Canvas<T>,
    pub tex: &'a mut UiTextures<'tc, T::Context>,
    pub sys: &'a TextSystem,
}

impl<'tc, T: RenderTarget> Ui<'_, 'tc, T> {
    pub fn view(&self) -> (i32, i32) {
        // The layer of an HD interface has more pixels than its layout.
        let k = self.canvas.scale().0.max(1.0);
        self.canvas.output_size().map_or((0, 0), |(w, h)| ((w as f32 / k) as i32, (h as f32 / k) as i32))
    }

    pub fn fill(&mut self, r: impl Into<FRect>, color: Rgba) -> Result<()> {
        self.canvas.set_blend_mode(BlendMode::Blend);
        self.canvas.set_draw_color(color);
        Ok(self.canvas.fill_rect(r.into())?)
    }

    pub fn frame(&mut self, r: impl Into<FRect>, color: Rgba) -> Result<()> {
        self.canvas.set_blend_mode(BlendMode::Blend);
        self.canvas.set_draw_color(color);
        Ok(self.canvas.draw_rect(r.into())?)
    }

    pub fn panel(&mut self, r: impl Into<FRect>, fill: Rgba, border: Rgba) -> Result<()> {
        let r = r.into();
        self.fill(r, fill)?;
        self.frame(r, border)
    }

    /// Anti-aliased line strip through `pts`.
    pub fn lines(&mut self, pts: &[FPoint], color: Rgba) -> Result<()> {
        self.canvas.set_blend_mode(BlendMode::Blend);
        self.canvas.set_draw_color(color);
        crate::render::stroke(self.canvas, pts)
    }

    /// Darken the whole view.
    pub fn dim(&mut self, alpha: u8) -> Result<()> {
        let (w, h) = self.view();
        self.fill(RectI::new(0, 0, w, h), (0, 0, 0, alpha))
    }

    fn glyphs(&mut self, font: &BitmapFont, text: &str, x: i32, y: i32, shadow: bool) -> Result<i32> {
        // SDL software geometry rasterizes triangles differently. Retain its exact blits.
        if self.canvas.renderer_name != "software" && text.len() >= 3 {
            let atlas = self.tex.font(font, shadow)?;
            let run = atlas.runs.get_or_insert_with(Default::default).line(font, text, x, y);
            let end = x + run.advance;
            if !run.vertices.is_empty() {
                self.canvas.render_geometry(&run.vertices, Some(&atlas.tex), sdl3::render::VertexIndices::Sequential)?;
                self.tex.count_draws(1);
            }
            return Ok(end);
        }
        let tex = self.tex.font(font, shadow)?;
        let mut copies = 0;
        let mut pen = x;
        for ch in text.chars() {
            let Some(g) = font.glyph(ch) else { continue };
            if ch != ' ' && g.width > 0 {
                let dst = RectI::new(pen + g.pre, y, g.width as i32, font.height as i32);
                copies += 1;
                self.canvas.copy(&tex.tex, tex.src(RectI::new(g.x as i32, 0, g.width as i32, font.height as i32)), FRect::from(dst))?;
            }
            pen += font.advance_of(g);
        }
        self.tex.count_draws(copies);
        Ok(pen)
    }

    /// Draw one line; returns the x after it.
    pub fn text(&mut self, font: &BitmapFont, text: &str, x: i32, y: i32) -> Result<i32> {
        self.glyphs(font, text, x, y, false)
    }

    fn shadowed(&mut self, font: &BitmapFont, text: &str, x: i32, y: i32, offset: i32) -> Result<i32> {
        self.glyphs(font, text, x + offset, y + offset, true)?;
        self.text(font, text, x, y)
    }

    /// One line centred in `r`.
    pub fn centered(&mut self, font: &BitmapFont, text: &str, r: RectI) -> Result<()> {
        self.centered_at(font, text, r, r.y + font.center_offset(r.h))
    }

    /// One line centred across `r` with its top at `y`.
    pub fn centered_at(&mut self, font: &BitmapFont, text: &str, r: RectI, y: i32) -> Result<()> {
        self.text(font, text, r.x + (r.w - font.measure_line(text)) / 2, y).map(drop)
    }

    pub(crate) fn wrap(&mut self, font: &BitmapFont, text: &str, width: i32, panel: Option<(i32, i32)>) -> Rc<[String]> {
        let metrics = (font.strip_width, font.height, font.spacing);
        let cache = &mut self.tex.wrapped;
        if let Some(hit) = cache.iter().rev().find(|e| {
            e.width == width && e.panel == panel && e.metrics == metrics && e.font == font.name && e.text == text
        }) {
            return Rc::clone(&hit.lines);
        }
        let lines: Rc<[String]> = match panel {
            Some((height, gap)) => crate::text::layout::wrap_panel_lines(font, text, width, height, gap),
            None => wrap_text(font, text, width),
        }.into();
        if cache.len() == 64 {
            cache.pop_front();
        }
        cache.push_back(Wrapped {
            font: font.name.clone(), metrics, text: text.into(), width, panel, lines: Rc::clone(&lines),
        });
        lines
    }

    /// Wrapped text; lines that do not fit into `r` are left out. Returns the height of all lines.
    pub fn wrapped(&mut self, font: &BitmapFont, text: &str, r: RectI, gap: i32) -> Result<i32> {
        let lines = self.wrap(font, text, r.w, None);
        self.wrapped_with(font, &lines, r, gap, Self::text)
    }

    fn wrapped_with(
        &mut self,
        font: &BitmapFont,
        lines: &[String],
        r: RectI,
        gap: i32,
        draw: fn(&mut Self, &BitmapFont, &str, i32, i32) -> Result<i32>,
    ) -> Result<i32> {
        let h = font.height as i32;
        for (line, y) in lines.iter().zip((r.y..).step_by((h + gap) as usize)).take_while(|(_, y)| y + h <= r.y + r.h) {
            draw(self, font, line, r.x, y)?;
        }
        Ok(block_height(font, lines.len(), gap))
    }

    /// The new parchment as large as `r`: the upper part as long as needed, then the foot. Nothing is stretched.
    fn remade_scroll(&mut self, r: RectI, scale: f32) -> Result<()> {
        self.tex.count_draws(2);
        let t = self.tex.remade(PIC_WIDE_SCROLL)?;
        let foot = SCROLL_FOOT as f32;
        let (w, h, own) = (t.w as f32, r.h as f32 - foot * scale, t.h as f32 - foot);
        let r = FRect::from(r);
        self.canvas.copy(&t.tex, t.src(FRect::new(0., 0., w, (h / scale).min(own))), FRect::new(r.x, r.y, r.w, h))?;
        Ok(self.canvas.copy(&t.tex, t.src(FRect::new(0., own, w, foot)), FRect::new(r.x, r.y + h, r.w, foot * scale))?)
    }

    /// Image `slot` of resource `id` over `dst`.
    pub fn image(&mut self, id: u32, slot: u8, img: &ResImage, dst: impl Into<FRect>) -> Result<()> {
        self.tex.count_draws(1);
        Ok(self.canvas.copy(&self.tex.picture(self.sys.remade(), id, slot, img)?.tex, None, dst.into())?)
    }

    /// [`Self::image`] at its own size.
    pub fn image_at(&mut self, id: u32, slot: u8, img: &ResImage, x: i32, y: i32) -> Result<()> {
        self.image(id, slot, img, RectI::new(x, y, img.width.into(), img.height.into()))
    }

    /// The part `src` of an image.
    pub fn image_part(&mut self, id: u32, slot: u8, img: &ResImage, src: FRect, dst: FRect) -> Result<()> {
        self.tex.count_draws(1);
        let t = self.tex.picture(self.sys.remade(), id, slot, img)?;
        Ok(self.canvas.copy(&t.tex, t.src(src), dst)?)
    }

    /// Picture `id` at its own size (nothing when there is none).
    pub fn pic(&mut self, id: u32, x: i32, y: i32) -> Result<()> {
        let Some(img) = self.sys.pic(id) else { return Ok(()) };
        if self.sys.remade() && id == PIC_PAUSE_SCROLL {
            return self.remade_scroll(RectI::new(x, y, img.width.into(), img.height.into()), 1.);
        }
        self.image_at(id, 0, img, x, y)
    }

    /// Picture `id` drawn smoothly into `dst` (linear filtering when scaled).
    pub fn pic_scaled(&mut self, id: u32, dst: impl Into<FRect>) -> Result<()> {
        let Some(img) = self.sys.pic(id) else { return Ok(()) };
        self.tex.count_draws(1);
        let dst = dst.into();
        let t = self.tex.picture(self.sys.remade(), id, 0, img)?;
        let scaled = (dst.w - t.w as f32).abs() > 0.5 || (dst.h - t.h as f32).abs() > 0.5;
        if scaled {
            t.tex.set_scale_mode(ScaleMode::Linear);
        }
        let res = self.canvas.copy(&t.tex, None, dst);
        if scaled {
            t.tex.set_scale_mode(if t.k > 1 { ScaleMode::Linear } else { ScaleMode::Nearest });
        }
        Ok(res?)
    }

    /// Soft golden aura behind picture `id` drawn into `dst`, padded by `pad` px around `dst`.
    pub fn pic_glow(&mut self, id: u32, dst: impl Into<FRect>, pad: u8, alpha: u8) -> Result<()> {
        let Some(img) = self.sys.pic(id) else { return Ok(()) };
        self.tex.count_draws(1);
        let dst = dst.into();
        let p = f32::from(pad);
        let out = FRect::new(dst.x - p, dst.y - p, dst.w + 2.0 * p, dst.h + 2.0 * p);
        let t = self.tex.glow(self.sys.remade(), id, 0, img, pad)?;
        t.tex.set_alpha_mod(alpha);
        let res = self.canvas.copy(&t.tex, None, out);
        t.tex.set_alpha_mod(255);
        Ok(res?)
    }

    /// Soft golden aura behind button `id` in `state` at `(x, y)`.
    pub fn bttn_glow(&mut self, id: u32, state: WidgetState, x: i32, y: i32, pad: u8, alpha: u8) -> Result<()> {
        let Some((slot, img)) = self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, state)) else {
            return Ok(());
        };
        self.tex.count_draws(1);
        let p = i32::from(pad);
        let dst = RectI::new(x - p, y - p, i32::from(img.width) + 2 * p, i32::from(img.height) + 2 * p);
        let t = self.tex.glow(self.sys.remade(), id, slot, img, pad)?;
        t.tex.set_alpha_mod(alpha);
        let res = self.canvas.copy(&t.tex, None, FRect::from(dst));
        t.tex.set_alpha_mod(255);
        Ok(res?)
    }

    /// Warm translucent sheen over the opaque pixels of button `id` in `state` at `(x, y)`.
    pub fn bttn_shine(&mut self, id: u32, state: WidgetState, x: i32, y: i32, alpha: u8) -> Result<()> {
        let Some((slot, img)) = self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, state)) else {
            return Ok(());
        };
        self.tex.count_draws(1);
        let dst = RectI::new(x, y, i32::from(img.width), i32::from(img.height));
        let t = self.tex.shine(self.sys.remade(), id, slot, img)?;
        t.tex.set_alpha_mod(alpha);
        let res = self.canvas.copy(&t.tex, None, FRect::from(dst));
        t.tex.set_alpha_mod(255);
        Ok(res?)
    }

    /// Frame `frame` of the strip `id`.
    pub fn picc(&mut self, id: u32, frame: usize, x: i32, y: i32) -> Result<()> {
        self.sys.picc_frame(id, frame).map_or(Ok(()), |img| self.image_at(id, frame as u8, img, x, y))
    }

    /// A plain box with a centred label.
    pub fn box_button(&mut self, r: FRect, label: &str, font: &BitmapFont, fill: Rgba, border: Rgba) -> Result<()> {
        self.panel(r, fill, border)?;
        let x = r.x + (r.w - font.measure_line(label) as f32) / 2.0;
        self.text(font, label, x as i32, (r.y + (r.h - font.height as f32) / 2.0) as i32).map(drop)
    }

    pub fn bttn(&mut self, id: u32, state: WidgetState, x: i32, y: i32) -> Result<()> {
        match self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, state)) {
            Some((slot, img)) => self.image_at(id, slot, img, x, y),
            None => Ok(()),
        }
    }

    /// Town button `id` at `(x, y)`, which is `at` on the campaign map, `shine` brighter than at rest. On the new
    /// map its own drawing of the town lights up; the original's buttons are pictures of the old one.
    pub fn town(&mut self, id: u32, at: (i32, i32), (x, y): (i32, i32), shine: u8) -> Result<()> {
        let Some((_, img)) = self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, WidgetState::Normal)) else { return Ok(()) };
        self.tex.count_draws(2);
        let t = self.tex.town(id, img, at)?;
        let dst = FRect::from(RectI::new(x - TOWN_RIM, y - TOWN_RIM, t.w, t.h));
        self.canvas.copy(&t.tex, None, dst)?;
        if shine > 0 {
            t.tex.set_blend_mode(BlendMode::Add);
            t.tex.set_alpha_mod(shine);
            let res = self.canvas.copy(&t.tex, None, dst);
            t.tex.set_alpha_mod(255);
            t.tex.set_blend_mode(BlendMode::Blend);
            res?;
        }
        Ok(())
    }

    /// A button stretched over `r`; a wide one keeps its ends.
    pub fn bttn_in(&mut self, id: u32, state: WidgetState, r: RectI) -> Result<()> {
        let Some((slot, img)) = self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, state)) else { return Ok(()) };
        if r.w <= img.width.into() || img.width <= 44 {
            return self.image(id, slot, img, RectI { w: r.w.max(0), h: r.h.max(0), ..r });
        }
        self.three_slices(id, slot, img, r, 20, false)
    }

    /// A button stretched over `r`, using linear filtering when scaled by a non-integer factor.
    pub fn bttn_scaled(&mut self, id: u32, state: WidgetState, r: RectI) -> Result<()> {
        let Some((slot, img)) = self.sys.default_res.get(id).and_then(|e| slot_for_bttn(e, state)) else { return Ok(()) };
        let (iw, ih) = (i32::from(img.width), i32::from(img.height));
        let smooth = r.w != iw || r.h != ih;
        let integer = iw > 0 && ih > 0 && r.w % iw == 0 && r.h % ih == 0;
        self.image_filtered(id, slot, img, r, smooth && !integer)
    }

    /// Image `slot` of resource `id` over `dst`, optionally with linear filtering.
    fn image_filtered(&mut self, id: u32, slot: u8, img: &ResImage, dst: impl Into<FRect>, linear: bool) -> Result<()> {
        self.tex.count_draws(1);
        let t = self.tex.picture(self.sys.remade(), id, slot, img)?;
        if linear {
            t.tex.set_scale_mode(ScaleMode::Linear);
        }
        let res = self.canvas.copy(&t.tex, None, dst.into());
        if linear {
            t.tex.set_scale_mode(if t.k > 1 { ScaleMode::Linear } else { ScaleMode::Nearest });
        }
        Ok(res?)
    }

    /// The parchment `PIC 0xa2`, stretched downwards between its rolled ends.
    pub fn parchment(&mut self, x: i32, y: i32, h: i32) -> Result<()> {
        let Some(img) = self.sys.pic(PIC_WIDE_SCROLL) else { return Ok(()) };
        let r = RectI::new(x, y, img.width.into(), h.max(96));
        if self.sys.remade() {
            return self.remade_scroll(r, 1.);
        }
        self.three_slices(PIC_WIDE_SCROLL, 0, img, r, 40, true)
    }

    /// The parchment `PIC 0xa2` scaled by `scale` across `r`, preserving rolled end proportions **[eng]**.
    fn parchment_scaled(&mut self, r: RectI, scale: f32) -> Result<()> {
        if (scale - 1.0).abs() < 0.01 {
            return self.parchment(r.x, r.y, r.h);
        }
        let Some(img) = self.sys.pic(PIC_WIDE_SCROLL) else { return Ok(()) };
        if self.sys.remade() {
            return self.remade_scroll(r, scale);
        }
        let cap_src = 40;
        let cap_dst = ((cap_src as f32 * scale).round() as i32).min(r.h / 2);
        let linear = scale.fract() != 0.0;
        self.tex.count_draws(3);
        let t = self.tex.picture(self.sys.remade(), PIC_WIDE_SCROLL, 0, img)?;
        if linear {
            t.tex.set_scale_mode(ScaleMode::Linear);
        }
        let mid_src = (t.h - 2 * cap_src).max(1);
        let mid_dst = (r.h - 2 * cap_dst).max(0);
        let slices = [
            (RectI::new(0, 0, t.w, cap_src), RectI::new(r.x, r.y, r.w, cap_dst)),
            (RectI::new(0, cap_src, t.w, mid_src), RectI::new(r.x, r.y + cap_dst, r.w, mid_dst)),
            (RectI::new(0, t.h - cap_src, t.w, cap_src), RectI::new(r.x, r.y + r.h - cap_dst, r.w, cap_dst)),
        ];
        let mut res = Ok(());
        for (src, dst) in slices {
            if dst.h > 0
                && let Err(e) = self.canvas.copy(&t.tex, t.src(src), FRect::from(dst))
            {
                res = Err(e);
                break;
            }
        }
        if linear {
            t.tex.set_scale_mode(if t.k > 1 { ScaleMode::Linear } else { ScaleMode::Nearest });
        }
        Ok(res?)
    }

    /// An image whose ends of `cap` pixels keep their size while the middle is stretched.
    fn three_slices(&mut self, id: u32, slot: u8, img: &ResImage, r: RectI, cap: i32, down: bool) -> Result<()> {
        self.tex.count_draws(3);
        let t = self.tex.picture(self.sys.remade(), id, slot, img)?;
        let (len, out) = if down { (t.h, r.h) } else { (t.w, r.w) };
        for (from, from_len, to, to_len) in [(0, cap, 0, cap), (cap, len - 2 * cap, cap, out - 2 * cap), (len - cap, cap, out - cap, cap)] {
            let (src, dst) = if down {
                (RectI::new(0, from, t.w, from_len), RectI::new(r.x, r.y + to, r.w, to_len))
            } else {
                (RectI::new(from, 0, from_len, t.h), RectI::new(r.x + to, r.y, to_len, r.h))
            };
            self.canvas.copy(&t.tex, t.src(src), FRect::from(dst))?;
        }
        Ok(())
    }

    /// A picture taller than a GPU texture may be (the credits roll), as strips; only those in view are drawn.
    pub fn tall_pic(&mut self, id: u32, x: i32, top: i32) -> Result<()> {
        let Some(img) = self.sys.pic(id) else { return Ok(()) };
        let (w, h) = (img.width as usize, img.height as usize);
        let view_h = self.view().1;
        if top >= view_h || top + h as i32 <= 0 {
            return Ok(());
        }
        // The entire image is one compressed stream. Populate all strips on first
        // use to avoid decompressing the credits again whenever a strip enters view.
        let warm = self.tex.cache.contains_key(&(Key::Res(id, 0), self.tex.hd_on));
        let mut rgba = None;
        for (i, y0) in (0..h).step_by(STRIP_H).enumerate() {
            let sh = STRIP_H.min(h - y0);
            let dst = RectI::new(x, top + y0 as i32, w as i32, sh as i32);
            let visible = dst.y + dst.h > 0 && dst.y < view_h;
            if warm && !visible {
                continue;
            }
            let t = self.tex.get(Key::Res(id, i as u8), PixelFormat::RGBA32, w as u32, sh as u32, || {
                if rgba.is_none() {
                    rgba = Some(img.decode_rgba()?);
                }
                Ok(rgba.as_ref().map_or(Vec::new(), |px| px[y0 * w * 4..(y0 + sh) * w * 4].to_vec()))
            })?;
            if visible {
                self.canvas.copy(&t.tex, None, FRect::from(dst))?;
                self.tex.count_draws(1);
            }
        }
        Ok(())
    }

    /// A 16-bit picture cached under `key`.
    pub fn image565(&mut self, key: &str, img: &Image565, dst: impl Into<FRect>) -> Result<()> {
        self.tex.count_draws(1);
        let (key, w, h) = (Key::Image(key.into()), img.width, img.height);
        let t = if self.tex.hd_on {
            self.tex.art(key, w, h, || Ok(opaque_rgba(&img.pixels)), |_| ())?
        } else {
            self.tex.get(key, PixelFormat::RGB565, w, h, || Ok(img.as_le_bytes()))?
        };
        Ok(self.canvas.copy(&t.tex, None, dst.into())?)
    }

    /// Show a picture that changes, `w` x `h` in shape, as large as fits on a black view; returns where.
    /// `size` is that of its RGBA `pixels`, which may be finer.
    pub fn fit_changing(&mut self, key: &str, (w, h): (u32, u32), size: (u32, u32), pixels: &[u8]) -> Result<FRect> {
        let view = self.view();
        self.tex.count_draws(1);
        let key = Key::Image(format!("{key}:{}x{}", size.0, size.1));
        if let Some(t) = self.tex.cache.get_mut(&(key.clone(), self.tex.hd_on)) {
            t.tex.update(None, pixels, size.0 as usize * 4)?;
        }
        let t = self.tex.get(key, PixelFormat::RGBA32, size.0, size.1, || Ok(pixels.to_vec()))?;
        t.tex.set_scale_mode(ScaleMode::Linear);
        self.canvas.set_draw_color(Color::BLACK);
        self.canvas.clear();
        let dst = fit_rect(w, h, view.0 as u32, view.1 as u32);
        self.canvas.copy(&t.tex, None, dst)?;
        Ok(dst)
    }

    /// [`Self::image565`] with its green key colour see-through.
    pub fn image565_keyed(&mut self, key: &str, img: &Image565, dst: impl Into<FRect>) -> Result<()> {
        self.tex.count_draws(1);
        let t = self.tex.art(Key::Image(key.into()), img.width, img.height, || Ok(opaque_rgba(&img.pixels)), |px| {
            for p in px.as_chunks_mut::<4>().0 {
                if p[1] >= 200 && p[0] <= 24 && p[2] <= 24 {
                    p[3] = 0;
                }
            }
        })?;
        Ok(self.canvas.copy(&t.tex, None, dst.into())?)
    }

    /// The options slider: end caps `s0` / `s2`, rail `s4`, knob `s3` (`s5` while dragged).
    pub fn slider(&mut self, r: RectI, value: f32, active: bool) -> Result<()> {
        let Some(ResBody::Masked { slots, .. }) = self.sys.default_res.get(SLID_OPTIONS).map(|e| &e.body) else { return Ok(()) };
        let knob_slot = if active { 5 } else { 3 };
        let [Some(left), Some(right), Some(rail), Some(knob)] = [0, 2, 4, knob_slot].map(|s| find_slot(slots, s)) else {
            return Ok(());
        };
        let (lw, rw, kw) = (left.width as i32, right.width as i32, knob.width as i32);
        let rail_h = (rail.height as f32).max(5.0);
        let rail_y = r.y as f32 + (r.h as f32 - rail_h) * 0.5;
        let y = r.y + (r.h - left.height as i32) / 2;
        self.image(SLID_OPTIONS, 4, rail, FRect::new((r.x + lw - 4) as f32, rail_y, (r.w - lw - rw + 8) as f32, rail_h))?;
        self.image_at(SLID_OPTIONS, 0, left, r.x, y)?;
        self.image_at(SLID_OPTIONS, 2, right, r.x + r.w - rw, y)?;
        let travel = (r.w - lw - rw - kw).max(1) as f32;
        let x = r.x + lw + (value.clamp(0.0, 1.0) * travel).round() as i32;
        self.image_at(SLID_OPTIONS, knob_slot, knob, x, r.y + (r.h - knob.height as i32) / 2)
    }

    /// Cursor `id` pointing at `(mx, my)`. The animation uses elapsed milliseconds.
    pub fn cursor(&mut self, id: u32, mx: i32, my: i32, tick: u64) -> Result<()> {
        self.cursor_styled(id, mx, my, tick, false)
    }

    /// [`Self::cursor`], optionally applying colour-blind green/red remapping for paired cursors **[eng]**.
    pub fn cursor_styled(&mut self, id: u32, mx: i32, my: i32, _tick: u64, paired_state: bool) -> Result<()> {
        let cb = self.tex.color_palette.is_colorblind();
        if matches!(id, dagger::CUR_FINISH | dagger::CUR_FINISH_NO_KEY) {
            self.tex.cursor.id = id;
            let (w, h) = (dagger::WIDTH, dagger::HEIGHT);
            self.tex.count_draws(1);
            let t = self.tex.get(Key::Res(id, u8::from(cb)), PixelFormat::RGBA32, w, h, || {
                Ok(dagger::pixels_with_palette(id == dagger::CUR_FINISH, cb))
            })?;
            let dst = RectI::new(mx - dagger::HOT.0, my - dagger::HOT.1, w as i32, h as i32);
            return Ok(self.canvas.copy(&t.tex, None, FRect::from(dst))?);
        }
        let Some(cur) = self.sys.cursor(id).or_else(|| self.sys.cursor(CUR_DEFAULT)) else { return Ok(()) };
        let step = self.tex.cursor.step(cur.id, cur.meta.delay, cur.frames.len(), Instant::now());
        let Some(img) = cur.frames.get(step) else { return Ok(()) };
        let id = cur.id | if paired_state && cb { CB_CURSOR } else { 0 };
        self.image_at(id, step as u8, img, mx - cur.meta.hot_x as i32, my - cur.meta.hot_y as i32)
    }

    /// Cursor `badge`, `scale` times its size, at the lower left corner of cursor `id` at `(mx, my)`,
    /// 3 px outside it so that it reads as a separate sign **[eng]**.
    pub fn cursor_badge(&mut self, id: u32, badge: u32, scale: f32, mx: i32, my: i32) -> Result<()> {
        let (Some(cur), Some(badge)) = (self.sys.cursor(id), self.sys.cursor(badge)) else { return Ok(()) };
        let ([main, ..], [img, ..]) = (cur.frames, badge.frames) else { return Ok(()) };
        let (w, h) = (img.width as f32 * scale, img.height as f32 * scale);
        let x = (mx - cur.meta.hot_x as i32) as f32 - 3.0;
        let y = (my - cur.meta.hot_y as i32) as f32 + main.height as f32 - h + 3.0;
        self.image(badge.id, 0, img, FRect::new(x, y, w, h))
    }

    /// Popup `p` on a parchment, with `extra_bottom` pixels (at 1x) left free under its text;
    /// scales cleanly with the logical UI size (`popup_scale`) and returns the drawn box, or
    /// `None` without a text **[eng]**.
    pub fn popup(&mut self, p: &Popup, extra_bottom: i32) -> Result<Option<RectI>> {
        const PAD: i32 = 42;
        const GAP: i32 = 3;
        let sys = self.sys;
        let (base_font, base_head) = (sys.font("PopupScroll"), sys.font("Debrief"));
        let resolved = sys.resolve_popup_entry(p);
        let Some(text) = resolved.text else { return Ok(None) };
        let portrait = resolved.portrait_id.and_then(|id| Some((id, sys.portrait_frame(id, p.portrait_frame)?)));
        let (mut pw, mut ph) = portrait.map_or((0, 0), |(_, im)| (im.width as i32, im.height as i32));
        // Large portraits are drawn smaller, to leave room for the text.
        if pw > 120 {
            (pw, ph) = (110, (ph as f32 * (110.0 / pw as f32)).round() as i32);
        }
        let base_w = sys.pic(PIC_WIDE_SCROLL).map_or(496, |im| im.width as i32);
        let base_text_dx = if pw > 0 { pw + 14 } else { 0 };
        let base_text_w = (base_w - PAD * 2 - base_text_dx).max(120);
        let base_head_h = if p.speaker.is_some() { base_head.height as i32 + 6 } else { 0 };
        let base_lines = self.wrap(base_font, &text, base_text_w, None);
        let base_h = (base_head_h + block_height(base_font, base_lines.len(), GAP)).max(ph) + PAD * 2 + extra_bottom.max(0);

        let view = self.view();
        let scale = popup_scale_for(view, base_w, base_h);
        let sc = |v: i32| (v as f32 * scale).round() as i32;
        let pad = sc(PAD);
        let gap = sc(GAP).max(1);
        let (spw, sph) = (sc(pw), sc(ph));
        let text_dx = if spw > 0 { spw + sc(14) } else { 0 };
        let w = sc(base_w);
        let text_w = (w - pad * 2 - text_dx).max(120);
        let scaled_fonts = ((scale - 1.0).abs() >= 0.01).then(|| {
            (self.tex.scaled_font(base_font, scale), self.tex.scaled_font(base_head, scale))
        });
        let font: &BitmapFont = scaled_fonts.as_ref().map_or(base_font, |f| f.0.as_ref());
        let head: &BitmapFont = scaled_fonts.as_ref().map_or(base_head, |f| f.1.as_ref());
        let head_h = if p.speaker.is_some() { head.height as i32 + sc(6) } else { 0 };
        let lines = self.wrap(font, &text, text_w, None);
        let body_h = block_height(font, lines.len(), gap);
        let h = (head_h + body_h).max(sph) + pad * 2 + sc(extra_bottom.max(0));
        let x = ((view.0 - w) / 2).max(8);
        // Clear the top-right HUD button strip (W - 369 .. W, y = 4..64) when enlarged on mid-width windows.
        let y = if scale > 1.0 && x + w > view.0 - 375 && view.1 - 66 - h >= 92 { 66 } else { 18 };
        let r = RectI::new(x, y, w, h);

        self.parchment_scaled(r, scale)?;
        if let Some((id, im)) = portrait {
            let linear = (scale - 1.0).abs() >= 0.01 && scale.fract() != 0.0;
            self.image_filtered(id, p.portrait_frame as u8 | RAW, im, RectI::new(r.x + pad, r.y + pad, spw, sph), linear)?;
        }
        let (tx, ty) = (r.x + pad + text_dx, r.y + pad);
        let shadow_off = if scale >= 1.9 { 2 } else { 1 };
        if let Some(speaker) = &p.speaker {
            self.shadowed(head, &format!("{speaker}:"), tx, ty, shadow_off)?;
        }
        let line_h = font.height as i32;
        let text_area = RectI::new(tx, ty + head_h, text_w, r.h - pad);
        for (line, ly) in lines
            .iter()
            .zip((text_area.y..).step_by((line_h + gap) as usize))
            .take_while(|(_, ly)| ly + line_h <= text_area.y + text_area.h)
        {
            self.shadowed(font, line, text_area.x, ly, shadow_off)?;
        }
        Ok(Some(r))
    }

    /// A small framed label over the middle of `r`.
    pub fn tooltip_above(&mut self, text: &str, r: RectI) -> Result<()> {
        let font = self.sys.font("Tooltips");
        let (w, h) = (font.measure_line(text) + 16, font.height as i32 + 8);
        let (x, y) = ((r.x + r.w / 2 - w / 2).max(0), (r.y - h - 4).max(0));
        self.panel(RectI::new(x, y, w, h), (20, 17, 12, 220), (156, 128, 72, 220))?;
        self.text(font, text, x + 8, y + 4).map(drop)
    }

    /// Run `draw` with the UI enlarged `scale` times **[eng]** (Options → UI size): into a
    /// transparent layer of the view size divided by `scale`, so that every layout sees the smaller
    /// screen, then stretched over the view. Pointer coordinates must be divided by `scale` too
    /// ([`super::assets::ui_point`]). The layer is composited with premultiplied alpha (what drawing
    /// onto transparent black leaves), so translucent UI keeps its look; whole scales stay crisp.
    /// With the HD interface or the new lettering the layer has two pixels per layout pixel, which is what its art is made for.
    pub fn scaled<R>(&mut self, scale: f32, draw: impl FnOnce(&mut Ui<'_, 'tc, T>) -> Result<R>) -> Result<R> {
        let start = self.tex.profile.as_ref().map(|_| Instant::now());
        let result = self.draw_scaled(scale, draw);
        if let (Some(start), Some(profile)) = (start, &mut self.tex.profile) {
            profile.record(start);
        }
        result
    }

    fn draw_scaled<R>(&mut self, scale: f32, draw: impl FnOnce(&mut Ui<'_, 'tc, T>) -> Result<R>) -> Result<R> {
        if (scale - 1.0).abs() < 0.01 {
            return draw(&mut Ui { canvas: self.canvas, tex: self.tex, sys: self.sys });
        }
        let (w, h) = self.canvas.output_size()?;
        let hd = self.tex.hd.is_some() || self.sys.remade();
        let k = if hd { 2 } else { 1 };
        let size = [w, h].map(|v| ((v as f32 / scale).round() as u32).max(1) * k).into();
        let nearest = if hd { scale == 2.0 } else { scale.fract() == 0.0 };
        let mut layer = match self.tex.layer.take() {
            Some((s, old_nearest, mut t)) if s == size => {
                if nearest != old_nearest {
                    t.set_scale_mode(if nearest { ScaleMode::Nearest } else { ScaleMode::Linear });
                }
                t
            }
            _ => {
                if let Some(p) = &mut self.tex.profile { p.created += 1; }
                let mut t = self.tex.creator.create_texture_target(PixelFormat::RGBA32, size.0, size.1)?;
                t.set_scale_mode(if nearest { ScaleMode::Nearest } else { ScaleMode::Linear });
                // SAFETY: plain FFI call on a live texture.
                unsafe { SDL_SetTextureBlendMode(t.raw(), SDL_BLENDMODE_BLEND_PREMULTIPLIED) };
                t
            }
        };
        let mut out = None;
        self.canvas.with_texture_canvas(&mut layer, |canvas| {
            canvas.set_draw_color(Color::RGBA(0, 0, 0, 0));
            canvas.clear();
            out = Some(canvas.set_scale(k as f32, k as f32).map_err(Into::into).and_then(|()| {
                self.tex.hd_on = hd;
                let out = draw(&mut Ui { canvas, tex: self.tex, sys: self.sys });
                self.tex.hd_on = false;
                out
            }));
        })?;
        self.tex.count_draws(1);
        let copied = self.canvas.copy(&layer, None, None);
        self.tex.layer = Some((size, nearest, layer));
        copied?;
        out.expect("SDL invokes the draw closure on success")
    }
}

/// Clean scale step for in-mission scroll popups in a logical UI of size `view` **[eng]**:
/// reuses [`super::menu::UiScale`]'s clean step ladder (`1.0`, `1.25`, `1.5`, `2.0`) so the
/// 496 px parchment and its bitmap text grow crisply with larger windows without crowding the HUD.
pub fn popup_scale(view: (i32, i32)) -> f32 {
    popup_scale_for(view, 496, 300)
}

fn popup_scale_for(view: (i32, i32), base_w: i32, base_h: i32) -> f32 {
    let (w, h) = (view.0 as f32, view.1 as f32);
    let avail_h = (h - 110.0).max(0.0);
    [2.0f32, 1.5, 1.25]
        .into_iter()
        .find(|&s| base_w as f32 * s <= w * 0.50 && base_h as f32 * s <= avail_h && 300.0 * s <= h * 0.56)
        .unwrap_or(1.0)
}

fn read_canvas_rgba<T: RenderTarget>(canvas: &Canvas<T>) -> Result<(u32, u32, Vec<u8>)> {
    let shot = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba = shot.with_lock(|px| px.chunks(pitch).take(h as usize).flat_map(|row| &row[..w as usize * 4]).copied().collect::<Vec<u8>>());
    Ok((w, h, rgba))
}

/// Write what `canvas` shows to a PNG file; returns its size and RGBA pixels.
pub fn save_canvas_png<T: RenderTarget>(canvas: &Canvas<T>, path: &std::path::Path) -> Result<(u32, u32, Vec<u8>)> {
    let (w, h, rgba) = read_canvas_rgba(canvas)?;
    write_rgba_png(path, w, h, &rgba)?;
    Ok((w, h, rgba))
}

/// Run `draw` on a software canvas; returns its result and the RGBA pixels.
#[cfg(test)]
pub fn headless<R>(
    sys: &TextSystem,
    (w, h): (u32, u32),
    draw: impl FnOnce(&mut Ui<'_, '_, sdl3::surface::Surface<'static>>) -> Result<R>,
) -> (R, Vec<u8>) {
    let mut canvas = Canvas::from_surface(sdl3::surface::Surface::new(w, h, PixelFormat::ABGR8888).unwrap()).unwrap();
    let creator = canvas.texture_creator();
    let out = draw(&mut Ui { canvas: &mut canvas, tex: &mut UiTextures::new(&creator), sys }).unwrap();
    let rgba = read_canvas_rgba(&canvas).unwrap().2;
    (out, rgba)
}

#[test]
fn cursor_uses_strict_millisecond_delay_and_resets_on_change() {
    let start = Instant::now();
    let mut anim = CursorAnimation { id: 1, frame: 0, changed: start };
    let mut at = |id, ms| anim.step(id, 2, 3, start + std::time::Duration::from_millis(ms));
    assert_eq!(at(1, 50), 0);
    assert_eq!(at(1, 51), 1);
    assert_eq!(at(1, 500), 2); // one step, even after a stall
    assert_eq!(at(1, 551), 0);
    assert_eq!(at(1, 602), 1);
    assert_eq!(at(2, 700), 0);
    assert_eq!(at(2, 750), 0);
    assert_eq!(at(2, 751), 1);
}
