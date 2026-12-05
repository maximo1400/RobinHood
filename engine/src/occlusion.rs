//! Character occlusion (FACE masks), night/fog tint and shadow maths, as done by Game.exe.
//! Pure functions on RGB565 sprite buffers; no SDL. Findings and addresses: `notes/rendering.md`.
//!
//! Draw order in the original (`FUN_005bba00`, per character frame):
//! 1. unpack the frame into a 16-bit buffer, tinted for night/fog (`FUN_00504cd0` → `FUN_005046e0`);
//! 2. clear the pixels covered by every FACE mask the character stands behind (`FUN_005bbf20`), or
//!    turn them into a 1-pixel silhouette outline when the outline option is on (`FUN_005bc3c0`);
//! 3. blit; pixels equal to the shadow colour darken the destination (`FUN_005ec5f0` →
//!    `FUN_00622550`), every other non-key pixel is copied.

use crate::formats::level::{FaceMask, Level, point_in_poly};
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};

/// `FUN_005ef320` for a 16-bit (RGB565) display.
pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16 & 0xf8) << 5 | (g as u16 & 0xfc)) << 3) | (b as u16 >> 3)
}

/// Lighting modes (FOOT `mode`, `+0x4ad0`) that change the rendering. The test in `FUN_004c7d50`
/// is an equality, not a bit test.
pub const MODE_FOG: u32 = 2;
pub const MODE_NIGHT: u32 = 4;

/// Per-pixel blend toward a colour (`FUN_005046e0` / palette version `FUN_00504830`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tint {
    /// Percentage of the original pixel kept.
    pub keep: u32,
    pub color: u16,
}

/// Night: tint mode 1, 50 % toward RGB(0, 30, 60).
pub const NIGHT_TINT: Tint = Tint { keep: 50, color: rgb565(0, 30, 60) };
/// Fog: tint mode 2, 60 % kept, 40 % toward white.
pub const FOG_TINT: Tint = Tint { keep: 60, color: 0xFFFF };

/// Character tint for a mission lighting mode (`FUN_004c7d50`: mode 2 → tint 2, mode 4 → tint 1).
pub fn tint_for_mode(mode: u32) -> Option<Tint> {
    match mode {
        MODE_FOG => Some(FOG_TINT),
        MODE_NIGHT => Some(NIGHT_TINT),
        _ => None,
    }
}

/// Exact `FUN_005046e0` arithmetic (16-bit branch). Keys are left alone. Green keeps only its top
/// five bits (`>> 5 & 0x3e`), as in the original.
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

/// Shadow colour `+0x4aa6` set in `FUN_004c0510`: the value the loader substitutes for the 0x001F key
/// (`FUN_005e3919`, palettes via `FUN_00504b80`). It is only *visible* where a sprite is drawn with
/// a plain colour-keyed blit (map elements whose FLIM flag `+0xa8` is 0); translucent blits use it
/// as a marker only.
pub fn shadow_color(mode: u32) -> u16 {
    match mode {
        MODE_FOG => rgb565(0x55, 0x4d, 0x5a),
        MODE_NIGHT => rgb565(0, 0, 0),
        _ => rgb565(0x2d, 0x2d, 0x23),
    }
}

/// Shadow strength in percent: `*(DAT_006c0b1c + 0x48)`, set to 40 in `FUN_00503ba0`.
pub const SHADOW_PERCENT: u32 = 40;
/// Destination multiplier out of 256 (`FUN_005ec5f0`: `(100 - pct) * 256 / 100` = 153).
pub const SHADOW_FACTOR: u32 = (100 - SHADOW_PERCENT) * 256 / 100;

/// `FUN_00622028`/`FUN_00622550` (MMX `pmulhw`): each RGB565 channel of the destination is
/// multiplied by `SHADOW_FACTOR / 256`, rounding down.
pub fn darken(dst: u16) -> u16 {
    let d = dst as u32;
    let r = ((d >> 11) * SHADOW_FACTOR) >> 8;
    let g = (((d >> 5) & 0x3f) * SHADOW_FACTOR) >> 8;
    let b = ((d & 0x1f) * SHADOW_FACTOR) >> 8;
    ((r << 11) | (g << 5) | b) as u16
}

/// A FACE mask decoded to packed bits, ready to apply.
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

/// Indices of the masks a character hides behind (`FUN_004ede00`, draw mode 0): same layer, flag
/// bit 0, mask rectangle intersects the frame rectangle, and the feet are above the `front`
/// polyline (`FUN_005243a0`).
///
/// Confirmed in `Game.exe`: `FUN_004ede00` NEVER tests the `back` polyline (`flags & 2`,
/// `FUN_00524530`). The `back` polyline is registered separately on the level's special layer
/// (`level+0x3e9c`, `FUN_004eddb0`) and tested only by `FUN_004ee120` (draw modes 1/2, see
/// [`masks_hiding_3d`]).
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

/// Indices of the masks an elevated 3D sprite hides behind (`FUN_004ee120`, draw modes 1/2):
/// masks on the level's special layer (`flags & 2 != 0`), intersecting `frame`, whose `back`
/// polyline lies strictly below `ground_pos` (`FUN_00524530`: `y_back > ground_pos.1`).
pub fn masks_hiding_3d(level: &Level, frame: (i32, i32, i32, i32), ground_pos: (f32, f32)) -> Vec<usize> {
    let (fx, fy, fw, fh) = frame;
    level
        .masks
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m.flags & 2 != 0
                && (m.x as i32) < fx + fw
                && fx < m.x as i32 + m.w as i32
                && (m.y as i32) < fy + fh
                && fy < m.y as i32 + m.h as i32
                && m.is_behind_back(ground_pos.0, ground_pos.1)
        })
        .map(|(i, _)| i)
        .collect()
}

/// `FUN_004e9570` with DARK zones: is the point inside a zone of this layer enabled in `mode`?
pub fn in_lit_zone(level: &Level, mode: u32, layer: u16, p: (f32, f32)) -> bool {
    level.dark_zones.iter().any(|z| z.layer == layer && z.modes & mode != 0 && point_in_poly(&z.poly, p.0, p.1))
}

/// Apply one mask to a `w × h` sprite buffer whose top-left is at map `(fx, fy)`.
///
/// Without `outline`: covered pixels become transparent (`FUN_005bbf20`). With `outline`
/// (`FUN_005bc3c0`): a covered pixel becomes the outline colour when it and its right neighbour
/// differ and one of them is transparent (shadow counts as transparent), else transparent. The
/// right neighbour is not tested for the last column of the covered run, as in the original.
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
        // white at night: r = 31*50/100 + 0 = 15, g = (62*50/100 + 6*50/100)=31+3=34 -> &0x3e = 34,
        // b = 15 + 7*50/100 = 15+3 = 18.
        let c = tint_pixel(0xFFFF, NIGHT_TINT);
        assert_eq!((c >> 11, (c >> 5) & 0x3f, c & 0x1f), (15, 34, 18));
        // black in fog: 40 % toward white.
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
        // 4x1 sprite: T X X T ; mask covers all 4 pixels.
        let m = DecodedMask { x: 10, y: 5, w: 4, h: 1, stride: 1, bits: vec![0xF0] };
        let mut b = vec![KEY_TRANSPARENT, 0x1234, 0x1234, KEY_TRANSPARENT];
        apply_mask(&mut b, 4, 1, 10, 5, &m, None);
        assert!(b.iter().all(|&c| c == KEY_TRANSPARENT));
        let mut b = vec![KEY_TRANSPARENT, 0x1234, 0x1234, KEY_TRANSPARENT];
        apply_mask(&mut b, 4, 1, 10, 5, &m, Some(0xF800));
        assert_eq!(b, vec![0xF800, KEY_TRANSPARENT, 0xF800, KEY_TRANSPARENT]);
        // offset: mask starts 2 px right of the sprite and only covers bit 0 (its column 0).
        let m = DecodedMask { x: 12, y: 5, w: 8, h: 1, stride: 1, bits: vec![0x80] };
        let mut b = vec![1, 2, 3, 4];
        apply_mask(&mut b, 4, 1, 10, 5, &m, None);
        assert_eq!(b, vec![1, 2, KEY_TRANSPARENT, 4]);
    }

    #[test]
    fn draw_mode_0_ignores_back_polyline_while_3d_uses_back() {
        // Mask has both `front` (y = 200) and `back` (y = 280), flags = 3 (front + back).
        // Per Game.exe FUN_004ede00 (draw mode 0), normal characters only test `front`:
        // - feet at y = 240 are below `front` (200) -> NOT hidden in mode 0,
        //   even though y = 240 is above `back` (280).
        // Per FUN_004ee120 (draw mode 1/2), 3D objects test `back` (`FUN_00524530`):
        // - ground_pos at y = 240 IS above `back` (280) -> hidden in mode 1/2.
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
        // Above both front and back: hidden in both modes.
        assert_eq!(masks_hiding(&level, 0, frame, (50.0, 180.0)), vec![0]);
        assert_eq!(masks_hiding_3d(&level, frame, (50.0, 180.0)), vec![0]);
        // Between front (200) and back (280): visible in mode 0, hidden in mode 1/2.
        assert!(masks_hiding(&level, 0, frame, (50.0, 240.0)).is_empty());
        assert_eq!(masks_hiding_3d(&level, frame, (50.0, 240.0)), vec![0]);
        // Below both front and back: visible in both modes.
        assert!(masks_hiding(&level, 0, frame, (50.0, 300.0)).is_empty());
        assert!(masks_hiding_3d(&level, frame, (50.0, 300.0)).is_empty());
        // Mask without bit 1 is never returned by mode 1/2.
        level.masks[0].flags = 1;
        assert!(masks_hiding_3d(&level, frame, (50.0, 180.0)).is_empty());
    }
}
