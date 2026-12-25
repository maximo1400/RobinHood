//! RGB565 tint, FACE occlusion and shadows in draw order. See notes/rendering.md.
//! Game.exe FUN_005bba00 FUN_00504cd0 FUN_005046e0 FUN_005bbf20 FUN_005bc3c0 FUN_005ec5f0 FUN_00622550

use crate::ai::perception::Prism;
use crate::formats::level::{FaceMask, Level, point_in_poly, polyline_above};
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT};

/// FUN_005ef320
pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16 & 0xf8) << 5 | (g as u16 & 0xfc)) << 3) | (b as u16 >> 3)
}

/// FUN_004c7d50
pub const MODE_FOG: u32 = 2;
pub const MODE_NIGHT: u32 = 4;
const MODE_DAY: u32 = 0;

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

/// Opacity of a translucent shadow in percent: 40, 10 in fog; of a silhouetted NPC 60, 40 in fog (`+0x48`, `+0x4a`,
/// `0x4c1807..0x4c1845`; read `0x486d3f`, `0x4a862b`) [bin].
pub const fn shadow_percent(mode: u32, blipped: bool) -> u32 {
    match (mode == MODE_FOG, blipped) {
        (false, false) | (true, true) => 40,
        (true, false) => 10,
        (false, true) => 60,
    }
}

/// Brightness the ground keeps under a shadow, in 1/256 (`FUN_005ec5f0`).
pub const fn shadow_factor(mode: u32, blipped: bool) -> u32 {
    (100 - shadow_percent(mode, blipped)) * 256 / 100
}

const SHADOW_FACTOR: u32 = shadow_factor(MODE_DAY, false);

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

/// [`masks_hiding`] of a character in the air at the world point `p` (x, y on the ground plane, z): the masks of every
/// layer whose `back` line he is behind, or with a sight obstacle he is under (`FUN_004ee120` mode 2, `0x5246c0`) [bin].
pub fn masks_hiding_airborne(level: &Level, prisms: &[Prism], frame: (i32, i32, i32, i32), p: (f32, f32, f32), out: &mut Vec<usize>) {
    let (fx, fy, fw, fh) = frame;
    let under = |&o: &u16| prisms.get(usize::from(o)).is_some_and(|q| q.contains(p.0, p.1) && q.bottom.at(p.0, p.1) > p.2);
    out.clear();
    out.extend(level.masks.iter().enumerate().filter_map(|(i, m)| {
        (m.flags & 2 != 0
            && i32::from(m.x) < fx + fw
            && fx < i32::from(m.x) + i32::from(m.w)
            && i32::from(m.y) < fy + fh
            && fy < i32::from(m.y) + i32::from(m.h)
            && (polyline_above(&m.back, p.0, p.1) || m.obstacles.iter().any(under)))
        .then_some(i)
    }));
}

/// Uniform grid over the level's drawable FACE masks (`flags & 1`) **[eng]**: [`MaskIndex::hiding`]
/// gives exactly [`masks_hiding`] (same masks, ascending), testing only the masks whose cells
/// the frame overlaps instead of every mask of the level for every character every frame.
#[derive(Debug, Clone, Default)]
pub struct MaskIndex {
    x0: i32,
    y0: i32,
    cols: i32,
    rows: i32,
    /// Ascending mask indices per cell, row-major.
    cells: Vec<Vec<u32>>,
}

const MASK_CELL: i32 = 128;

impl MaskIndex {
    pub fn new(level: &Level) -> MaskIndex {
        let rect = |m: &FaceMask| (m.x as i32, m.y as i32, m.x as i32 + m.w as i32, m.y as i32 + m.h as i32);
        let drawn = || level.masks.iter().enumerate().filter(|(_, m)| m.flags & 1 != 0 && m.w > 0 && m.h > 0);
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (_, m) in drawn() {
            let r = rect(m);
            (x0, y0, x1, y1) = (x0.min(r.0), y0.min(r.1), x1.max(r.2), y1.max(r.3));
        }
        if x0 >= x1 || y0 >= y1 {
            return MaskIndex::default();
        }
        let cols = (x1 - x0 + MASK_CELL - 1) / MASK_CELL;
        let rows = (y1 - y0 + MASK_CELL - 1) / MASK_CELL;
        let mut idx = MaskIndex { x0, y0, cols, rows, cells: vec![Vec::new(); (cols * rows) as usize] };
        for (i, m) in drawn() {
            let r = rect(m);
            let (c0, r0, c1, r1) = idx.span(r.0, r.1, r.2, r.3);
            for row in r0..=r1 {
                for col in c0..=c1 {
                    idx.cells[(row * cols + col) as usize].push(i as u32);
                }
            }
        }
        idx
    }

    /// Cells (inclusive, clamped to the grid) touched by the half-open rect `x0..x1, y0..y1`.
    fn span(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> (i32, i32, i32, i32) {
        let c = |v: i32, o: i32, n: i32| ((v - o).div_euclid(MASK_CELL)).clamp(0, n - 1);
        (c(x0, self.x0, self.cols), c(y0, self.y0, self.rows), c(x1 - 1, self.x0, self.cols), c(y1 - 1, self.y0, self.rows))
    }

    /// [`masks_hiding`] into `out` (cleared first).
    pub fn hiding(&self, level: &Level, layer: u16, frame: (i32, i32, i32, i32), feet: (f32, f32), out: &mut Vec<usize>) {
        out.clear();
        let (fx, fy, fw, fh) = frame;
        if self.cells.is_empty() || fw <= 0 || fh <= 0 {
            return;
        }
        let (c0, r0, c1, r1) = self.span(fx, fy, fx + fw, fy + fh);
        for row in r0..=r1 {
            for col in c0..=c1 {
                out.extend(self.cells[(row * self.cols + col) as usize].iter().map(|&i| i as usize));
            }
        }
        if r0 != r1 || c0 != c1 {
            out.sort_unstable();
            out.dedup();
        }
        out.retain(|&i| {
            let m = &level.masks[i];
            m.layer == layer
                && (m.x as i32) < fx + fw
                && fx < m.x as i32 + m.w as i32
                && (m.y as i32) < fy + fh
                && fy < m.y as i32 + m.h as i32
                && m.is_behind(feet.0, feet.1)
        });
    }
}

/// FUN_004e9570
pub fn in_lit_zone(level: &Level, mode: u32, layer: u16, p: (f32, f32)) -> bool {
    level.dark_zones.iter().any(|z| z.layer == layer && z.modes & mode != 0 && point_in_poly(&z.poly, p.0, p.1))
}

/// Without `outline`: covered pixels become transparent (`FUN_005bbf20`).
/// FUN_005bc3c0
pub fn apply_mask(buf: &mut [u16], w: i32, h: i32, fx: i32, fy: i32, m: &DecodedMask, outline: Option<u16>) {
    apply_mask_scaled::<1>(buf, w, h, fx, fy, m, outline);
}

/// Texture dimensions are texels. FACE bits, placement and outline width stay in map pixels.
pub(crate) fn apply_mask_scaled<const S: i32>(
    buf: &mut [u16], w: i32, h: i32, fx: i32, fy: i32, m: &DecodedMask, outline: Option<u16>,
) {
    let (ox, oy) = ((m.x - fx) * S, (m.y - fy) * S);
    let x0 = ox.max(0);
    let x1 = (ox + m.w * S).min(w);
    let y0 = oy.max(0);
    let y1 = (oy + m.h * S).min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let solid = |c: u16| if c == KEY_SHADOW || c == KEY_TRANSPARENT_ALT { KEY_TRANSPARENT } else { c };
    for y in y0..y1 {
        let row = (y * w) as usize;
        for x in x0..x1 {
            if !m.bit((x - ox) / S, (y - oy) / S) {
                continue;
            }
            let i = row + x as usize;
            buf[i] = match outline {
                None => KEY_TRANSPARENT,
                Some(col) => {
                    let a = solid(buf[i]);
                    let edge = x < x1 - S && {
                        let b = solid(buf[i + S as usize]);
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
        let f = |mode, blip| shadow_factor(mode, blip);
        assert_eq!((f(MODE_DAY, false), f(MODE_NIGHT, false), f(MODE_FOG, false)), (153, 153, 230));
        assert_eq!((f(MODE_DAY, true), f(MODE_NIGHT, true), f(MODE_FOG, true)), (102, 102, 153));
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
    fn hd_masks_expand_each_face_bit_and_outline_to_two_texels() {
        let m = DecodedMask { x: 11, y: 6, w: 4, h: 1, stride: 1, bits: vec![0xE0] };
        for col in [None, Some(0xf800)] {
            let mut one = [KEY_SHADOW, 42, 42, KEY_TRANSPARENT, 42].repeat(3);
            let double = |px: &[u16]| -> Vec<u16> {
                px.chunks_exact(5).flat_map(|row| row.iter().flat_map(|&c| [c, c]).collect::<Vec<_>>().repeat(2)).collect()
            };
            let mut two = double(&one);
            apply_mask(&mut one, 5, 3, 10, 5, &m, col);
            apply_mask_scaled::<2>(&mut two, 10, 6, 10, 5, &m, col);
            assert_eq!(two, double(&one));
        }
    }

    /// The grid finds exactly what the full scan finds, on every level's masks.
    #[test]
    fn mask_index_matches_full_scan() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        for mission in ["H04_Lei_VL", "H01_Lin_VL", "Tac03_FoC_MP"] {
            let scene = crate::scene::Scene::load(&gd, mission).unwrap();
            let lv = &scene.level;
            let idx = MaskIndex::new(lv);
            let mut out = Vec::new();
            let mut hits = 0;
            let (w, h) = (scene.backdrop.width as i32, scene.backdrop.height as i32);
            for layer in 0..4u16 {
                for y in (-100..h + 100).step_by(37) {
                    for x in (-100..w + 100).step_by(41) {
                        let frame = (x, y, 30 + (x % 90).abs(), 60 + (y % 70).abs());
                        let feet = ((x + frame.2 / 2) as f32, (y + frame.3) as f32 - 3.0);
                        let want = masks_hiding(lv, layer, frame, feet);
                        idx.hiding(lv, layer, frame, feet, &mut out);
                        assert_eq!(out, want, "{mission} layer {layer} frame {frame:?}");
                        hits += want.len();
                    }
                }
            }
            assert!(hits > 0, "{mission}: no mask ever hides");
        }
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
