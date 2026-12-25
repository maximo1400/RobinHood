//! Cursor of the finishing blow: a dagger dripping blood, drawn here because the game has none
//! (it shows a red arrow, `CUR 0x41`) **[eng, user choice]**. In the style of the game's own cursors: a
//! green mark in the corner when the click does it, all grey with a red mark when it would not.

/// Ids outside the range of `DEFAULT.RES`.
pub const CUR_FINISH: u32 = 0xffff_0001;
pub const CUR_FINISH_NO_KEY: u32 = 0xffff_0002;

pub const WIDTH: u32 = 42;
pub const HEIGHT: u32 = 46;
/// The tip of the blade.
pub const HOT: (i32, i32) = (TIP.0 as i32, TIP.1 as i32);

const TIP: (f32, f32) = (9.0, 33.0);
const POMMEL: (f32, f32) = (36.0, 6.0);
/// Samples per pixel along each axis.
const FINE: u32 = 4;

type Rgb = [f32; 3];
const RIM: Rgb = [22.0, 12.0, 10.0];
const BLOOD: Rgb = [190.0, 12.0, 14.0];
const BLOOD_DARK: Rgb = [120.0, 4.0, 8.0];
const BLOOD_LIGHT: Rgb = [255.0, 90.0, 80.0];

/// Straight-alpha RGBA of [`CUR_FINISH`] (`ready`) or [`CUR_FINISH_NO_KEY`].
pub fn pixels(ready: bool) -> Vec<u8> {
    pixels_with_palette(ready, false)
}

/// [`pixels`] with optional deuteranopia/protanopia-safe corner indicator (blue/orange) **[eng]**.
pub fn pixels_with_palette(ready: bool, colorblind: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    let n = (FINE * FINE) as f32;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (mut sum, mut hits) = ([0.0f32; 3], 0.0f32);
            for s in 0..FINE * FINE {
                let at = |p: u32, i: u32| p as f32 + (i as f32 + 0.5) / FINE as f32;
                let Some(c) = sample(at(x, s % FINE), at(y, s / FINE), ready, colorblind) else { continue };
                hits += 1.0;
                for k in 0..3 {
                    sum[k] += c[k];
                }
            }
            let px = sum.map(|v| if hits > 0.0 { (v / hits) as u8 } else { 0 });
            out.extend_from_slice(&[px[0], px[1], px[2], (hits / n * 255.0) as u8]);
        }
    }
    out
}

fn sample(x: f32, y: f32, ready: bool, colorblind: bool) -> Option<Rgb> {
    // Corner mark, as on the game's cursors.
    if x + y < 10.0 {
        let inner = x > 1.0 && y > 1.0 && x + y < 8.5;
        return Some(match (inner, ready, colorblind) {
            (false, _, _) => RIM,
            (true, true, false) => [120.0, 215.0, 30.0],
            (true, false, false) => [215.0, 30.0, 30.0],
            (true, true, true) => [40.0, 185.0, 255.0],
            (true, false, true) => [235.0, 105.0, 0.0],
        });
    }
    let c = figure(x, y).or_else(|| {
        let near = (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            figure(x + a.cos(), y + a.sin()).is_some()
        });
        near.then_some(RIM)
    })?;
    Some(if ready {
        c
    } else {
        [0.3 * c[0] + 0.5 * c[1] + 0.2 * c[2] + 12.0; 3]
    })
}

fn figure(x: f32, y: f32) -> Option<Rgb> {
    blood(x, y).or_else(|| dagger(x, y))
}

/// Streams running down from the blade, a falling drop and the pool under the tip.
fn blood(x: f32, y: f32) -> Option<Rgb> {
    let disc = |cx: f32, cy: f32, rx: f32, ry: f32| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0;
    if disc(x, y, 1.0, 1.0) && (disc(14.6, 30.4, 0.6, 1.0) || disc(19.6, 27.0, 0.5, 0.9)) {
        return Some(BLOOD_LIGHT);
    }
    let stream = |cx: f32, from: f32, to: f32, r: f32| ((x - cx).abs() <= r * 0.65 && (from..=to).contains(&y)) || disc(cx, to, r, r * 1.25);
    if stream(15.0, 27.0, 31.0, 1.8) || stream(20.0, 22.0, 27.5, 1.5) || disc(15.0, 37.0, 1.3, 1.9) {
        return Some(BLOOD);
    }
    if disc(9.0, 41.6, 3.6, 1.0) {
        return Some(BLOOD);
    }
    (disc(10.5, 42.0, 8.5, 2.4) || disc(20.5, 43.0, 1.8, 0.9)).then_some(BLOOD_DARK)
}

fn dagger(x: f32, y: f32) -> Option<Rgb> {
    let (ax, ay) = (POMMEL.0 - TIP.0, POMMEL.1 - TIP.1);
    let len = ax.hypot(ay);
    let (ax, ay) = (ax / len, ay / len);
    // Along the axis from the tip, and across it (negative = upper left, the lit side).
    let (u, v) = ((x - TIP.0) * ax + (y - TIP.1) * ay, -(x - TIP.0) * ay + (y - TIP.1) * ax);
    let v = -v;
    if u < 0.0 {
        return None;
    }
    let lit = v > 0.0;
    if u <= 23.0 {
        let half = (u * 0.5).min(3.7);
        if v.abs() > half {
            return None;
        }
        // Blood up to a ragged line.
        if u < 13.0 + 2.0 * (v * 1.7).sin() {
            return Some(if lit { BLOOD } else { BLOOD_DARK });
        }
        return Some(match (v.abs() < 0.5, lit) {
            (true, _) => [120.0, 125.0, 135.0],
            (_, true) => [235.0, 238.0, 245.0],
            (_, false) => [160.0, 166.0, 178.0],
        });
    }
    let gold: Rgb = if lit { [245.0, 200.0, 90.0] } else { [175.0, 115.0, 35.0] };
    if u <= 26.0 {
        return (v.abs() <= 8.0).then_some(gold);
    }
    if u <= 34.5 && v.abs() <= 2.1 {
        let band = ((u - 26.0) / 1.7) as i32 % 2 == 0;
        return Some(if band { [120.0, 66.0, 30.0] } else { [78.0, 40.0, 18.0] });
    }
    ((u - 36.0).hypot(v) <= 3.0).then_some(gold)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_when_ready_grey_without_the_key() {
        let count = |px: &[u8], f: fn(&[u8]) -> bool| px.chunks_exact(4).filter(|p| p[3] > 200 && f(p)).count();
        let red = |p: &[u8]| p[0] > 100 && p[1] < 60 && p[2] < 60;
        let (on, off) = (pixels(true), pixels(false));
        assert_eq!(on.len(), (WIDTH * HEIGHT * 4) as usize);
        assert!(count(&on, red) > 100, "{}", count(&on, red));
        // Only the corner mark keeps its colour.
        assert!(count(&off, red) < 50, "{}", count(&off, red));
        // Colour-blind mode swaps corner green/red to sky-blue/orange.
        let blue = |p: &[u8]| p[2] > 180 && p[1] > 120 && p[0] < 90;
        let orange = |p: &[u8]| p[0] > 180 && p[1] > 70 && p[1] < 150 && p[2] < 40;
        let (cb_on, cb_off) = (pixels_with_palette(true, true), pixels_with_palette(false, true));
        assert!(count(&cb_on, blue) > 10, "expected blue corner mark in ready cb dagger");
        assert!(count(&cb_off, orange) > 10, "expected orange corner mark in not-ready cb dagger");
        assert_eq!(pixels(true), pixels_with_palette(true, false));
        if let Ok(dir) = std::env::var("RH_SHOT_DIR") {
            std::fs::write(format!("{dir}/dagger.rgba"), [on, off].concat()).unwrap();
        }
    }
}
