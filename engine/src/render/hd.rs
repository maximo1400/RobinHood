//! HD backdrop tiles **[eng]** (`hdpack.rs`): decoded on worker threads when they first come near
//! the view, uploaded on the render thread, and drawn over the same backdrop rectangles as the
//! original tiles. Tiles not loaded yet (or that failed) fall back to the original pixels.

use crate::hdpack::{HD_BORDER, HD_SCALE, HdPack, read_png_rgb};
use sdl3::pixels::PixelFormat;
use sdl3::render::{FRect, ScaleMode, Texture, TextureCreator};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// Decoder threads per pack.
const WORKERS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TileState {
    Idle,
    Pending,
    Ready,
    Failed,
}

/// Decoded tile: index, size, XRGB8888 bytes.
type Decoded = (usize, anyhow::Result<(u32, u32, Vec<u8>)>);

pub(super) struct HdBackdrop<'tc> {
    pub(super) pack: HdPack,
    state: Vec<TileState>,
    tex: Vec<Option<Texture<'tc>>>,
    /// Texel rectangle of each tile inside its texture (skips the border).
    src: Vec<FRect>,
    req: Sender<usize>,
    res: Receiver<Decoded>,
    pending: usize,
    /// Renderer limit (`SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER`, 0 = none reported).
    max_texture: u32,
    bytes: u64,
}

/// `SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER` of the renderer behind `creator` (0 = unknown).
pub(super) fn max_texture_size<C>(creator: &TextureCreator<C>) -> u32 {
    use sdl3::sys::properties::SDL_GetNumberProperty;
    use sdl3::sys::render::{SDL_GetRendererProperties, SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER};
    // SAFETY: `creator.raw()` is the live renderer the creator owns a reference to.
    let n = unsafe { SDL_GetNumberProperty(SDL_GetRendererProperties(creator.raw()), SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER, 0) };
    n.clamp(0, u32::MAX as i64) as u32
}

impl<'tc> HdBackdrop<'tc> {
    pub(super) fn new(pack: HdPack, max_texture: u32) -> HdBackdrop<'tc> {
        let n = pack.tiles.len();
        let (req, req_rx) = channel::<usize>();
        let (res_tx, res) = channel::<Decoded>();
        let req_rx = Arc::new(Mutex::new(req_rx));
        let paths: Arc<Vec<_>> = Arc::new((0..n).map(|i| pack.tile_path(i)).collect());
        let sizes: Arc<Vec<_>> = Arc::new(pack.tiles.iter().map(|t| t.hd_size()).collect());
        for _ in 0..WORKERS {
            let (rx, tx, paths, sizes) = (req_rx.clone(), res_tx.clone(), paths.clone(), sizes.clone());
            // Workers stop when the renderer drops its request sender (or the result receiver).
            std::thread::spawn(move || {
                loop {
                    let Ok(i) = rx.lock().map_err(|_| ()).and_then(|r| r.recv().map_err(|_| ())) else { break };
                    let r = read_png_rgb(&paths[i]).and_then(|(w, h, rgb)| {
                        if (w, h) != sizes[i] {
                            anyhow::bail!("{}: {w}x{h}, expected {:?}", paths[i].display(), sizes[i]);
                        }
                        // XRGB8888 little-endian: B, G, R, X.
                        let px = rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
                        Ok((w, h, px))
                    });
                    if tx.send((i, r)).is_err() {
                        break;
                    }
                }
            });
        }
        let src = pack
            .tiles
            .iter()
            .map(|t| FRect::new(HD_BORDER as f32, HD_BORDER as f32, (t.w * HD_SCALE) as f32, (t.h * HD_SCALE) as f32))
            .collect();
        HdBackdrop {
            pack,
            state: vec![TileState::Idle; n],
            tex: (0..n).map(|_| None).collect(),
            src,
            req,
            res,
            pending: 0,
            max_texture,
            bytes: 0,
        }
    }

    /// Queue tile `i` for decoding (once). Tiles missing on disk or over the renderer's texture
    /// limit are marked failed and stay original.
    pub(super) fn request(&mut self, i: usize) {
        if self.state.get(i) != Some(&TileState::Idle) {
            return;
        }
        let (w, h) = self.pack.tiles[i].hd_size();
        let too_big = self.max_texture > 0 && w.max(h) > self.max_texture;
        if too_big || !self.pack.tile_path(i).is_file() || self.req.send(i).is_err() {
            self.state[i] = TileState::Failed;
            return;
        }
        self.state[i] = TileState::Pending;
        self.pending += 1;
    }

    /// Upload decoded tiles: at most `max` (0 = all received), waiting for every pending tile when
    /// `block`. Returns how many were uploaded.
    pub(super) fn poll<C>(&mut self, creator: &'tc TextureCreator<C>, scale: ScaleMode, max: usize, block: bool) -> usize {
        let mut n = 0;
        while self.pending > 0 && (max == 0 || n < max) {
            let msg = if block { self.res.recv().ok() } else { self.res.try_recv().ok() };
            let Some((i, r)) = msg else { break };
            self.pending -= 1;
            let up = r.and_then(|(w, h, px)| {
                let mut t = creator.create_texture_static(PixelFormat::XRGB8888, w, h)?;
                t.update(None, &px, (w * 4) as usize)?;
                t.set_scale_mode(scale);
                Ok((t, w as u64 * h as u64 * 4))
            });
            match up {
                Ok((t, b)) => {
                    self.tex[i] = Some(t);
                    self.state[i] = TileState::Ready;
                    self.bytes += b;
                    n += 1;
                }
                Err(e) => {
                    eprintln!("warning: HD backdrop tile {}: {e:#}", self.pack.tile_path(i).display());
                    self.state[i] = TileState::Failed;
                }
            }
        }
        n
    }

    /// Texture and texel rectangle of tile `i`, once uploaded.
    pub(super) fn tile(&self, i: usize) -> Option<(&Texture<'tc>, FRect)> {
        self.tex.get(i)?.as_ref().map(|t| (t, self.src[i]))
    }

    pub(super) fn set_scale_mode(&mut self, scale: ScaleMode) {
        for t in self.tex.iter_mut().flatten() {
            t.set_scale_mode(scale);
        }
    }

    /// (tiles uploaded, tiles in the pack, texture bytes uploaded).
    pub(super) fn stats(&self) -> (usize, usize, u64) {
        (self.state.iter().filter(|&&s| s == TileState::Ready).count(), self.state.len(), self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use crate::formats::bank::SpriteBank;
    use crate::formats::rgb565_to_rgb888;
    use crate::gamedata::test_game_data;
    use crate::hdpack::{HD_BORDER, HD_SCALE, Manifest, SourceId, pack_dir, source_key, tile_grid, write_png_rgb};
    use crate::render::{Camera, DrawOptions, SceneRenderer, UpscaleMode};
    use crate::scene::Scene;
    use sdl3::pixels::PixelFormat;
    use sdl3::render::Canvas;
    use sdl3::surface::Surface;
    use std::path::Path;

    /// A synthetic pack: the backdrop colour-inverted and nearest-scaled ×2, with its border.
    fn write_inverted_pack(root: &Path, scene: &Scene, crc_ok: bool) {
        let img = &scene.backdrop;
        let dir = pack_dir(root, &scene.backdrop_path);
        std::fs::create_dir_all(&dir).unwrap();
        let mut id = SourceId::of(&std::fs::read(&scene.backdrop_path).unwrap());
        if !crc_ok {
            id.crc32 ^= 1;
        }
        Manifest::new(source_key(&scene.backdrop_path), id, img.width, img.height, "test").write(&dir).unwrap();
        for t in tile_grid(img.width, img.height) {
            let (tw, th) = t.hd_size();
            let mut rgb = Vec::with_capacity((tw * th * 3) as usize);
            for y in 0..th {
                let sy = (t.y as i64 + (y as i64 - HD_BORDER as i64).div_euclid(HD_SCALE as i64)).clamp(0, img.height as i64 - 1);
                for x in 0..tw {
                    let sx = (t.x as i64 + (x as i64 - HD_BORDER as i64).div_euclid(HD_SCALE as i64)).clamp(0, img.width as i64 - 1);
                    let c = rgb565_to_rgb888(img.pixels[(sy as u32 * img.width + sx as u32) as usize]);
                    rgb.extend(c.map(|v| 255 - v));
                }
            }
            write_png_rgb(&dir.join(t.file_name()), tw, th, &rgb, png::Compression::Fast).unwrap();
        }
    }

    fn pixels(c: &mut Canvas<Surface<'_>>) -> Vec<[u8; 3]> {
        let shot = c.read_pixels(None).unwrap().convert_format(PixelFormat::RGBA32).unwrap();
        let (w, h, pitch) = (shot.width() as usize, shot.height() as usize, shot.pitch() as usize);
        shot.with_lock(|px| (0..h).flat_map(|y| (0..w).map(move |x| y * pitch + x * 4)).map(|o| [px[o], px[o + 1], px[o + 2]]).collect())
    }

    /// HD tiles are drawn over exactly the original backdrop rectangles when zoomed in, never at
    /// zoom <= 1, and a pack built from another version of the `.map` file is ignored.
    #[test]
    fn hd_pack_replaces_the_backdrop_only_when_zoomed_in() {
        let Some(gd) = test_game_data() else { return };
        let bank = SpriteBank::open_game(&gd).unwrap();
        let scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let root = std::env::temp_dir().join(format!("rhviewer-hd-test-{}", std::process::id()));
        let mut canvas = Canvas::from_surface(Surface::new(240, 160, PixelFormat::RGBA32).unwrap()).unwrap();
        let creator = canvas.texture_creator();

        write_inverted_pack(&root, &scene, false);
        let mut r = SceneRenderer::new(&creator, &bank, &scene).unwrap();
        let msg = r.set_hd_backgrounds(true, Some(&root));
        assert!(msg.contains("stale") && !r.hd_active(), "{msg}");
        let missing = r.set_hd_backgrounds(true, Some(&root.join("none")));
        assert!(missing.contains("no pack") && !r.hd_active(), "{missing}");

        write_inverted_pack(&root, &scene, true);
        let mut r = SceneRenderer::new(&creator, &bank, &scene).unwrap();
        r.set_upscale_mode(UpscaleMode::Nearest).unwrap();
        // Across the x = 1024 tile seam, integer camera position.
        for zoom in [1.0f32, 0.75, 2.0] {
            let cam = Camera { x: 1024.0 - 60.0, y: 400.0, zoom };
            r.set_hd_backgrounds(false, None);
            r.draw(&mut canvas, &scene, &cam, 0, DrawOptions::default()).unwrap();
            let off = pixels(&mut canvas);
            assert!(r.set_hd_backgrounds(true, Some(&root)).contains("2/2 tiles"));
            assert_eq!(r.preload_hd(), 2);
            r.draw(&mut canvas, &scene, &cam, 0, DrawOptions::default()).unwrap();
            let on = pixels(&mut canvas);
            let inverted = off.iter().zip(&on).filter(|(a, b)| a.iter().zip(b.iter()).all(|(x, y)| 255 - x == *y)).count();
            if zoom <= 1.0 {
                assert!(off == on, "zoom {zoom}: HD must not be used at zoom <= 1");
            } else {
                // Everything but the sprites drawn over the backdrop shows the inverted pack, texel
                // for pixel: the HD tiles line up with the original ones.
                assert!(inverted * 10 >= off.len() * 8, "zoom {zoom}: {inverted}/{} px from the pack", off.len());
                let (up, all, bytes) = r.hd_stats().unwrap();
                assert_eq!((up, all), (2, 2));
                assert_eq!(bytes, tile_grid(scene.backdrop.width, scene.backdrop.height).iter().map(|t| t.hd_size()).map(|(w, h)| w as u64 * h as u64 * 4).sum::<u64>());
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
