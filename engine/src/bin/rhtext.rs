//! `rhtext` — render sample UI text popups, mission briefings, HUD frames, and cursors to PNG.
//!
//! Usage:
//!   rhtext [MISSION] --show-text ID [--speaker NAME] [--line N] [--out OUT.png]
//!          [--data DIR] [--size WxH] [--zoom Z] [--hud] [--export-ui DIR]

use anyhow::{Context, Result, bail};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use rhviewer::text::{DEFAULT_POPUP_TICKS, Popups, TextRenderer, TextSystem, write_rgba_png};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
usage: rhtext [MISSION] --show-text ID [options]
       rhtext --export-ui DIR [--data DIR]

  MISSION            optional mission backdrop behind popup (e.g. H01_Lin_VL)
  --show-text ID     Level.res/DEFAULT.RES text id (e.g. 0xf4240) or .red hint index (e.g. 0)
  --briefing CODE    active .red briefing code (e.g. HA, HB, EA) when using hint index
  --speaker NAME     optional speaker name header
  --line N           line index within a multi-string TEXT entry
  --hud              also overlay the identified HUD frame borders and cursor
  --out OUT.png      output PNG path (default text_popup.png)
  --size WxH         canvas size (default 1024x768)
  --zoom Z           scene zoom when MISSION is given (default 1.5)
  --data DIR         game directory containing DATA/ (default ../game)
  --export-ui DIR    export all 79 CUR cursors and HUD frame pieces to DIR";

struct Args {
    mission: Option<String>,
    show_text: Option<u32>,
    briefing: Option<String>,
    speaker: Option<String>,
    line: Option<usize>,
    hud: bool,
    out: PathBuf,
    size: (u32, u32),
    zoom: f32,
    data: PathBuf,
    export_ui: Option<PathBuf>,
}

fn parse_id(s: &str) -> Result<u32> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).with_context(|| format!("invalid hex id {s:?}"))
    } else {
        s.parse::<u32>().with_context(|| format!("invalid decimal id {s:?}"))
    }
}

fn parse_size(s: &str) -> Result<(u32, u32)> {
    let (w, h) = s.split_once('x').context("expected WxH")?;
    Ok((w.trim().parse()?, h.trim().parse()?))
}

fn parse_args() -> Result<Args> {
    let mut a = Args {
        mission: None,
        show_text: None,
        briefing: None,
        speaker: None,
        line: None,
        hud: false,
        out: PathBuf::from("text_popup.png"),
        size: (1024, 768),
        zoom: 1.5,
        data: PathBuf::from("../game"),
        export_ui: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--show-text" => a.show_text = Some(parse_id(&val()?)?),
            "--briefing" => a.briefing = Some(val()?),
            "--speaker" => a.speaker = Some(val()?),
            "--line" => a.line = Some(val()?.parse()?),
            "--hud" => a.hud = true,
            "--out" => a.out = val()?.into(),
            "--size" => a.size = parse_size(&val()?)?,
            "--zoom" => a.zoom = val()?.parse()?,
            "--data" => a.data = val()?.into(),
            "--export-ui" => a.export_ui = Some(val()?.into()),
            s if s.starts_with('-') => bail!("unknown option {s}\n\n{USAGE}"),
            s if a.mission.is_none() => a.mission = Some(s.to_string()),
            s => bail!("unexpected argument {s}"),
        }
    }
    if a.show_text.is_none() && a.export_ui.is_none() {
        bail!("pass --show-text ID or --export-ui DIR\n\n{USAGE}");
    }
    Ok(a)
}

fn draw_hud_overlay<T: sdl3::render::RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tr: &mut TextRenderer<'_, C>,
    sys: &TextSystem,
    size: (u32, u32),
) -> Result<()> {
    let (w, h) = (size.0 as i32, size.1 as i32);
    if let Some(im) = sys.pic(0x2e) {
        tr.draw_res_image(canvas, 0x2e, im, 0, 0)?;
    }
    if let Some(im) = sys.pic(0x2f) {
        tr.draw_res_image(canvas, 0x2f, im, w - im.width as i32, 0)?;
    }
    if let Some(im) = sys.pic(0x30) {
        tr.draw_res_image(canvas, 0x30, im, 0, h - im.height as i32)?;
    }
    if let Some(im) = sys.pic(0x31) {
        tr.draw_res_image(canvas, 0x31, im, w - im.width as i32, h - im.height as i32)?;
    }
    if let Some(im) = sys.pic(0x33) {
        tr.draw_res_image(canvas, 0x33, im, (w - im.width as i32) / 2, h - im.height as i32)?;
    }
    if let Some(cur) = sys.cursor(0x11)
        && let Some(im) = cur.frames.first()
    {
        tr.draw_res_image(canvas, 0x11, im, w / 2 + 120, h / 2 + 40)?;
    }
    Ok(())
}

fn save_canvas_png<T: sdl3::render::RenderTarget>(canvas: &Canvas<T>, path: &Path) -> Result<()> {
    let shot = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba: Vec<u8> = shot.with_lock(|px| {
        (0..h as usize)
            .flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec())
            .collect()
    });
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    write_rgba_png(path, w, h, &rgba)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    let mut sys = TextSystem::load(&gd)?;

    if let Some(dir) = &args.export_ui {
        let stats = sys.export_cursors_and_hud(dir)?;
        println!(
            "exported {} cursor entries ({} frames) and {} HUD images to {}",
            stats.cursor_entries,
            stats.cursor_frames,
            stats.hud_images,
            dir.display()
        );
    }

    let Some(text_id) = args.show_text else {
        return Ok(());
    };

    if let Some(code) = &args.briefing {
        if !sys.set_briefing(code) {
            bail!("unknown briefing {code:?}");
        }
    } else if let Some(m) = &args.mission {
        sys.set_mission(m);
    }

    let surface = Surface::new(args.size.0, args.size.1, PixelFormat::RGBA32)?;
    let mut canvas = Canvas::from_surface(surface)?;
    let creator = canvas.texture_creator();

    if let Some(m) = &args.mission {
        let bank = SpriteBank::open_game(&gd)?;
        let scene = Scene::load(&gd, m)?;
        let focus = scene.default_focus();
        let mut cam = Camera::centered_on((focus.0 as f32, focus.1 as f32), args.size, args.zoom);
        cam.clamp((scene.backdrop.width, scene.backdrop.height), args.size);
        let mut sr = SceneRenderer::new(&creator, &bank, &scene)?;
        sr.draw(&mut canvas, &scene, &cam, 0, DrawOptions::default())?;
    } else {
        canvas.set_draw_color(Color::RGB(24, 30, 24));
        canvas.clear();
    }

    let mut tr = TextRenderer::new(&creator);
    if args.hud {
        draw_hud_overlay(&mut canvas, &mut tr, &sys, args.size)?;
    }

    let mut popups = Popups::new();
    match args.line {
        Some(line) => popups.push_line(text_id, line, args.speaker.as_deref(), DEFAULT_POPUP_TICKS),
        None => popups.push(text_id, args.speaker.as_deref(), DEFAULT_POPUP_TICKS),
    }
    let resolved = sys.resolve_popup_entry(&popups.active()[0]);
    if resolved.text.is_none() {
        bail!("text id {text_id:#x} ({text_id}) not found");
    }
    popups.draw(&mut canvas, &mut tr, &sys)?;
    save_canvas_png(&canvas, &args.out)?;
    Ok(())
}
