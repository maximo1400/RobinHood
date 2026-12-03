//! `rhviewer` — view a Robin Hood mission: backdrop, animated map sprites and hero starts.

use anyhow::{Context, Result, bail};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::orders::ClickTracker;
use rhviewer::scene::{Scene, TICK_SECONDS};
use rhviewer::script::ScriptRuntime;
use rhviewer::text::{Popups, TextRenderer, TextSystem};
use rhviewer::gamedata::GameData as Gd;

use sdl3::event::Event;
use sdl3::keyboard::{Keycode, Scancode};
use sdl3::mouse::MouseButton;
use sdl3::pixels::PixelFormat;
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::PathBuf;
use std::time::Instant;

const USAGE: &str = "\
usage: rhviewer MISSION [options]
       rhviewer --list [--data DIR]

  MISSION                 mission name, e.g. Emb01_FoA_EC (Data/Levels/<MISSION>.rhm)
  --data DIR              game directory containing DATA/ (default ../game)
  --zoom Z                initial zoom factor (default 1)
  --overlay               start with the debug overlay on (F1 toggles)
  --screenshot OUT.png    render one frame offscreen to OUT.png and exit (no window)
  --at X,Y                map point to centre on (default: first hero start)
  --size WxH              view / screenshot size (default 1280x720)
  --full                  screenshot the whole map (ignores --at/--size)
  --time SECONDS          animation time for the screenshot (default 0)
  --no-script             do not run the mission script (.scb)
  --order X,Y             headless test: order hero --hero N (default 0) to map point X,Y at time 0;
                          the screenshot shows it --time seconds later with its path
  --run                   with --order: run instead of walk
  --hero N                with --order: which hero (index among the heroes, default 0)
  --graph                 draw the pathfinder corner graph (also key Shift+G)

Window keys: arrows scroll (Shift = faster), right/middle mouse drag pans, wheel or +/- zoom,
0 resets zoom, Enter closes a script popup, F1 debug overlay, Shift+G pathfinder graph, L hero labels, O occlusion outlines, M wall masks, N night/fog tint, Space pause animation, Esc quit.
Heroes (keyset1): left click selects a hero (Shift adds), left drag selects by box, 1-5 select a hero,
Q selects all, D unselects all; left click on the ground walks there, double click runs, right click
stops the selected heroes. Actions: C crouch (sneak), S get up; right click on an enemy knocks him
out, on a body picks it up (Shift: ties it up), on the ground puts a carried body down; G/H/J arm
action 1..3 (Robin's bow, Little John's knock-out), then left click a character.";

struct Args {
    mission: Option<String>,
    data: PathBuf,
    zoom: f32,
    overlay: bool,
    screenshot: Option<PathBuf>,
    at: Option<(f32, f32)>,
    size: (u32, u32),
    full: bool,
    time: f64,
    list: bool,
    no_script: bool,
    order: Option<(f32, f32)>,
    run: bool,
    hero: usize,
    graph: bool,
}

fn parse_pair<T: std::str::FromStr>(s: &str, sep: char) -> Result<(T, T)> {
    let (a, b) = s.split_once(sep).with_context(|| format!("expected A{sep}B, got {s:?}"))?;
    match (a.trim().parse(), b.trim().parse()) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        _ => bail!("cannot parse {s:?}"),
    }
}

fn parse_args() -> Result<Args> {
    let mut a = Args {
        mission: None,
        data: PathBuf::from("../game"),
        zoom: 1.0,
        overlay: false,
        screenshot: None,
        at: None,
        size: (1280, 720),
        full: false,
        time: 0.0,
        list: false,
        no_script: false,
        order: None,
        run: false,
        hero: 0,
        graph: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--data" => a.data = val()?.into(),
            "--zoom" => a.zoom = val()?.parse().context("--zoom")?,
            "--overlay" => a.overlay = true,
            "--screenshot" => a.screenshot = Some(val()?.into()),
            "--at" => a.at = Some(parse_pair(&val()?, ',')?),
            "--size" => a.size = parse_pair(&val()?, 'x')?,
            "--full" => a.full = true,
            "--time" => a.time = val()?.parse().context("--time")?,
            "--list" => a.list = true,
            "--no-script" => a.no_script = true,
            "--order" => a.order = Some(parse_pair(&val()?, ',')?),
            "--run" => a.run = true,
            "--hero" => a.hero = val()?.parse().context("--hero")?,
            "--graph" => a.graph = true,
            s if s.starts_with('-') => bail!("unknown option {s}\n\n{USAGE}"),
            s if a.mission.is_none() => a.mission = Some(s.to_string()),
            s => bail!("unexpected argument {s}"),
        }
    }
    if a.zoom.is_nan() || a.zoom <= 0.0 || a.size.0 == 0 || a.size.1 == 0 {
        bail!("invalid --zoom or --size");
    }
    Ok(a)
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    if args.list {
        let mut names: Vec<String> = std::fs::read_dir(gd.require(&["DATA", "Levels"])?)?
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
            .collect();
        names.sort();
        println!("{}", names.join("\n"));
        return Ok(());
    }
    let Some(mission) = args.mission.as_deref() else { bail!("{USAGE}") };
    let mut scene = Scene::load(&gd, mission)?;
    // Mission script (workstream L): startup now, then one script tick per scene tick.
    let mut script = if args.no_script { None } else { ScriptRuntime::load(&gd, &scene)? };
    if let Some(rt) = script.as_mut() {
        rt.start(&scene);
    }
    for w in &scene.warnings {
        eprintln!("warning: {w}");
    }
    eprintln!(
        "{}: level {} mode {:#x}, backdrop {} ({}x{}), {} sprites, {} hero starts",
        scene.mission_name,
        scene.mission.level,
        scene.mission.mode,
        scene.backdrop_path.display(),
        scene.backdrop.width,
        scene.backdrop.height,
        scene.sprites.len(),
        scene.mission.heroes.len()
    );
    let bank = SpriteBank::open_game(&gd)?;
    match &args.screenshot {
        Some(out) => screenshot(&args, &gd, &mut scene, script, &bank, out),
        None => run_window(&args, &gd, &mut scene, script, &bank),
    }
}

/// Advance the mission script to scene tick `tick` (printing popups / speech / objectives).
fn run_script(script: Option<&mut ScriptRuntime>, scene: &mut Scene, tick: u64) {
    let Some(rt) = script else { return };
    while rt.tick <= tick {
        rt.tick(scene);
        for ev in rt.take_ui_events() {
            eprintln!("script @{:.2}s: {ev:?}", rt.tick as f64 * TICK_SECONDS);
        }
        for e in rt.errors.drain(..) {
            eprintln!("script error: {e}");
        }
    }
}

fn screenshot(args: &Args, gd: &Gd, scene: &mut Scene, mut script: Option<ScriptRuntime>, bank: &SpriteBank, out: &PathBuf) -> Result<()> {
    let tick = (args.time / TICK_SECONDS) as u64;
    if let Some(rt) = script.as_mut() {
        rt.popup_auto_close = Some(50);
    }
    // Movement test (workstream M): order one hero at tick 0 and simulate up to `tick`.
    let mut ordered = Vec::new();
    if let Some(target) = args.order {
        let heroes = scene.heroes();
        let who = *heroes.get(args.hero).with_context(|| format!("--hero {}: only {} heroes", args.hero, heroes.len()))?;
        ordered.push(who);
        let n = scene.order_move(&[who], target, args.run);
        let m = scene.sprites[who].motion.as_deref().unwrap();
        eprintln!(
            "order: {} -> {target:?}: {}",
            scene.sprites[who].label,
            if n == 0 {
                "no path".to_string()
            } else {
                let mut layers: Vec<u16> = m.path.iter().map(|p| p.layer).collect();
                layers.dedup();
                format!("{} points, {:.0} px, layers {layers:?}", m.path.len(), rhviewer::nav::path_length(&m.path))
            }
        );
    }
    if std::env::var_os("RH_PATH_DEBUG").is_some() {
        for &i in &ordered {
            for p in &scene.sprites[i].motion.as_deref().unwrap().path {
                let link = p.link.and_then(|l| scene.nav.as_ref().map(|n| n.links[l].kind));
                eprintln!("  {:?} area {} layer {} {link:?}", p.pos, p.area, p.layer);
            }
        }
    }
    let planned: Vec<Vec<(f32, f32)>> =
        ordered.iter().filter_map(|&i| scene.sprites[i].motion.as_deref()).map(|m| m.remaining_path()).collect();
    for t in 1..=tick {
        scene.step(t);
    }
    if let Some(&i) = ordered.first() {
        let m = scene.sprites[i].motion.as_deref().unwrap();
        eprintln!("after {tick} ticks: at {:?} layer {} anim {} dir {}", m.feet(), m.layer, m.anim, m.dir);
    }
    run_script(script.as_mut(), scene, tick);
    let script_focus = script.as_ref().and_then(|rt| rt.camera_focus());
    let scene = &*scene;
    let map = (scene.backdrop.width, scene.backdrop.height);
    let (size, cam) = if args.full {
        let size = ((map.0 as f32 * args.zoom) as u32, (map.1 as f32 * args.zoom) as u32);
        (size, Camera { x: 0.0, y: 0.0, zoom: args.zoom })
    } else {
        let focus = args.at.or(script_focus).unwrap_or_else(|| {
            let f = scene.default_focus();
            (f.0 as f32, f.1 as f32)
        });
        let mut cam = Camera::centered_on(focus, args.size, args.zoom);
        if args.at.is_none() {
            cam.clamp(map, args.size);
        }
        (args.size, cam)
    };
    let surface = Surface::new(size.0, size.1, PixelFormat::RGBA32)?;
    let mut canvas = Canvas::from_surface(surface)?;
    let creator = canvas.texture_creator();
    let mut renderer = SceneRenderer::new(&creator, bank, scene)?;
    renderer.draw(&mut canvas, scene, &cam, tick, DrawOptions { overlay: args.overlay, labels: false })?;
    if args.order.is_some() || args.overlay || args.graph {
        let sel = Selection { heroes: ordered, ..Default::default() };
        draw_orders(&mut canvas, scene, &cam, &sel, args.overlay || args.order.is_some(), args.graph, &planned)?;
    }
    if let Some(id) = script.as_ref().and_then(|rt| rt.popup())
        && let Some(text) = load_text(gd, scene)
    {
        let mut tr = TextRenderer::new(&creator);
        script_popups(id).draw(&mut canvas, &mut tr, &text)?;
    }
    let shot = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba: Vec<u8> = shot.with_lock(|px| {
        (0..h as usize).flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec()).collect()
    });
    let file = std::io::BufWriter::new(std::fs::File::create(out).with_context(|| format!("creating {}", out.display()))?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header()?;
    wr.write_image_data(&rgba)?;
    wr.finish()?;
    let c = cam.center(size);
    eprintln!(
        "wrote {} ({w}x{h}, centre {:.0},{:.0}, zoom {}, {} frames decoded)",
        out.display(),
        c.0,
        c.1,
        cam.zoom,
        renderer.cached_frames()
    );
    Ok(())
}

fn run_window(args: &Args, gd: &Gd, scene: &mut Scene, mut script: Option<ScriptRuntime>, bank: &SpriteBank) -> Result<()> {
    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let window = video.window("rhviewer", args.size.0, args.size.1).resizable().position_centered().build()?;
    let mut canvas = window.into_canvas();
    // SAFETY: plain FFI call on a live renderer.
    unsafe { sdl3::sys::render::SDL_SetRenderVSync(canvas.raw(), 1) };
    let creator = canvas.texture_creator();
    let mut renderer = SceneRenderer::new(&creator, bank, scene)?;
    let map = (scene.backdrop.width, scene.backdrop.height);
    let focus = args.at.unwrap_or_else(|| {
        let f = scene.default_focus();
        (f.0 as f32, f.1 as f32)
    });
    let mut cam = Camera::centered_on(focus, canvas.output_size()?, args.zoom);
    let mut opts = DrawOptions { overlay: args.overlay, labels: false };
    let mut events = sdl.event_pump()?;
    let start = Instant::now();
    let mut last = Instant::now();
    let mut anim_time = args.time;
    let mut paused = false;
    let mut dragging = false;
    let mut title_tick = u64::MAX;
    let mut sel = Selection::default();
    // Order armed by G/H/J (keyset1 Action 1..3), carried out on the next left click on a character.
    let mut armed: Option<rhviewer::actions::Order> = None;
    let keyboard = sdl.keyboard();
    let mut clicks = ClickTracker::default();
    let mut sim_tick = (anim_time / TICK_SECONDS) as u64;
    let mut show_graph = args.graph;
    let mut script_focus = None;
    let text = load_text(gd, scene);
    let mut text_renderer = TextRenderer::new(&creator);
    let mut audio = start_audio(&sdl, gd, scene);
    'main: loop {
        let view = canvas.output_size()?;
        for ev in events.poll_iter() {
            match ev {
                Event::Quit { .. } | Event::KeyDown { keycode: Some(Keycode::Escape), .. } => break 'main,
                // Keyset1 (Data/Configuration/keyset1.cfg, DirectInput scan codes = physical keys):
                // DIK 2..6 select hero 1..5, DIK 0x10 (Q) select all, DIK 0x20 (D) unselect all.
                Event::KeyDown { scancode: Some(sc), repeat: false, keymod, .. }
                    if hero_key(sc).is_some() || matches!(sc, Scancode::Q | Scancode::D) =>
                {
                    let heroes = scene.heroes();
                    let add = keymod.intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD);
                    match sc {
                        Scancode::Q => sel.heroes = heroes,
                        Scancode::D => sel.heroes.clear(),
                        _ => {
                            if let Some(&h) = hero_key(sc).and_then(|i| heroes.get(i)) {
                                sel.pick(h, add);
                            }
                        }
                    }
                }
                // Keyset1: DIK 0x2e (C) crouch down, 0x1f (S) get up, 0x22/0x23/0x24 (G/H/J) action 1..3.
                // Shift+G keeps the pathfinder-graph toggle.
                Event::KeyDown { scancode: Some(sc), repeat: false, keymod, .. }
                    if matches!(sc, Scancode::C | Scancode::S | Scancode::H | Scancode::J)
                        || (sc == Scancode::G
                            && !keymod.intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD)) =>
                {
                    if matches!(sc, Scancode::C | Scancode::S) {
                        for &h in &sel.heroes {
                            if let Err(e) = scene.order_crouch(h, sc == Scancode::C) {
                                eprintln!("{}: {e}", scene.sprites[h].label);
                            }
                        }
                    } else {
                        let slot = match sc {
                            Scancode::G => 0,
                            Scancode::H => 1,
                            _ => 2,
                        };
                        armed = sel.heroes.first().and_then(|&h| scene.slot_order(h, slot));
                        match armed {
                            Some(o) => eprintln!("action {}: {o:?} — click a character", slot + 1),
                            None => eprintln!("action {} is not implemented for this hero", slot + 1),
                        }
                    }
                }
                Event::KeyDown { keycode: Some(k), repeat: false, .. } => match k {
                    Keycode::F1 => opts.overlay = !opts.overlay,
                    Keycode::G => show_graph = !show_graph,
                    Keycode::L => opts.labels = !opts.labels,
                    Keycode::O => renderer.outlines = !renderer.outlines,
                    Keycode::M => renderer.occlusion = !renderer.occlusion,
                    Keycode::N => renderer.lighting = !renderer.lighting,
                    Keycode::Space => paused = !paused,
                    Keycode::Return | Keycode::KpEnter => {
                        if let Some(rt) = script.as_mut() {
                            rt.close_popup();
                        }
                    }
                    Keycode::Plus | Keycode::Equals | Keycode::KpPlus => zoom_at(&mut cam, view, None, 2.0),
                    Keycode::Minus | Keycode::KpMinus => zoom_at(&mut cam, view, None, 0.5),
                    Keycode::_0 => {
                        let f = 1.0 / cam.zoom;
                        zoom_at(&mut cam, view, None, f)
                    }
                    _ => {}
                },
                Event::MouseButtonDown { mouse_btn: MouseButton::Left, x, y, .. } => sel.press = Some((x, y, x, y)),
                Event::MouseMotion { x, y, .. } if sel.press.is_some() => {
                    if let Some(p) = sel.press.as_mut() {
                        (p.2, p.3) = (x, y);
                    }
                }
                Event::MouseButtonUp { mouse_btn: MouseButton::Left, x, y, .. } => {
                    let tick = (anim_time / TICK_SECONDS) as u64;
                    let add = keyboard.mod_state().intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD);
                    let Some((x0, y0, _, _)) = sel.press.take() else { continue };
                    let to_map = |sx: f32, sy: f32| (cam.x + sx / cam.zoom, cam.y + sy / cam.zoom);
                    if (x - x0).abs() > 4.0 || (y - y0).abs() > 4.0 {
                        // Box selection by feet position.
                        let (a, b) = (to_map(x0.min(x), y0.min(y)), to_map(x0.max(x), y0.max(y)));
                        let inside: Vec<usize> = scene
                            .heroes()
                            .into_iter()
                            .filter(|&i| {
                                let f = scene.sprites[i].pos;
                                (a.0..=b.0).contains(&(f.0 as f32)) && (a.1..=b.1).contains(&(f.1 as f32))
                            })
                            .collect();
                        if !add {
                            sel.heroes.clear();
                        }
                        for i in inside {
                            if !sel.heroes.contains(&i) {
                                sel.heroes.push(i);
                            }
                        }
                    } else if let (Some(order), Some(&h), Some(v)) = (armed, sel.heroes.first(), scene.npc_at(to_map(x, y), tick)) {
                        armed = None;
                        if let Err(e) = scene.order_action(h, order, v) {
                            eprintln!("{order:?}: {e}");
                        }
                    } else if let Some(h) = scene.hero_at(to_map(x, y), tick) {
                        sel.pick(h, add);
                    } else if !sel.heroes.is_empty() {
                        let run = clicks.click(start.elapsed().as_millis() as u64, x, y);
                        if scene.order_move(&sel.heroes, to_map(x, y), run) == 0 {
                            eprintln!("no path to {:?}", to_map(x, y));
                        }
                    }
                }
                Event::MouseButtonDown { mouse_btn: MouseButton::Right | MouseButton::Middle, x, y, .. } => {
                    dragging = true;
                    sel.pan_from = Some((x, y));
                }
                Event::MouseButtonUp { mouse_btn: MouseButton::Right | MouseButton::Middle, x, y, .. } => {
                    dragging = false;
                    // A right click without dragging: context action on the character under the cursor
                    // (punch / pick up a body; Shift: tie up), else put a carried body down, else stop
                    // **[inf: mapping of the original cursor modes]**.
                    if sel.pan_from.take().is_some_and(|(px, py)| (px - x).abs() <= 4.0 && (py - y).abs() <= 4.0) {
                        let who = sel.heroes.clone();
                        let p = (cam.x + x / cam.zoom, cam.y + y / cam.zoom);
                        let tick = (anim_time / TICK_SECONDS) as u64;
                        let shift = keyboard.mod_state().intersects(sdl3::keyboard::Mod::LSHIFTMOD | sdl3::keyboard::Mod::RSHIFTMOD);
                        armed = None;
                        let carrying = |h: usize| scene.actions.heroes.get(&h).is_some_and(|x| x.carrying.is_some());
                        match (who.first().copied(), scene.npc_at(p, tick)) {
                            (Some(h), Some(v)) => {
                                if let Err(e) = scene.order_context(h, v, shift) {
                                    eprintln!("{}: {e}", scene.sprites[h].label);
                                }
                            }
                            (Some(h), None) if carrying(h) => {
                                let _ = scene.order_drop(h);
                            }
                            _ => {
                                scene.cancel_actions(&who);
                                scene.order_stop(&who);
                            }
                        }
                    }
                }
                Event::MouseMotion { xrel, yrel, .. } if dragging => {
                    cam.x -= xrel / cam.zoom;
                    cam.y -= yrel / cam.zoom;
                }
                Event::MouseWheel { y, mouse_x, mouse_y, .. } if y != 0.0 => {
                    zoom_at(&mut cam, view, Some((mouse_x, mouse_y)), if y > 0.0 { 2.0 } else { 0.5 })
                }
                _ => {}
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32();
        last = now;
        if !paused {
            anim_time += dt as f64;
        }
        let ks = events.keyboard_state();
        let fast = if ks.is_scancode_pressed(Scancode::LShift) || ks.is_scancode_pressed(Scancode::RShift) { 3.0 } else { 1.0 };
        let step = 700.0 * fast * dt / cam.zoom;
        let held = |a: Scancode, b: Scancode| ks.is_scancode_pressed(a) || ks.is_scancode_pressed(b);
        if held(Scancode::Left, Scancode::Kp4) {
            cam.x -= step;
        }
        if held(Scancode::Right, Scancode::Kp6) {
            cam.x += step;
        }
        if held(Scancode::Up, Scancode::Kp8) {
            cam.y -= step;
        }
        if held(Scancode::Down, Scancode::Kp2) {
            cam.y += step;
        }
        cam.clamp(map, view);
        let tick = (anim_time / TICK_SECONDS) as u64;
        // Ordered movement runs at the game rate: one step per 40 ms tick.
        while sim_tick < tick {
            sim_tick += 1;
            scene.step(sim_tick);
        }
        run_script(script.as_mut(), scene, tick);
        // Follow the script camera (jumps / scrolls) when it moves.
        let focus = script.as_ref().and_then(|rt| rt.camera_focus());
        if let Some(f) = focus
            && focus != script_focus
        {
            cam = Camera::centered_on(f, view, cam.zoom);
            cam.clamp(map, view);
        }
        script_focus = focus;
        renderer.draw(&mut canvas, scene, &cam, tick, opts)?;
        draw_orders(&mut canvas, scene, &cam, &sel, opts.overlay, show_graph, &[])?;
        if let Some(id) = script.as_ref().and_then(|rt| rt.popup())
            && let Some(text) = text.as_ref()
        {
            script_popups(id).draw(&mut canvas, &mut text_renderer, text)?;
        }
        if let Some(a) = audio.as_mut() {
            a.update(cam.center(view), tick);
        }
        canvas.present();
        let secs = start.elapsed().as_secs();
        if secs != title_tick {
            title_tick = secs;
            let c = cam.center(view);
            let popup = match script.as_ref().and_then(|rt| rt.popup()) {
                Some(t) => format!(" — popup {t} (Enter)"),
                None => String::new(),
            };
            let title = format!(
                "rhviewer — {} ({}) — centre {:.0},{:.0} zoom {}{}{popup} — F1 overlay",
                scene.mission_name,
                scene.mission.level,
                c.0,
                c.1,
                cam.zoom,
                if paused { " [paused]" } else { "" }
            );
            let _ = canvas.window().set_title(&title);
        }
    }
    Ok(())
}

/// Multiply zoom by `factor` (clamped to 1/4..8), keeping the map point under `anchor` (screen) fixed.
fn zoom_at(cam: &mut Camera, view: (u32, u32), anchor: Option<(f32, f32)>, factor: f32) {
    let (ax, ay) = anchor.unwrap_or((view.0 as f32 / 2.0, view.1 as f32 / 2.0));
    let (mx, my) = (cam.x + ax / cam.zoom, cam.y + ay / cam.zoom);
    cam.zoom = (cam.zoom * factor).clamp(0.25, 8.0);
    cam.x = mx - ax / cam.zoom;
    cam.y = my - ay / cam.zoom;
}

/// Hero selection and mouse gesture state (window mode, workstream M).
#[derive(Default)]
struct Selection {
    heroes: Vec<usize>,
    /// Left button press (x0, y0) and current (x, y), screen pixels.
    press: Option<(f32, f32, f32, f32)>,
    /// Right/middle press position (pan vs click).
    pan_from: Option<(f32, f32)>,
}

impl Selection {
    /// Select hero `h`; with `add`, toggle it in the current selection.
    fn pick(&mut self, h: usize, add: bool) {
        if !add {
            self.heroes = vec![h];
        } else if let Some(i) = self.heroes.iter().position(|&x| x == h) {
            self.heroes.remove(i);
        } else {
            self.heroes.push(h);
        }
    }
}

/// Keyset1 hero keys: DIK 2..6 = top-row 1..5.
fn hero_key(sc: Scancode) -> Option<usize> {
    [Scancode::_1, Scancode::_2, Scancode::_3, Scancode::_4, Scancode::_5].iter().position(|&k| k == sc)
}

/// Selection marks, drag box and hero paths; with `links` doors (cyan), lifts (magenta) and jumps
/// (orange); with `graph` the pathfinder corner graph and switchable holes (pink). `planned` = extra
/// polylines (the full planned path in screenshots).
fn draw_orders<T: sdl3::render::RenderTarget>(
    canvas: &mut Canvas<T>,
    scene: &Scene,
    cam: &Camera,
    sel: &Selection,
    links: bool,
    graph: bool,
    planned: &[Vec<(f32, f32)>],
) -> Result<()> {
    use rhviewer::nav::LinkKind;
    use sdl3::pixels::Color;
    use sdl3::render::{BlendMode, FPoint, FRect};
    let pt = |p: (f32, f32)| cam.to_screen(p.0, p.1);
    let line = |canvas: &mut Canvas<T>, a: (f32, f32), b: (f32, f32)| canvas.draw_line(pt(a), pt(b));
    let Some(nav) = scene.nav.as_ref() else { return Ok(()) };
    canvas.set_blend_mode(BlendMode::None);
    if graph {
        for a in &nav.areas {
            canvas.set_draw_color(Color::RGB(70, 90, 140));
            for (u, v) in a.adj.iter().enumerate() {
                for &(w, _) in v.iter().filter(|&&(w, _)| w as usize > u) {
                    line(canvas, a.waypoints[u], a.waypoints[w as usize])?;
                }
            }
            canvas.set_draw_color(Color::RGB(150, 190, 255));
            for &w in &a.waypoints {
                let p = pt(w);
                canvas.fill_rect(FRect::new(p.x - 1.0, p.y - 1.0, 3.0, 3.0))?;
            }
            canvas.set_draw_color(Color::RGB(255, 120, 200));
            for (_, h) in &a.switch_holes {
                for i in 0..h.len() {
                    line(canvas, h[i], h[(i + 1) % h.len()])?;
                }
            }
        }
    }
    if links || graph {
        for l in &nav.links {
            canvas.set_draw_color(match l.kind {
                LinkKind::Door | LinkKind::BuildingDoor => Color::RGB(0, 230, 255),
                LinkKind::Lift { .. } => Color::RGB(255, 0, 255),
                LinkKind::Jump { .. } => Color::RGB(255, 160, 0),
            });
            line(canvas, l.a.pos, l.b.pos)?;
            let p = pt(l.b.pos);
            canvas.fill_rect(FRect::new(p.x - 2.0, p.y - 2.0, 4.0, 4.0))?;
        }
    }
    // Planned (full) paths, then each hero's remaining path.
    canvas.set_draw_color(Color::RGB(255, 255, 0));
    for p in planned {
        for w in p.windows(2) {
            line(canvas, w[0], w[1])?;
        }
        for &q in p {
            let s = pt(q);
            canvas.fill_rect(FRect::new(s.x - 2.0, s.y - 2.0, 5.0, 5.0))?;
        }
    }
    canvas.set_draw_color(Color::RGB(80, 255, 80));
    for s in &scene.sprites {
        let Some(m) = s.motion.as_deref() else { continue };
        let rest = m.remaining_path();
        for w in rest.windows(2) {
            line(canvas, w[0], w[1])?;
        }
        if let Some(&end) = rest.last() {
            let e = pt(end);
            canvas.draw_rect(FRect::new(e.x - 3.0, e.y - 3.0, 7.0, 7.0))?;
        }
    }
    // Selection: ellipse under the feet.
    for &i in &sel.heroes {
        let f = scene.sprites[i].pos;
        let c = pt((f.0 as f32, f.1 as f32));
        let (rx, ry) = (14.0 * cam.zoom, 7.0 * cam.zoom);
        let pts: Vec<FPoint> = (0..=24)
            .map(|k| {
                let a = k as f32 / 24.0 * std::f32::consts::TAU;
                FPoint::new(c.x + rx * a.cos(), c.y + ry * a.sin())
            })
            .collect();
        canvas.draw_lines(pts.as_slice())?;
    }
    if let Some((x0, y0, x1, y1)) = sel.press
        && ((x1 - x0).abs() > 4.0 || (y1 - y0).abs() > 4.0)
    {
        canvas.draw_rect(FRect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()))?;
    }
    Ok(())
}

/// Text system for script popups; `.red` hint indices resolve through the mission's briefing.
fn load_text(gd: &Gd, scene: &Scene) -> Option<TextSystem> {
    match TextSystem::load(gd) {
        Ok(mut t) => {
            t.set_mission(&scene.mission_name);
            Some(t)
        }
        Err(e) => {
            eprintln!("warning: text system: {e:#}");
            None
        }
    }
}

/// The script popup on screen as a one-entry overlay (it stays until closed with Enter).
fn script_popups(id: i32) -> Popups {
    let mut p = Popups::new();
    p.push(id.max(0) as u32, None, u64::MAX);
    p
}

/// Level ambients (LOUD) and music; audio problems only warn.
fn start_audio(sdl: &sdl3::Sdl, gd: &Gd, scene: &Scene) -> Option<rhviewer::audio::Audio> {
    let run = || -> Result<rhviewer::audio::Audio> {
        let mut a = rhviewer::audio::Audio::with_sdl(sdl, gd)?;
        if let Some(raw) = scene.level.raw_chunk("LOUD") {
            let loud = rhviewer::formats::loud::parse_loud_chunk(raw)?;
            a.set_level_sources_for_mode(&loud, scene.mission.mode);
        }
        if let Some(track) = rhviewer::audio::level_music_name(&scene.mission.level, scene.mission.mode) {
            a.play_music(track)?;
        }
        Ok(a)
    };
    run().map_err(|e| eprintln!("warning: audio disabled: {e:#}")).ok()
}
