//! Before/after screenshots for the FACE occlusion, tint and shadow work (`notes/rendering.md`).
//!
//! `rhshots OUT_DIR MISSION[@X,Y]... [--data DIR] [--zoom Z] [--size WxH] [--time S] [--hd PACK_ROOT]`
//! (`@X,Y` = view centre; `--hd` also writes `<mission>_hd.png` with the HD backgrounds pack).
//!
//! For each mission it finds the character whose sprite loses the most pixels to FACE masks,
//! centres the view on it and writes `<mission>_before.png` (occlusion, tint and shadow blend off,
//! the round-2 look), `<mission>_after.png` and `<mission>_outline.png` (silhouette option on).

use anyhow::{Context, Result, bail};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::formats::{KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};
use rhviewer::gamedata::GameData;
use rhviewer::occlusion::{self, DecodedMask};
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::{Scene, SpriteKind, TICK_SECONDS};
use sdl3::pixels::PixelFormat;
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::{Path, PathBuf};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut data, mut zoom, mut size, mut time) = (PathBuf::from("../game"), 2.0f32, (960u32, 600u32), 1.3f64);
    let mut pos = Vec::new();
    let mut hd: Option<PathBuf> = None;
    while let Some(a) = args.next() {
        let mut val = || args.next().context("missing value");
        match a.as_str() {
            "--data" => data = val()?.into(),
            "--zoom" => zoom = val()?.parse()?,
            "--time" => time = val()?.parse()?,
            "--hd" => hd = Some(val()?.into()),
            "--size" => {
                let v = val()?;
                let (w, h) = v.split_once('x').context("--size WxH")?;
                size = (w.parse()?, h.parse()?);
            }
            _ => pos.push(a),
        }
    }
    if pos.len() < 2 {
        bail!("usage: rhshots OUT_DIR MISSION... [--data DIR] [--zoom Z] [--size WxH] [--time S] [--hd PACK_ROOT]");
    }
    let out = PathBuf::from(pos.remove(0));
    std::fs::create_dir_all(&out)?;
    let gd = GameData::new(data)?;
    let bank = SpriteBank::open_game(&gd)?;
    let tick = (time / TICK_SECONDS) as u64;
    for arg in &pos {
        // MISSION or MISSION@X,Y (explicit view centre).
        let (m, at) = match arg.split_once('@') {
            Some((m, xy)) => {
                let (x, y) = xy.split_once(',').context("MISSION@X,Y")?;
                (m, Some((x.parse::<f32>()?, y.parse::<f32>()?)))
            }
            None => (arg.as_str(), None),
        };
        let scene = Scene::load(&gd, m)?;
        let masks: Vec<Option<DecodedMask>> = scene.level.masks.iter().map(|m| DecodedMask::new(m).ok()).collect();
        // Most-occluded character at this tick.
        let mut best: Option<(usize, (i32, i32), String)> = None;
        for s in scene.sprites.iter().filter(|s| matches!(s.kind, SpriteKind::Hero | SpriteKind::Actor)) {
            let Some(p) = s.placement_at(tick) else { continue };
            let Ok((w, h, mut px)) = bank.decode_565(p.bank_frame) else { continue };
            let layer = layer_of(&scene, s.pos);
            let feet = s.walk_state(tick).map_or(s.pos, |w| w.pos);
            let frame = (p.x, p.y, w as i32, h as i32);
            let hit = occlusion::masks_hiding(&scene.level, layer, frame, (feet.0 as f32, feet.1 as f32));
            let opaque = |px: &[u16]| px.iter().filter(|&&c| c != KEY_TRANSPARENT && c != KEY_TRANSPARENT_ALT).count();
            let before = opaque(&px);
            for dm in hit.iter().filter_map(|&i| masks[i].as_ref()) {
                occlusion::apply_mask(&mut px, w as i32, h as i32, p.x, p.y, dm, None);
            }
            let lost = before - opaque(&px);
            if std::env::var_os("RHSHOTS_DEBUG").is_some() && lost > 0 {
                eprintln!("  {} pos {:?} frame {} at {},{} {}x{} layer {layer} lost {lost}/{before} masks {hit:?}", s.label, s.pos, p.bank_frame, p.x, p.y, w, h);
            }
            // Prefer partly hidden characters (both the occluded and the visible part show).
            let partial = lost * 10 >= before && lost * 10 <= before * 8;
            if partial && best.as_ref().is_none_or(|b| lost > b.0) {
                best = Some((lost, s.pos, s.label.clone()));
            }
        }
        let (focus, what) = match (at, &best) {
            (Some(f), _) => (f, "explicit centre".to_string()),
            (None, best) => match best {
            Some((lost, pos, label)) => ((pos.0 as f32, pos.1 as f32 - 40.0), format!("{label}: {lost} px hidden")),
            None => {
                let f = scene.default_focus();
                ((f.0 as f32, f.1 as f32), "no occluded character".to_string())
            }
            },
        };
        let chars: Vec<_> = scene.sprites.iter().filter(|s| matches!(s.kind, SpriteKind::Hero | SpriteKind::Actor)).collect();
        let lit = chars
            .iter()
            .filter(|s| {
                let p = (s.pos.0 as f32, s.pos.1 as f32);
                occlusion::in_lit_zone(&scene.level, scene.mission.mode, layer_of(&scene, s.pos), p)
            })
            .count();
        eprintln!(
            "{m}: mode {:#x}, {what}, centre {:.0},{:.0}; {} characters, {lit} in lit (DARK) zones",
            scene.mission.mode,
            focus.0,
            focus.1,
            chars.len()
        );
        let cam = Camera::centered_on(focus, size, zoom);
        let mut variants = vec![("before", false, false), ("after", true, false), ("outline", true, true)];
        if hd.is_some() {
            variants.push(("hd", true, false));
        }
        for (suffix, on, outline) in variants {
            let surface = Surface::new(size.0, size.1, PixelFormat::RGBA32)?;
            let mut canvas = Canvas::from_surface(surface)?;
            let creator = canvas.texture_creator();
            let mut r = SceneRenderer::new(&creator, &bank, &scene)?;
            r.occlusion = on;
            r.lighting = on;
            r.outlines = outline;
            r.occluded_outlines = outline;
            if suffix == "hd" {
                eprintln!("  {}", r.set_hd_backgrounds(true, hd.as_deref()));
                let t = std::time::Instant::now();
                let n = r.preload_hd();
                if let Some((up, all, bytes)) = r.hd_stats() {
                    eprintln!("  HD: {n} tiles loaded in {:.2} s ({up}/{all}, {:.0} MB of textures)", t.elapsed().as_secs_f64(), bytes as f64 / 1048576.0);
                }
            }
            r.draw(&mut canvas, &scene, &cam, tick, DrawOptions::default())?;
            let shot = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
            write_png(&out.join(match at { Some((x, y)) => format!("{m}_{x}_{y}_{suffix}.png"), None => format!("{m}_{suffix}.png") }), &shot)?;
        }
    }
    Ok(())
}

fn layer_of(scene: &Scene, pos: (i32, i32)) -> u16 {
    scene
        .mission
        .heroes
        .iter()
        .find(|h| (h.x as i32, h.y as i32) == pos)
        .map(|h| h.layer)
        .or_else(|| scene.actors.iter().find(|a| (a.x as i32, a.y as i32) == pos).map(|a| a.layer))
        .unwrap_or(0)
}

fn write_png(path: &Path, shot: &Surface) -> Result<()> {
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba: Vec<u8> =
        shot.with_lock(|px| (0..h as usize).flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec()).collect());
    let file = std::io::BufWriter::new(std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header()?;
    wr.write_image_data(&rgba)?;
    wr.finish()?;
    eprintln!("  wrote {}", path.display());
    Ok(())
}
