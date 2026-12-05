//! SDL3 drawing of a [`Scene`]. Works on any SDL render target, so the same code draws into a
//! window and into an offscreen surface (headless screenshots, software renderer).

use crate::formats::actors::ActorKind;
use crate::formats::bank::SpriteBank;
use crate::formats::{KEY_SHADOW, rgb565_to_rgb888, sprite_pixel_rgba};
use crate::occlusion::{self, DecodedMask};
use crate::formats::level::Point;
use crate::scene::{Scene, SpriteKind};
use anyhow::{Result, anyhow};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{BlendMode, Canvas, FPoint, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};
use std::collections::HashMap;

/// Backdrops are uploaded in tiles so they fit under GPU texture size limits.
const TILE: u32 = 1024;

/// View onto the map. `x, y` = map pixel at the top-left of the view.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Camera {
    /// Camera whose view of `view_w × view_h` screen pixels is centred on map point `focus`.
    pub fn centered_on(focus: (f32, f32), view: (u32, u32), zoom: f32) -> Camera {
        Camera { x: focus.0 - view.0 as f32 / zoom / 2.0, y: focus.1 - view.1 as f32 / zoom / 2.0, zoom }
    }

    /// Keep the view inside the map where possible (centre the map when it is smaller than the view).
    pub fn clamp(&mut self, map: (u32, u32), view: (u32, u32)) {
        let vw = view.0 as f32 / self.zoom;
        let vh = view.1 as f32 / self.zoom;
        let fit = |pos: f32, map: f32, v: f32| if v >= map { (map - v) / 2.0 } else { pos.clamp(0.0, map - v) };
        self.x = fit(self.x, map.0 as f32, vw);
        self.y = fit(self.y, map.1 as f32, vh);
    }

    pub fn to_screen(&self, x: f32, y: f32) -> FPoint {
        FPoint::new(((x - self.x) * self.zoom).round(), ((y - self.y) * self.zoom).round())
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> FRect {
        let p = self.to_screen(x, y);
        FRect::new(p.x, p.y, (w * self.zoom).round(), (h * self.zoom).round())
    }

    pub fn center(&self, view: (u32, u32)) -> (f32, f32) {
        (self.x + view.0 as f32 / self.zoom / 2.0, self.y + view.1 as f32 / self.zoom / 2.0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DrawOptions {
    pub overlay: bool,
    pub labels: bool,
    /// Render sprite shadows as translucent darkening (`BlendMode::Mod`); `false` draws opaque
    /// shadows in the level's shadow colour (`MenuSettings::transparent_shadows`).
    pub transparent_shadows: bool,
    /// Render enemy FOV cones in the F1 overlay with alpha-blended fills (`MenuSettings::alpha_fov`).
    pub alpha_fov: bool,
}

impl Default for DrawOptions {
    fn default() -> Self {
        Self {
            overlay: false,
            labels: false,
            transparent_shadows: true,
            alpha_fov: true,
        }
    }
}

/// How a sprite is drawn (see `notes/rendering.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Style {
    /// Map element / patch with FLIM flag `+0xa8` = 1: translucent (darkening) shadow.
    ElementSoft,
    /// Map element / patch with flag 0: plain keyed blit, shadow key drawn opaque in the level's
    /// shadow colour.
    ElementHard,
    /// Character: tint (unless in a lit zone), FACE masks, translucent shadow.
    Character,
    /// BOOM target: translucent shadow, no tint or mask **[inf]**.
    Target,
}

/// Per-sprite data the drawing needs that [`Scene`] does not carry directly.
#[derive(Debug, Clone, Copy)]
struct SpriteInfo {
    style: Style,
    layer: u16,
    /// Outline colour for the silhouette option (`+0x94`).
    outline: u16,
}

/// Texture cache key: frame, style, tint, and shadow/lighting flags; masked frames also carry
/// their map position and outline toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FrameKey {
    frame: u32,
    style: Style,
    tinted: bool,
    transparent_shadows: bool,
    lighting: bool,
    /// (x, y, layer, outline, outlines_enabled) of a masked placement; `None` when no mask applies.
    masked: Option<(i32, i32, u16, u16, bool)>,
}

/// Colour texture plus an optional multiply (`BlendMode::Mod`) texture for translucent shadows.
struct FrameTex<'tc> {
    color: Option<Texture<'tc>>,
    shadow: Option<Texture<'tc>>,
}

/// Masked frames are cached by position; drop them all past this many entries.
const MASKED_CACHE_LIMIT: usize = 2048;

/// `SHADOW_FACTOR / 256` as an 8-bit modulate value (closest to the original 153/256).
const SHADOW_MOD: u8 = ((occlusion::SHADOW_FACTOR * 255 + 128) / 256) as u8;

/// Owns the SDL textures for one scene: backdrop tiles and a lazily filled sprite-frame cache.
pub struct SceneRenderer<'tc, C> {
    creator: &'tc TextureCreator<C>,
    bank: &'tc SpriteBank,
    tiles: Vec<(FRect, Texture<'tc>)>,
    frames: HashMap<FrameKey, FrameTex<'tc>>,
    masked: HashMap<FrameKey, FrameTex<'tc>>,
    info: Vec<SpriteInfo>,
    masks: Vec<Option<DecodedMask>>,
    mode: u32,
    /// Draw hidden parts of characters as a silhouette outline (`FUN_005bc3c0`) instead of
    /// clearing them. In the game this is an option (`FUN_00546050()+0x17`, default 0).
    pub outlines: bool,
    /// Apply FACE occlusion (on by default; off to compare).
    pub occlusion: bool,
    /// Apply night/fog tint and the real shadow blend (on by default; off = round-2 look).
    pub lighting: bool,
    /// Use translucent darkening (`BlendMode::Mod`) for soft shadows (`MenuSettings::transparent_shadows`);
    /// when `false`, shadow pixels are drawn opaque in the level's shadow colour.
    pub transparent_shadows: bool,
}

impl<'tc, C> SceneRenderer<'tc, C> {
    pub fn new(creator: &'tc TextureCreator<C>, bank: &'tc SpriteBank, scene: &Scene) -> Result<Self> {
        let img = &scene.backdrop;
        let mut tiles = Vec::new();
        for ty in (0..img.height).step_by(TILE as usize) {
            for tx in (0..img.width).step_by(TILE as usize) {
                let (w, h) = (TILE.min(img.width - tx), TILE.min(img.height - ty));
                let mut bytes = Vec::with_capacity((w * h * 2) as usize);
                for y in ty..ty + h {
                    let row = (y * img.width + tx) as usize;
                    bytes.extend(img.pixels[row..row + w as usize].iter().flat_map(|p| p.to_le_bytes()));
                }
                let mut t = creator.create_texture_static(PixelFormat::RGB565, w, h)?;
                t.update(None, &bytes, (w * 2) as usize)?;
                t.set_scale_mode(ScaleMode::Nearest);
                tiles.push((FRect::new(tx as f32, ty as f32, w as f32, h as f32), t));
            }
        }
        let masks = scene
            .level
            .masks
            .iter()
            .enumerate()
            .map(|(i, m)| DecodedMask::new(m).map_err(|e| eprintln!("warning: FACE mask {i}: {e:#}")).ok())
            .collect();
        Ok(SceneRenderer {
            creator,
            bank,
            tiles,
            frames: HashMap::new(),
            masked: HashMap::new(),
            info: sprite_infos(scene),
            masks,
            mode: scene.mission.mode,
            outlines: false,
            occlusion: true,
            lighting: true,
            transparent_shadows: true,
        })
    }

    pub fn cached_frames(&self) -> usize {
        self.frames.len() + self.masked.len()
    }

    /// Build the textures for one placed frame.
    fn build(&self, key: FrameKey, masks: &[usize]) -> Option<FrameTex<'tc>> {
        let (w, h, mut px) =
            self.bank.decode_565(key.frame).map_err(|e| eprintln!("warning: frame {}: {e:#}", key.frame)).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let lighting = key.lighting;
        if let Some(t) = occlusion::tint_for_mode(self.mode).filter(|_| key.tinted) {
            px.iter_mut().for_each(|c| *c = occlusion::tint_pixel(*c, t));
        }
        if let Some((fx, fy, _, outline, outlines_enabled)) = key.masked {
            let col = outlines_enabled.then_some(outline);
            for m in masks.iter().filter_map(|&i| self.masks.get(i)?.as_ref()) {
                occlusion::apply_mask(&mut px, w as i32, h as i32, fx, fy, m, col);
            }
        }
        let soft = lighting && key.transparent_shadows && key.style != Style::ElementHard;
        let hard_shadow = (lighting && !soft).then(|| occlusion::shadow_color(self.mode));
        let mut rgba = Vec::with_capacity(px.len() * 4);
        let mut shadow = Vec::new();
        let mut any_shadow = false;
        for &c in &px {
            let out = match (c, hard_shadow) {
                (KEY_SHADOW, Some(sc)) => {
                    let [r, g, b] = rgb565_to_rgb888(sc);
                    [r, g, b, 255]
                }
                (KEY_SHADOW, None) if soft => [0, 0, 0, 0],
                _ => sprite_pixel_rgba(c),
            };
            rgba.extend_from_slice(&out);
            if soft {
                let s = if c == KEY_SHADOW { SHADOW_MOD } else { 255 };
                any_shadow |= c == KEY_SHADOW;
                shadow.extend_from_slice(&[s, s, s, 255]);
            }
        }
        let upload = |bytes: &[u8], mode: BlendMode| -> Option<Texture<'tc>> {
            let mut t = self.creator.create_texture_static(PixelFormat::RGBA32, w, h).ok()?;
            t.update(None, bytes, (w * 4) as usize).ok()?;
            t.set_blend_mode(mode);
            t.set_scale_mode(ScaleMode::Nearest);
            Some(t)
        };
        let any_color = rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        Some(FrameTex {
            color: if any_color { upload(&rgba, BlendMode::Blend) } else { None },
            shadow: if any_shadow { upload(&shadow, BlendMode::Mod) } else { None },
        })
    }

    pub fn draw<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        scene: &Scene,
        cam: &Camera,
        tick: u64,
        opts: DrawOptions,
    ) -> Result<()> {
        let (vw, vh) = canvas.output_size()?;
        let visible = |r: &FRect| r.x < vw as f32 && r.y < vh as f32 && r.x + r.w > 0.0 && r.y + r.h > 0.0;
        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();
        for (r, t) in &self.tiles {
            let dst = cam.rect(r.x, r.y, r.w, r.h);
            if visible(&dst) {
                canvas.copy(t, None, dst).map_err(|e| anyhow!("{e}"))?;
            }
        }
        if self.masked.len() > MASKED_CACHE_LIMIT {
            self.masked.clear();
        }
        let base = scene.sprites.as_ptr() as usize;
        let tints = occlusion::tint_for_mode(self.mode).is_some();
        for (s, p) in scene.placements(tick) {
            let Some(info) = self.bank.frame(p.bank_frame) else { continue };
            let (fw, fh) = (info.width as i32, info.height as i32);
            let dst = cam.rect(p.x as f32, p.y as f32, fw as f32, fh as f32);
            if !visible(&dst) {
                continue;
            }
            // `placements` yields references into `scene.sprites`; recover the index for `self.info`.
            let idx = (std::ptr::from_ref(s) as usize - base) / std::mem::size_of::<crate::scene::Sprite>();
            // Sprites added after the renderer was built have no info: skip them.
            let Some(mut si) = self.info.get(idx).copied() else { continue };
            // Ordered heroes change layer on stairs/doors (workstream M): occlude with the current one.
            if let Some(m) = s.motion.as_deref() {
                si.layer = m.layer;
            }
            let character = si.style == Style::Character;
            // Walkers: current feet; others: their placed position.
            let feet = s.walk_state(tick).map_or(s.pos, |w| w.pos);
            let feet = (feet.0 as f32, feet.1 as f32);
            let masks = if character && self.occlusion {
                let mut m = occlusion::masks_hiding(&scene.level, si.layer, (p.x, p.y, fw, fh), feet);
                m.retain(|&i| scene.world.patches.is_mask_enabled(i));
                m
            } else {
                Vec::new()
            };
            let tinted = character
                && tints
                && self.lighting
                && !occlusion::in_lit_zone(&scene.level, self.mode, si.layer, feet);
            let transparent_shadows = self.transparent_shadows && opts.transparent_shadows;
            let key = FrameKey {
                frame: p.bank_frame,
                style: si.style,
                tinted,
                transparent_shadows,
                lighting: self.lighting,
                masked: (!masks.is_empty()).then_some((p.x, p.y, si.layer, si.outline, self.outlines)),
            };
            let cache = if key.masked.is_some() { &self.masked } else { &self.frames };
            if !cache.contains_key(&key) {
                let Some(tex) = self.build(key, &masks) else { continue };
                if key.masked.is_some() { &mut self.masked } else { &mut self.frames }.insert(key, tex);
            }
            let tex = if key.masked.is_some() { &self.masked[&key] } else { &self.frames[&key] };
            // Shadow and colour pixels are disjoint, so the two passes equal the original single blit.
            for t in [&tex.shadow, &tex.color].into_iter().flatten() {
                canvas.copy(t, None, dst).map_err(|e| anyhow!("{e}"))?;
            }
        }
        if opts.overlay {
            draw_overlay_with_alpha(canvas, scene, cam, opts.alpha_fov)?;
        }
        if opts.labels || opts.overlay {
            canvas.set_draw_color(Color::RGB(255, 255, 255));
            for s in scene.sprites.iter().filter(|s| s.kind == SpriteKind::Hero) {
                let p = cam.to_screen(s.pos.0 as f32, s.pos.1 as f32);
                canvas.draw_debug_text(&s.label, FPoint::new(p.x - 4.0 * s.label.len() as f32, p.y + 6.0))?;
            }
        }
        Ok(())
    }
}

/// Outline colours (`+0x94`): soldiers red (`FUN_004a5c30`); script-customised allies green and
/// others blue (`FUN_005788a0`). Which colour heroes/civilians get is **[inf]**.
const OUTLINE_ENEMY: u16 = occlusion::rgb565(0xff, 0, 0);
const OUTLINE_ALLY: u16 = occlusion::rgb565(0xa5, 0xff, 0x52);
const OUTLINE_OTHER: u16 = occlusion::rgb565(0, 0xbe, 0xff);

/// Recover each sprite's layer / element flag from the level and mission data (matched by position).
fn sprite_infos(scene: &Scene) -> Vec<SpriteInfo> {
    let lv = &scene.level;
    let element_flag = |s: &crate::scene::Sprite| {
        lv.elements
            .iter()
            .chain(lv.patches.iter().map(|p| &p.element))
            .chain(scene.mission.patches.iter().map(|p| &p.element))
            .find(|e| (e.x as i32, e.y as i32) == s.pos && e.object == s.label)
            .map(|e| e.flags[0])
            .unwrap_or(1)
    };
    scene
        .sprites
        .iter()
        .map(|s| {
            let (style, layer, outline) = match s.kind {
                SpriteKind::Element | SpriteKind::Patch => {
                    let st = if element_flag(s) != 0 { Style::ElementSoft } else { Style::ElementHard };
                    (st, 0, 0)
                }
                SpriteKind::Target | SpriteKind::Scroll | SpriteKind::Bonus => (Style::Target, 0, 0),
                SpriteKind::Cart => (Style::ElementSoft, 0, 0),
                SpriteKind::Hero => {
                    let layer = scene
                        .mission
                        .heroes
                        .iter()
                        .find(|h| (h.x as i32, h.y as i32) == s.pos)
                        .map_or(0, |h| h.layer);
                    (Style::Character, layer, OUTLINE_OTHER)
                }
                SpriteKind::Actor => {
                    let a = scene
                        .actors
                        .iter()
                        .find(|a| a.kind != ActorKind::Hero && a.kind != ActorKind::Target && (a.x as i32, a.y as i32) == s.pos);
                    let outline = match a {
                        Some(a) if a.kind == ActorKind::Soldier && !a.ally => OUTLINE_ENEMY,
                        Some(a) if a.ally => OUTLINE_ALLY,
                        _ => OUTLINE_OTHER,
                    };
                    (Style::Character, a.map_or(0, |a| a.layer), outline)
                }
            };
            SpriteInfo { style, layer, outline }
        })
        .collect()
}

const LAYER_COLORS: [(u8, u8, u8); 14] = [
    (255, 255, 0),
    (0, 255, 255),
    (255, 0, 255),
    (0, 255, 0),
    (255, 128, 0),
    (128, 128, 255),
    (255, 255, 255),
    (255, 0, 0),
    (0, 128, 255),
    (128, 255, 128),
    (255, 128, 192),
    (192, 192, 0),
    (0, 192, 192),
    (192, 0, 192),
];

fn poly<T: RenderTarget>(canvas: &mut Canvas<T>, cam: &Camera, pts: &[Point], closed: bool) -> Result<()> {
    if pts.len() < 2 {
        return Ok(());
    }
    let mut v: Vec<FPoint> = pts.iter().map(|&(x, y)| cam.to_screen(x as f32, y as f32)).collect();
    if closed {
        v.push(v[0]);
    }
    canvas.draw_lines(v.as_slice())?;
    Ok(())
}

fn dot<T: RenderTarget>(canvas: &mut Canvas<T>, cam: &Camera, x: f32, y: f32, r: f32, c: Color) -> Result<()> {
    let p = cam.to_screen(x, y);
    canvas.set_draw_color(c);
    canvas.fill_rect(FRect::new(p.x - r, p.y - r, 2.0 * r + 1.0, 2.0 * r + 1.0))?;
    Ok(())
}

/// Debug overlay in the style of `tools/rhlevel.py overlay`: walk areas per layer, obstacles (holes)
/// red, sight obstacles grey, element baselines white, bonds orange, doors blue, patrol paths green,
/// script sectors magenta, bonuses gold, hero starts white/blue, actors (PC cyan, civilian white, enemy red,
/// ally green, target orange) with a facing tick.
pub fn draw_overlay<T: RenderTarget>(canvas: &mut Canvas<T>, scene: &Scene, cam: &Camera) -> Result<()> {
    draw_overlay_with_alpha(canvas, scene, cam, true)
}

pub fn draw_overlay_with_alpha<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    scene: &Scene,
    cam: &Camera,
    alpha_fov: bool,
) -> Result<()> {
    let lv = &scene.level;
    canvas.set_blend_mode(BlendMode::None);
    for o in &lv.obstacles {
        canvas.set_draw_color(Color::RGB(150, 150, 150));
        let pts: Vec<Point> = o.points.iter().map(|p| (p[0] as i16, p[1] as i16)).collect();
        poly(canvas, cam, &pts, true)?;
    }
    for (li, areas) in lv.walk.layers.iter().enumerate() {
        let (r, g, b) = LAYER_COLORS[li % LAYER_COLORS.len()];
        for a in areas {
            canvas.set_draw_color(Color::RGB(r, g, b));
            poly(canvas, cam, &a.poly, true)?;
            canvas.set_draw_color(Color::RGB(255, 0, 0));
            for h in &a.holes {
                poly(canvas, cam, &h.poly, true)?;
            }
        }
    }
    // FACE masks: front polyline (purple) and rectangle (dark purple); DARK zones (yellow).
    for m in &lv.masks {
        canvas.set_draw_color(Color::RGB(90, 0, 120));
        let (x0, y0, x1, y1) = (m.x, m.y, m.x.saturating_add(m.w), m.y.saturating_add(m.h));
        poly(canvas, cam, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], true)?;
        canvas.set_draw_color(Color::RGB(200, 60, 255));
        poly(canvas, cam, &m.front, false)?;
    }
    canvas.set_draw_color(Color::RGB(255, 230, 0));
    for z in lv.dark_zones.iter().filter(|z| z.modes & scene.mission.mode != 0) {
        poly(canvas, cam, &z.poly, true)?;
    }
    canvas.set_draw_color(Color::RGB(255, 255, 255));
    for e in &lv.elements {
        poly(canvas, cam, &e.poly, false)?;
    }
    canvas.set_draw_color(Color::RGB(255, 128, 0));
    for b in &lv.bonds {
        poly(canvas, cam, &[b.p0, b.p1], false)?;
    }
    for d in lv.buildings.iter().flat_map(|b| &b.doors) {
        dot(canvas, cam, d.door_point.0 as f32, d.door_point.1 as f32, 3.0, Color::RGB(0, 0, 255))?;
    }
    let m = &scene.mission;
    for path in &m.paths {
        let pts: Vec<Point> = path.iter().map(|w| (w.x, w.y)).collect();
        canvas.set_draw_color(Color::RGB(0, 255, 0));
        poly(canvas, cam, &pts, false)?;
        for p in &pts {
            dot(canvas, cam, p.0 as f32, p.1 as f32, 1.0, Color::RGB(0, 160, 0))?;
        }
    }
    canvas.set_draw_color(Color::RGB(255, 0, 255));
    for s in &m.script_sectors {
        poly(canvas, cam, &s.poly, true)?;
    }
    for b in &scene.world.bonuses.bonuses {
        if !b.collected {
            dot(canvas, cam, b.x as f32, b.y as f32, 3.0, Color::RGB(255, 215, 0))?;
        }
    }
    // Hiding spots (BUSH): forest green cross/diamond.
    for b in &scene.world.bushes.bushes {
        dot(canvas, cam, b.x as f32, b.y as f32, 3.0, Color::RGB(40, 200, 80))?;
    }
    // Archery paths and shooting points (NLIP): amber polygon + path, bright yellow shooting points.
    for nlip in &scene.world.bushes.archery {
        canvas.set_draw_color(Color::RGB(255, 180, 40));
        poly(canvas, cam, &nlip.poly, true)?;
        let pts: Vec<Point> = nlip.points.iter().map(|pt| (pt.x as i16, pt.y as i16)).collect();
        canvas.set_draw_color(Color::RGB(255, 130, 0));
        poly(canvas, cam, &pts, false)?;
        for pt in &nlip.points {
            let col = if pt.shoot { Color::RGB(255, 255, 100) } else { Color::RGB(200, 100, 0) };
            dot(canvas, cam, pt.x as f32, pt.y as f32, if pt.shoot { 3.5 } else { 2.0 }, col)?;
        }
    }
    // Scrolls (SKRO): pale yellow marker.
    for s in &scene.world.scrolls.scrolls {
        if !s.collected || !s.consumable {
            dot(canvas, cam, s.x as f32, s.y as f32, 3.0, Color::RGB(255, 255, 160))?;
        }
    }
    // Carts (TING): brown footprint & centre.
    for c in &scene.world.carts.carts {
        let pts: Vec<Point> = c.transformed_poly().into_iter().map(|(x, y)| (x.round() as i16, y.round() as i16)).collect();
        canvas.set_draw_color(Color::RGB(180, 110, 50));
        poly(canvas, cam, &pts, true)?;
        dot(canvas, cam, c.pos.0, c.pos.1, 4.0, Color::RGB(180, 110, 50))?;
    }
    for h in &m.heroes {
        dot(canvas, cam, h.x as f32, h.y as f32, 5.0, Color::RGB(255, 255, 255))?;
        dot(canvas, cam, h.x as f32, h.y as f32, 3.0, Color::RGB(0, 0, 255))?;
    }
    // Actors (as rhlevel.py's actor overlay): dot by class, tick = facing, dark green = soldier -> its path start.
    for a in scene.actors.iter().filter(|a| a.kind != ActorKind::Hero) {
        let (x, y) = (a.x as f32, a.y as f32);
        if let Some(wp) = a.path.and_then(|p| m.paths.get(p as usize)).and_then(|p| p.first()) {
            canvas.set_draw_color(Color::RGB(0, 110, 0));
            canvas.draw_line(cam.to_screen(x, y), cam.to_screen(wp.x as f32, wp.y as f32))?;
        }
        let c = match a.kind {
            ActorKind::Pc => Color::RGB(0, 255, 255),
            ActorKind::Civilian => Color::RGB(255, 255, 255),
            ActorKind::Soldier if a.ally => Color::RGB(160, 255, 60),
            ActorKind::Soldier => Color::RGB(255, 30, 30),
            _ => Color::RGB(255, 140, 0),
        };
        let ang = a.facing as f32 * std::f32::consts::PI / 8.0;
        canvas.set_draw_color(c);
        canvas.draw_line(cam.to_screen(x, y), cam.to_screen(x + 12.0 * ang.sin(), y - 6.0 * ang.cos()))?;
        dot(canvas, cam, x, y, 2.0, c)?;
    }
    // Guard/civilian AI: sight cones, suspicion meters, states.
    crate::ai::overlay::draw_with_alpha(canvas, scene, &scene.ai, cam, alpha_fov)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use sdl3::surface::Surface;

    #[test]
    fn draw_options_defaults_enable_transparent_shadows_and_alpha_fov() {
        let opts = DrawOptions::default();
        assert!(!opts.overlay);
        assert!(!opts.labels);
        assert!(opts.transparent_shadows);
        assert!(opts.alpha_fov);
    }

    #[test]
    fn transparent_shadows_toggle_changes_rendered_shadow_pixels_live() {
        let Some(gd) = test_game_data() else { return };
        let bank = SpriteBank::open_game(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let focus = scene.default_focus();
        let cam = Camera::centered_on((focus.0 as f32, focus.1 as f32), (320, 240), 1.0);

        let mut canvas = Canvas::from_surface(Surface::new(320, 240, PixelFormat::RGBA32).unwrap()).unwrap();
        let creator = canvas.texture_creator();
        let mut renderer = SceneRenderer::new(&creator, &bank, &scene).unwrap();
        assert!(renderer.transparent_shadows);

        fn render_pixels<'a, 'b>(
            r: &mut SceneRenderer<'a, sdl3::surface::SurfaceContext<'b>>,
            c: &mut Canvas<Surface<'b>>,
            scene: &Scene,
            cam: &Camera,
            opts: DrawOptions,
        ) -> Vec<u8> {
            r.draw(c, scene, cam, 0, opts).unwrap();
            let shot = c.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
            let (w, h, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
            shot.with_lock(|px| {
                (0..h).flat_map(|y| px[y * pitch..y * pitch + w * 4].to_vec()).collect()
            })
        }

        let soft_px = render_pixels(&mut renderer, &mut canvas, &scene, &cam, DrawOptions::default());

        // Toggle via SceneRenderer::transparent_shadows live (same renderer & cache).
        renderer.transparent_shadows = false;
        let hard_px = render_pixels(&mut renderer, &mut canvas, &scene, &cam, DrawOptions::default());
        assert_ne!(soft_px, hard_px, "disabling transparent_shadows should change shadow pixels live");

        // Toggling back restores exact translucent rendering.
        renderer.transparent_shadows = true;
        let soft_again = render_pixels(&mut renderer, &mut canvas, &scene, &cam, DrawOptions::default());
        assert_eq!(soft_px, soft_again);

        // DrawOptions::transparent_shadows = false also switches to opaque shadows.
        let hard_via_opts = render_pixels(
            &mut renderer,
            &mut canvas,
            &scene,
            &cam,
            DrawOptions { transparent_shadows: false, ..Default::default() },
        );
        assert_eq!(hard_px, hard_via_opts);
    }
}
