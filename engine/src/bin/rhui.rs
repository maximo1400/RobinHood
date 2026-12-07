//! Render Robin Hood's in-game HUD and menus to PNGs for visual inspection.
//!
//! Usage:
//! `cargo run --release --bin rhui [-- --data ../game --out-dir ../extracted/round5 --day H01_Lin_VL --night H05_Lin_EC]`

use anyhow::{Context, Result, bail};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::{GameData, mode_dir};
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use rhviewer::text::{Popups, TextRenderer, TextSystem, write_rgba_png};
use rhviewer::ui::{CursorKind, Hud, Menu, MenuScreen, UiTextures};
use sdl3::pixels::PixelFormat;
use sdl3::render::{Canvas, RenderTarget};
use sdl3::surface::Surface;
use std::path::{Path, PathBuf};

fn main() -> Result<()> {
    let mut data_arg: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut day_mission = String::from("H01_Lin_VL");
    let mut night_mission = String::from("H05_Lin_EC");

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => data_arg = Some(PathBuf::from(args.next().context("--data value")?)),
            "--out-dir" => out_dir = Some(PathBuf::from(args.next().context("--out-dir value")?)),
            "--day" => day_mission = args.next().context("--day value")?,
            "--night" => night_mission = args.next().context("--night value")?,
            other => bail!("unknown argument {other:?}"),
        }
    }

    let data_root = data_arg.unwrap_or_else(|| {
        if Path::new("game").is_dir() {
            PathBuf::from("game")
        } else {
            PathBuf::from("../game")
        }
    });
    let out_dir = out_dir.unwrap_or_else(|| {
        if Path::new("extracted").is_dir() || Path::new("game").is_dir() {
            PathBuf::from("extracted/round5")
        } else {
            PathBuf::from("../extracted/round5")
        }
    });
    std::fs::create_dir_all(&out_dir)?;

    let gd = GameData::new(data_root)?;
    let mut sys = TextSystem::load(&gd)?;
    let bank = SpriteBank::open_game(&gd)?;

    // Ensure night_mission really uses Night lighting; fall back cleanly if customized
    let mut day_scene = Scene::load(&gd, &day_mission)?;
    let night_scene = Scene::load(&gd, &night_mission)?;
    println!(
        "Loaded day={} (mode={:?}, heroes={}), night={} (mode={:?}, heroes={})",
        day_mission,
        mode_dir(day_scene.mission.mode),
        day_scene.heroes().len(),
        night_mission,
        mode_dir(night_scene.mission.mode),
        night_scene.heroes().len()
    );

    // Knock out the NPCs nearest the view centre (meters 250 / 120 / 40) to preview the KO stars.
    {
        let f = day_scene.default_focus();
        let mut near: Vec<usize> = day_scene.actions.npcs.keys().copied().collect();
        near.sort_by_key(|&i| {
            let p = day_scene.feet_of(i);
            ((p.0 - f.0 as f32).abs() + (p.1 - f.1 as f32).abs()) as i64
        });
        for (&i, meter) in near.iter().zip([250u16, 120, 40]) {
            let n = day_scene.actions.npcs.get_mut(&i).unwrap();
            n.state = rhviewer::actions::NpcState::KnockedOut { until: u64::MAX };
            n.ko_meter = meter;
        }
    }

    // 1. Day mission HUD (1280x720 to exercise PIC 0x32 horizontal filler)
    let day_path = out_dir.join("ui_hud_day.png");
    render_hud_png(&gd, &bank, &mut sys, &day_scene, (1280, 720), CursorKind::Attack, false, &day_path)?;
    println!("wrote {}", day_path.display());

    // 1a. Paused HUD with objectives at the 800x600 minimum and at 1280x720 (top-row layout).
    for size in [(800u32, 600u32), (1280, 720)] {
        let path = out_dir.join(format!("ui_hud_paused_{}x{}.png", size.0, size.1));
        render_hud_png(&gd, &bank, &mut sys, &day_scene, size, CursorKind::Attack, true, &path)?;
        println!("wrote {}", path.display());
    }

    // 1b. Walk-area / pathing overlay (areas + one line per adjacent area pair) over the day scene.
    {
        let size = (1280u32, 720u32);
        let surf = Surface::new(size.0, size.1, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
        let tc = canvas.texture_creator();
        let mut sr = SceneRenderer::new(&tc, &bank, &day_scene)?;
        let f = day_scene.default_focus();
        let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), size, 1.0);
        cam.clamp((day_scene.backdrop.width, day_scene.backdrop.height), size);
        sr.draw(&mut canvas, &day_scene, &cam, 0, DrawOptions::default())?;
        let heroes = day_scene.heroes();
        rhviewer::render::draw_accessible_overlay(&mut canvas, &day_scene, &cam, &heroes)?;
        let path = out_dir.join("ui_walk_overlay.png");
        save_canvas_png(&canvas, &path)?;
        println!("wrote {}", path.display());
    }

    // 2. Night mission HUD (1024x768)
    let night_path = out_dir.join("ui_hud_night.png");
    render_hud_png(&gd, &bank, &mut sys, &night_scene, (1024, 768), CursorKind::Walk, false, &night_path)?;
    println!("wrote {}", night_path.display());

    // 3. Menus (Main, Pause over scene, Options, MissionSelect)
    let mut menu = Menu::new(&gd, &sys)?;
    menu.set_view_size(1024, 768);
    menu.mouse_pos = (512.0, 450.0);

    for (screen, file) in [
        (MenuScreen::Main, "ui_menu_main.png"),
        (MenuScreen::Pause, "ui_menu_pause.png"),
        (MenuScreen::Options, "ui_menu_options.png"),
        (MenuScreen::MissionSelect, "ui_menu_missions.png"),
    ] {
        if screen == MenuScreen::Options {
            menu.screen = MenuScreen::Main;
            // Point at the "Auto-continue melee" row to show its help line.
            menu.mouse_pos = (380.0, 64.0 + 360.0);
        } else {
            menu.mouse_pos = (512.0, 450.0);
        }
        menu.open(screen);
        let surf = Surface::new(1024, 768, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
        let tc = canvas.texture_creator();
        let mut sr = SceneRenderer::new(&tc, &bank, &day_scene)?;
        let mut tr = TextRenderer::new(&tc);
        let mut tex = UiTextures::new(&tc);

        if screen == MenuScreen::Pause {
            let f = day_scene.default_focus();
            let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), (1024, 768), 1.0);
            cam.clamp(
                (day_scene.backdrop.width, day_scene.backdrop.height),
                (1024, 768),
            );
            sr.draw(&mut canvas, &day_scene, &cam, 0, DrawOptions::default())?;
            let mut hud = Hud::new(&gd, &sys, &day_scene)?;
            hud.set_view_size(1024, 768);
            hud.draw_cursor = false;
            hud.draw(&mut canvas, &mut tex, &mut tr, &sys, &cam, 0)?;
        }

        menu.draw(&mut canvas, &mut tex, &mut tr, &sys, 0)?;
        let path = out_dir.join(file);
        save_canvas_png(&canvas, &path)?;
        println!("wrote {}", path.display());
    }

    Ok(())
}

fn render_hud_png(
    gd: &GameData,
    bank: &SpriteBank,
    sys: &mut TextSystem,
    scene: &Scene,
    size: (u32, u32),
    cursor: CursorKind,
    paused: bool,
    out_path: &Path,
) -> Result<()> {
    let surf = Surface::new(size.0, size.1, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
    let tc = canvas.texture_creator();
    let mut sr = SceneRenderer::new(&tc, bank, scene)?;
    let mut tr = TextRenderer::new(&tc);
    let mut tex = UiTextures::new(&tc);

    let f = scene.default_focus();
    let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), size, 1.0);
    cam.clamp((scene.backdrop.width, scene.backdrop.height), size);
    sr.draw(&mut canvas, scene, &cam, 0, DrawOptions::default())?;

    let mut hud = Hud::new(gd, sys, scene)?;
    rhviewer::render::draw_ko_stars(&mut canvas, scene, &cam, 0, &mut tex, sys)?;
    hud.set_view_size(size.0, size.1);
    if !hud.heroes.is_empty() {
        hud.set_hero_health(0, 82.0, 100.0);
        if hud.heroes.len() > 1 {
            hud.set_hero_health(1, 48.0, 100.0);
        }
        if hud.heroes.len() > 2 {
            hud.set_hero_health(2, 0.0, 100.0);
        }
    }
    hud.set_cursor(cursor);
    hud.paused = paused;
    hud.show_objectives = paused;
    hud.mouse_pos = (size.0 as f32 * 0.56, size.1 as f32 * 0.44);
    // Action slots of every hero (grouped per hero), the first one's first usable slot armed.
    let all: Vec<usize> = hud.heroes.iter().map(|h| h.sprite_idx).collect();
    if let Some(&h) = all.first() {
        let armed = (0..3).find_map(|k| scene.slot_order(h, k));
        hud.sync_from_scene(scene, &all, 0);
        hud.sync_action_slots(scene, &all, armed);
    }

    let mut popups = Popups::new();
    if let Some(code) = rhviewer::text::mission_to_red_code(&scene.mission_name)
        && sys.set_briefing(code)
        && let Some(b) = sys.briefing(code)
        && let Some(d) = b.dialogs.first()
    {
        popups.push_line(d.text_id, 0, Some("Robin Hood"), 150);
        popups.draw(&mut canvas, &mut tr, sys)?;
    }

    hud.draw(&mut canvas, &mut tex, &mut tr, sys, &cam, 0)?;
    save_canvas_png(&canvas, out_path)
}

fn save_canvas_png<T: RenderTarget>(canvas: &Canvas<T>, path: &Path) -> Result<()> {
    let shot = canvas.read_pixels(None).map_err(|e| anyhow::anyhow!("{e}"))?;
    let shot = shot
        .convert_format(PixelFormat::RGBA32)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba: Vec<u8> = shot.with_lock(|px| {
        (0..h as usize)
            .flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec())
            .collect()
    });
    write_rgba_png(path, w, h, &rgba)
}
