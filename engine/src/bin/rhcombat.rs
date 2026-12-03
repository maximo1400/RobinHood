//! Screenshots of sword fights, a guard finding a body, and a crossbowman shooting (workstream U,
//! `notes/actions.md` §6, `notes/ai.md`), rendered offscreen with the AI on.
//!
//! `rhcombat OUT_DIR [--data DIR] [--mission M] [--zoom Z]`

use anyhow::{Context, Result};
use rhviewer::actions::{ActionEvent, Hit, Order};
use rhviewer::ai::sub;
use rhviewer::formats::actors::ActorKind;
use rhviewer::formats::bank::SpriteBank;
use rhviewer::gamedata::GameData;
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use sdl3::pixels::PixelFormat;
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::{Path, PathBuf};

const SIZE: (u32, u32) = (640, 400);

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut data, mut mission, mut zoom) = (PathBuf::from("../game"), "H02_Not_EC".to_string(), 2.0f32);
    let mut out = None;
    while let Some(a) = args.next() {
        let mut val = || args.next().context("missing value");
        match a.as_str() {
            "--data" => data = val()?.into(),
            "--mission" => mission = val()?,
            "--zoom" => zoom = val()?.parse()?,
            _ => out = Some(PathBuf::from(a)),
        }
    }
    let out = out.context("usage: rhcombat OUT_DIR [--data DIR] [--mission M] [--zoom Z]")?;
    std::fs::create_dir_all(&out)?;
    let gd = GameData::new(data)?;
    let bank = SpriteBank::open_game(&gd)?;
    let shot = |s: &Scene, t: u64, name: &str, focus: (f32, f32)| -> Result<()> {
        let cam = Camera::centered_on((focus.0, focus.1 - 40.0), SIZE, zoom);
        let surface = Surface::new(SIZE.0, SIZE.1, PixelFormat::RGBA32)?;
        let mut canvas = Canvas::from_surface(surface)?;
        let creator = canvas.texture_creator();
        let mut r = SceneRenderer::new(&creator, &bank, s)?;
        r.draw(&mut canvas, s, &cam, t, DrawOptions::default())?;
        let px = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
        write_png(&out.join(format!("{name}.png")), &px)
    };

    // 1. Sword fight: an alerted soldier attacks Robin, Robin answers with the sword.
    let mut s = Scene::load(&gd, &mission)?;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let robin = hero(&s, "RobinHood");
    let v = soldiers(&s)[2];
    place_near(&mut s, robin, v, 45.0);
    let g = s.ai.npc_of(v).context("soldier without AI")?;
    let hp = s.feet_of(robin);
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.target, n.main, n.sub, n.lost, n.last_seen) = (false, 0, Some(robin), 4, sub::RUNNING_TO_ENEMY, 0, hp);
    let mut t = 1u64;
    let (mut n_soldier, mut n_robin, mut hit_shot) = (0, 0, false);
    for _ in 0..1500 {
        t += 1;
        s.step(t);
        let mid = mid(s.feet_of(robin), s.feet_of(v));
        for e in s.drain_action_events() {
            eprintln!("  [fight] {e:?}");
            if let ActionEvent::Strike { by, .. } = e {
                if by == v {
                    n_soldier += 1;
                } else {
                    n_robin += 1;
                }
            }
            if !hit_shot && matches!(e, ActionEvent::Hit { target, .. } if target == v) {
                hit_shot = true;
                shot(&s, t, "combat_03_soldier_hit", mid)?;
            }
        }
        if n_soldier == 1 && s.npc_action(v).is_some() && !out.join("combat_01_soldier_strikes.png").exists() {
            shot(&s, t, "combat_01_soldier_strikes", mid)?;
        }
        if n_robin == 0 && s.actions.heroes[&robin].action().is_some() && !out.join("combat_02_robin_strikes.png").exists() {
            shot(&s, t, "combat_02_robin_strikes", mid)?;
        }
        if s.is_down(robin) || s.is_down(v) {
            for _ in 0..30 {
                t += 1;
                s.step(t);
            }
            shot(&s, t, "combat_04_fight_over", mid)?;
            break;
        }
        if n_soldier > 0 && !s.actions.heroes[&robin].busy() && s.can_order(robin, Order::Sword, v).is_ok() {
            s.order_action(robin, Order::Sword, v).ok();
        }
    }
    eprintln!("fight: robin {:?} hp, soldier {:?} hp", s.actions.heroes[&robin].health, s.actions.npcs[&v].health);

    // 2. A guard finds a knocked-out comrade, kneels, wakes him and raises the alarm.
    let mut s = Scene::load(&gd, &mission)?;
    s.ai.prisms.clear();
    s.ai.area_prism.clear();
    let (body, guard) = (soldiers(&s)[3], soldiers(&s)[4]);
    s.on_npc_hit(body, None, Hit { health: 0, ko: 1000 });
    place_near(&mut s, guard, body, 120.0);
    let bp = s.feet_of(body);
    let gp = s.feet_of(guard);
    let g = s.ai.npc_of(guard).context("guard without AI")?;
    s.sprites[guard].motion.as_deref_mut().unwrap().dir = rhviewer::anim::dir_from_vector(bp.0 - gp.0, 0.0);
    let n = &mut s.ai.npcs[g];
    (n.locked, n.locks, n.sub, n.main, n.posted, n.until) = (false, 0, sub::ONPOST, 1, true, u64::MAX);
    let mut t = 1u64;
    let mut done = (false, false);
    for _ in 0..600 {
        t += 1;
        s.step(t);
        report(&mut s, "body");
        let sb = s.ai.npcs[g].sub;
        if sb == sub::SEEKING_BODY && !done.0 {
            done.0 = true;
            shot(&s, t, "combat_05_guard_runs_to_body", mid(bp, s.feet_of(guard)))?;
        }
        if s.sprites[guard].anim == rhviewer::actions::ids::KNEELING && !done.1 {
            done.1 = true;
            shot(&s, t, "combat_06_guard_wakes_body", bp)?;
        }
        if done.1 && s.ai.npcs[g].sub == sub::SEEKPOINT_WATCHING {
            shot(&s, t, "combat_07_alarm_search", bp)?;
            break;
        }
    }

    // 3. A crossbowman shoots at a hero.
    let dir = gd.find(&["DATA", "Levels"]).context("Levels")?;
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".rhm").map(str::to_string))
        .collect();
    names.sort();
    for m in names {
        let Ok(mut s) = Scene::load(&gd, &m) else { continue };
        let Some(g) = (0..s.ai.npcs.len()).find(|&i| {
            let n = &s.ai.npcs[i];
            let sp = &s.sprites[n.sprite];
            !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.actors[n.actor].rhs.as_deref().is_some_and(|r| r.to_ascii_lowercase().starts_with("crossbow"))
        }) else {
            continue;
        };
        let Some(&h) = s.heroes().first() else { continue };
        eprintln!("crossbowman in {m}");
        s.ai.prisms.clear();
        s.ai.area_prism.clear();
        let cb = s.ai.npcs[g].sprite;
        place_near(&mut s, h, cb, 200.0);
        let hp = s.feet_of(h);
        let n = &mut s.ai.npcs[g];
        (n.locked, n.locks, n.target, n.main, n.sub, n.lost, n.last_seen) = (false, 0, Some(h), 4, sub::RUNNING_TO_ENEMY, 0, hp);
        let mut t = 1u64;
        let mut shots = 0;
        for _ in 0..300 {
            t += 1;
            s.step(t);
            let ev = s.drain_action_events();
            for e in &ev {
                eprintln!("  [crossbow] {e:?}");
            }
            let focus = mid(s.feet_of(cb), s.feet_of(h));
            if ev.iter().any(|e| matches!(e, ActionEvent::ArrowShot { .. })) && shots == 0 {
                shots = 1;
                t += 1;
                s.step(t);
                shot(&s, t, "combat_08_crossbow_shot", focus)?;
            }
            if ev.iter().any(|e| matches!(e, ActionEvent::Hit { target, .. } if *target == h)) {
                shot(&s, t, "combat_09_hero_hit_by_bolt", focus)?;
                break;
            }
        }
        break;
    }
    Ok(())
}

fn mid(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

fn report(s: &mut Scene, what: &str) {
    for e in s.drain_action_events() {
        eprintln!("  [{what}] {e:?}");
    }
}

fn hero(s: &Scene, stem: &str) -> usize {
    let mut v: Vec<usize> = s.actions.heroes.keys().copied().filter(|&h| s.sprites[h].label.starts_with(stem)).collect();
    v.sort_unstable();
    v[0]
}

fn soldiers(s: &Scene) -> Vec<usize> {
    let mut v: Vec<usize> = s
        .actions
        .npcs
        .keys()
        .copied()
        .filter(|&i| {
            let sp = &s.sprites[i];
            !sp.hidden
                && sp.motion.as_deref().is_some_and(|m| m.area.is_some())
                && s.actors.iter().any(|a| a.kind == ActorKind::Soldier && !a.ally && (a.x as i32, a.y as i32) == sp.pos)
        })
        .collect();
    v.sort_unstable();
    v
}

/// Put hero `h` `dx` ground pixels to the right of sprite `t`, on its walk area.
fn place_near(s: &mut Scene, h: usize, t: usize, dx: f32) {
    let tp = s.feet_of(t);
    let (area, layer) = s.sprites[t].motion.as_deref().map_or((None, 0), |m| (m.area, m.layer));
    let sp = &mut s.sprites[h];
    let a = sp.object().anchor;
    if let Some(m) = sp.motion.as_deref_mut() {
        m.pos = (tp.0 + dx, tp.1);
        m.area = area;
        m.layer = layer;
        sp.pos = m.feet();
        sp.origin = (sp.pos.0 - a.0 as i32, sp.pos.1 - a.1 as i32);
        sp.sort_y = sp.pos.1;
    }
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
