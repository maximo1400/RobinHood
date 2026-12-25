//! HD sprites: characters, and map elements, building patches and carts ("scenery"), from the same packs.
//! Characters follow the "HD characters" option, scenery the "HD backgrounds" one it has to blend into.
//! The HD texture cache is separate so switching zoom never poisons the original
//! caches. A cold miss reads only the displayed pose (typically a few KiB).

use super::{FastMap, FrameKey, FrameTex, SceneRenderer, Style};
use crate::hdcharacters;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// One opened-up building is up to 10 MB, so leave room for several and their animations.
const BUDGET: usize = 192 * 1024 * 1024;
/// Also bound fully occluded placements, which have no textures.
const FRAME_LIMIT: usize = 4096;

#[derive(Default)]
pub(super) struct Cache<'tc> {
    root: PathBuf,
    characters: bool,
    scenery: bool,
    missing: HashSet<u32>,
    pub(super) frames: FastMap<FrameKey, (FrameTex<'tc>, u64, Vec<usize>)>,
    pub(super) bytes: usize,
}

fn size(tex: &FrameTex<'_>) -> usize {
    tex.src.w as usize * tex.src.h as usize * 4 * (tex.color.is_some() as usize + tex.shadow.is_some() as usize)
}

impl Cache<'_> {
    pub(super) fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }
}

impl<'tc, C> SceneRenderer<'tc, C> {
    /// Enable character packs independently of the backdrop. Turning both off releases all HD poses.
    pub fn set_hd_characters(&mut self, on: bool, root: Option<&Path>) {
        let scenery = self.hd_characters.as_ref().is_some_and(|c| c.scenery);
        self.set_hd_sprites(on, scenery, root);
    }

    /// The same for map elements, building patches and carts, switched with the backdrop.
    pub(super) fn set_hd_scenery(&mut self, on: bool, root: Option<&Path>) {
        let characters = self.hd_characters.as_ref().is_some_and(|c| c.characters);
        self.set_hd_sprites(characters, on, root);
    }

    fn set_hd_sprites(&mut self, characters: bool, scenery: bool, root: Option<&Path>) {
        if !characters && !scenery {
            self.hd_characters = None;
            return;
        }
        if let Some(root) = root.map(Path::to_path_buf).or_else(crate::hdpack::default_root)
            && self.hd_characters.as_ref().is_none_or(|c| c.root != root)
        {
            self.hd_characters = root.join("Characters").is_dir().then(|| Cache {
                root,
                ..Cache::default()
            });
        }
        if let Some(c) = &mut self.hd_characters {
            (c.characters, c.scenery) = (characters, scenery);
        }
    }

    pub(super) fn prepare_hd_character(&mut self, key: FrameKey, masks: &[usize]) -> bool {
        let Some(cache) = &mut self.hd_characters else {
            return false;
        };
        let on = match key.style {
            Style::Character | Style::Target => cache.characters,
            Style::ElementSoft | Style::ElementHard => cache.scenery,
        };
        if !on {
            return false;
        }
        if cache.missing.contains(&key.frame) {
            return false;
        }
        if let Some((_, last, cut)) = cache.frames.get_mut(&key)
            && cut == masks
        {
            *last = self.draws;
            return true;
        }
        let Ok(frame) = hdcharacters::load(&cache.root, self.bank, key.frame) else {
            cache.missing.insert(key.frame);
            return false;
        };
        let Some(tex) = self.upload_frame::<2>(key, masks, frame) else {
            return false;
        };
        let cache = self.hd_characters.as_mut().unwrap();
        if let Some((old, ..)) = cache.frames.remove(&key) {
            cache.bytes -= size(&old);
        }
        cache.bytes += size(&tex);
        if cache.bytes > BUDGET || cache.frames.len() >= FRAME_LIMIT {
            // Evict in batches so we only sort when the budget fills.
            let mut ages: Vec<_> = cache.frames.iter().map(|(&k, (_, age, _))| (*age, k)).collect();
            ages.sort_unstable_by_key(|&(age, _)| age);
            for (_, k) in ages {
                let (old, ..) = cache.frames.remove(&k).unwrap();
                cache.bytes -= size(&old);
                if cache.bytes <= BUDGET * 3 / 4 && cache.frames.len() <= FRAME_LIMIT * 3 / 4 {
                    break;
                }
            }
        }
        cache.frames.insert(key, (tex, self.draws, masks.to_vec()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::bank::SpriteBank;
    use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT};
    use crate::gamedata::test_game_data;
    use crate::hdcharacters::{GROUP, Group, source_crc};
    use crate::render::{Camera, DrawOptions};
    use crate::scene::Scene;
    use sdl3::pixels::PixelFormat;
    use sdl3::render::{Canvas, ScaleMode};
    use sdl3::surface::Surface;

    #[test]
    fn only_magnified_valid_frames_replace_original_colours() {
        let Some(gd) = test_game_data() else { return };
        let bank = SpriteBank::open_game_shared(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let p = scene.sprite_placement_at(scene.start_hero().unwrap(), 0).unwrap();
        let id = p.bank_frame;
        let (w, h, src) = bank.decode_565(id).unwrap();
        let crc = source_crc(w, h, &src);
        let root = std::env::temp_dir().join(format!("rh-hd-poses-{}", std::process::id()));
        let path = hdcharacters::path(&root, id);
        let first = id / GROUP * GROUP;
        let replace = |tag| {
            let mut hd = Vec::new();
            for row in src.chunks_exact(w as usize) {
                for _ in 0..2 {
                    for &c in row {
                        hd.extend(
                            [if matches!(c, KEY_TRANSPARENT | KEY_SHADOW) {
                                c
                            } else {
                                0xf81f
                            }; 2],
                        );
                    }
                }
            }
            Group::open(&path)
                .unwrap()
                .update(&path, first, 7, &[(id, (tag, hd))].into())
                .unwrap();
        };
        let mut canvas = Canvas::from_surface(Surface::new(320, 240, PixelFormat::RGBA32).unwrap()).unwrap();
        let creator = canvas.texture_creator();
        let mut renderer = SceneRenderer::with_filter(&creator, &bank, &scene, ScaleMode::Nearest).unwrap();
        let mut draw = |hd, zoom| {
            renderer.set_hd_characters(hd, Some(&root));
            let cam = Camera::centered_on((p.x as f32 + 20., p.y as f32 + 30.), (320, 240), zoom);
            renderer
                .draw(&mut canvas, &scene, &cam, 0, DrawOptions::default())
                .unwrap();
            canvas
                .read_pixels(None)
                .unwrap()
                .convert_format(PixelFormat::RGBA32)
                .unwrap()
                .with_lock(|b| b.to_vec())
        };
        let original = draw(false, 2.);
        replace(crc ^ 1);
        assert!(original == draw(true, 2.), "stale frame");
        replace(crc);
        let old = Group::open(&path).unwrap();
        assert!(old.matches(id, crc, Some(7)));
        assert!(!old.matches(id, crc, Some(8)));
        // A different selection in the same group must preserve this frame.
        old.update(&path, first, 8, &[(id ^ 1, (0, vec![0; 4]))].into())
            .unwrap();
        assert!(draw(false, 1.) == draw(true, 1.));
        let hd = draw(true, 2.);
        let mut changed = 0;
        for (a, b) in original.chunks_exact(4).zip(hd.chunks_exact(4)) {
            if a != b {
                assert_eq!(b, [255, 0, 255, 255], "only body colour should change");
                changed += 1;
            }
        }
        assert!(changed > 100);
        assert!(original == draw(false, 2.));
        std::fs::write(&path, b"RHCHAR01").unwrap();
        assert!(original == draw(true, 2.), "truncated pack");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn scenery_follows_the_backdrop_option() {
        let Some(gd) = test_game_data() else { return };
        let bank = SpriteBank::open_game_shared(&gd).unwrap();
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let root = std::env::temp_dir().join(format!("rh-hd-scenery-{}", std::process::id()));
        let mut canvas = Canvas::from_surface(Surface::new(320, 240, PixelFormat::RGBA32).unwrap()).unwrap();
        let creator = canvas.texture_creator();
        let mut r = SceneRenderer::new(&creator, &bank, &scene).unwrap();
        let i = r.info.iter().position(|s| s.style == Style::ElementSoft).unwrap();
        let p = scene.sprite_placement_at(i, 0).unwrap();
        let (w, h, src) = bank.decode_565(p.bank_frame).unwrap();
        let path = hdcharacters::path(&root, p.bank_frame);
        let frames = [(p.bank_frame, (source_crc(w, h, &src), vec![0xf81f; src.len() * 4]))].into();
        Group::open(&path).unwrap().update(&path, p.bank_frame / GROUP * GROUP, 1, &frames).unwrap();
        let cam = Camera::centered_on((p.x as f32 + w as f32 / 2., p.y as f32 + h as f32 / 2.), (320, 240), 2.);
        let mut draws_hd = |characters, backgrounds| {
            r.set_hd_characters(characters, Some(&root));
            r.set_hd_backgrounds(backgrounds, Some(&root));
            r.draw(&mut canvas, &scene, &cam, 0, DrawOptions::default()).unwrap();
            r.hd_characters.as_ref().is_some_and(|c| c.frames.keys().any(|k| k.frame == p.bank_frame))
        };
        assert!(!draws_hd(false, false));
        assert!(!draws_hd(true, false), "a map element is not a character");
        assert!(draws_hd(true, true));
        assert!(!draws_hd(false, false), "off frees the textures");
        assert!(draws_hd(false, true));
        std::fs::remove_dir_all(root).unwrap();
    }
}
