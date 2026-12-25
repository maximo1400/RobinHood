//! Font parsers: `SBFONT` (`.bfn` / `dialog.fnt`), `SBTTFT` (`.tfn`), and `manager.cfg` roles.
//!
//! SBFONT layout (little-endian):
//! - `0x00`: `"SBFONT"`, `u8 0`, `u8 version (2)`, `u16 0`
//! - `0x0a`: `char name[36]`
//! - `0x2e`: `u32 style` (used for TrueType only, `0x61e970`), `u32 height`, `u32` never used (`0x6170f3`), `u32 baseline`, `u32 glyph_count`, `i32 spacing`
//! - `0x46`: `glyph_count * { u16 unicode, u32 x, u32 width, i32 pre, i32 post }` (18 bytes each)
//! - colour strip: `u16 w, u16 h, u32 codec, u32 size, data` (RGB565)
//! - alpha strip:  `u16 w, u16 h, u32 codec, u32 size, data` (RGB565 grey; alpha = `(v & 31) / 31`)

use super::reader::{Reader, latin1};
use super::rgb565_to_rgb888;
use crate::text::lettering::Letters;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

/// Single glyph entry inside an [`BitmapFont`] atlas strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub codepoint: char,
    pub x: u32,
    pub width: u32,
    pub pre: i32,
    pub post: i32,
}

/// Decoded `SBFONT` bitmap font (`.bfn` or `.fnt`) with RGBA8888 atlas strip.
#[derive(Debug, Clone)]
pub struct BitmapFont {
    pub version: u8,
    pub name: String,
    pub style: u32,
    pub height: u32,
    pub unk: u32,
    /// Height used for vertical centring (file +0x3a, getter 0x616f40).
    pub baseline: u32,
    pub spacing: i32,
    pub strip_width: u32,
    /// Row-major RGBA8888 pixels of the horizontal glyph strip (`strip_width * height * 4`).
    pub strip_rgba: Vec<u8>,
    glyphs: HashMap<char, Glyph>,
    /// Drawn from outlines, at this scale **[eng]**.
    letters: Option<(Arc<Letters>, f32)>,
}

fn read_strip(r: &mut Reader, label: &str) -> Result<(u32, u32, Vec<u16>)> {
    let w = r.u16()? as u32;
    let h = r.u16()? as u32;
    let codec = r.u32()?;
    let size = r.u32()? as usize;
    let blob = r.bytes(size)?;
    let need = (w * h * 2) as usize;
    let mut raw = Vec::with_capacity(need);
    match codec {
        0 => raw.extend_from_slice(blob),
        1 => {
            flate2::read::ZlibDecoder::new(blob)
                .read_to_end(&mut raw)
                .context(label.to_string())?;
        }
        2 => {
            bzip2::read::BzDecoder::new(blob)
                .read_to_end(&mut raw)
                .context(label.to_string())?;
        }
        _ => bail!("{label}: unsupported codec {codec}"),
    }
    if raw.len() != need {
        bail!("{label}: got {} bytes, expected {need}", raw.len());
    }
    Ok((
        w,
        h,
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect(),
    ))
}

impl BitmapFont {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.bytes(6)? != b"SBFONT" {
            bail!("not an SBFONT file");
        }
        let _pad0 = r.u8()?;
        let version = r.u8()?;
        let _pad1 = r.u16()?;
        let name_bytes = r.bytes(36)?;
        let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(36);
        let name = latin1(&name_bytes[..nul]);

        let style = r.u32()?;
        let height = r.u32()?;
        let unk = r.u32()?;
        let baseline = r.u32()?;
        let glyph_count = r.u32()? as usize;
        let spacing = r.u32()? as i32;

        let mut glyphs = HashMap::with_capacity(glyph_count);
        for _ in 0..glyph_count {
            let code = r.u16()?;
            let codepoint = char::from_u32(code as u32)
                .with_context(|| format!("invalid glyph code {code:#x}"))?;
            let x = r.u32()?;
            let width = r.u32()?;
            let pre = r.u32()? as i32;
            let post = r.u32()? as i32;
            glyphs.insert(codepoint, Glyph { codepoint, x, width, pre, post });
        }

        let (cw, ch, color) = read_strip(&mut r, "SBFONT color")?;
        let (aw, ah, alpha) = read_strip(&mut r, "SBFONT alpha")?;
        if (cw, ch) != (aw, ah) || ch != height {
            bail!("SBFONT strip size mismatch: color {cw}x{ch}, alpha {aw}x{ah}, height {height}");
        }
        r.expect_end("SBFONT")?;

        let mut strip_rgba = Vec::with_capacity(color.len() * 4);
        for (&c, &a) in color.iter().zip(alpha.iter()) {
            let [rr, gg, bb] = rgb565_to_rgb888(c);
            let aa = (((a & 31) as u32 * 255 + 15) / 31) as u8;
            strip_rgba.extend_from_slice(&[rr, gg, bb, aa]);
        }

        Ok(Self {
            version,
            name,
            style,
            height,
            unk,
            baseline,
            spacing,
            strip_width: cw,
            strip_rgba,
            glyphs,
            letters: None,
        })
    }

    /// A font of [`Letters`], its strip still to be drawn.
    pub(crate) fn remade(
        name: String, height: u32, baseline: u32, strip_width: u32, glyphs: HashMap<char, Glyph>, letters: (Arc<Letters>, f32),
    ) -> Self {
        Self {
            version: 2, name, style: 0, height, unk: 0, baseline, spacing: 0, strip_width, strip_rgba: Vec::new(), glyphs, letters: Some(letters),
        }
    }

    /// The strip with `k` times the pixels each way, of a font that can be drawn at any size.
    pub fn fine_strip(&self, k: u32) -> Option<Vec<u8>> {
        self.letters.as_ref().map(|(l, scale)| l.strip(self, *scale, k))
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn glyphs(&self) -> impl Iterator<Item = Glyph> + '_ {
        self.glyphs.values().copied()
    }

    pub fn glyph(&self, ch: char) -> Option<Glyph> {
        self.glyphs.get(&ch).copied().or_else(|| self.glyphs.get(&'?').copied())
    }

    /// Horizontal advance in pixels for glyph `g`.
    #[inline]
    pub fn advance_of(&self, g: Glyph) -> i32 {
        g.pre + g.width as i32 + g.post + self.spacing
    }

    /// Horizontal advance in pixels for character `ch` (falling back to `'?'`).
    pub fn advance(&self, ch: char) -> i32 {
        self.glyph(ch).map_or(0, |g| self.advance_of(g))
    }

    /// Vertical centring flag 0x10 (0x6146b8..0x614738). A tight box keeps its top.
    pub fn center_offset(&self, box_height: i32) -> i32 {
        if box_height > self.height as i32 { (box_height - self.baseline as i32) / 2 } else { 0 }
    }

    /// Measure a single line (without wrapping) in pixels.
    pub fn measure_line(&self, text: &str) -> i32 {
        text.chars().map(|c| self.advance(c)).sum()
    }

    /// Return a scaled copy of this bitmap font at `scale` **[eng]**. Each glyph is resampled
    /// strictly within its own bounds (exact pixel doubling at integer scales, premultiplied-alpha
    /// bilinear at fractional scales) with a 1 px transparent gap so adjacent glyphs never bleed.
    pub fn scaled(&self, scale: f32) -> Self {
        if (scale - 1.0).abs() < 0.01 || scale <= 0.0 {
            return self.clone();
        }
        if let Some((letters, own)) = &self.letters {
            return letters.at(own * scale);
        }
        let scale_pct = (scale * 100.0).round() as u32;
        let dst_h = ((self.height as f32 * scale).round() as u32).max(1);
        let nearest = scale.fract() == 0.0;
        let mut sorted: Vec<Glyph> = self.glyphs.values().copied().collect();
        sorted.sort_unstable_by_key(|g| g.codepoint);

        let mut glyphs = HashMap::with_capacity(sorted.len());
        let mut placed: Vec<(Glyph, u32, u32)> = Vec::with_capacity(sorted.len());
        let mut cursor_x = 0u32;
        for g in sorted {
            let gw = if g.width == 0 { 0 } else { ((g.width as f32 * scale).round() as u32).max(1) };
            let scaled_g = Glyph {
                codepoint: g.codepoint,
                x: cursor_x,
                width: gw,
                pre: (g.pre as f32 * scale).round() as i32,
                post: (g.post as f32 * scale).round() as i32,
            };
            glyphs.insert(g.codepoint, scaled_g);
            if gw > 0 {
                placed.push((g, cursor_x, gw));
                cursor_x += gw + 1;
            }
        }
        let strip_width = cursor_x.max(1);
        let mut strip_rgba = vec![0u8; (strip_width * dst_h * 4) as usize];
        let src_w = self.strip_width as usize;
        let src_h = self.height;

        let sample = |gx: u32, sx: u32, sy: u32| -> [f32; 4] {
            let idx = (sy as usize * src_w + (gx + sx) as usize) * 4;
            let p = &self.strip_rgba[idx..idx + 4];
            let a = p[3] as f32;
            [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a]
        };

        for (g, dst_x, gw) in placed {
            let max_sx = (g.width - 1) as f32;
            let max_sy = (src_h - 1) as f32;
            for dy in 0..dst_h {
                for dx in 0..gw {
                    let out_idx = (dy as usize * strip_width as usize + (dst_x + dx) as usize) * 4;
                    if nearest {
                        let sx = ((dx as f32 / scale).floor() as u32).min(g.width - 1);
                        let sy = ((dy as f32 / scale).floor() as u32).min(src_h - 1);
                        let src_idx = (sy as usize * src_w + (g.x + sx) as usize) * 4;
                        strip_rgba[out_idx..out_idx + 4].copy_from_slice(&self.strip_rgba[src_idx..src_idx + 4]);
                    } else {
                        let fx = ((dx as f32 + 0.5) / scale - 0.5).clamp(0.0, max_sx);
                        let fy = ((dy as f32 + 0.5) / scale - 0.5).clamp(0.0, max_sy);
                        let x0 = fx.floor() as u32;
                        let y0 = fy.floor() as u32;
                        let x1 = (x0 + 1).min(g.width - 1);
                        let y1 = (y0 + 1).min(src_h - 1);
                        let tx = fx - x0 as f32;
                        let ty = fy - y0 as f32;
                        let p00 = sample(g.x, x0, y0);
                        let p10 = sample(g.x, x1, y0);
                        let p01 = sample(g.x, x0, y1);
                        let p11 = sample(g.x, x1, y1);
                        let mut acc = [0.0f32; 4];
                        let w00 = (1.0 - tx) * (1.0 - ty);
                        let w10 = tx * (1.0 - ty);
                        let w01 = (1.0 - tx) * ty;
                        let w11 = tx * ty;
                        for c in 0..4 {
                            acc[c] = p00[c] * w00 + p10[c] * w10 + p01[c] * w01 + p11[c] * w11;
                        }
                        let a = acc[3].round().clamp(0.0, 255.0) as u8;
                        if a > 0 {
                            let inv = 1.0 / acc[3];
                            strip_rgba[out_idx] = (acc[0] * inv).round().clamp(0.0, 255.0) as u8;
                            strip_rgba[out_idx + 1] = (acc[1] * inv).round().clamp(0.0, 255.0) as u8;
                            strip_rgba[out_idx + 2] = (acc[2] * inv).round().clamp(0.0, 255.0) as u8;
                            strip_rgba[out_idx + 3] = a;
                        }
                    }
                }
            }
        }

        Self {
            version: self.version,
            name: format!("{}@{scale_pct}", self.name),
            style: self.style,
            height: dst_h,
            unk: self.unk,
            baseline: (self.baseline as f32 * scale).round() as u32,
            spacing: (self.spacing as f32 * scale).round() as i32,
            strip_width,
            strip_rgba,
            glyphs,
            letters: None,
        }
    }
}

/// `SBTTFT` TrueType font descriptor (`.tfn`, 90 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtfFont {
    pub version: u8,
    pub name: String,
    pub bold: bool,
    pub size: u32,
    pub face: String,
    pub color: [u8; 3],
    pub pad: u8,
}

impl TtfFont {
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() != 90 {
            bail!("SBTTFT expected 90 bytes, got {}", data.len());
        }
        let mut r = Reader::new(data);
        if r.bytes(6)? != b"SBTTFT" {
            bail!("not an SBTTFT file");
        }
        let _pad0 = r.u8()?;
        let version = r.u8()?;
        let _pad1 = r.u16()?;
        let name_b = r.bytes(36)?;
        let name = latin1(&name_b[..name_b.iter().position(|&b| b == 0).unwrap_or(36)]);
        let bold = r.u32()? != 0;
        let size = r.u32()?;
        let face_b = r.bytes(32)?;
        let face = latin1(&face_b[..face_b.iter().position(|&b| b == 0).unwrap_or(32)]);
        let color = [r.u8()?, r.u8()?, r.u8()?];
        let pad = r.u8()?;
        r.expect_end("SBTTFT")?;
        Ok(Self { version, name, bold, size, face, color, pad })
    }
}

/// Single entry in `DATA/Interface/Fonts/manager.cfg`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontRole {
    pub role: String,
    pub bitmap_font: Option<String>,
    pub ttf_font: Option<String>,
}

/// Parse `manager.cfg` mapping UI roles to `.bfn`/`.fnt` and `.tfn` files.
pub fn parse_manager_cfg(text: &str) -> Result<Vec<FontRole>> {
    let mut roles = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let (role, rest) = line
            .split_once(':')
            .with_context(|| format!("manager.cfg:{}: missing ':' in {:?}", line_no + 1, line))?;
        let mut parts = rest.splitn(2, ',');
        let bfn = parts.next().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let tfn = parts.next().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        roles.push(FontRole { role: role.trim().to_string(), bitmap_font: bfn, ttf_font: tfn });
    }
    Ok(roles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_real_fonts_and_manager_cfg() {
        let gd = game_data!();
        let font_dir = gd.require(&["DATA", "Interface", "Fonts"]).unwrap();
        let mut bfn_count = 0;
        let mut tfn_count = 0;
        for entry in std::fs::read_dir(&font_dir).unwrap().flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
            let data = std::fs::read(&p).unwrap();
            match ext.as_str() {
                "bfn" | "fnt" => {
                    let f = BitmapFont::parse(&data).unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
                    assert!(f.glyph_count() >= 161, "{}", p.display());
                    assert_eq!(f.strip_rgba.len(), (f.strip_width * f.height * 4) as usize);
                    assert_eq!(f.center_offset(f.height as i32), 0);
                    assert_eq!(f.center_offset(f.height as i32 - 1), 0);
                    assert_eq!(f.center_offset(40), (40 - f.baseline as i32) / 2);
                    bfn_count += 1;
                }
                "tfn" => {
                    let t = TtfFont::parse(&data).unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
                    assert!(!t.face.is_empty());
                    tfn_count += 1;
                }
                _ => {}
            }
        }
        assert_eq!(bfn_count, 11);
        assert_eq!(tfn_count, 16);

        let cfg_bytes = gd.read(&["DATA", "Interface", "Fonts", "manager.cfg"]).unwrap();
        let roles = parse_manager_cfg(&latin1(&cfg_bytes)).unwrap();
        assert_eq!(roles.len(), 20);
        for r in &roles {
            if let Some(bfn) = &r.bitmap_font {
                assert!(gd.find(&["DATA", "Interface", "Fonts", bfn]).is_some(), "missing {bfn}");
            }
            if let Some(tfn) = &r.ttf_font {
                assert!(gd.find(&["DATA", "Interface", "Fonts", tfn]).is_some(), "missing {tfn}");
            }
        }
    }

    #[test]
    fn scaled_bitmap_font_preserves_glyphs_and_separators() {
        let gd = game_data!();
        let data = gd.read(&["DATA", "Interface", "Fonts", "Scroll.bfn"]).unwrap();
        let base = BitmapFont::parse(&data).unwrap();
        for scale in [1.25f32, 1.5, 2.0] {
            let scaled = base.scaled(scale);
            assert_eq!(scaled.glyph_count(), base.glyph_count());
            assert_eq!(scaled.height, (base.height as f32 * scale).round() as u32);
            assert!(scaled.measure_line("Robin Hood") > base.measure_line("Robin Hood"));
            // Every non-empty glyph has opaque pixels and a 1 px transparent separator after it.
            let g = scaled.glyph('R').unwrap();
            assert!(g.width > base.glyph('R').unwrap().width);
            let mut non_zero_alpha = 0usize;
            for y in 0..scaled.height {
                for dx in 0..g.width {
                    let a = scaled.strip_rgba[((y * scaled.strip_width + g.x + dx) * 4 + 3) as usize];
                    if a > 0 {
                        non_zero_alpha += 1;
                    }
                }
                let sep_x = g.x + g.width;
                if sep_x < scaled.strip_width {
                    let sep_a = scaled.strip_rgba[((y * scaled.strip_width + sep_x) * 4 + 3) as usize];
                    assert_eq!(sep_a, 0, "scale {scale}: separator column leaked at y={y}");
                }
            }
            assert!(non_zero_alpha > 0);
        }
    }
}
