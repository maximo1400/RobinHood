//! New lettering for the original's bitmap fonts **[eng]** (Options → *Remade textures*): outline typefaces drawn
//! at the very size they are shown, instead of enlarged 18-pixel bitmaps. Each takes the place, height, average
//! width and colours of the font it stands for, all measured from that font, so layouts keep working.
//! The typefaces are under the SIL Open Font License (`art/remade/fonts`).

use crate::formats::bfn::{BitmapFont, Glyph};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use std::collections::HashMap;
use std::sync::Arc;

/// A dark, broken hand like the original's.
const HAND: &[u8] = include_bytes!("../../art/remade/fonts/NewRocker-Regular.ttf");
/// Blackletter for titles.
const TITLE: &[u8] = include_bytes!("../../art/remade/fonts/PirataOne-Regular.ttf");

#[derive(Debug, Clone, Copy)]
enum Edge {
    None,
    /// A dark rim, for text over pictures: how far it reaches, in original pixels.
    Halo(f32),
}

#[derive(Debug, Clone, Copy)]
struct Style {
    face: &'static [u8],
    /// Pixels added on every side of a stroke, at the original's size.
    weight: f32,
    edge: Edge,
    /// Height of its capitals against the original's.
    size: f32,
    /// How much brighter than the original's: its titles are dark letters with bright rims, these have none.
    light: f32,
    /// The original's colour changes from the top of a line to its bottom.
    shaded: bool,
}

fn style(file: &str) -> Option<Style> {
    let hand = Style { face: HAND, weight: 0., edge: Edge::None, size: 1.12, light: 1.0, shaded: false };
    Some(match file {
        "scroll.bfn" | "debrief.bfn" => hand,
        "infoscroll.bfn" => Style { edge: Edge::Halo(1.2), weight: 0.1, ..hand },
        "tooltips.bfn" => Style { edge: Edge::Halo(1.3), weight: 0.1, shaded: true, ..hand },
        "editfields.bfn" | "menubuttonenabled.bfn" | "menubuttondisabled.bfn" => {
            Style { edge: Edge::Halo(1.7), weight: 0.2, shaded: true, ..hand }
        }
        "dialog.fnt" => Style { edge: Edge::Halo(1.8), weight: 0.1, shaded: true, ..hand },
        "shortbriefingactive.bfn" | "shortbriefinginactive.bfn" => Style { edge: Edge::Halo(0.9), weight: 0.1, size: 1.15, ..hand },
        "title.bfn" => Style { face: TITLE, weight: 0.05, light: 1.25, shaded: true, ..hand },
        _ => return None,
    })
}

/// How one font is written anew, at any size.
#[derive(Debug)]
pub struct Letters {
    style: Style,
    name: String,
    chars: Vec<char>,
    height: u32,
    /// Twice the way from the top to the middle of the letters ([`BitmapFont::center_offset`]).
    centre: f32,
    /// `PxScale` at the original's size.
    px: PxScale,
    /// The line the letters stand on, from the top.
    foot: f32,
    /// Height of a capital.
    cap: f32,
    /// Colour of each pixel row, for letters and for digits (some fonts have red ones).
    ink: [Vec<[f32; 3]>; 2],
}

/// Coverage of the letter proper, without a dark halo round it.
fn core(font: &BitmapFont, x: u32, y: u32, bright: f32) -> f32 {
    let p = &font.strip_rgba[4 * (y * font.strip_width + x) as usize..][..4];
    let luma = f32::from(p[0]).max(f32::from(p[1]));
    let a = f32::from(p[3]) / 255.;
    if bright > 120. { a * ((luma / bright - 0.45) / 0.35).clamp(0., 1.) } else { a }
}

/// The brightest a font gets.
fn brightest(font: &BitmapFont) -> f32 {
    font.strip_rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 200).map(|p| p[0].max(p[1])).max().unwrap_or(0).into()
}

/// Top and bottom of glyph `ch`, to a part of a pixel.
fn ink_rows(font: &BitmapFont, ch: char, bright: f32) -> Option<(f32, f32)> {
    let g = font.glyph(ch).filter(|g| g.codepoint == ch)?;
    let rows: Vec<f32> = (0..font.height).map(|y| (g.x..g.x + g.width).map(|x| core(font, x, y, bright)).sum()).collect();
    let mut sorted = rows.clone();
    sorted.sort_by(f32::total_cmp);
    let full = sorted[sorted.len() * 7 / 10].max(0.5);
    let first = rows.iter().position(|&r| r > 0.25 * full)?;
    let last = rows.iter().rposition(|&r| r > 0.25 * full)?;
    let part = |i: usize| (rows[i] / full).min(1.);
    Some((first as f32 + 1. - part(first), last as f32 + part(last)))
}

/// Mean colour of each row of the letters `of`, or one for all rows.
fn ink(font: &BitmapFont, bright: f32, shaded: bool, of: impl Fn(char) -> bool) -> Vec<[f32; 3]> {
    let h = font.height as usize;
    let mut sum = vec![[0f32; 4]; h];
    for g in font.glyphs().filter(|g| of(g.codepoint)) {
        for y in 0..font.height {
            for x in g.x..g.x + g.width {
                // Only the inside of strokes: rims are mixed with what is behind.
                let a = core(font, x, y, bright);
                if a > 0.7 {
                    let p = &font.strip_rgba[4 * (y * font.strip_width + x) as usize..];
                    (0..3).for_each(|c| sum[y as usize][c] += f32::from(p[c]) * a);
                    sum[y as usize][3] += a;
                }
            }
        }
    }
    let reach = if shaded { 1 } else { h };
    let mix = |y: usize, reach: usize| {
        let near = &sum[y.saturating_sub(reach)..(y + reach + 1).min(h)];
        let n: f32 = near.iter().map(|s| s[3]).sum();
        (n > 3.).then(|| [0, 1, 2].map(|c| near.iter().map(|s| s[c]).sum::<f32>() / n))
    };
    let all = mix(0, h).unwrap_or([255.; 3]);
    // Rows without enough ink take the nearest that has.
    (0..h).map(|y| (reach..=h).find_map(|r| mix(y, r)).unwrap_or(all)).collect()
}

impl Letters {
    /// New lettering in the style of the font `file`, if there is one for it.
    pub fn like(file: &str, font: &BitmapFont) -> Option<BitmapFont> {
        let style = style(file)?;
        let face = FontRef::try_from_slice(style.face).ok()?;
        // Dark halos count only where the new letters have one too: other fonts are ink all through.
        let bright = if matches!(style.edge, Edge::Halo(_)) { brightest(font) } else { 0. };
        let (top, foot) = ink_rows(font, 'H', bright)?;
        // Short lines leave no room under them: stand a little higher, for tails to show.
        let cap = (foot - top) * style.size;
        let foot = foot.min(font.height as f32 - 0.3 * cap - 0.5);
        let probe = PxScale::from(1000.);
        let bounds = face.outline_glyph(face.glyph_id('H').with_scale(probe))?.px_bounds();
        let y = 1000. * cap / bounds.height();
        // As wide as the original on average, over ordinary English.
        let sample = "Robin must get into the castle to find Godwin and leave the town with Edward's brave son.";
        let old = font.measure_line(sample) as f32;
        let new: f32 = sample.chars().map(|c| face.as_scaled(PxScale::from(y)).h_advance(face.glyph_id(c))).sum();
        // Bolder letters also stand further apart.
        let bold = 2. * style.weight * sample.chars().count() as f32;
        let px = PxScale { x: y * ((old - bold) / new).clamp(0.8, 1.15), y };
        let digit = |c: char| c.is_ascii_digit();
        let mut chars: Vec<char> = font.glyphs().map(|g| g.codepoint).collect();
        chars.sort_unstable();
        let letters = Self {
            style,
            name: format!("{} remade", font.name),
            chars,
            height: font.height,
            // Most letters are lower than capitals, so the eye puts the middle a little lower too.
            centre: 2. * foot - 0.92 * cap,
            px,
            foot,
            cap,
            ink: [ink(font, bright, style.shaded, |c| !digit(c)), ink(font, bright, style.shaded, digit)],
        };
        Some(Arc::new(letters).at(1.0))
    }

    /// The font at `scale` times the original's size.
    pub fn at(self: &Arc<Self>, scale: f32) -> BitmapFont {
        let face = FontRef::try_from_slice(self.style.face).expect("parsed before");
        let px = PxScale { x: self.px.x * scale, y: self.px.y * scale };
        let margin = scale * self.margin() + 0.5;
        let mut glyphs = HashMap::with_capacity(self.chars.len());
        let mut x = 0;
        for &codepoint in &self.chars {
            let id = face.glyph_id(codepoint);
            let advance = (face.as_scaled(px).h_advance(id) + 2. * self.style.weight * scale).round() as i32;
            let ink = face.outline_glyph(id.with_scale(px)).map(|o| o.px_bounds());
            let (left, right) = ink.map_or((0, 0), |b| {
                let bold = self.style.weight * scale;
                ((b.min.x + bold - margin).floor() as i32, (b.max.x + bold + margin).ceil() as i32)
            });
            let width = (right - left) as u32;
            glyphs.insert(codepoint, Glyph { codepoint, x, width, pre: left, post: advance - right });
            // Clear pixels between the letters keep them apart when the strip is filtered.
            x += if width > 0 { width + 2 } else { 0 };
        }
        let at = |v: u32| (v as f32 * scale).round() as u32;
        let name = if scale == 1. { self.name.clone() } else { format!("{}@{:.0}", self.name, scale * 100.) };
        let mut font = BitmapFont::remade(name, at(self.height).max(1), (self.centre * scale).round() as u32, x.max(1), glyphs, (Arc::clone(self), scale));
        font.strip_rgba = self.strip(&font, scale, 1);
        font
    }

    fn margin(&self) -> f32 {
        self.style.weight + match self.style.edge { Edge::None => 0., Edge::Halo(r) => 1.6 * r }
    }

    /// The glyph strip of `font`, which is these letters at `scale`, with `k` pixels for each of its own.
    pub fn strip(&self, font: &BitmapFont, scale: f32, k: u32) -> Vec<u8> {
        let (sw, k) = ((font.strip_width * k) as usize, k as usize);
        let mut out = vec![0; sw * font.height as usize * k * 4];
        let glyphs: Vec<Glyph> = font.glyphs().filter(|g| g.width > 0).collect();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let drawn: Vec<(Glyph, Vec<u8>)> = std::thread::scope(|scope| {
            let draw = |g: &Glyph| (*g, self.draw(g, font.height as usize, scale, k));
            let glyphs = &glyphs;
            let parts: Vec<_> =
                (0..cores).map(|n| scope.spawn(move || glyphs.iter().skip(n).step_by(cores).map(draw).collect::<Vec<_>>())).collect();
            parts.into_iter().flat_map(|t| t.join().expect("drawing letters")).collect()
        });
        for (g, px) in drawn {
            let row = 4 * g.width as usize * k;
            for (y, px) in px.chunks_exact(row).enumerate() {
                out[4 * (y * sw + g.x as usize * k)..][..row].copy_from_slice(px);
            }
        }
        out
    }

    /// One glyph of a line `h` pixels high: RGBA, `k` pixels for each of the font's own.
    fn draw(&self, g: &Glyph, h: usize, scale: f32, k: usize) -> Vec<u8> {
        /// Finer steps in which the outlines are filled.
        const FINE: usize = 4;
        let face = FontRef::try_from_slice(self.style.face).expect("parsed before");
        let h = h * k;
        let s = scale * k as f32;
        let f = s * FINE as f32;
        let w = g.width as usize * k;
        let mut out = vec![0; w * h * 4];
        let (fw, fh) = (w * FINE, h * FINE);
        let (foot, margin) = (self.foot * f, self.margin() * f);
        let px = PxScale { x: self.px.x * f, y: self.px.y * f };
        let mut mask = vec![0f32; fw * fh];
        let at = point((self.style.weight * scale - g.pre as f32) * (k * FINE) as f32, foot);
        if let Some(o) = face.outline_glyph(face.glyph_id(g.codepoint).with_scale_and_position(px, at)) {
            let b = o.px_bounds();
            // Tails and accents that reach out of the line are pressed together, the rest keeps its shape.
            let cap = foot - self.cap * f;
            let press = |room: f32, need: f32| if need > 0. { (room / need).clamp(0.2, 1.) } else { 1. };
            let (up, down) = (press(cap - margin, cap - b.min.y), press(fh as f32 - margin - foot, b.max.y - foot));
            o.draw(|x, y, c| {
                let y = b.min.y + y as f32;
                let y = if y > foot { foot + (y - foot) * down } else if y < cap { cap - (cap - y) * up } else { y };
                let (x, y) = (b.min.x as i32 + x as i32, y as i32);
                if (0..fw as i32).contains(&x) && (0..fh as i32).contains(&y) {
                    let m = &mut mask[y as usize * fw + x as usize];
                    *m = m.max(c.min(1.));
                }
            });
        }
        let mask = grown(&mask, fw, self.style.weight * f);
        let edge = match self.style.edge {
            Edge::None => None,
            Edge::Halo(r) => {
                let soft = blurred(&shrunk(&grown(&mask, fw, 0.75 * r * f), fw, FINE), w, (0.3 * r * s).max(0.3));
                Some(soft.into_iter().map(|v| (v * 1.3).min(1.) * 0.95).collect::<Vec<f32>>())
            }
        };
        let mask = shrunk(&mask, fw, FINE);
        let ink = &self.ink[usize::from(g.codepoint.is_ascii_digit())];
        for (i, &a) in mask.iter().enumerate() {
            let y = i / w;
            let row = ((y as f32 + 0.5) / s - 0.5).clamp(0., (ink.len() - 1) as f32);
            let (r0, t) = (row as usize, row.fract());
            let r1 = (r0 + 1).min(ink.len() - 1);
            let e = edge.as_ref().map_or(0., |e| e[i] * (1. - a));
            let alpha = a + e;
            if alpha > 0. {
                let to = &mut out[4 * i..][..4];
                for c in 0..3 {
                    let own = ink[r0][c] * (1. - t) + ink[r1][c] * t;
                    to[c] = (own * self.style.light * a / alpha).round() as u8;
                }
                to[3] = (alpha * 255.).round() as u8;
            }
        }
        out
    }
}

/// `mask` with its shapes grown by `r` pixels.
fn grown(mask: &[f32], w: usize, r: f32) -> Vec<f32> {
    if r < 0.5 {
        return mask.to_vec();
    }
    let (h, n) = ((mask.len() / w) as i32, r.ceil() as i32);
    let disc: Vec<(i32, i32)> =
        (-n..=n).flat_map(|y| (-n..=n).map(move |x| (x, y))).filter(|&(x, y)| ((x * x + y * y) as f32) <= r * r).collect();
    let mut out = vec![0f32; mask.len()];
    for (i, &v) in mask.iter().enumerate().filter(|(_, v)| **v > 0.) {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        out[i] = out[i].max(v);
        // Inside a shape the neighbours reach everything this pixel does: only its edge needs work.
        let inside = x > 0 && x + 1 < w as i32 && y > 0 && y + 1 < h;
        if inside && [i - 1, i + 1, i - w, i + w].iter().all(|&n| mask[n] >= v) {
            continue;
        }
        for &(dx, dy) in &disc {
            let (x, y) = (x + dx, y + dy);
            if (0..w as i32).contains(&x) && (0..h).contains(&y) {
                let to = &mut out[y as usize * w + x as usize];
                *to = to.max(v);
            }
        }
    }
    out
}

/// Every `n` x `n` pixels averaged into one.
fn shrunk(mask: &[f32], w: usize, n: usize) -> Vec<f32> {
    let (ow, oh) = (w / n, mask.len() / w / n);
    let mut out = vec![0f32; ow * oh];
    for (i, v) in mask.iter().enumerate() {
        out[i / w / n * ow + i % w / n] += v / (n * n) as f32;
    }
    out
}

/// Gaussian blur.
pub(crate) fn blurred(mask: &[f32], w: usize, sigma: f32) -> Vec<f32> {
    let n = (2.5 * sigma).ceil() as isize;
    let kernel: Vec<f32> = (-n..=n).map(|i| (-(i * i) as f32 / (2. * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    let h = mask.len() / w;
    // Whole rows for one distance after another: far quicker than pixel by pixel.
    let pass = |src: &[f32], down: bool| -> Vec<f32> {
        let mut out = vec![0.; src.len()];
        for (y, out) in out.chunks_exact_mut(w).enumerate() {
            let row = &src[y * w..][..w];
            for (k, d) in kernel.iter().zip(-n..=n) {
                let off = d.unsigned_abs();
                let (to, from): (&mut [f32], &[f32]) = match y.checked_add_signed(d).filter(|y| *y < h) {
                    Some(y) if down => (&mut *out, &src[y * w..][..w]),
                    _ if down || off >= w => continue,
                    _ if d < 0 => (&mut out[off..], &row[..w - off]),
                    _ => (&mut out[..w - off], &row[off..]),
                };
                to.iter_mut().zip(from).for_each(|(o, s)| *o += k * s);
            }
            out.iter_mut().for_each(|o| *o /= total);
        }
        out
    };
    pass(&pass(mask, false), true)
}

#[cfg(test)]
mod tests {
    use crate::gamedata::test_game_data;
    use crate::text::TextSystem;

    const ROLES: [&str; 12] = [
        "PopupScroll", "Debrief", "MissionTitle", "Dialogue", "Tooltips", "MenuButtonEnabled", "MenuButtonDisabled", "EditField",
        "InfoScroll", "ActiveShortBriefing", "InactiveShortBriefing", "Loading",
    ];

    #[test]
    fn stands_in_for_every_font_at_its_size() {
        let Some(gd) = test_game_data() else { return };
        let old = TextSystem::load(&gd).unwrap();
        let mut new = old.clone();
        new.set_remade(true);
        for role in ROLES {
            let (a, b) = (old.font(role), new.font(role));
            assert_ne!(a.name, b.name, "{role}");
            assert_eq!((a.height, a.glyph_count()), (b.height, b.glyph_count()), "{role}");
            // Capitals come to stand in the middle of a button.
            let h = b.glyph('H').unwrap();
            let solid = |y: u32| (h.x..h.x + h.width).any(|x| {
                let p = &b.strip_rgba[4 * (y * b.strip_width + x) as usize..][..4];
                p[3] > 200 && p[0].max(p[1]).max(p[2]) > 60
            });
            let rows: Vec<u32> = (0..b.height).filter(|&y| solid(y)).collect();
            let middle = b.center_offset(60) as f32 + (rows[0] + rows[rows.len() - 1] + 1) as f32 / 2.;
            assert!((middle - 30.).abs() <= 1.5, "{role}: {middle}");
            let text = "The Sheriff of Nottingham has taken the village's gold, and nobody dares to speak.";
            let ratio = b.measure_line(text) as f32 / a.measure_line(text) as f32;
            assert!((0.9..1.1).contains(&ratio), "{role}: {ratio} times as wide");
            for g in a.glyphs().filter(|g| !g.codepoint.is_whitespace()) {
                let g = b.glyph(g.codepoint).filter(|n| n.codepoint == g.codepoint).unwrap();
                let inked = |x: u32, y: u32| b.strip_rgba[4 * (y * b.strip_width + x) as usize + 3] > 60;
                let ink = (g.x..g.x + g.width).any(|x| (0..b.height).any(|y| inked(x, y)));
                assert!(ink || g.codepoint == '\u{a0}' || g.codepoint == '\u{ad}', "{role}: no {:?}", g.codepoint);
            }
        }
        new.set_remade(false);
        assert_eq!(new.font("PopupScroll").name, old.font("PopupScroll").name);
    }

    #[test]
    fn is_drawn_anew_at_every_size() {
        let Some(gd) = test_game_data() else { return };
        let mut sys = TextSystem::load(&gd).unwrap();
        sys.set_remade(true);
        let font = sys.font("PopupScroll");
        let large = font.scaled(1.5);
        assert_eq!(large.height, 27);
        let text = "Young Robin of Locksley";
        let ratio = large.measure_line(text) as f32 / font.measure_line(text) as f32;
        assert!((1.4..1.6).contains(&ratio), "{ratio}");
        let fine = large.fine_strip(2).unwrap();
        assert_eq!(fine.len(), large.strip_rgba.len() * 4);
        assert!(sys.font("PopupScroll").fine_strip(2).is_some());
        // Digits of the debriefing stay red.
        let sum = |c: char| {
            let f = sys.font("Debrief");
            let g = f.glyph(c).unwrap();
            let at = |x: u32, y: u32| &f.strip_rgba[4 * (y * f.strip_width + x) as usize..][..4];
            let px = (g.x..g.x + g.width).flat_map(|x| (0..f.height).map(move |y| (x, y))).map(|(x, y)| at(x, y)).filter(|p| p[3] > 200);
            px.fold((0, 0), |s, p| (s.0 + u32::from(p[0]), s.1 + u32::from(p[1])))
        };
        assert!(sum('8').0 > 4 * sum('8').1, "{:?}", sum('8'));
        assert!(sum('B').0 < 4 * sum('B').1, "{:?}", sum('B'));
    }
}
