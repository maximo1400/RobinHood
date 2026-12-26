//! Calm water, night sky and shade of the towns without the steps of 16-bit colour **[eng]**: where a picture has
//! next to no marks of its own, neighbours of nearly the same colour are averaged. Waves, stones and edges stay.

use super::super::{BackdropTile, SceneRenderer};
use super::ground::Rgb;
use crate::formats::bank::SpriteBank;
use crate::formats::backdrop::Image565;
use crate::formats::{rgb565_to_rgb888, sprite_pixel_rgba};
use crate::scene::Scene;
use anyhow::Result;
use sdl3::render::{BlendMode, FRect, Texture};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How far neighbours reach, in pixels, and the spread of their weight.
const REACH: usize = 4;
const SPREAD: f32 = 2.4;
/// Neighbours whose colour differs by much more than this count for nothing: a little over one step of 16-bit colour.
const STEP: f32 = 9.;
/// Contrast around a pixel up to which it is wholly smoothed, and from which it is left alone.
struct Limits(f32, f32);
const WATER: Limits = Limits(3.5, 7.5);
/// For backdrops, and water in fog: walls, grass and weeds there have hardly more contrast than the steps have, 3.4 and up [data].
const FAINT: Limits = Limits(1.8, 3.2);
/// In the dark, where all marks are faint, the limits are no more than these shares of the light there.
const DARK: Limits = Limits(0.08, 0.18);
/// Only so many threads, to leave the computer some.
pub(super) const THREADS: usize = 4;

/// Red, green, blue and share of what is there, multiplied by that share.
type Px = [f32; 4];

/// The sum of the neighbours in a row, or `down` in a column, weighed by `weight(here, there, distance)`; 0 where not `wanted`.
fn sums(src: &[Px], w: usize, down: bool, reach: usize, wanted: impl Fn(usize) -> bool, weight: impl Fn(usize, usize, usize) -> f32) -> Vec<Px> {
    let h = src.len() / w;
    let mut out = vec![[0.; 4]; src.len()];
    for (i, out) in out.iter_mut().enumerate().filter(|(i, _)| src[*i][3] > 0. && wanted(*i)) {
        let (at, len, step) = if down { (i / w, h, w) } else { (i % w, w, 1) };
        for n in at.saturating_sub(reach)..(at + reach + 1).min(len) {
            let j = i + n * step - at * step;
            if src[j][3] > 0. {
                let k = weight(i, j, n.abs_diff(at));
                (0..4).for_each(|c| out[c] += k * src[j][c]);
            }
        }
    }
    out
}

fn whole(px: &mut [Px]) {
    for p in px.iter_mut().filter(|p| p[3] > 0.) {
        *p = [p[0] / p[3], p[1] / p[3], p[2] / p[3], 1.];
    }
}

/// `px`, RGBA `w` wide, smoothed where it is flat; `false` if it is so nowhere. How opaque a pixel is stays.
fn calm(px: &mut [[u8; 4]], w: usize, limits: &Limits) -> bool {
    let all = |_: usize| true;
    // How much of the smoothed picture shows, by the contrast around a pixel.
    let light = |p: &[u8; 4]| if p[3] > 0 { let l = (f32::from(p[0]) + f32::from(p[1]) + f32::from(p[2])) / 3.; [l, l * l, 0., 1.] } else { [0.; 4] };
    let even = |_: usize, _: usize, _: usize| 1.;
    let mut around = sums(&px.iter().map(light).collect::<Vec<_>>(), w, false, REACH, all, even);
    around = sums(&around, w, true, REACH, all, even);
    whole(&mut around);
    let share = |p: &Px| {
        let sd = (p[1] - p[0] * p[0]).max(0.).sqrt();
        let (flat, rough) = (limits.0.min(DARK.0 * p[0]).max(0.1), limits.1.min(DARK.1 * p[0]).max(0.2));
        ((rough - sd) / (rough - flat)).clamp(0., 1.)
    };
    let shares: Vec<f32> = around.iter().zip(&*px).map(|(a, p)| if p[3] > 0 { share(a) } else { 0. }).collect();
    if shares.iter().all(|k| *k == 0.) {
        return false;
    }
    let src: Vec<Px> = px.iter().map(|p| if p[3] > 0 { [p[0].into(), p[1].into(), p[2].into(), 1.] } else { [0.; 4] }).collect();
    let bell = |sigma: f32| std::array::from_fn::<f32, { REACH + 1 }, _>(|d| (-((d * d) as f32) / (2. * sigma * sigma)).exp());
    // The colours are compared without their finest grain.
    let near = bell(1.);
    let mut guide = sums(&sums(&src, w, false, 2, all, |_, _, d| near[d]), w, true, 2, all, |_, _, d| near[d]);
    whole(&mut guide);
    // By the square of the difference, in quarters.
    let alike: Vec<f32> = (0..(36. * STEP * STEP) as usize).map(|v| (-(v as f32) / 4. / (2. * STEP * STEP)).exp()).collect();
    let far = bell(SPREAD);
    let weight = |i: usize, j: usize, d: usize| {
        let (a, b) = (&guide[i], &guide[j]);
        let off = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
        far[d] * alike.get((4. * off) as usize).copied().unwrap_or(0.)
    };
    // The columns need the rows above and below, too.
    let reached = |i: usize| (0..=REACH).any(|d| i.checked_sub(d * w).is_some_and(|i| shares[i] > 0.) || shares.get(i + d * w).is_some_and(|k| *k > 0.));
    let mut smooth = sums(&src, w, false, REACH, reached, weight);
    whole(&mut smooth);
    smooth = sums(&smooth, w, true, REACH, |i| shares[i] > 0., weight);
    whole(&mut smooth);
    for (i, p) in px.iter_mut().enumerate().filter(|(i, _)| shares[*i] > 0.) {
        (0..3).for_each(|c| p[c] = (src[i][c] + shares[i] * (smooth[i][c] - src[i][c])).round() as u8);
    }
    true
}

/// `work` on 0 to `n`, on a few threads.
pub(super) fn spread_out<T: Send>(n: usize, work: impl Fn(usize) -> Option<T> + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let some = || std::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < n)).filter_map(&work).collect::<Vec<_>>();
    std::thread::scope(|s| {
        let all: Vec<_> = (0..THREADS.min(n)).map(|_| s.spawn(some)).collect();
        all.into_iter().flat_map(|t| t.join().expect("smoothing")).collect()
    })
}

/// Water that moves in place on a picture of the original: of moats and rivers [data].
pub(super) fn is_water(name: &str) -> bool {
    let what = name.rsplit(" - ").next().unwrap_or_default().to_lowercase();
    ["eau", "riviere", "flotte"].iter().any(|w| what.starts_with(w))
}

/// The smoothed water of a scene, RGBA, by bank frame.
pub(super) fn water(bank: &SpriteBank, scene: &Scene) -> HashMap<u32, Vec<u8>> {
    let mut frames: Vec<u32> = scene.sprites.iter().filter(|s| is_water(&s.object().name)).flat_map(|s| &s.group().frames).map(|f| f.bank_frame).collect();
    frames.sort_unstable();
    frames.dedup();
    let fog = scene.backdrop_path.parent().and_then(Path::file_name).is_some_and(|d| d.eq_ignore_ascii_case("Fog"));
    let limits = if fog { FAINT } else { WATER };
    let work = |i: usize| {
        let (w, _, px) = bank.decode_565(frames[i]).ok().filter(|f| f.0 > 0)?;
        let mut px: Vec<[u8; 4]> = px.into_iter().map(sprite_pixel_rgba).collect();
        calm(&mut px, w as usize, &limits).then(|| (frames[i], px.as_flattened().to_vec()))
    };
    spread_out(frames.len(), work).into_iter().collect()
}

/// The whole backdrop, smoothed: block by block, as most have nothing flat.
fn backdrop(old: &Image565) -> Rgb {
    const BLOCK: usize = 256;
    // What a pixel is made from lies within twice the reach, and the grain.
    const ROOM: usize = 2 * REACH + 2;
    let (w, h) = (old.width as usize, old.height as usize);
    let rgba = |c: u16| {
        let [r, g, b] = rgb565_to_rgb888(c);
        [r, g, b, 255]
    };
    let mut out = Rgb { w, h, px: old.pixels.iter().map(|&c| rgba(c)).collect() };
    let across = w.div_ceil(BLOCK);
    let blocks = spread_out(across * h.div_ceil(BLOCK), |n| {
        let (x, y) = (n % across * BLOCK, n / across * BLOCK);
        let (left, top) = (x.saturating_sub(ROOM), y.saturating_sub(ROOM));
        let (right, bottom) = ((x + BLOCK + ROOM).min(w), (y + BLOCK + ROOM).min(h));
        let mut px: Vec<_> = (top..bottom).flat_map(|v| &old.pixels[v * w + left..v * w + right]).map(|&c| rgba(c)).collect();
        calm(&mut px, right - left, &FAINT).then_some((x, y, left, top, right - left, px))
    });
    for (x, y, left, top, wide, px) in blocks {
        let n = BLOCK.min(w - x);
        for v in y..(y + BLOCK).min(h) {
            out.px[v * w + x..][..n].copy_from_slice(&px[(v - top) * wide + x - left..][..n]);
        }
    }
    out
}

impl<'tc, C> SceneRenderer<'tc, C> {
    /// The tiles of the original's backdrop, smoothed.
    pub(super) fn calm_tiles(&self, scene: &Scene) -> Result<Vec<(Texture<'tc>, FRect)>> {
        let picture = backdrop(&scene.backdrop);
        let tile = |t: &BackdropTile<'tc>| {
            // With a border of a pixel, so that filtering shows no seams.
            let r = t.world;
            let px = picture.cut(r.x as i32 - 1, r.y as i32 - 1, r.w as usize + 2, r.h as usize + 2);
            Ok((self.upload_ground(&px, r.w as u32 + 2, r.h as u32 + 2, BlendMode::None)?, FRect::new(1., 1., r.w, r.h)))
        };
        self.tiles.iter().map(tile).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slope drawn in steps becomes even; stripes of a clear pattern, and what is clear, stay.
    #[test]
    fn steps_go_and_marks_stay() {
        let (w, h) = (64usize, 48usize);
        let step = |x: usize| (40 + x / 8 * 8) as u8;
        let mut slope: Vec<[u8; 4]> = (0..w * h).map(|i| [step(i % w), 60, 50, 255]).collect();
        slope[0] = [1, 2, 3, 0];
        let old = slope.clone();
        assert!(calm(&mut slope, w, &WATER));
        assert_eq!(slope[0], old[0]);
        let row = &slope[20 * w..21 * w];
        let jump = |r: &[[u8; 4]]| r.windows(2).map(|p| p[0][0].abs_diff(p[1][0])).max().unwrap();
        assert_eq!(jump(&old[20 * w..21 * w]), 8);
        assert!(jump(row) <= 3, "{row:?}");
        assert!(row.iter().zip(&old[20 * w..]).all(|(a, b)| a[0].abs_diff(b[0]) <= 5 && a[1..] == b[1..]));

        let mut stripes: Vec<[u8; 4]> = (0..w * h).map(|i| if i / w / 3 % 2 == 0 { [90, 90, 90, 255] } else { [40, 40, 40, 255] }).collect();
        let old = stripes.clone();
        assert!(!calm(&mut stripes, w, &WATER));
        assert!(stripes == old);
    }

    #[test]
    fn names_of_water() {
        assert!(["Nottingham - eau01", "Lincoln - Riviere_b1", "York - flotte_b17"].iter().all(|n| is_water(n)));
        assert!(!["York - drapeau01", "Nottingham - chateau", "Panneau", "York - corbeau01"].iter().any(|n| is_water(n)));
    }
}
