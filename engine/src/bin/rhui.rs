//! Render Robin Hood's in-game HUD and menus to PNGs for visual inspection.
//!
//! Usage:
//! `cargo run --release --bin rhui [-- --data ../game --out-dir ../extracted/round5 --day H01_Lin_VL --night H05_Lin_EC]`

use anyhow::{Context, Result, bail};
use rhviewer::campaign::Campaign;
use rhviewer::ui::campaign_map::{draw_campaign_map, mark_rect};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::{GameData, mode_dir};
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use rhviewer::text::{Popup, TextSystem};
use rhviewer::ui::paint::save_canvas_png;
use rhviewer::ui::{CursorKind, Hud, Menu, MenuScreen, Ui, UiTextures};
use sdl3::pixels::PixelFormat;
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::{Path, PathBuf};

fn main() -> Result<()> {
    let mut data_arg: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut day_mission = String::from("H01_Lin_VL");
    let mut night_mission = String::from("H05_Lin_EC");
    let mut remade = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => data_arg = Some(PathBuf::from(args.next().context("--data value")?)),
            "--out-dir" => out_dir = Some(PathBuf::from(args.next().context("--out-dir value")?)),
            "--remade" => remade = true,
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
    sys.set_remade(remade);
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
    render_hud_png(&gd, &bank, &mut sys, &day_scene, ((1280, 720), 1.0), CursorKind::Attack, false, &day_path)?;
    println!("wrote {}", day_path.display());

    // 1a. Paused HUD with objectives at the 800x600 minimum and larger (top-row layout), then enlarged.
    for (size, scale) in [((800u32, 600u32), 1.0f32), ((1280, 720), 1.0), ((1920, 1080), 1.0), ((1920, 1080), 1.5)] {
        let enlarged = if scale > 1.0 { format!("_x{scale}") } else { String::new() };
        let path = out_dir.join(format!("ui_hud_paused_{}x{}{enlarged}.png", size.0, size.1));
        render_hud_png(&gd, &bank, &mut sys, &day_scene, (size, scale), CursorKind::Attack, true, &path)?;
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
    render_hud_png(&gd, &bank, &mut sys, &night_scene, ((1024, 768), 1.0), CursorKind::Walk, false, &night_path)?;
    println!("wrote {}", night_path.display());

    // 3. Menus (Main, Pause over scene, Options, MissionSelect)
    let mut menu = Menu::new(&gd, &sys)?;
    menu.set_view_size(1024, 768);
    menu.mouse_pos = (512.0, 450.0);

    for (screen, tab, (w, h), file) in [
        (MenuScreen::Main, 0, (1024, 768), "ui_menu_main.png"),
        (MenuScreen::Pause, 0, (1024, 768), "ui_menu_pause.png"),
        (MenuScreen::Options, 0, (1024, 768), "ui_menu_options.png"),
        (MenuScreen::Options, 1, (1024, 768), "ui_menu_options_graphics.png"),
        (MenuScreen::Options, 2, (1024, 768), "ui_menu_options_game.png"),
        (MenuScreen::Options, 1, (800, 600), "ui_menu_options_800x600.png"),
        (MenuScreen::MissionSelect, 0, (1024, 768), "ui_menu_missions.png"),
    ] {
        menu.set_view_size(w, h);
        menu.mouse_pos = (512.0, 450.0);
        if screen == MenuScreen::Options {
            menu.screen = MenuScreen::Main;
            menu.open_options(tab);
            // Point at the second row to show its help line.
            let (x, y) = (w as f32 / 2.0 - 250.0, h as f32 / 2.0 - 92.0);
            let motion = sdl3::event::Event::MouseMotion {
                timestamp: 0, window_id: 0, which: 0, mousestate: sdl3::mouse::MouseState::from_sdl_state(0), x, y, xrel: 0.0, yrel: 0.0,
            };
            menu.handle_event(&motion, &sys, None);
        } else {
            menu.open(screen);
        }
        let surf = Surface::new(w, h, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
        let tc = canvas.texture_creator();
        let mut sr = SceneRenderer::new(&tc, &bank, &day_scene)?;
        let mut tex = UiTextures::new(&tc);
        let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys: &sys };

        if screen == MenuScreen::Pause {
            let f = day_scene.default_focus();
            let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), (1024, 768), 1.0);
            cam.clamp(
                (day_scene.backdrop.width, day_scene.backdrop.height),
                (1024, 768),
            );
            sr.draw(ui.canvas, &day_scene, &cam, 0, DrawOptions::default())?;
            let mut hud = Hud::new(&gd, &sys, &day_scene)?;
            hud.set_view_size(1024, 768);
            hud.draw_cursor = false;
            hud.draw(&mut ui, &cam, 0)?;
        }

        menu.draw(&mut ui, 0)?;
        let path = out_dir.join(file);
        save_canvas_png(&canvas, &path)?;
        println!("wrote {}", path.display());
    }

    // Stage both city and forest offers on the same map, during the blink's off phase.
    let mut campaign = Campaign::load(&gd, 1)?;
    campaign.offer.clear();
    for town in [7, 1, 3] {
        if let Some(i) = campaign.missions.iter().position(|m| m.location_id == town) {
            campaign.offer.push(i);
        }
    }
    let size = (1024, 768);
    let marks = campaign.map_marks();
    let mission_at = |loc: u32| -> Result<usize> {
        marks.iter().find(|m| m.location == loc).map(|m| m.mission).context("missing map mission")
    };
    for (pick, hover, name) in [
        (None, None, "none"),
        (None, Some(7), "hover_city"),
        (None, Some(1), "hover_forest"),
        (Some(7), Some(1), "city"),
        (Some(1), Some(7), "forest"),
    ] {
        let pick_m = pick.map(mission_at).transpose()?;
        let mouse = match hover {
            Some(loc) => mark_rect(&sys, size, loc).context("missing map location")?.mid(),
            None => (16.0, 16.0),
        };
        let surf = Surface::new(size.0 as u32, size.1 as u32, PixelFormat::ABGR8888)?;
        let mut canvas = Canvas::from_surface(surf)?;
        let tc = canvas.texture_creator();
        let mut tex = UiTextures::new(&tc);
        let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys: &sys };
        draw_campaign_map(&mut ui, &campaign, pick_m, true, Some(false), mouse, 12)?;
        let path = out_dir.join(format!("ui_campaign_{name}.png"));
        save_canvas_png(&canvas, &path)?;
        println!("wrote {}", path.display());
    }
    // The armies on their way, with the town they go to.
    for (level, town) in [(1, 5), (7, 9)] {
        let attack = |m: &rhviewer::campaign::CampaignMission| m.location_id == town && m.kind.strategic();
        let Some(i) = campaign.missions.iter().position(attack) else { continue };
        (campaign.level, campaign.offer) = (Some(level), vec![i]);
        let mut canvas = Canvas::from_surface(Surface::new(size.0 as u32, size.1 as u32, PixelFormat::ABGR8888)?)?;
        let tc = canvas.texture_creator();
        let mut ui = Ui { canvas: &mut canvas, tex: &mut UiTextures::new(&tc), sys: &sys };
        draw_campaign_map(&mut ui, &campaign, None, true, None, (16.0, 16.0), 12)?;
        let path = out_dir.join(format!("ui_campaign_army{level}.png"));
        save_canvas_png(&canvas, &path)?;
        println!("wrote {}", path.display());
    }

    // In-mission scroll/hint message box at 800x600 and a large window (1920x1080), plus dialogue buttons.
    for (size, with_buttons, name) in [
        ((800u32, 600u32), false, "ui_popup_800x600.png"),
        ((1920, 1080), false, "ui_popup_1920x1080.png"),
        ((1920, 1080), true, "ui_dialogue_1920x1080.png"),
    ] {
        let path = out_dir.join(name);
        render_popup_png(&gd, &bank, &mut sys, &day_scene, size, with_buttons, &path)?;
        println!("wrote {}", path.display());
    }

    Ok(())
}

fn render_popup_png(
    gd: &GameData,
    bank: &SpriteBank,
    sys: &mut TextSystem,
    scene: &Scene,
    size: (u32, u32),
    with_buttons: bool,
    out_path: &Path,
) -> Result<()> {
    let surf = Surface::new(size.0, size.1, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
    let tc = canvas.texture_creator();
    let mut sr = SceneRenderer::new(&tc, bank, scene)?;
    let mut hud = Hud::new(gd, sys, scene)?;
    sys.set_mission(&scene.mission_name);
    let mut tex = UiTextures::new(&tc);
    let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys };

    let f = scene.default_focus();
    let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), size, 1.0);
    cam.clamp((scene.backdrop.width, scene.backdrop.height), size);
    sr.draw(ui.canvas, scene, &cam, 0, DrawOptions::default())?;

    hud.set_view_size(size.0, size.1);
    hud.draw_cursor = false;
    let all: Vec<usize> = hud.heroes.iter().map(|h| h.sprite_idx).collect();
    hud.sync_from_scene(scene, &all, 0);
    hud.sync_action_slots(scene, &all, None);

    hud.draw(&mut ui, &cam, 0)?;
    let popup = Popup {
        text_id: 0,
        speaker: with_buttons.then(|| "Robin Hood".to_string()),
        portrait_id: with_buttons.then(|| rhviewer::formats::red::speaker_portrait_id(0)),
        ..Popup::default()
    };
    let reserve = if with_buttons { rhviewer::ui::dialogue::BUTTON_ROW_RESERVE } else { 0 };
    if let Some(b) = ui.popup(&popup, reserve)?
        && with_buttons
    {
        rhviewer::ui::dialogue::draw(&mut ui, b, &rhviewer::ui::dialogue::LABELS, Some(0), false)?;
    }

    save_canvas_png(&canvas, out_path).map(drop)
}

fn render_hud_png(
    gd: &GameData,
    bank: &SpriteBank,
    sys: &mut TextSystem,
    scene: &Scene,
    (size, scale): ((u32, u32), f32),
    cursor: CursorKind,
    paused: bool,
    out_path: &Path,
) -> Result<()> {
    let surf = Surface::new(size.0, size.1, PixelFormat::ABGR8888).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut canvas = Canvas::from_surface(surf).map_err(|e| anyhow::anyhow!("{e}"))?;
    let tc = canvas.texture_creator();
    let mut sr = SceneRenderer::new(&tc, bank, scene)?;
    let mut hud = Hud::new(gd, sys, scene)?;
    let code = rhviewer::text::mission_to_red_code(&scene.mission_name).filter(|code| sys.set_briefing(code));
    let mut tex = UiTextures::new(&tc);
    let mut ui = Ui { canvas: &mut canvas, tex: &mut tex, sys };

    let f = scene.default_focus();
    let mut cam = Camera::centered_on((f.0 as f32, f.1 as f32), size, 1.0);
    cam.clamp((scene.backdrop.width, scene.backdrop.height), size);
    rhviewer::render::draw_scene(&mut sr, &mut ui, scene, None, &cam, 0, DrawOptions::default())?;
    let view = ((size.0 as f32 / scale).round() as u32, (size.1 as f32 / scale).round() as u32);
    hud.set_view_size(view.0, view.1);
    hud.ui_scale = scale;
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
    hud.mouse_pos = (view.0 as f32 * 0.56, view.1 as f32 * 0.44);
    // Action slots of every hero (grouped per hero), the first one's first usable slot armed.
    let all: Vec<usize> = hud.heroes.iter().map(|h| h.sprite_idx).collect();
    if let Some(&h) = all.first() {
        let armed = (0..3).find_map(|k| scene.slot_order(h, k));
        hud.sync_from_scene(scene, &all, 0);
        hud.sync_action_slots(scene, &all, armed);
    }

    ui.scaled(scale, |ui| hud.draw(ui, &cam, 0))?;
    if let Some(b) = code.and_then(|code| sys.briefing(code))
        && let Some(d) = b.dialogs.first()
    {
        let speaker = Some("Robin Hood".to_string());
        ui.popup(&Popup { text_id: d.text_id, line_index: Some(0), speaker, ..Popup::default() }, 0)?;
    }

    save_canvas_png(&canvas, out_path).map(drop)
}
