//! Font parsers: `SBFONT` (`.bfn` / `dialog.fnt`), `SBTTFT` (`.tfn`), and `manager.cfg` roles.
//!
//! SBFONT layout (little-endian):
//! - `0x00`: `"SBFONT"`, `u8 0`, `u8 version (2)`, `u16 0`
//! - `0x0a`: `char name[36]`
//! - `0x2e`: `u32 style`, `u32 height`, `u32 unk`, `u32 baseline`, `u32 glyph_count`, `i32 spacing`
//! - `0x46`: `glyph_count * { u16 unicode, u32 x, u32 width, i32 pre, i32 post }` (18 bytes each)
//! - colour strip: `u16 w, u16 h, u32 codec, u32 size, data` (RGB565)
//! - alpha strip:  `u16 w, u16 h, u32 codec, u32 size, data` (RGB565 grey; alpha = `(v & 31) / 31`)

use super::reader::{Reader, latin1};
use super::rgb565_to_rgb888;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::Read;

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
    pub baseline: u32,
    pub spacing: i32,
    pub strip_width: u32,
    /// Row-major RGBA8888 pixels of the horizontal glyph strip (`strip_width * height * 4`).
    pub strip_rgba: Vec<u8>,
    glyphs: HashMap<char, Glyph>,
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
        })
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn glyph(&self, ch: char) -> Option<Glyph> {
        self.glyphs.get(&ch).copied().or_else(|| self.glyphs.get(&'?').copied())
    }

    pub fn exact_glyph(&self, ch: char) -> Option<Glyph> {
        self.glyphs.get(&ch).copied()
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

    /// Measure a single line (without wrapping) in pixels.
    pub fn measure_line(&self, text: &str) -> i32 {
        text.chars().map(|c| self.advance(c)).sum()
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
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_all_real_fonts_and_manager_cfg() {
        let Some(gd) = test_game_data() else { return };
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
}
