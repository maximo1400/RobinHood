//! Helpers of the scripted screenshot tools (`rhactions`, `rhcombat`).

#[path = "png.rs"]
mod png;

use anyhow::Result;
use rhviewer::formats::actors::ActorKind;
use rhviewer::formats::bank::SpriteBank;
use rhviewer::render::{Camera, DrawOptions, SceneRenderer};
use rhviewer::scene::Scene;
use sdl3::pixels::PixelFormat;
use sdl3::render::Canvas;
use sdl3::surface::Surface;
use std::path::Path;

const SIZE: (u32, u32) = (640, 400);

/// Render the view centred 40 px above `focus` at tick `t` into `path`.
pub fn screenshot(bank: &SpriteBank, s: &Scene, t: u64, focus: (f32, f32), zoom: f32, path: &Path) -> Result<()> {
    let cam = Camera::centered_on((focus.0, focus.1 - 40.0), SIZE, zoom);
    let surface = Surface::new(SIZE.0, SIZE.1, PixelFormat::RGBA32)?;
    let mut canvas = Canvas::from_surface(surface)?;
    let creator = canvas.texture_creator();
    let mut r = SceneRenderer::new(&creator, bank, s)?;
    r.draw(&mut canvas, s, &cam, t, DrawOptions::default())?;
    let px = canvas.read_pixels(None)?.convert_format(PixelFormat::RGBA32)?;
    png::write_png(path, &px)
}

pub fn report(s: &mut Scene, what: &str) {
    for e in s.drain_action_events() {
        eprintln!("  [{what}] {e:?}");
    }
}

pub fn hero(s: &Scene, stem: &str) -> usize {
    let heroes = s.actions.heroes.keys().copied().filter(|&h| s.sprites[h].label.starts_with(stem));
    heroes.min().expect("hero on the map")
}

/// The visible enemy soldiers that stand on a walk area, in sprite order.
pub fn soldiers(s: &Scene) -> Vec<usize> {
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
pub fn place_near(s: &mut Scene, h: usize, t: usize, dx: f32) {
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
