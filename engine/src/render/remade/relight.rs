//! A town is painted once, by day **[eng]**. Its fog and night come from the original, which has the same picture in
//! every light: around each spot the brightness and contrast of one picture follow from those of the other, and the
//! painting gets the same change. Haze so takes contrast away and does not merely brighten. Where the original shows
//! something else in this light, a lamp lit or a door open, the difference that is left is laid over the painting.

use super::calm::THREADS;
use super::ground::Rgb;
use crate::formats::backdrop::Image565;
use crate::formats::rgb565_to_rgb888;
use anyhow::{Result, ensure};
use std::sync::Mutex;

/// Rows of the original done at once, and how many more on either side they depend on. Even.
const BAND: usize = 64;
const ROOM: usize = 24;
/// How far a spot reaches, in pixels of half the original's size.
const REACH: f32 = 1.5;
/// Contrast, squared, below which the original tells little: marks then get no stronger, and weaker if it is darker.
const FLAT: f32 = 20.;
/// A difference that is left counts from here: below is the grain of the original.
const GRAIN: f32 = 8.;
/// Share of the original's marks that the day does not explain: from here on it shows something else, and wholly.
const STRANGE: (f32, f32) = (0.4, 0.7);

/// Gaussian blur of a picture `w` wide; what is at its border goes on beyond.
pub(super) fn blur(src: &[f32], w: usize, sigma: f32) -> Vec<f32> {
    let n = (2.8 * sigma).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=n).map(|i| (-((i * i) as f32) / (2. * sigma * sigma)).exp()).collect();
    let total = 2. * kernel.iter().sum::<f32>() - 1.;
    kernel.iter_mut().for_each(|k| *k /= total);
    let h = src.len() / w;
    let mut across = vec![0.; src.len()];
    let mut line = vec![0.; w + 2 * n];
    for (row, out) in src.chunks_exact(w).zip(across.chunks_exact_mut(w)) {
        line[..n].fill(row[0]);
        line[n..n + w].copy_from_slice(row);
        line[n + w..].fill(row[w - 1]);
        for (d, k) in kernel.iter().enumerate() {
            let (left, right) = (&line[n - d..][..w], &line[n + d..][..w]);
            let k = if d == 0 { k / 2. } else { *k };
            out.iter_mut().zip(left.iter().zip(right)).for_each(|(o, (a, b))| *o += k * (a + b));
        }
    }
    let mut out = vec![0.; src.len()];
    for (y, out) in out.chunks_exact_mut(w).enumerate() {
        for (d, k) in kernel.iter().enumerate() {
            let (up, down) = (&across[y.saturating_sub(d) * w..][..w], &across[(y + d).min(h - 1) * w..][..w]);
            let k = if d == 0 { k / 2. } else { *k };
            out.iter_mut().zip(up.iter().zip(down)).for_each(|(o, (a, b))| *o += k * (a + b));
        }
    }
    out
}

/// Row `y` of a picture `w` wide enlarged `k` times, an even number.
pub(super) fn stretched(src: &[f32], w: usize, k: usize, y: usize, out: &mut Vec<f32>) {
    let last = src.len() / w - 1;
    let at = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0., last as f32);
    let (up, t) = (at as usize, at.fract());
    let (a, b) = (&src[up * w..][..w], &src[(up + 1).min(last) * w..][..w]);
    let row: Vec<f32> = a.iter().zip(b).map(|(a, b)| a + t * (b - a)).collect();
    out.clear();
    out.resize(k * w, 0.);
    out[..k / 2].fill(row[0]);
    out[k * w - k / 2..].fill(row[w - 1]);
    for (cell, ends) in out[k / 2..].chunks_exact_mut(k).zip(row.windows(2)) {
        cell.iter_mut().enumerate().for_each(|(i, v)| *v = ends[0] + (i as f32 + 0.5) / k as f32 * (ends[1] - ends[0]));
    }
}

/// Four pixels to one.
fn halved(w: usize, h: usize, at: impl Fn(usize) -> f32) -> Vec<f32> {
    (0..w / 2 * (h / 2)).map(|i| {
        let j = i / (w / 2) * 2 * w + i % (w / 2) * 2;
        (at(j) + at(j + 1) + at(j + w) + at(j + w + 1)) / 4.
    }).collect()
}

fn light([r, g, b]: [f32; 3]) -> f32 {
    (r + g + b) / 3.
}

/// How some rows change. A colour becomes `gain` of the light, `tint` of what sets it apart from grey, and `lift`:
/// all at half the original's size. `rest` is what is left, at its own.
struct Change {
    gain: [Vec<f32>; 3],
    tint: Vec<f32>,
    lift: [Vec<f32>; 3],
    rest: [Vec<f32>; 3],
}

impl Change {
    fn new(day: &[[f32; 3]], other: &[[f32; 3]], w: usize) -> Self {
        let h = day.len() / w;
        let mean = |at: &dyn Fn(usize) -> f32| blur(&halved(w, h, at), w / 2, REACH);
        let old: [Vec<f32>; 3] = std::array::from_fn(|c| mean(&|i| day[i][c]));
        let new: [Vec<f32>; 3] = std::array::from_fn(|c| mean(&|i| other[i][c]));
        let bright: Vec<f32> = day.iter().map(|&p| light(p)).collect();
        let (squares, n) = (mean(&|i| bright[i] * bright[i]), new[0].len());
        let was: Vec<f32> = (0..n).map(|i| light([old[0][i], old[1][i], old[2][i]])).collect();
        let is: Vec<f32> = (0..n).map(|i| light([new[0][i], new[1][i], new[2][i]])).collect();
        let gain: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let both = mean(&|i| bright[i] * other[i][c]);
            let at = |i: usize| (both[i] - was[i] * new[c][i] + FLAT * ((new[c][i] + 6.) / (was[i] + 6.)).min(1.)) / (squares[i] - was[i] * was[i] + FLAT);
            (0..n).map(|i| at(i).clamp(0., 3.)).collect()
        });
        // Of all three colours together.
        let grey = |p: [f32; 3]| p.map(|v| v - light(p));
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let (own, both) = (mean(&|i| dot(grey(day[i]), grey(day[i]))), mean(&|i| dot(grey(day[i]), grey(other[i]))));
        let tint: Vec<f32> = (0..n).map(|i| {
            let (a, b) = (grey([old[0][i], old[1][i], old[2][i]]), grey([new[0][i], new[1][i], new[2][i]]));
            ((both[i] - dot(a, b) + FLAT * ((is[i] + 6.) / (was[i] + 6.)).min(1.)) / (own[i] - dot(a, a) + FLAT)).clamp(0., 1.2)
        }).collect();
        let lift: [Vec<f32>; 3] = std::array::from_fn(|c| (0..n).map(|i| new[c][i] - gain[c][i] * was[i] - tint[i] * (old[c][i] - was[i])).collect());
        let soft = |v: Vec<f32>| blur(&v, w / 2, REACH);
        let (gain, tint, lift) = (gain.map(soft), soft(tint), lift.map(soft));
        let mut rows: [Vec<f32>; 3] = Default::default();
        let left: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let mut rest = Vec::with_capacity(day.len());
            for y in 0..h {
                rows.iter_mut().zip([&gain[c], &tint, &lift[c]]).for_each(|(row, from)| stretched(from, w / 2, 2, y, row));
                rest.extend((0..w).map(|x| {
                    let i = y * w + x;
                    let made = rows[0][x] * bright[i] + rows[1][x] * (day[i][c] - bright[i]) + rows[2][x];
                    other[i][c] - made.clamp(0., 255.)
                }));
            }
            rest
        });
        // Where most of the marks are others than by day (the gate that is broken in one light alone), all of them
        // are the original's.
        let marks = mean(&|i| dot(other[i], other[i]));
        let missed = mean(&|i| left.iter().map(|l| l[i] * l[i]).sum());
        let strange: Vec<f32> = (0..n).map(|i| {
            let all = marks[i] - new.iter().map(|m| m[i] * m[i]).sum::<f32>();
            ((missed[i] / (all + FLAT) - STRANGE.0) / (STRANGE.1 - STRANGE.0)).clamp(0., 1.)
        }).collect();
        let soft: [Vec<f32>; 3] = std::array::from_fn(|c| blur(&left[c], w, 0.8));
        let mut rest = left;
        let mut row = Vec::new();
        for y in 0..h {
            stretched(&strange, w / 2, 2, y, &mut row);
            for (i, k) in (y * w..).zip(&row) {
                let most = soft.iter().map(|r| r[i].abs()).fold(0., f32::max);
                let share = ((most - GRAIN) / most.max(0.001) * 1.5).clamp(0., 1.);
                rest.iter_mut().zip(&soft).for_each(|(r, s)| r[i] = share * s[i] * (1. - k) + r[i] * k);
            }
        }
        Self { gain, tint, lift, rest }
    }
}

/// Put the light of `other` on what was painted over `day`, at twice its size.
pub(super) fn relight(painted: &mut Rgb, day: &Image565, other: &Image565) -> Result<()> {
    let (w, h) = (day.width as usize, day.height as usize);
    ensure!((day.width, day.height) == (other.width, other.height), "two sizes of one map");
    ensure!((painted.w, painted.h) == (2 * w, 2 * h) && w % 2 == 0 && h % 2 == 0, "painted at {}x{}", painted.w, painted.h);
    let bands = Mutex::new(painted.px.chunks_mut(2 * BAND * 2 * w).enumerate());
    let work = || {
        loop {
            let Some((n, out)) = bands.lock().expect("bands").next() else { break };
            let top = (n * BAND).saturating_sub(ROOM);
            let bottom = ((n + 1) * BAND + ROOM).min(h);
            let part = |im: &Image565| -> Vec<[f32; 3]> { im.pixels[top * w..bottom * w].iter().map(|&p| rgb565_to_rgb888(p).map(f32::from)).collect() };
            let change = Change::new(&part(day), &part(other), w);
            let (mut tint, mut gain, mut lift, mut rest) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for (y, row) in out.chunks_exact_mut(2 * w).enumerate() {
                let y = y + 2 * (n * BAND - top);
                let bright: Vec<f32> = row.iter().map(|p| light([p[0].into(), p[1].into(), p[2].into()])).collect();
                stretched(&change.tint, w / 2, 4, y, &mut tint);
                for c in 0..3 {
                    stretched(&change.gain[c], w / 2, 4, y, &mut gain);
                    stretched(&change.lift[c], w / 2, 4, y, &mut lift);
                    stretched(&change.rest[c], w, 2, y, &mut rest);
                    for (x, p) in row.iter_mut().enumerate() {
                        p[c] = (gain[x] * bright[x] + tint[x] * (f32::from(p[c]) - bright[x]) + lift[x] + rest[x] + 0.5) as u8;
                    }
                }
            }
        }
    };
    std::thread::scope(|s| (0..THREADS).for_each(|_| { s.spawn(work); }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::occlusion::rgb565;

    /// Haze takes contrast from the painting as it does from the original, and a lamp of the night is lit in it.
    #[test]
    fn the_painting_changes_as_the_original_does() {
        let (w, h) = (96usize, 160usize);
        let wall = |i: usize| if (i % w / 4 + i / w / 4) % 2 == 0 { 40u8 } else { 120 };
        let lamp = |i: usize| (40..48).contains(&(i % w)) && (60..68).contains(&(i / w));
        let image = |f: &dyn Fn(usize) -> u8| Image565 {
            width: w as u32,
            height: h as u32,
            kind: 0,
            pixels: (0..w * h).map(|i| rgb565(f(i), f(i), f(i))).collect(),
        };
        let day = image(&wall);
        let painted = || Rgb { w: 2 * w, h: 2 * h, px: (0..4 * w * h).map(|i| { let v = wall(i / (2 * w) / 2 * w + i % (2 * w) / 2); [v, v, v, 255] }).collect() };
        let mut fog = painted();
        relight(&mut fog, &day, &image(&|i| 100 + wall(i) / 4)).unwrap();
        let mut night = painted();
        relight(&mut night, &day, &image(&|i| if lamp(i) { 250 } else { wall(i) / 4 })).unwrap();
        for (i, p) in fog.px.iter().enumerate() {
            let v = wall(i / (2 * w) / 2 * w + i % (2 * w) / 2);
            assert!(p[0].abs_diff(100 + v / 4) < 9 && p[3] == 255, "{i}: {v} became {p:?}");
        }
        assert!(night.px[128 * 2 * w + 88][0] > 200);
        assert!(night.px[20 * 2 * w + 20][0] < 40);
    }
}
