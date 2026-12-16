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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use crate::text::TextSystem;

    #[test]
    fn repositions_cached_lines_and_bounds_changing_labels() {
        let Some(gd) = test_game_data() else { return };
        let sys = TextSystem::load(&gd).unwrap();
        let font = sys.font("PopupScroll");
        let mut runs = Runs::default();
        let text = "Robin Hood";
        let line = runs.line(font, text, 4, 7);
        assert_eq!(line.advance, font.measure_line(text));
        assert_eq!(line.vertices.len(), 9 * 6);
        let original = line.vertices.clone();
        let moved = runs.line(font, text, -3, 20);
        for (a, b) in original.iter().zip(&moved.vertices) {
            assert_eq!(b.position, FPoint::new(a.position.x - 7.0, a.position.y + 13.0));
            assert_eq!(a.tex_coord, b.tex_coord);
        }
        for i in 0..300 {
            runs.line(font, &format!("Money: {i}"), 0, 0);
        }
        assert!(runs.lines.len() <= 128);
    }
}
