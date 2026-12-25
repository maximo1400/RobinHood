//! `rhtext` — render sample UI text popups, mission briefings, HUD frames, and cursors to PNG.
//!
//! Usage:
//!   rhtext [MISSION] --show-text ID [--speaker NAME] [--line N] [--out OUT.png]
//!          [--data DIR] [--size WxH] [--zoom Z] [--hud] [--remade] [--export-ui DIR]

use anyhow::{Context, Result, bail};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use rhviewer::text::{Popup, TextSystem};
use rhviewer::ui::paint::save_canvas_png;
use rhviewer::ui::{Ui, UiTextures};
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::PathBuf;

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
    remade: bool,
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
        remade: false,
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
            "--remade" => a.remade = true,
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

fn draw_hud_overlay<T: sdl3::render::RenderTarget>(ui: &mut Ui<T>) -> Result<()> {
    let (w, h) = ui.view();
    // The slot bit keeps the pictures as decoded.
    let frames = [(0x2e, 0, 0), (0x2f, 2, 0), (0x30, 0, 2), (0x31, 2, 2), (0x33, 1, 2)];
    for (id, right, down) in frames {
        if let Some(im) = ui.sys.pic(id) {
            ui.image_at(id, 0x80, im, (w - im.width as i32) * right / 2, (h - im.height as i32) * down / 2)?;
        }
    }
    if let Some(im) = ui.sys.cursor(0x11).and_then(|cur| cur.frames.first()) {
        ui.image_at(0x11, 0x80, im, w / 2 + 120, h / 2 + 40)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    let mut sys = TextSystem::load(&gd)?;
    sys.set_remade(args.remade);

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

    let mut tex = UiTextures::new(&creator);
    let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys: &sys };
    if args.hud {
        draw_hud_overlay(&mut ui)?;
    }

    let popup = Popup { text_id, line_index: args.line, speaker: args.speaker, ..Popup::default() };
    let resolved = sys.resolve_popup_entry(&popup);
    if resolved.text.is_none() {
        bail!("text id {text_id:#x} ({text_id}) not found");
    }
    ui.popup(&popup, 0)?;
    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    save_canvas_png(&canvas, &args.out)?;
    println!("wrote {}", args.out.display());
    Ok(())
}
