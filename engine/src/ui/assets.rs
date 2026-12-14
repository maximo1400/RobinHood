//! Shared UI resource IDs, widget slot helpers, and SDL3 texture cache.

use super::dagger;
use crate::formats::backdrop::Image565;
use crate::formats::bfn::BitmapFont;
use crate::formats::sres::{ResBody, ResEntry, ResImage};
use crate::text::{TextRenderer, TextSystem};
use anyhow::{Result, anyhow};
use sdl3::pixels::PixelFormat;
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// DEFAULT.RES & menu.fxg resource identifiers
// ---------------------------------------------------------------------------

pub const TEXT_MENU_STRINGS: u32 = 0xf_443b;

/// A screen point in the logical coordinates of a UI drawn at `scale` ([`UiTextures::with_ui_scale`]).
pub fn ui_point(p: (f32, f32), scale: f32) -> (f32, f32) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    (p.0 / s, p.1 / s)
}

// Leafy HUD frame pieces
pub const HUD_TOP_LEFT: u32 = 0x2e;
pub const HUD_TOP_RIGHT: u32 = 0x2f;
pub const HUD_BOTTOM_LEFT: u32 = 0x30;
pub const HUD_BOTTOM_RIGHT: u32 = 0x31;
pub const HUD_BOTTOM_FILLER: u32 = 0x32;
pub const HUD_BOTTOM_CENTER: u32 = 0x33;

// HUD buttons & strips
/// `[285]` "Plan a QuickAction" (HUD `+0x204c` "Clock", `0x50c3dd` create, `0x50a670` layout) [bin].
pub const BTN_PLAN_QUICK: u32 = 0x01;
pub const BTN_CROUCH: u32 = 0x02;
pub const BTN_STAND: u32 = 0x03;
pub const BTN_ZOOM_IN: u32 = 0x04;
pub const BTN_ZOOM_OUT: u32 = 0x05;
pub const BTN_MENU: u32 = 0x0e;
pub const BTN_HORN: u32 = 0x17;
pub const BTN_FOV: u32 = 0x3c;
/// Objectives toggle art **[eng: art choice]**: `61x52` rolled-parchment scrolls, 3 states (`mask 0xe`).
/// The original HUD has no objectives button (its `BTTN 0x01` scroll map is the QuickAction plan
/// button), so this unused-by-the-HUD parchment keeps the original button style.
pub const BTN_OBJECTIVES: u32 = 0x3d;
/// HUD "leave the mission" button (`+0x27d0`, green check, `0x50dc83`), enabled after a victory [bin].
pub const BTN_LEAVE_MISSION: u32 = 0x119;
/// HUD "abort the mission" button (`+0x28bc`, red cross, `0x50dd9a`) [bin; not used by the engine].
pub const BTN_ABORT_MISSION: u32 = 0x11a;
pub const PIC_HP_DARK: u32 = 0x46;
/// Action icons (`PICC`, 11 frames of 40x50, green plate with a pale-yellow border), the strip of the
/// mission "Required action" requirement icons (`FUN_005db920`, frame by `FUN_005dcb10`).
pub const PICC_ACTION_ICONS: u32 = 0xf3;
/// First of the 30x38 item markers `0x11c..=0x127` (arrow, purse, stone, apple, wasps' nest, leg of
/// meat, medicinal herb, net, ...), registered as world overlays 0x1a..0x25 (`0x5c2abd`).
pub const PIC_ITEM_MARKER_ARROW: u32 = 0x11c;
pub const BTN_SCROLL_UP: u32 = 0xb8;
pub const BTN_SCROLL_DOWN: u32 = 0xb9;
/// `BTTN 0xf0` (`128×72`, the band of merry men): the HUD "Select All" button (`hud+0x1de0`, named
/// `"Select All"`, created at `0x50c53c`, tooltip `[294]` at `0x50c7ce`, click `0x510c69` = order `0xd`)
/// [bin]. `0xf1` (a horseman) is only the HQ "Select team" button.
pub const BTN_SELECT_ALL: u32 = 0xf0;
/// `BTTN 0xfb`: the HQ "Select mission" button (`hud+0x22b0`, tooltip `[297]`) in Game.exe; the
/// engine also uses its art for its own minimap toggle outside the HQ **[eng]**.
pub const BTN_MINIMAP_TOGGLE: u32 = 0xfb;
/// `BTTN 0xf1`: the HQ "Select team" button (`hud+0x21e4`, tooltip `[299]`, `0x50d107`) [bin].
pub const BTN_SELECT_TEAM: u32 = 0xf1;
/// Four-leaved clover icon button (`33x39`, 4 states; `RHWidgetPortrait.cpp` `0x48fd19` ->
/// `[portrait+0x5fc]`, shown on a lucky hero's portrait when safe; clicking calls `FUN_004a05a0`).
pub const BTN_CLOVER: u32 = 0x0a5;

// Hero portrait buttons (112x50) and KO overlays (112x50)
pub const PORTRAIT_ROBIN: (u32, u32) = (0x47, 0x12b);
pub const PORTRAIT_TUCK: (u32, u32) = (0x48, 0x12f);
pub const PORTRAIT_MARIAN: (u32, u32) = (0x49, 0x130);
pub const PORTRAIT_JOHN: (u32, u32) = (0x4a, 0x12c);
pub const PORTRAIT_WILL: (u32, u32) = (0x4b, 0x12d);
pub const PORTRAIT_STUTELEY: (u32, u32) = (0x2a, 0x12e);
pub const PORTRAIT_MERRY_A: (u32, u32) = (0x71, 0x131);
pub const PORTRAIT_MERRY_B: (u32, u32) = (0x72, 0x132);
pub const PORTRAIT_MERRY_C: (u32, u32) = (0x73, 0x133);

// Menu backgrounds & widgets
pub const PIC_CAMPAIGN_SCROLL: u32 = 0x7b;
pub const PIC_PAUSE_SCROLL: u32 = 0x93;
pub const PIC_WIDE_SCROLL: u32 = 0xa2;
pub const PIC_MENU_COLUMN: u32 = 0xba;
pub const PIC_MENU_COLUMN_ALT: u32 = 0xbc;
pub const PIC_DIVIDER: u32 = 0x11b;
/// Intro movie preview button (`264×134`, `RHMenuMovies` `0x53700f`) **[obs]**.
pub const BTTN_MOVIE_INTRO: u32 = 0x129;
/// Outro movie preview button (`264×134`, `RHMenuMovies` `0x537094`) **[obs]**.
pub const BTTN_MOVIE_OUTRO: u32 = 0x12a;
/// Pre-rendered scrolling credits image (`400×7659`, `FUN_0052f540` `0x52f5a6`) **[obs]**.
pub const PIC_CREDITS_ROLL: u32 = 0x134;
/// Credits background splash (`1024×768`, `FUN_0052f540` `0x52f567`) **[obs]**.
pub const PIC_MAIN_SPLASH: u32 = 0x135;

pub const BTTN_MENU: u32 = 0xbe;
pub const NPTF_BAR: u32 = 0xbf;
pub const SLID_OPTIONS: u32 = 0xc9;
pub const RDO_WAX: u32 = 0xd3;

// Context cursors (CUR entries)
pub const CUR_DEFAULT: u32 = 0x11;
pub const CUR_OK_ANIM: u32 = 0x16;
pub const CUR_CANCEL_X: u32 = 0x1d;
pub const CUR_TARGET_GREEN: u32 = 0x34;
pub const CUR_TARGET_RED: u32 = 0x35;
pub const CUR_WALK: u32 = 0x3a;
pub const CUR_BLOCKED: u32 = 0x3b;
pub const CUR_HAND: u32 = 0x5b;
/// Greyed-out hand with red arrow (`34x41`, `hot = (17, 34)`): bonus cannot be picked up
/// (`RHElementBonus::vfunc+0x1c` `0x4b2a55`, when `vfunc+0x6c` `FUN_004a78c0` returns false).
pub const CUR_HAND_DISABLED: u32 = 0x5c;
pub const CUR_HOVER_UI: u32 = 0x5d;
pub const CUR_KO: u32 = 0x5e;
/// Two hands with a rope: tie up a knocked-out man (`FUN_0048c380`, `0x48c496`) [bin].
pub const CUR_TIE: u32 = 0x66;
/// Hand holding out a coin purse (`24x22`): pay a beggar 50 gold for information (`FUN_00470f70`).
pub const CUR_GIVE_MONEY: u32 = 0x67;
/// Same purse, refused (`24x22`): the purse holds less than 50 (`FUN_00470f70`).
pub const CUR_GIVE_MONEY_SHORT: u32 = 0x68;
/// Minimap symbols (`PICC`, 21 frames): actor dots `3..=15`, revealed-scroll marker `18` (`19x13`).
pub const PICC_MINIMAP: u32 = 0x1e;
/// `PICC_MINIMAP` frame drawn on a scroll a beggar revealed (`FUN_0054b490` → `FUN_0054b5e0(pos, 0x12)`).
pub const MINIMAP_SCROLL_FRAME: usize = 0x12;
/// Lock picks, green mark: a locked door the selected lock picker can open (`FUN_004cc970`) [bin].
pub const CUR_PICK_LOCK: u32 = 0x60;
/// Lock picks, red mark: a locked door that cannot be picked (`+0x8f` clear) [bin].
pub const CUR_PICK_LOCK_NO: u32 = 0x61;
/// Green arrows up / down: a jump or climb is possible here.
pub const CUR_JUMP_UP: u32 = 0x42;
pub const CUR_JUMP_DOWN: u32 = 0x43;
pub const CUR_ATTACK: u32 = 0xc4;
pub const CUR_ATTACK_RED: u32 = 0xc5;
pub const CUR_SELECT_HEROES: [u32; 5] = [0xca, 0xcb, 0xcc, 0xcd, 0xce];
pub const CUR_TALK: u32 = 0xf8;
pub const CUR_DOOR: u32 = 0x10e;
/// Grey door, red mark: a locked door, `FUN_004cc970` (`0x110` / `0x111` are padlocks it never returns) [bin].
pub const CUR_LOCKED: u32 = 0x10f;
pub const CUR_RUN: u32 = 0x112;
/// `BOOM` target cursors (`FUN_004baff0`, `RHElementTarget::vfunc+0x1c`) [bin]: `0x70` skill-0x17
/// target, `0x112` kick (a boot; the engine's [`CUR_RUN`] uses the same art **[unk: Game.exe's own
/// run cursor not traced]**), `0xc5` mechanism / lever (sword; also the engine's [`CUR_ATTACK_RED`]
/// **[unk]**), `0xc6` handle / search (cog wheel).
pub const CUR_TARGET_SKILL: u32 = 0x70;
pub const CUR_TARGET_KICK: u32 = 0x112;
pub const CUR_TARGET_MECHANISM: u32 = 0xc5;
pub const CUR_TARGET_HANDLE: u32 = 0xc6;

// menu.fxg sound indices (confirmed in Game.exe menu handlers)
pub const SFX_CLICK: u32 = 2;
pub const SFX_CONFIRM: u32 = 11;
pub const SFX_MISSION_SLIDER: u32 = 20;
pub const SFX_HOVER: u32 = 42;

/// Integer screen rectangle used for HUD/menu layout and hit-testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectI {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x as f32
            && py >= self.y as f32
            && px < (self.x + self.w) as f32
            && py < (self.y + self.h) as f32
    }

    pub fn to_frect(self) -> FRect {
        FRect::new(self.x as f32, self.y as f32, self.w.max(0) as f32, self.h.max(0) as f32)
    }
}

/// Interactive visual state of a UI widget (`BTTN`, `RDO `, `SLID`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WidgetState {
    Disabled,
    #[default]
    Normal,
    Hover,
    Pressed,
}

/// Texture cache for multi-slot `DEFAULT.RES` entries (`BTTN`, `SLID`, `RDO `, `CUR `, `PIC`)
/// and decoded `Image565` bitmaps (`Start.sxt`, level `.min` minimaps).
pub struct UiTextures<'tc, C> {
    creator: &'tc TextureCreator<C>,
    res_tex: HashMap<(u32, u8), (u16, u16, Texture<'tc>)>,
    img565_tex: HashMap<String, (u32, u32, Texture<'tc>)>,
    tall_strips: HashMap<u32, (u16, u16, Vec<(u32, u32, Texture<'tc>)>)>,
    /// Off-screen layer the UI is drawn into when it is scaled ([`Self::with_ui_scale`]).
    ui_layer: Option<(u32, u32, Texture<'tc>)>,
}

impl<'tc, C> UiTextures<'tc, C> {
    pub fn new(creator: &'tc TextureCreator<C>) -> Self {
        Self {
            creator,
            res_tex: HashMap::new(),
            img565_tex: HashMap::new(),
            tall_strips: HashMap::new(),
            ui_layer: None,
        }
    }

    /// Run `draw` with the UI enlarged `scale` times **[eng]** (Options → UI size): at 1 it draws
    /// straight onto `canvas`; otherwise it draws into a transparent off-screen layer of the view
    /// size divided by `scale` (so every `output_size`-based layout sees the smaller logical
    /// screen), which is then stretched over the whole view. Pointer coordinates for the UI must
    /// be divided by the same `scale` ([`ui_point`]). The layer is composited with premultiplied
    /// alpha (drawing onto transparent black leaves premultiplied colour), so translucent UI keeps
    /// its look; integral scales stay crisp (nearest), fractional ones are filtered (linear).
    pub fn with_ui_scale<T: RenderTarget<Context = C>, R>(
        &mut self,
        canvas: &mut Canvas<T>,
        scale: f32,
        draw: impl FnOnce(&mut Canvas<T>, &mut Self) -> Result<R>,
    ) -> Result<R> {
        if (scale - 1.0).abs() < 0.01 {
            return draw(canvas, self);
        }
        let (w, h) = canvas.output_size()?;
        let (lw, lh) = (((w as f32 / scale).round() as u32).max(1), ((h as f32 / scale).round() as u32).max(1));
        let mut layer = match self.ui_layer.take() {
            Some((a, b, t)) if (a, b) == (lw, lh) => t,
            _ => {
                let t = self.creator.create_texture_target(PixelFormat::RGBA32, lw, lh)?;
                // SAFETY: plain FFI call on a live texture.
                unsafe {
                    sdl3::sys::render::SDL_SetTextureBlendMode(t.raw(), sdl3::sys::blendmode::SDL_BLENDMODE_BLEND_PREMULTIPLIED);
                }
                t
            }
        };
        layer.set_scale_mode(if scale.fract() == 0.0 { ScaleMode::Nearest } else { ScaleMode::Linear });
        let mut out = None;
        canvas
            .with_texture_canvas(&mut layer, |c| {
                c.set_draw_color(sdl3::pixels::Color::RGBA(0, 0, 0, 0));
                c.clear();
                out = Some(draw(c, self));
            })
            .map_err(|e| anyhow!("UI layer: {e}"))?;
        let copied = canvas.copy(&layer, None, None).map_err(|e| anyhow!("{e}"));
        self.ui_layer = Some((lw, lh, layer));
        copied?;
        out.unwrap_or_else(|| Err(anyhow!("UI layer not drawn")))
    }

    /// Draw a tall `PIC` (such as `PIC 0x134` `400×7659` credits roll) sliced into ≤1024px-tall
    /// GPU textures so it never exceeds hardware max texture dimensions.
    /// Places the image's top-left at `(x, top_y)` and clips to `[0, view_h)`.
    pub fn draw_tall_pic<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        x: i32,
        top_y: i32,
        view_h: i32,
    ) -> Result<Option<(u16, u16)>> {
        if !self.tall_strips.contains_key(&id) {
            let Some(img) = sys.pic(id) else {
                return Ok(None);
            };
            let rgba = img.decode_rgba()?;
            let w = img.width as u32;
            let h = img.height as u32;
            let strip_h = 1024u32;
            let mut strips = Vec::new();
            let mut y0 = 0u32;
            while y0 < h {
                let sh = strip_h.min(h - y0);
                let mut tex = self
                    .creator
                    .create_texture_streaming(PixelFormat::ABGR8888, w.max(1), sh.max(1))
                    .map_err(|e| anyhow!("{e}"))?;
                tex.set_blend_mode(BlendMode::Blend);
                tex.set_scale_mode(ScaleMode::Linear);
                let byte_start = (y0 * w * 4) as usize;
                let byte_end = ((y0 + sh) * w * 4) as usize;
                tex.update(None, &rgba[byte_start..byte_end], w as usize * 4)
                    .map_err(|e| anyhow!("{e}"))?;
                strips.push((y0, sh, tex));
                y0 += sh;
            }
            self.tall_strips.insert(id, (img.width, img.height, strips));
        }
        let Some((w, h, strips)) = self.tall_strips.get(&id) else {
            return Ok(None);
        };
        let wf = *w as f32;
        for (y0, sh, tex) in strips {
            let sy = top_y + *y0 as i32;
            if sy + *sh as i32 <= 0 || sy >= view_h {
                continue;
            }
            canvas
                .copy(tex, None, FRect::new(x as f32, sy as f32, wf, *sh as f32))
                .map_err(|e| anyhow!("{e}"))?;
        }
        Ok(Some((*w, *h)))
    }

    /// Look up or upload `(id, slot)` as an `ABGR8888` blended texture.
    pub fn ensure_res(&mut self, id: u32, slot: u8, img: &ResImage) -> Result<(u16, u16)> {
        if let Some(&(w, h, _)) = self.res_tex.get(&(id, slot)) {
            return Ok((w, h));
        }
        let mut rgba = img.decode_rgba()?;
        // Clean stray near-pure-green anti-aliased edge key pixels (e.g. compressed PIC corners).
        for px in rgba.as_chunks_mut::<4>().0 {
            if px[3] > 0 && px[1] >= 160 && px[0] <= 16 && px[2] <= 16 {
                px[3] = 0;
            }
        }
        let w = img.width as u32;
        let h = img.height as u32;
        let mut tex = self
            .creator
            .create_texture_streaming(PixelFormat::ABGR8888, w.max(1), h.max(1))
            .map_err(|e| anyhow!("{e}"))?;
        tex.set_blend_mode(BlendMode::Blend);
        tex.set_scale_mode(ScaleMode::Nearest);
        if w > 0 && h > 0 {
            tex.update(None, &rgba, w as usize * 4)
                .map_err(|e| anyhow!("{e}"))?;
        }
        self.res_tex.insert((id, slot), (img.width, img.height, tex));
        Ok((img.width, img.height))
    }

    /// Look up or upload a named [`Image565`] bitmap (e.g. a `.min` minimap or `Start.sxt`).
    pub fn ensure_img565(&mut self, key: &str, img: &Image565) -> Result<(u32, u32)> {
        if let Some(&(w, h, _)) = self.img565_tex.get(key) {
            return Ok((w, h));
        }
        let mut tex = self
            .creator
            .create_texture_streaming(PixelFormat::RGB565, img.width.max(1), img.height.max(1))
            .map_err(|e| anyhow!("{e}"))?;
        tex.set_scale_mode(ScaleMode::Nearest);
        if img.width > 0 && img.height > 0 {
            let bytes = img.as_le_bytes();
            tex.update(None, &bytes, img.width as usize * 2)
                .map_err(|e| anyhow!("{e}"))?;
        }
        self.img565_tex
            .insert(key.to_string(), (img.width, img.height, tex));
        Ok((img.width, img.height))
    }

    /// Look up or upload a named [`Image565`] bitmap with `#00f800` colorkey transparency
    /// (used for rolled-scroll `.min` minimaps whose corners use chroma-green transparent keys).
    pub fn ensure_img565_keyed(&mut self, key: &str, img: &Image565) -> Result<(u32, u32)> {
        if let Some(&(w, h, _)) = self.img565_tex.get(key) {
            return Ok((w, h));
        }
        let mut tex = self
            .creator
            .create_texture_streaming(PixelFormat::ABGR8888, img.width.max(1), img.height.max(1))
            .map_err(|e| anyhow!("{e}"))?;
        tex.set_blend_mode(BlendMode::Blend);
        tex.set_scale_mode(ScaleMode::Nearest);
        if img.width > 0 && img.height > 0 {
            let mut rgba = Vec::with_capacity(img.pixels.len() * 4);
            for &p in &img.pixels {
                let r = (((p >> 11) & 0x1f) * 255 / 31) as u8;
                let g = (((p >> 5) & 0x3f) * 255 / 63) as u8;
                let b = ((p & 0x1f) * 255 / 31) as u8;
                let a = if g >= 200 && r <= 24 && b <= 24 { 0 } else { 255 };
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            tex.update(None, &rgba, img.width as usize * 4)
                .map_err(|e| anyhow!("{e}"))?;
        }
        self.img565_tex
            .insert(key.to_string(), (img.width, img.height, tex));
        Ok((img.width, img.height))
    }

    /// Draw `img` at `(x, y)` in native size.
    pub fn draw_res_at<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        id: u32,
        slot: u8,
        img: &ResImage,
        x: i32,
        y: i32,
    ) -> Result<(u16, u16)> {
        let (w, h) = self.ensure_res(id, slot, img)?;
        let (_, _, tex) = &self.res_tex[&(id, slot)];
        let dst = FRect::new(x as f32, y as f32, w as f32, h as f32);
        canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
        Ok((w, h))
    }

    /// Draw a cropped/scaled `ResImage` region.
    pub fn draw_res_rect<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        id: u32,
        slot: u8,
        img: &ResImage,
        src: Option<Rect>,
        dst: FRect,
    ) -> Result<()> {
        let _ = self.ensure_res(id, slot, img)?;
        let (_, _, tex) = &self.res_tex[&(id, slot)];
        canvas.copy(tex, src.map(FRect::from), dst).map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// Draw a `PIC` entry by ID at `(x, y)`. Returns its pixel dimensions if found.
    pub fn draw_pic<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        x: i32,
        y: i32,
    ) -> Result<Option<(u16, u16)>> {
        let Some(img) = sys.pic(id) else {
            return Ok(None);
        };
        Ok(Some(self.draw_res_at(canvas, id, 0, img, x, y)?))
    }

    /// Draw a `BTTN` entry in `state` at `(x, y)`, returning native dimensions if present.
    pub fn draw_bttn<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        state: WidgetState,
        x: i32,
        y: i32,
    ) -> Result<Option<(u16, u16)>> {
        let Some(entry) = sys.default_res.get(id) else {
            return Ok(None);
        };
        let Some((slot, img)) = slot_for_bttn(entry, state) else {
            return Ok(None);
        };
        Ok(Some(self.draw_res_at(canvas, id, slot, img, x, y)?))
    }

    /// Draw a `BTTN` entry stretched horizontally via 3-slice (`cap = 20px`) to `rect.w`.
    pub fn draw_bttn_in_rect<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        state: WidgetState,
        rect: RectI,
    ) -> Result<bool> {
        let Some(entry) = sys.default_res.get(id) else {
            return Ok(false);
        };
        let Some((slot, img)) = slot_for_bttn(entry, state) else {
            return Ok(false);
        };
        let (sw, sh) = self.ensure_res(id, slot, img)?;
        let (_, _, tex) = &self.res_tex[&(id, slot)];
        let sw_i = sw as i32;
        if rect.w <= sw_i || sw_i <= 44 {
            canvas
                .copy(tex, None, rect.to_frect())
                .map_err(|e| anyhow!("{e}"))?;
            return Ok(true);
        }
        let cap = 20i32;
        let src_mid = (sw_i - cap * 2).max(1);
        let dst_mid = (rect.w - cap * 2).max(0);
        let sh_u = sh as u32;
        let h_f = rect.h as f32;
        canvas
            .copy(tex, FRect::new(0.0, 0.0, cap as f32, sh_u as f32), FRect::new(rect.x as f32, rect.y as f32, cap as f32, h_f))
            .map_err(|e| anyhow!("{e}"))?;
        if dst_mid > 0 {
            canvas
                .copy(
                    tex,
                    FRect::new(cap as f32, 0.0, src_mid as f32, sh_u as f32),
                    FRect::new((rect.x + cap) as f32, rect.y as f32, dst_mid as f32, h_f),
                )
                .map_err(|e| anyhow!("{e}"))?;
        }
        canvas
            .copy(
                tex,
                FRect::new((sw_i - cap) as f32, 0.0, cap as f32, sh_u as f32),
                FRect::new((rect.x + rect.w - cap) as f32, rect.y as f32, cap as f32, h_f),
            )
            .map_err(|e| anyhow!("{e}"))?;
        Ok(true)
    }

    /// Draw an `RDO ` wax-seal toggle in `(checked, state)` at `pos = (x, y)`.
    pub fn draw_rdo<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        checked: bool,
        state: WidgetState,
        pos: (i32, i32),
    ) -> Result<Option<(u16, u16)>> {
        let Some(entry) = sys.default_res.get(id) else {
            return Ok(None);
        };
        let Some((slot, img)) = slot_for_rdo(entry, checked, state) else {
            return Ok(None);
        };
        Ok(Some(self.draw_res_at(canvas, id, slot, img, pos.0, pos.1)?))
    }

    /// Draw an [`Image565`] into `dst`.
    pub fn draw_img565<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        key: &str,
        img: &Image565,
        dst: FRect,
    ) -> Result<()> {
        let _ = self.ensure_img565(key, img)?;
        let (_, _, tex) = &self.img565_tex[key];
        canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// Draw an [`Image565`] with chroma-green colorkey transparency into `dst`.
    pub fn draw_img565_keyed<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        key: &str,
        img: &Image565,
        dst: FRect,
    ) -> Result<()> {
        let _ = self.ensure_img565_keyed(key, img)?;
        let (_, _, tex) = &self.img565_tex[key];
        canvas.copy(tex, None, dst).map_err(|e| anyhow!("{e}"))?;
        Ok(())
    }

    /// Draw a 3-sliced vertical parchment panel (`PIC 0xa2` or `0x26`) stretched to `total_h`.
    pub fn draw_vertical_parchment<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        x: i32,
        y: i32,
        total_h: u32,
    ) -> Result<Option<(u16, u32)>> {
        let Some(img) = sys.pic(id) else {
            return Ok(None);
        };
        let (sw, sh) = self.ensure_res(id, 0, img)?;
        let (_, _, tex) = &self.res_tex[&(id, 0)];
        let top_h = 40u32.min(sh as u32 / 2);
        let bot_h = 40u32.min(sh as u32 / 2);
        let src_mid_h = (sh as u32).saturating_sub(top_h + bot_h).max(1);
        let out_h = total_h.max(top_h + bot_h + 16);
        let mid_h = out_h - top_h - bot_h;
        let wf = sw as f32;

        canvas
            .copy(tex, FRect::new(0.0, 0.0, sw as f32, top_h as f32), FRect::new(x as f32, y as f32, wf, top_h as f32))
            .map_err(|e| anyhow!("{e}"))?;
        canvas
            .copy(
                tex,
                FRect::new(0.0, top_h as f32, sw as f32, src_mid_h as f32),
                FRect::new(x as f32, (y + top_h as i32) as f32, wf, mid_h as f32),
            )
            .map_err(|e| anyhow!("{e}"))?;
        canvas
            .copy(
                tex,
                FRect::new(0.0, (sh as u32 - bot_h) as f32, sw as f32, bot_h as f32),
                FRect::new(x as f32, (y + top_h as i32 + mid_h as i32) as f32, wf, bot_h as f32),
            )
            .map_err(|e| anyhow!("{e}"))?;
        Ok(Some((sw, out_h)))
    }

    /// Draw a horizontal `SLID 0xc9` slider across `rect`, with `value` in `0.0..=1.0`.
    pub fn draw_slider<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        id: u32,
        rect: RectI,
        value: f32,
        active: bool,
    ) -> Result<()> {
        let Some(entry) = sys.default_res.get(id) else {
            return Ok(());
        };
        let ResBody::Masked { slots, .. } = &entry.body else {
            return Ok(());
        };
        let left = find_slot(slots, 0);
        let right = find_slot(slots, 2);
        let rail = find_slot(slots, 4).or_else(|| find_slot(slots, 1));
        let rail_slot = if find_slot(slots, 4).is_some() { 4 } else { 1 };
        let knob_slot = if active { 5 } else { 3 };
        let knob = find_slot(slots, knob_slot).or_else(|| find_slot(slots, 3));

        let lw = left.map_or(25, |i| i.width as i32);
        let rw = right.map_or(25, |i| i.width as i32);
        let mid_w = (rect.w - lw - rw + 8).max(0);
        let ty = rect.y + (rect.h - left.map_or(21, |i| i.height as i32)) / 2;

        if let Some(img) = rail
            && mid_w > 0
        {
            let rail_h = (img.height as i32).max(5) as f32;
            let ry = rect.y as f32 + (rect.h as f32 - rail_h) * 0.5;
            self.draw_res_rect(
                canvas,
                id,
                rail_slot,
                img,
                None,
                FRect::new((rect.x + lw - 4) as f32, ry, mid_w as f32, rail_h),
            )?;
        }
        if let Some(img) = left {
            self.draw_res_at(canvas, id, 0, img, rect.x, ty)?;
        }
        if let Some(img) = right {
            self.draw_res_at(canvas, id, 2, img, rect.x + rect.w - rw, ty)?;
        }
        if let Some(img) = knob {
            let kw = img.width as i32;
            let kh = img.height as i32;
            let track_start = rect.x + lw;
            let travel = (rect.w - lw - rw - kw).max(1);
            let kx = track_start + (value.clamp(0.0, 1.0) * travel as f32).round() as i32;
            let ky = rect.y + (rect.h - kh) / 2;
            self.draw_res_at(canvas, id, knob_slot, img, kx, ky)?;
        }
        Ok(())
    }

    /// Draw a `CUR ` cursor entry with its hotspot anchored at `(mx, my)`.
    pub fn draw_cursor<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        cur_id: u32,
        mx: i32,
        my: i32,
        tick: u64,
    ) -> Result<bool> {
        if matches!(cur_id, dagger::CUR_FINISH | dagger::CUR_FINISH_NO_KEY) {
            self.draw_dagger(canvas, cur_id, mx, my)?;
            return Ok(true);
        }
        let Some(cur) = sys.cursor(cur_id).or_else(|| sys.cursor(CUR_DEFAULT)) else {
            return Ok(false);
        };
        if cur.frames.is_empty() {
            return Ok(false);
        }
        let step = if cur.meta.delay > 0 {
            (tick / cur.meta.delay as u64) as usize % cur.frames.len()
        } else {
            0
        };
        let img = &cur.frames[step];
        let x = mx - cur.meta.hot_x as i32;
        let y = my - cur.meta.hot_y as i32;
        self.draw_res_at(canvas, cur.id, step as u8, img, x, y)?;
        Ok(true)
    }

    fn draw_dagger<T: RenderTarget<Context = C>>(&mut self, canvas: &mut Canvas<T>, id: u32, mx: i32, my: i32) -> Result<()> {
        let (w, h) = (dagger::WIDTH, dagger::HEIGHT);
        if !self.res_tex.contains_key(&(id, 0)) {
            let mut tex = self.creator.create_texture_streaming(PixelFormat::ABGR8888, w, h).map_err(|e| anyhow!("{e}"))?;
            tex.set_blend_mode(BlendMode::Blend);
            tex.set_scale_mode(ScaleMode::Nearest);
            tex.update(None, &dagger::pixels(id == dagger::CUR_FINISH), w as usize * 4).map_err(|e| anyhow!("{e}"))?;
            self.res_tex.insert((id, 0), (w as u16, h as u16, tex));
        }
        let dst = FRect::new((mx - dagger::HOT.0) as f32, (my - dagger::HOT.1) as f32, w as f32, h as f32);
        canvas.copy(&self.res_tex[&(id, 0)].2, None, dst).map_err(|e| anyhow!("{e}"))
    }

    /// Draw frame 0 of `CUR ` `badge_id` scaled by `scale` in the lower-left corner of cursor
    /// `cur_id` drawn at `(mx, my)` (composite cursors, `CursorKind::badge`) **[eng]**. The badge
    /// sticks out 3 px left and below so it reads as a separate sign.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_cursor_badge<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        sys: &TextSystem,
        cur_id: u32,
        badge_id: u32,
        scale: f32,
        mx: i32,
        my: i32,
    ) -> Result<()> {
        let (Some(cur), Some(badge)) = (sys.cursor(cur_id), sys.cursor(badge_id)) else {
            return Ok(());
        };
        let (Some(main), Some(img)) = (cur.frames.first(), badge.frames.first()) else {
            return Ok(());
        };
        let (w, h) = (img.width as f32 * scale, img.height as f32 * scale);
        let x = (mx - cur.meta.hot_x as i32) as f32 - 3.0;
        let y = (my - cur.meta.hot_y as i32) as f32 + main.height as f32 - h + 3.0;
        self.draw_res_rect(canvas, badge.id, 0, img, None, FRect::new(x, y, w, h))
    }
}

/// Find a slot image inside a masked SRES slice list.
pub fn find_slot(slots: &[(u8, ResImage)], want: u8) -> Option<&ResImage> {
    slots.iter().find(|(idx, _)| *idx == want).map(|(_, img)| img)
}

/// Pick the best matching image slot for a `BTTN` entry in `state`.
///
/// Confirmed from `DEFAULT.RES`: `s0` = disabled (optional, omitted on `mask=0xe` buttons),
/// `s1` = normal, `s2` = hover, `s3` = pressed/active.
pub fn slot_for_bttn(entry: &ResEntry, state: WidgetState) -> Option<(u8, &ResImage)> {
    let ResBody::Masked { slots, .. } = &entry.body else {
        return None;
    };
    let order: &[u8] = match state {
        WidgetState::Disabled => &[0, 1, 2, 3],
        WidgetState::Normal => &[1, 2, 3, 0],
        WidgetState::Hover => &[2, 3, 1, 0],
        WidgetState::Pressed => &[3, 2, 1, 0],
    };
    for &idx in order {
        if let Some(img) = find_slot(slots, idx) {
            return Some((idx, img));
        }
    }
    slots.first().map(|(i, img)| (*i, img))
}

/// Pick the matching wax-seal image slot for an `RDO ` toggle (`0xd3`, `mask=0x7e`).
///
/// Visual inspection of `RDO 0xd3`:
/// - `s1`: dark/disabled unchecked seal
/// - `s2`: unchecked seal
/// - `s3`: checked seal (normal)
/// - `s4`: checked seal (hover)
/// - `s5`: unchecked seal (hover)
/// - `s6`: checked/pressed seal
pub fn slot_for_rdo(entry: &ResEntry, checked: bool, state: WidgetState) -> Option<(u8, &ResImage)> {
    let ResBody::Masked { slots, .. } = &entry.body else {
        return None;
    };
    let order: &[u8] = match (checked, state) {
        (_, WidgetState::Disabled) => &[1, 2, 3],
        (true, WidgetState::Pressed) => &[6, 3, 4],
        (true, WidgetState::Hover) => &[4, 3, 6],
        (true, WidgetState::Normal) => &[3, 4, 2],
        (false, WidgetState::Pressed) => &[6, 5, 2],
        (false, WidgetState::Hover) => &[5, 2, 4],
        (false, WidgetState::Normal) => &[2, 5, 1],
    };
    for &idx in order {
        if let Some(img) = find_slot(slots, idx) {
            return Some((idx, img));
        }
    }
    slots.first().map(|(i, img)| (*i, img))
}

/// Image `want` of a masked `RDO ` entry (such as the 7-state HUD slot buttons `0x2b..0xc3`), else
/// its normal image `s1`, else the first one.
pub fn slot_for_rdo_index(entry: &ResEntry, want: u8) -> Option<(u8, &ResImage)> {
    let ResBody::Masked { slots, .. } = &entry.body else {
        return None;
    };
    [want, 1]
        .into_iter()
        .find_map(|i| find_slot(slots, i).map(|img| (i, img)))
        .or_else(|| slots.first().map(|(i, img)| (*i, img)))
}

/// Safe lookup into `Level.res TEXT 0xF443B` menu/HUD string table.
pub fn menu_text(sys: &TextSystem, idx: usize) -> &str {
    sys.text(TEXT_MENU_STRINGS, idx).unwrap_or("")
}

/// Native `(width, height)` of `BTTN` `id`'s primary slot (`s1`, or first available).
pub fn bttn_size(sys: &TextSystem, id: u32) -> (i32, i32) {
    sys.default_res
        .get(id)
        .and_then(|e| slot_for_bttn(e, WidgetState::Normal))
        .map_or((0, 0), |(_, img)| (img.width as i32, img.height as i32))
}

/// Draw `text` horizontally & vertically centered inside `rect` with `font`.
pub fn draw_centered_in_rect<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    font: &BitmapFont,
    text: &str,
    rect: RectI,
) -> Result<()> {
    let tw = font.measure_line(text);
    let x = rect.x + (rect.w - tw) / 2;
    let y = rect.y + (rect.h - font.height as i32) / 2;
    tr.draw_line(canvas, font, text, x, y)?;
    Ok(())
}
