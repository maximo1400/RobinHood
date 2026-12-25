//! Grain finer than the original's pixels **[eng]**. [`super::color_fix`] gives a result that averages to the
//! original, but the model paints soil, stone and cloth smooth inside each pixel. A picture's grain looks much
//! the same at neighbouring scales, so what is missing is taken from the original itself: small patches of its
//! finest detail, from the same spot, laid at half their size. Only the shortfall is added, so lines
//! and edges the model made sharp stay as they are.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Patch side in result pixels; patches overlap by half. Tile crops start at multiples of half of it.
const PATCH: usize = 16;
/// Largest change of a channel.
const LIMIT: f32 = 28.0;
/// Weaker grain than this (levels) counts as a plain surface.
const PLAIN: f32 = 1.5;

/// Textured result pixels, and those of them too soft before and after.
static TEXTURED: AtomicU64 = AtomicU64::new(0);
static SOFT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Fill `row(y, line)` for every line of `out` on all cores.
pub(super) fn lines<T: Send>(out: &mut [T], width: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let per = (out.len() / width).div_ceil(cores).max(1);
    std::thread::scope(|s| {
        for (k, part) in out.chunks_mut(per * width).enumerate() {
            let row = &row;
            s.spawn(move || part.chunks_mut(width).enumerate().for_each(|(i, line)| row(k * per + i, line)));
        }
    });
}

/// Box mean over `2r + 1` pixels each way, edges repeated.
fn mean(src: &[f32], w: usize, r: usize) -> Vec<f32> {
    let n = (2 * r + 1) as f32;
    let h = src.len() / w;
    let mut a = vec![0f32; src.len()];
    lines(&mut a, w, |y, out| {
        let get = |i: isize| src[y * w + i.clamp(0, w as isize - 1) as usize];
        let mut acc: f32 = (-(r as isize)..=r as isize).map(get).sum();
        for (i, o) in out.iter_mut().enumerate() {
            *o = acc / n;
            acc += get((i + r + 1) as isize) - get(i as isize - r as isize);
        }
    });
    let mut b = vec![0f32; src.len()];
    lines(&mut b, w, |y, out| {
        for k in y as isize - r as isize..=(y + r) as isize {
            let line = &a[k.clamp(0, h as isize - 1) as usize * w..][..w];
            out.iter_mut().zip(line).for_each(|(o, v)| *o += v / n);
        }
    });
    b
}

fn luma(rgb: &[u8]) -> Vec<f32> {
    rgb.chunks_exact(3).map(|p| 0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])).collect()
}

/// The finest detail of `l`, and its mean strength around each pixel (`r` pixels each way).
fn grain(l: &[f32], w: usize, r: usize) -> (Vec<f32>, Vec<f32>) {
    let fine: Vec<f32> = l.iter().zip(mean(l, w, 1)).map(|(a, b)| a - b).collect();
    let size: Vec<f32> = fine.iter().map(|v| v.abs()).collect();
    let strength = mean(&size, w, r);
    (fine, strength)
}

/// Bring the finest detail of `hd` (`2w × 2h`) up to `amount` times the strength of `orig`'s own.
pub(super) fn add(hd: &mut [u8], orig: &[u8], w: usize, h: usize, amount: f32) {
    let (fine, strength) = grain(&luma(orig), w, 3);
    let light = luma(hd);
    let w2 = 2 * w;
    let (_, have) = grain(&light, w2, 6);
    // The original's detail at even strength, without the spikes that edges leave.
    let even: Vec<f32> = fine.iter().zip(&strength).map(|(f, s)| (f / s.max(PLAIN)).clamp(-2.0, 2.0)).collect();
    let (half, side) = (PATCH / 2, PATCH as isize);
    let mut laid = vec![0f32; hd.len() / 3];
    lines(&mut laid, w2, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let (mut sum, mut weights) = (0.0, 0.0);
            for (ox, oy) in [(0, 0), (half, 0), (0, half), (half, half)] {
                // Place in the patch, from its middle; the patch's middle in the original is half as far.
                let (px, py) = (((x + ox) % PATCH) as isize - side / 2, ((y + oy) % PATCH) as isize - side / 2);
                let sx = ((x as isize - px) / 2 + px).clamp(0, w as isize - 1) as usize;
                let sy = ((y as isize - py) / 2 + py).clamp(0, h as isize - 1) as usize;
                let tent = |p: isize| 1.0 - (p as f32 + 0.5).abs() / half as f32;
                let t = tent(px) * tent(py);
                sum += t * even[sy * w + sx];
                weights += t * t;
            }
            *o = sum / weights.sqrt();
        }
    });
    // Only what is finer than a few pixels: colours and shading stay.
    let (laid, unit) = grain(&laid, w2, 6);
    let want = |i: usize| strength[i / w2 / 2 * w + i % w2 / 2];
    lines(hd, w2 * 3, |y, line| {
        for (x, p) in line.chunks_exact_mut(3).enumerate() {
            let i = y * w2 + x;
            let (full, got) = (amount * want(i), have[i]);
            if full <= got || want(i) < PLAIN * 0.5 {
                continue;
            }
            let v = laid[i] * (full * full - got * got).sqrt() / unit[i].max(0.3);
            let l = light[i].max(16.0);
            for c in p {
                *c = (f32::from(*c) + (v * f32::from(*c) / l).clamp(-LIMIT, LIMIT)).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
    let (_, now) = grain(&luma(hd), w2, 6);
    let soft = |s: &[f32]| (0..s.len()).filter(|&i| want(i) >= PLAIN && s[i] < 0.4 * want(i)).count() as u64;
    TEXTURED.fetch_add((0..have.len()).filter(|&i| want(i) >= PLAIN).count() as u64, Relaxed);
    SOFT[0].fetch_add(soft(&have), Relaxed);
    SOFT[1].fetch_add(soft(&now), Relaxed);
}

/// What was found and mended in this run.
pub(super) fn report() {
    let n = TEXTURED.load(Relaxed);
    if n > 0 {
        let share = |i: usize| 100.0 * SOFT[i].load(Relaxed) as f64 / n as f64;
        println!("texture: {:.1} % of the textured area was too soft, now {:.1} %", share(0), share(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_areas_get_grain_and_plain_ones_do_not() {
        let (w, h) = (64, 48);
        let mut seed = 1u32;
        let orig: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Left half grainy, right half plain.
                [if i % w < w / 2 { 90 + (seed >> 28) as u8 } else { 100 }; 3]
            })
            .collect();
        let doubled: Vec<u8> = (0..4 * w * h).flat_map(|i| [orig[(i / (2 * w) / 2 * w + i % (2 * w) / 2) * 3]; 3]).collect();
        let mut hd = doubled.clone();
        add(&mut hd, &orig, w, h, 1.0);
        assert_ne!(hd, doubled);
        let mean = |v: &[u8]| v.iter().map(|&c| f64::from(c)).sum::<f64>() / v.len() as f64;
        assert!((mean(&hd) - mean(&doubled)).abs() < 0.5, "brightness changed");
        let strength = |v: &[u8]| grain(&luma(v), 2 * w, 6).1[h * 2 * w + w / 2];
        assert!(strength(&hd) > strength(&doubled));
        for y in 0..2 * h {
            let at = |x: usize| (y * 2 * w + x) * 3;
            assert_eq!(hd[at(w + 16)..at(2 * w)], doubled[at(w + 16)..at(2 * w)], "plain part changed");
        }
    }
}
