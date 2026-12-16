//! Reuse the existing BFN atlas. Keep quad order even for glyphs with negative bearings.
use crate::formats::bfn::BitmapFont;
use sdl3::pixels::FColor;
use sdl3::render::{FPoint, Vertex};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Runs {
    lines: HashMap<String, Run>,
    vertices: usize,
}

pub(super) struct Run {
    pub vertices: Vec<Vertex>,
    pub advance: i32,
    origin: (i32, i32),
}

impl Runs {
    pub fn line(&mut self, font: &BitmapFont, text: &str, x: i32, y: i32) -> &Run {
        // Bound changing strings (counters, console, etc.) per atlas.
        if !self.lines.contains_key(text) {
            if self.lines.len() >= 128 || self.vertices >= 16_384 {
                self.lines.clear();
                self.vertices = 0;
            }
            let mut vertices = Vec::with_capacity(text.len() * 6);
            let mut pen = x;
            for ch in text.chars() {
                let Some(g) = font.glyph(ch) else { continue };
                if ch != ' ' && g.width > 0 {
                    let left = pen + g.pre;
                    let vertex = |dx: u32, dy: u32| Vertex {
                        position: FPoint::new((left + dx as i32) as f32, (y + dy as i32) as f32),
                        color: FColor::WHITE,
                        tex_coord: FPoint::new((g.x + dx) as f32 / font.strip_width as f32, dy as f32 / font.height as f32),
                    };
                    let (a, b) = (vertex(0, 0), vertex(g.width, 0));
                    let (c, d) = (vertex(g.width, font.height), vertex(0, font.height));
                    vertices.extend([a, b, c, a, c, d]);
                }
                pen += font.advance_of(g);
            }
            self.vertices += vertices.len();
            self.lines.insert(text.to_owned(), Run { vertices, advance: pen - x, origin: (x, y) });
        }
        let run = self.lines.get_mut(text).unwrap();
        if run.origin != (x, y) {
            for v in &mut run.vertices {
                v.position.x += (x - run.origin.0) as f32;
                v.position.y += (y - run.origin.1) as f32;
            }
            run.origin = (x, y);
        }
        run
    }
}
