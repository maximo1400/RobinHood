//! Sprites that lie on a painted town **[eng]**: walls and roofs in front of rooms, drawbridges, candles and fires.
//! The original cut them from its own picture of the town, often with a rim or a whole square of it [data]. Where they
//! still show just that, the painting is drawn; what is theirs comes from the HD pack if there is one, whatever its
//! options say, and fades into the painting.

use super::ground::Rgb;
use super::relight::{blur, stretched};
use super::{Picture, is_checkered, moving};
use crate::formats::backdrop::Image565;
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT, rgb565_to_rgb888, sprite_pixel_rgba};
use crate::render::{Camera, SceneRenderer, profile};
use crate::scene::{Placement, Scene, SpriteKind};
use anyhow::Result;
use sdl3::render::{Canvas, RenderTarget, Texture};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// By how much a sprite must differ from the old ground to count as something else, and to count wholly: one step of
/// 16-bit colour is 8.
const SAME: f32 = 9.;
const OTHER: f32 = 21.;
/// The pack's masonry has harder edges than the painting's: no finer mark stands out by more than this.
const EDGE: f32 = 45.;

/// The ground around one sprite, old and new.
struct Site {
    at: (i32, i32),
    size: (usize, usize),
    old: Vec<[u8; 3]>,
    /// At twice the size.
    new: Vec<[u8; 4]>,
}

pub(super) struct Facings<'tc> {
    sites: Vec<Site>,
    /// By bank frame: an object may stand in several places.
    sites_of: HashMap<u32, Vec<usize>>,
    /// Each frame where it is drawn, at twice the original's size and at that size; made when first drawn, `None` if
    /// the original's own is drawn.
    made: RefCell<HashMap<(u32, i32, i32), Option<[Texture<'tc>; 2]>>>,
}

fn clear(c: u16) -> bool {
    matches!(c, KEY_TRANSPARENT | KEY_TRANSPARENT_ALT)
}

impl Facings<'_> {
    pub(super) fn has(&self, frame: u32) -> bool {
        self.sites_of.contains_key(&frame)
    }
}

impl Site {
    /// Where in the site a frame of this size lies, if it does.
    fn place(&self, p: &Placement, (w, h): (usize, usize)) -> Option<(usize, usize)> {
        let (x, y) = (usize::try_from(p.x - self.at.0).ok()?, usize::try_from(p.y - self.at.1).ok()?);
        (x + w <= self.size.0 && y + h <= self.size.1).then_some((x, y))
    }

    /// `art` at twice the size of the sprite `px`, on the painting. `x`, `y`: where in the site it is.
    fn picture(&self, (x, y): (usize, usize), w: usize, px: &[u16], art: &[[u8; 4]]) -> Picture {
        let h = px.len() / w;
        let (w2, h2) = (2 * w, 2 * h);
        let here: Vec<f32> = px.iter().map(|&c| f32::from(u8::from(!clear(c)))).collect();
        let off = |i: usize| {
            let old = self.old[(y + i / w) * self.size.0 + x + i % w];
            rgb565_to_rgb888(px[i]).iter().zip(old).map(|(a, b)| a.abs_diff(b)).max().unwrap_or(0)
        };
        let off: Vec<f32> = (0..px.len()).map(|i| if here[i] > 0. { f32::from(off(i)).min(40.) } else { 0. }).collect();
        let (off, near) = (blur(&off, w, 1.2), blur(&here, w, 1.2));
        let own: Vec<f32> = off.iter().zip(&near).map(|(o, n)| ((o / n.max(0.001) - SAME) / (OTHER - SAME)).clamp(0., 1.)).collect();

        let solid: Vec<f32> = art.iter().map(|p| f32::from(u8::from(p[3] > 0))).collect();
        let edge = blur(&solid, w2, 0.7);
        let room = blur(&solid, w2, 2.5);
        let wide: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let light: Vec<f32> = art.iter().zip(&solid).map(|(p, s)| s * f32::from(p[c])).collect();
            blur(&light, w2, 2.5)
        });
        // The pack's nights lean to green and rust: the light over a few pixels is the original's.
        let around = blur(&here, w, 1.25);
        let true_light: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let light: Vec<f32> = px.iter().zip(&here).map(|(&p, h)| h * f32::from(rgb565_to_rgb888(p)[c])).collect();
            blur(&light, w, 1.25).iter().zip(&around).map(|(l, n)| l / n.max(0.001)).collect()
        });
        let mut out = Vec::with_capacity(w2 * h2);
        let mut share = Vec::new();
        let mut lights: [Vec<f32>; 3] = Default::default();
        for v in 0..h2 {
            stretched(&own, w, 2, v, &mut share);
            lights.iter_mut().zip(&true_light).for_each(|(row, light)| stretched(light, w, 2, v, row));
            let ground = &self.new[(2 * y + v) * 2 * self.size.0 + 2 * x..][..w2];
            for u in 0..w2 {
                let i = v * w2 + u;
                // Far from any pixel of its own `true_light` knows nothing, but there it is clear.
                let a = (edge[i] * 1.6 - 0.3).clamp(0., 1.);
                let k = if a > 0. { share[u] } else { 0. };
                let colour = |c: usize| {
                    let wide = wide[c][i] / room[i].max(0.001);
                    // Under the soft edge its own clear pixels have no colour.
                    let fine = if solid[i] > 0. { f32::from(art[i][c]) - wide } else { 0. };
                    let own = (lights[c][u] + EDGE * (fine / EDGE).tanh()).clamp(0., 255.);
                    a * (f32::from(ground[u][c]) * (1. - k) + own * k)
                };
                out.push([colour(0), colour(1), colour(2), a * 255.]);
            }
        }
        Picture { w: w2, h: h2, px: out }
    }
}

impl<'tc, C> SceneRenderer<'tc, C> {
    /// Remember the ground under everything in this town that `skip` does not name. `new` is twice the size of the old.
    pub(super) fn find_facings(&self, scene: &Scene, new: &Rgb, skip: impl Fn(u32) -> bool) -> Result<Facings<'tc>> {
        let old: &Arc<Image565> = &scene.backdrop;
        let (mut sites, mut sites_of) = (Vec::new(), HashMap::<u32, Vec<usize>>::new());
        for s in scene.sprites.iter().filter(|s| matches!(s.kind, SpriteKind::Element | SpriteKind::Patch | SpriteKind::Target)) {
            let frames: Vec<_> = s.object().groups.iter().flat_map(|g| &g.frames).collect();
            // Others are stand-ins of a pixel.
            let big = frames.iter().any(|f| self.bank.frame(f.bank_frame).is_some_and(|b| b.width > 1 && b.height > 1));
            if !big || frames.iter().any(|f| skip(f.bank_frame) || moving::has(f.bank_frame)) {
                continue;
            }
            let rects = frames.iter().filter_map(|f| {
                let b = self.bank.frame(f.bank_frame)?;
                let (x, y) = (s.origin.0 + i32::from(f.x), s.origin.1 + i32::from(f.y));
                Some((x, y, x + i32::from(b.width), y + i32::from(b.height)))
            });
            let Some((l, t, r, b)) = rects.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))) else { continue };
            let size = ((r - l) as usize, (b - t) as usize);
            let at = |v: i32, n: u32| v.clamp(0, n as i32 - 1) as usize;
            let under = (t..b).flat_map(|y| (l..r).map(move |x| (x, y)));
            sites.push(Site {
                at: (l, t),
                size,
                old: under.map(|(x, y)| rgb565_to_rgb888(old.pixels[at(y, old.height) * old.width as usize + at(x, old.width)])).collect(),
                new: new.cut(2 * l, 2 * t, 2 * size.0, 2 * size.1),
            });
            frames.iter().for_each(|f| sites_of.entry(f.bank_frame).or_default().push(sites.len() - 1));
        }
        let facings = Facings { sites, sites_of, made: RefCell::default() };
        // The walls are big: not in the middle of the game.
        for i in (0..scene.sprites.len()).filter(|&i| scene.sprites[i].kind == SpriteKind::Patch) {
            if let Some(p) = scene.sprite_placement_at(i, 0) {
                self.prepare(&facings, None, &p)?;
            }
        }
        Ok(facings)
    }

    /// `calm`: the original's water, smoothed.
    pub(super) fn draw_facing<T: RenderTarget<Context = C>>(
        &self, facings: &Facings<'tc>, calm: Option<&[u8]>, canvas: &mut Canvas<T>, p: &Placement, cam: &Camera,
    ) -> Result<bool> {
        if !facings.has(p.bank_frame) {
            return Ok(false);
        }
        self.prepare(facings, calm, p)?;
        let made = facings.made.borrow();
        let Some(Some(textures)) = made.get(&(p.bank_frame, p.x, p.y)) else { return Ok(false) };
        let (tex, k) = if cam.zoom <= 1. { (&textures[1], 1.) } else { (&textures[0], 0.5) };
        canvas.copy(tex, None, cam.rect(p.x as f32, p.y as f32, tex.width() as f32 * k, tex.height() as f32 * k))?;
        profile::copies(1);
        Ok(true)
    }

    fn prepare(&self, facings: &Facings<'tc>, calm: Option<&[u8]>, p: &Placement) -> Result<()> {
        let key = (p.bank_frame, p.x, p.y);
        if facings.made.borrow().contains_key(&key) {
            return Ok(());
        }
        let info = self.bank.frame(p.bank_frame).map_or((0, 0), |f| (f.width.into(), f.height.into()));
        let sites = facings.sites_of.get(&p.bank_frame).into_iter().flatten().map(|&i| &facings.sites[i]);
        let textures = match sites.into_iter().find_map(|s| Some((s, s.place(p, info)?))) {
            Some((site, at)) => self.make_facing(site, at, calm, p)?,
            None => None,
        };
        facings.made.borrow_mut().insert(key, textures);
        Ok(())
    }

    fn make_facing(&self, site: &Site, at: (usize, usize), calm: Option<&[u8]>, p: &Placement) -> Result<Option<[Texture<'tc>; 2]>> {
        let (w, h, px) = self.bank.decode_565(p.bank_frame)?;
        let (w, h) = (w as usize, h as usize);
        if w * h <= 1 || px.contains(&KEY_SHADOW) || is_checkered(&px, w, 1) {
            return Ok(None);
        }
        let art: Vec<[u8; 4]> = match moving::doubled(self.bank, p.bank_frame).filter(|_| calm.is_none()) {
            Some((_, _, px)) => px.into_iter().map(sprite_pixel_rgba).collect(),
            None => {
                let mut rgba: Vec<u8> = calm.map_or_else(|| px.iter().flat_map(|&c| sprite_pixel_rgba(c)).collect(), <[u8]>::to_vec);
                crate::render::bleed_transparent_rgb(&mut rgba, w as u32, h as u32);
                let planes: [Vec<f32>; 3] = std::array::from_fn(|c| rgba.iter().skip(c).step_by(4).map(|&v| f32::from(v)).collect());
                let mut rows = [Vec::new(), Vec::new(), Vec::new()];
                let mut art = Vec::with_capacity(4 * w * h);
                for v in 0..2 * h {
                    planes.iter().zip(&mut rows).for_each(|(p, row)| stretched(p, w, 2, v, row));
                    art.extend((0..2 * w).map(|u| {
                        let a = rgba[4 * (v / 2 * w + u / 2) + 3];
                        [rows[0][u] as u8, rows[1][u] as u8, rows[2][u] as u8, a]
                    }));
                }
                art
            }
        };
        let full = site.picture(at, w, &px, &art);
        Ok(Some([self.picture_texture(&full)?, self.picture_texture(&full.half())?]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::bank::SpriteBank;
    use crate::gamedata::test_game_data;
    use crate::occlusion::rgb565;
    use sdl3::pixels::PixelFormat;
    use sdl3::surface::Surface;

    /// A rim of the old ground becomes the painting, what is new in it stays, and what is clear stays clear.
    #[test]
    fn only_what_is_not_ground_covers_the_painting() {
        let n = 40;
        let site = Site { at: (0, 0), size: (n, n), old: vec![[80; 3]; n * n], new: vec![[90, 90, 90, 255]; 4 * n * n] };
        let px: Vec<u16> = (0..n * n).map(|i| match (i % n, i / n) {
            (10..30, 10..30) => rgb565(200, 40, 40),
            (0..5, _) => KEY_TRANSPARENT,
            _ => rgb565(80, 80, 80),
        }).collect();
        let art: Vec<_> = (0..4 * n * n).map(|i| sprite_pixel_rgba(px[i / (2 * n) / 2 * n + i % (2 * n) / 2])).collect();
        let made = site.picture((0, 0), n, &px, &art);
        let at = |x: usize, y: usize| made.px[2 * y * made.w + 2 * x].map(f32::round);
        assert_eq!(at(35, 20), [90., 90., 90., 255.]);
        assert_eq!(at(1, 20)[3], 0.);
        let own = at(20, 20);
        assert!((own[0] - 200.).abs() < 9. && (own[1] - 40.).abs() < 9., "{own:?}");
    }

    /// Every wall, drawbridge, candle and fire of Derby lies on the painting, in each state.
    #[test]
    fn derbys_facings_are_drawn_in_every_light() {
        let Some(gd) = test_game_data() else { return };
        let bank = SpriteBank::open_game_shared(&gd).unwrap();
        for mission in ["Str02_Der_MP", "H03_Der_MK", "S04_Der_EC"] {
            let scene = Scene::load(&gd, mission).unwrap();
            let mut canvas = Canvas::from_surface(Surface::new(64, 64, PixelFormat::RGBA32).unwrap()).unwrap();
            let creator = canvas.texture_creator();
            let mut r = SceneRenderer::new(&creator, &bank, &scene).unwrap();
            r.set_remade_art(true, &scene);
            let mut seen = 0;
            for s in scene.sprites.iter().filter(|s| ["Patch0", "Pont_levis", "bougie", "feu"].iter().any(|k| s.object().name.contains(k))) {
                for g in &s.object().groups {
                    let f = &g.frames[g.frames.len() - 1];
                    if bank.frame(f.bank_frame).unwrap().width < 2 {
                        continue;
                    }
                    let p = Placement { bank_frame: f.bank_frame, x: s.origin.0 + i32::from(f.x), y: s.origin.1 + i32::from(f.y) };
                    let cam = Camera { x: p.x as f32, y: p.y as f32, zoom: 1. };
                    assert!(r.draw_remade(&mut canvas, &p, &cam, 0).unwrap(), "{mission} {}", s.label);
                    seen += 1;
                }
            }
            assert_eq!(seen, 20, "{mission}");
        }
    }
}
