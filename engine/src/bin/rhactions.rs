//! Screenshots of hero actions (workstream Q, `notes/actions.md`): crouch, bow and arrow, punch /
//! knock-out, carry and tie, rendered offscreen from a scripted scenario.
//!
//! `rhactions OUT_DIR [--data DIR] [--mission M] [--zoom Z] [--soldiers A,B]` (A = archery target,
//! B = knocked out, carried and tied; indices among the mission's enemy soldiers)

use anyhow::{Context, Result};
use rhviewer::actions::{Order, ids};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::formats::actors::ActorKind;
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
    let (mut data, mut mission, mut zoom) = (PathBuf::from("../game"), "H04_Lei_VL".to_string(), 2.0f32);
    let mut pick = (0usize, 5usize);
    let mut out = None;
    while let Some(a) = args.next() {
        let mut val = || args.next().context("missing value");
        match a.as_str() {
            "--data" => data = val()?.into(),
            "--mission" => mission = val()?,
            "--zoom" => zoom = val()?.parse()?,
            "--soldiers" => {
                let v = val()?;
                let (a, b) = v.split_once(',').context("--soldiers A,B")?;
                pick = (a.parse()?, b.parse()?);
            }
            _ => out = Some(PathBuf::from(a)),
        }
    }
    let out = out.context("usage: rhactions OUT_DIR [--data DIR] [--mission M] [--zoom Z] [--soldiers A,B]")?;
    std::fs::create_dir_all(&out)?;
    let gd = GameData::new(data)?;
    let bank = SpriteBank::open_game(&gd)?;
    let mut s = Scene::load(&gd, &mission)?;
    s.ai.enabled = false;
    let robin = hero(&s, "RobinHood");
    let john = hero(&s, "LittleJohn");
    let soldiers = soldiers(&s);
    let (a, b) = (soldiers[pick.0], soldiers[pick.1]);
    eprintln!("{} enemy soldiers; target A {} at {:?}, B {} at {:?}", soldiers.len(), s.sprites[a].label, s.feet_of(a), s.sprites[b].label, s.feet_of(b));
    let mut t = 1u64;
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
    let step = |s: &mut Scene, t: &mut u64, n: u64| {
        for _ in 0..n {
            *t += 1;
            s.step(*t);
        }
    };

    // 1. Robin crouches 200 px from soldier A, then shoots him (crouched shot 94).
    place_near(&mut s, robin, a, 200.0);
    s.order_crouch(robin, true).map_err(anyhow::Error::msg)?;
    step(&mut s, &mut t, 20);
    let mid = |s: &Scene| {
        let (p, q) = (s.feet_of(robin), s.feet_of(a));
        ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0)
    };
    shot(&s, t, "01_robin_crouched", mid(&s))?;
    s.order_action(robin, Order::Shoot, a).map_err(anyhow::Error::msg)?;
    let mut flying = 0;
    for _ in 0..80 {
        step(&mut s, &mut t, 1);
        let arrow = s.sprites.iter().any(|x| x.label == "arrow" && !x.hidden);
        if arrow {
            flying += 1;
            if flying == 4 {
                shot(&s, t, "02_arrow_in_flight", mid(&s))?;
            }
        } else if flying > 0 {
            break;
        }
    }
    step(&mut s, &mut t, 3);
    shot(&s, t, "03_arrow_hit", mid(&s))?;
    report(&mut s, "shot");

    // 2. Little John knocks out soldier B.
    place_near(&mut s, john, b, 22.0);
    s.order_action(john, Order::Punch, b).map_err(anyhow::Error::msg)?;
    for k in 0..40 {
        step(&mut s, &mut t, 1);
        if s.sprites[john].anim == ids::PUNCH && k == 6 {
            shot(&s, t, "04_john_punch", s.feet_of(b))?;
        }
    }
    shot(&s, t, "05_soldier_knocked_out", s.feet_of(b))?;
    report(&mut s, "punch");

    // 3. Robin stands up; Little John (skill 25: only he and MerryManC may take a body,
    //    `0x483500`) picks the body up, walks with it and drops it; Tuck (skill 27, `0x48c243`) ties it up.
    s.order_crouch(robin, false).map_err(anyhow::Error::msg)?;
    step(&mut s, &mut t, 10);
    place_near(&mut s, john, b, -24.0);
    s.order_action(john, Order::Carry, b).map_err(anyhow::Error::msg)?;
    step(&mut s, &mut t, 26);
    shot(&s, t, "06_john_lifts_body", s.feet_of(b))?;
    step(&mut s, &mut t, 10);
    let p = s.feet_of(john);
    if s.order_move(&[john], (p.0 - 70.0, p.1 + 20.0), false) == 0 {
        s.order_move(&[john], (p.0 + 70.0, p.1 - 20.0), false);
    }
    step(&mut s, &mut t, 30);
    shot(&s, t, "07_john_carries_body", s.feet_of(john))?;
    step(&mut s, &mut t, 80);
    s.order_drop(john).map_err(anyhow::Error::msg)?;
    step(&mut s, &mut t, 20);
    shot(&s, t, "08_body_dropped", s.feet_of(b))?;
    let tuck = hero(&s, "Friar Tuck");
    place_near(&mut s, tuck, b, 24.0);
    s.order_action(tuck, Order::Tie, b).map_err(anyhow::Error::msg)?;
    step(&mut s, &mut t, 24);
    shot(&s, t, "09_tuck_ties_body", s.feet_of(b))?;
    step(&mut s, &mut t, 40);
    report(&mut s, "carry/tie");
    Ok(())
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
