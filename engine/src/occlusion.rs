//! RGB565 tint, FACE occlusion and shadows in draw order. See notes/rendering.md.
//! Game.exe FUN_005bba00 FUN_00504cd0 FUN_005046e0 FUN_005bbf20 FUN_005bc3c0 FUN_005ec5f0 FUN_00622550

use crate::formats::level::{FaceMask, Level, point_in_poly};
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};

/// FUN_005ef320
pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16 & 0xf8) << 5 | (g as u16 & 0xfc)) << 3) | (b as u16 >> 3)
}

/// FUN_004c7d50
pub const MODE_FOG: u32 = 2;
pub const MODE_NIGHT: u32 = 4;

/// Per-pixel blend toward a colour (`FUN_005046e0` / palette version `FUN_00504830`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tint {
    /// Percentage of the original pixel kept.
    pub keep: u32,
    pub color: u16,
}

pub const NIGHT_TINT: Tint = Tint { keep: 50, color: rgb565(0, 30, 60) };
pub const FOG_TINT: Tint = Tint { keep: 60, color: 0xFFFF };

/// FUN_004c7d50
pub fn tint_for_mode(mode: u32) -> Option<Tint> {
    match mode {
        MODE_FOG => Some(FOG_TINT),
        MODE_NIGHT => Some(NIGHT_TINT),
        _ => None,
    }
}

/// FUN_005046e0
pub fn tint_pixel(c: u16, t: Tint) -> u16 {
    if matches!(c, KEY_TRANSPARENT | KEY_TRANSPARENT_ALT | KEY_SHADOW) {
        return c;
    }
    let (p, q) = (t.keep, 100 - t.keep);
    let col = t.color as u32;
    let c = c as u32;
    let g = (((((c >> 5) & 0x3e) * p) / 100 + (((col >> 5) & 0x3e) * q) / 100) * 0x20) & 0x7c0;
    let r = (((c >> 11) * p) / 100 + ((col >> 11) * q) / 100) * 0x800;
    let b = (((c & 0x1f) * p) / 100 + ((col & 0x1f) * q) / 100) & 0x1f;
    (g | r | b) as u16
}

/// FUN_004c0510 FUN_005e3919 FUN_00504b80
pub fn shadow_color(mode: u32) -> u16 {
    match mode {
        MODE_FOG => rgb565(0x55, 0x4d, 0x5a),
        MODE_NIGHT => rgb565(0, 0, 0),
        _ => rgb565(0x2d, 0x2d, 0x23),
    }
}

/// DAT_006c0b1c FUN_00503ba0
pub const SHADOW_PERCENT: u32 = 40;
/// FUN_005ec5f0
pub const SHADOW_FACTOR: u32 = (100 - SHADOW_PERCENT) * 256 / 100;

/// FUN_00622028 FUN_00622550
pub fn darken(dst: u16) -> u16 {
    let d = dst as u32;
    let r = ((d >> 11) * SHADOW_FACTOR) >> 8;
    let g = (((d >> 5) & 0x3f) * SHADOW_FACTOR) >> 8;
    let b = ((d & 0x1f) * SHADOW_FACTOR) >> 8;
    ((r << 11) | (g << 5) | b) as u16
}

#[derive(Debug, Clone)]
pub struct DecodedMask {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub stride: usize,
    pub bits: Vec<u8>,
}

impl DecodedMask {
    pub fn new(m: &FaceMask) -> anyhow::Result<Self> {
        Ok(DecodedMask {
            x: m.x as i32,
            y: m.y as i32,
            w: m.w as i32,
            h: m.h as i32,
            stride: m.stride(),
            bits: m.row_bits()?,
        })
    }

    #[inline]
    pub fn bit(&self, mx: i32, my: i32) -> bool {
        let byte = self.bits[my as usize * self.stride + (mx as usize >> 3)];
        byte & (0x80 >> (mx & 7)) != 0
    }
}

/// Confirmed in `Game.exe`: `FUN_004ede00` NEVER tests the `back` polyline (`flags & 2`, `FUN_00524530`).
/// FUN_005243a0 FUN_004eddb0 FUN_004ee120
pub fn masks_hiding(level: &Level, layer: u16, frame: (i32, i32, i32, i32), feet: (f32, f32)) -> Vec<usize> {
    let (fx, fy, fw, fh) = frame;
    level
        .masks
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.layer == layer
                && m.flags & 1 != 0
                && (m.x as i32) < fx + fw
                && fx < m.x as i32 + m.w as i32
                && (m.y as i32) < fy + fh
                && fy < m.y as i32 + m.h as i32
                && m.is_behind(feet.0, feet.1)
        })
        .map(|(i, _)| i)
        .collect()
}

/// FUN_004e9570
pub fn in_lit_zone(level: &Level, mode: u32, layer: u16, p: (f32, f32)) -> bool {
    level.dark_zones.iter().any(|z| z.layer == layer && z.modes & mode != 0 && point_in_poly(&z.poly, p.0, p.1))
}

/// Without `outline`: covered pixels become transparent (`FUN_005bbf20`).
/// FUN_005bc3c0
pub fn apply_mask(buf: &mut [u16], w: i32, h: i32, fx: i32, fy: i32, m: &DecodedMask, outline: Option<u16>) {
    let (ox, oy) = (m.x - fx, m.y - fy);
    let x0 = ox.max(0);
    let x1 = (ox + m.w).min(w);
    let y0 = oy.max(0);
    let y1 = (oy + m.h).min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let solid = |c: u16| if c == KEY_SHADOW || c == KEY_TRANSPARENT_ALT { KEY_TRANSPARENT } else { c };
    for y in y0..y1 {
        let row = (y * w) as usize;
        for x in x0..x1 {
            if !m.bit(x - ox, y - oy) {
                continue;
            }
            let i = row + x as usize;
            buf[i] = match outline {
                None => KEY_TRANSPARENT,
                Some(col) => {
                    let a = solid(buf[i]);
                    let edge = x < x1 - 1 && {
                        let b = solid(buf[i + 1]);
                        a != b && (a == KEY_TRANSPARENT || b == KEY_TRANSPARENT)
                    };
                    if edge { col } else { KEY_TRANSPARENT }
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_match_ef320() {
        assert_eq!(rgb565(0, 30, 60), 0x00E7);
        assert_eq!(rgb565(0xff, 0xff, 0xff), 0xFFFF);
        assert_eq!(shadow_color(0), (0x28 << 8) | (0x2c << 3) | 4);
        assert_eq!(SHADOW_FACTOR, 153);
    }

    #[test]
    fn tint_math() {
        let c = tint_pixel(0xFFFF, NIGHT_TINT);
        assert_eq!((c >> 11, (c >> 5) & 0x3f, c & 0x1f), (15, 34, 18));
        let c = tint_pixel(0x0000, FOG_TINT);
        assert_eq!((c >> 11, (c >> 5) & 0x3f, c & 0x1f), (12, 24, 12));
        assert_eq!(tint_pixel(KEY_SHADOW, FOG_TINT), KEY_SHADOW);
        assert_eq!(tint_pixel(KEY_TRANSPARENT, NIGHT_TINT), KEY_TRANSPARENT);
    }

    #[test]
    fn darken_math() {
        assert_eq!(darken(0xFFFF), (18 << 11) | (37 << 5) | 18);
        assert_eq!(darken(0), 0);
    }

    #[test]
    fn mask_clears_and_outlines() {
        let m = DecodedMask { x: 10, y: 5, w: 4, h: 1, stride: 1, bits: vec![0xF0] };
        let mut b = vec![KEY_TRANSPARENT, 0x1234, 0x1234, KEY_TRANSPARENT];
        apply_mask(&mut b, 4, 1, 10, 5, &m, None);
        assert!(b.iter().all(|&c| c == KEY_TRANSPARENT));
        let mut b = vec![KEY_TRANSPARENT, 0x1234, 0x1234, KEY_TRANSPARENT];
        apply_mask(&mut b, 4, 1, 10, 5, &m, Some(0xF800));
        assert_eq!(b, vec![0xF800, KEY_TRANSPARENT, 0xF800, KEY_TRANSPARENT]);
        let m = DecodedMask { x: 12, y: 5, w: 8, h: 1, stride: 1, bits: vec![0x80] };
        let mut b = vec![1, 2, 3, 4];
        apply_mask(&mut b, 4, 1, 10, 5, &m, None);
        assert_eq!(b, vec![1, 2, KEY_TRANSPARENT, 4]);
    }

    #[test]
    fn draw_mode_0_ignores_back_polyline() {
        // FUN_004ede00
        let mut level = Level::default();
        level.masks.push(FaceMask {
            layer: 0,
            flags: 3,
            front: vec![(0, 200), (100, 200)],
            back: vec![(0, 280), (100, 280)],
            x: 0,
            y: 100,
            w: 100,
            h: 200,
            data: Vec::new(),
            obstacles: Vec::new(),
        });
        let frame = (20, 150, 40, 80);
        assert_eq!(masks_hiding(&level, 0, frame, (50.0, 180.0)), vec![0]);
        assert!(masks_hiding(&level, 0, frame, (50.0, 240.0)).is_empty());
        assert!(masks_hiding(&level, 0, frame, (50.0, 300.0)).is_empty());
    }
}
