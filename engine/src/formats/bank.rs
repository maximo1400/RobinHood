//! Sprite bank: `Data/RobinHood.dic` (index + palettes) and `Data/RobinHood.bks` (pixel data, memory-mapped).
//!
//! ```text
//! dic: u32 magic 0x0003EBC9; u16 palette_count;
//!      palette_count × { u16 n; n × 4 × u16 RGB565 }        // one entry = 4 horizontal pixels
//!      u32 frame_count; frame_count × { u16 w; u16 h; u32 bks_offset; u32 byte_size; u16 palette }
//! bks: paletted frame   = h rows × ceil(w/4) u16 entry indices
//!      palette == 0xFFFF = row spans: per row u16 x_start, u16 x_end (inclusive, 0xFFFF = empty row),
//!                          then (x_end - x_start + 1) RGB565 pixels
//! ```

use super::reader::Reader;
use super::{KEY_TRANSPARENT, KEY_TRANSPARENT_ALT, sprite_pixel_rgba};
use anyhow::{Context, Result, bail};
use memmap2::Mmap;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

pub const MAGIC: u32 = 0x0003_EBC9;
pub const RAW_PALETTE: u16 = 0xFFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u16,
    pub height: u16,
    pub offset: u32,
    pub size: u32,
    pub palette: u16,
}

impl FrameInfo {
    pub fn is_raw(&self) -> bool {
        self.palette == RAW_PALETTE
    }
}

/// Decoded frame, RGBA8888 (byte order R,G,B,A), row-major.
#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Clones share everything.
#[derive(Clone)]
pub struct SpriteBank {
    /// Each palette is a flat list of colours; entry `i` covers `colors[4i..4i+4]`.
    pub palettes: Arc<Vec<Vec<u16>>>,
    pub frames: Arc<Vec<FrameInfo>>,
    bks: Arc<Mmap>,
}

impl SpriteBank {
    pub fn open(dic: &Path, bks: &Path) -> Result<Self> {
        let index = File::open(dic).with_context(|| format!("opening {}", dic.display()))?;
        // SAFETY: like the pixel bank below, the index is a read-only game asset.
        // The mapping is only live while copying the parsed palettes and frames.
        let dic_data = unsafe { Mmap::map(&index) }.context("mmap dic")?;
        let (palettes, frames) = parse_dic(&dic_data)?;
        let file = File::open(bks).with_context(|| format!("opening {}", bks.display()))?;
        // SAFETY: the bank is a read-only game file; we never write through the map and assume it
        // is not truncated while the viewer runs.
        let bks = unsafe { Mmap::map(&file) }.context("mmap bks")?;
        for (i, f) in frames.iter().enumerate() {
            if f.offset as usize + f.size as usize > bks.len() {
                bail!("frame {i} lies outside the .bks file");
            }
        }
        Ok(SpriteBank {
            palettes: Arc::new(palettes),
            frames: Arc::new(frames),
            bks: Arc::new(bks),
        })
    }

    pub fn open_game(gd: &crate::gamedata::GameData) -> Result<Self> {
        Self::open(
            &gd.require(&["DATA", "robinhood.dic"])?,
            &gd.require(&["DATA", "robinhood.bks"])?,
        )
    }

    /// [`Self::open_game`], shared process-wide so missions do not re-parse the `.dic` and re-map 565 MB.
    pub fn open_game_shared(gd: &crate::gamedata::GameData) -> Result<std::sync::Arc<Self>> {
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex, OnceLock};
        static SHARED: OnceLock<Mutex<Option<(PathBuf, Arc<SpriteBank>)>>> = OnceLock::new();
        let lock = SHARED.get_or_init(|| Mutex::new(None));
        if let Some(bank) = lock
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(root, _)| *root == gd.root)
            .map(|(_, b)| Arc::clone(b))
        {
            return Ok(bank);
        }
        let bank = Arc::new(Self::open_game(gd)?);
        let mut guard = lock.lock().unwrap();
        if let Some((_, existing)) = guard.as_ref().filter(|(root, _)| *root == gd.root) {
            return Ok(Arc::clone(existing));
        }
        *guard = Some((gd.root.clone(), Arc::clone(&bank)));
        Ok(bank)
    }

    pub fn frame(&self, id: u32) -> Option<&FrameInfo> {
        self.frames.get(id as usize)
    }

    /// Read the dimensions of every frame from a `.dic` index without opening or mapping the pixel bank.
    pub fn frame_dimensions(d: &[u8]) -> Result<Vec<(u16, u16)>> {
        let mut r = Reader::new(d);
        let magic = r.u32()?;
        if magic != MAGIC {
            bail!("bad .dic magic {magic:#x}");
        }
        let palettes = r.u16()? as usize;
        for _ in 0..palettes {
            let colors = r.u16()? as usize * 4;
            r.skip(colors * 2)?;
        }
        let n = r.u32()? as usize;
        let mut dimensions = Vec::with_capacity(n);
        for _ in 0..n {
            dimensions.push((r.u16()?, r.u16()?));
            r.skip(10)?;
        }
        r.expect_end(".dic")?;
        Ok(dimensions)
    }

    pub fn frame_bytes(&self, id: u32) -> Option<&[u8]> {
        let f = self.frame(id)?;
        self.bks
            .get(f.offset as usize..(f.offset + f.size) as usize)
    }

    /// One RGB565 pixel of frame `id`, colour keys kept, `None` outside (`0x5b9e30`).
    pub fn pixel(&self, id: u32, x: i32, y: i32) -> Option<u16> {
        let f = *self.frame(id)?;
        let (w, h) = (f.width as usize, f.height as usize);
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        let data = self.frame_bytes(id)?;
        let c = if f.is_raw() {
            let mut r = Reader::new(data);
            let mut c = KEY_TRANSPARENT;
            for row in 0..=y {
                let x0 = r.u16().ok()? as usize;
                let x1 = r.u16().ok()?;
                if x1 == 0xFFFF {
                    continue;
                }
                let n = (x1 as usize).checked_sub(x0)? + 1;
                if row == y {
                    if (x0..x0 + n).contains(&x) {
                        let p = r.bytes(n * 2).ok()?;
                        let i = (x - x0) * 2;
                        c = u16::from_le_bytes([p[i], p[i + 1]]);
                    }
                    break;
                }
                r.skip(n * 2).ok()?;
            }
            c
        } else {
            let pal = self.palettes.get(f.palette as usize)?;
            let p = (y * w.div_ceil(4) + x / 4) * 2;
            let idx = u16::from_le_bytes([*data.get(p)?, *data.get(p + 1)?]) as usize * 4;
            *pal.get(idx + x % 4)?
        };
        Some(if c == KEY_TRANSPARENT_ALT { KEY_TRANSPARENT } else { c })
    }

    /// Decode a frame to RGB565 with colour keys preserved (0x07E0 normalised to 0x07C0;
    /// pixels outside raw spans are 0x07C0).
    pub fn decode_565(&self, id: u32) -> Result<(u32, u32, Vec<u16>)> {
        let f = *self
            .frame(id)
            .with_context(|| format!("frame {id} out of range"))?;
        let data = self.frame_bytes(id).unwrap();
        let (w, h) = (f.width as usize, f.height as usize);
        let mut out = vec![KEY_TRANSPARENT; w * h];
        if f.is_raw() {
            decode_spans(data, w, h, &mut out).with_context(|| format!("raw frame {id}"))?;
        } else {
            let pal = self
                .palettes
                .get(f.palette as usize)
                .with_context(|| format!("frame {id}: palette {} out of range", f.palette))?;
            let stride = w.div_ceil(4);
            if data.len() < stride * h * 2 {
                bail!(
                    "frame {id}: {} bytes, expected {}",
                    data.len(),
                    stride * h * 2
                );
            }
            for y in 0..h {
                for sx in 0..stride {
                    let p = (y * stride + sx) * 2;
                    let idx = u16::from_le_bytes([data[p], data[p + 1]]) as usize * 4;
                    let entry = pal
                        .get(idx..idx + 4)
                        .with_context(|| format!("frame {id}: palette index out of range"))?;
                    for (k, &c) in entry.iter().enumerate() {
                        let x = sx * 4 + k;
                        if x < w {
                            out[y * w + x] = if c == KEY_TRANSPARENT_ALT {
                                KEY_TRANSPARENT
                            } else {
                                c
                            };
                        }
                    }
                }
            }
        }
        Ok((w as u32, h as u32, out))
    }

    /// Decode a frame to RGBA (transparent key → alpha 0, shadow key → translucent black).
    pub fn decode_rgba(&self, id: u32) -> Result<RgbaFrame> {
        let (w, h, px) = self.decode_565(id)?;
        let rgba = px.iter().flat_map(|&c| sprite_pixel_rgba(c)).collect();
        Ok(RgbaFrame {
            width: w,
            height: h,
            rgba,
        })
    }
}

fn parse_dic(d: &[u8]) -> Result<(Vec<Vec<u16>>, Vec<FrameInfo>)> {
    let mut r = Reader::new(d);
    let magic = r.u32()?;
    if magic != MAGIC {
        bail!("bad .dic magic {magic:#x}");
    }
    let palettes = r.list(|r| {
        let n = r.u16()? as usize * 4;
        let b = r.bytes(n * 2)?;
        Ok(b.as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect::<Vec<u16>>())
    })?;
    let n = r.u32()? as usize;
    // Check the fixed-width table once before decoding its 400k records.
    let table = r.bytes(n.checked_mul(14).context("frame table too large")?)?;
    let frames = table.as_chunks::<14>().0.iter().map(|f| FrameInfo {
        width: u16::from_le_bytes([f[0], f[1]]),
        height: u16::from_le_bytes([f[2], f[3]]),
        offset: u32::from_le_bytes(f[4..8].try_into().unwrap()),
        size: u32::from_le_bytes(f[8..12].try_into().unwrap()),
        palette: u16::from_le_bytes([f[12], f[13]]),
    }).collect();
    r.expect_end(".dic")?;
    Ok((palettes, frames))
}

/// Raw row-span decoder (`FUN_005e3730`); fails unless exactly all bytes are consumed.
pub fn decode_spans(data: &[u8], w: usize, h: usize, out: &mut [u16]) -> Result<()> {
    let mut r = Reader::new(data);
    for y in 0..h {
        let x0 = r.u16()? as usize;
        let x1 = r.u16()?;
        if x1 == 0xFFFF {
            continue;
        }
        let x1 = x1 as usize;
        if x1 < x0 || x1 >= w {
            bail!("row {y}: bad span {x0}..{x1} (w={w})");
        }
        let px = r.bytes((x1 - x0 + 1) * 2)?;
        for (i, c) in px.as_chunks::<2>().0.iter().enumerate() {
            let c = u16::from_le_bytes([c[0], c[1]]);
            out[y * w + x0 + i] = if c == KEY_TRANSPARENT_ALT {
                KEY_TRANSPARENT
            } else {
                c
            };
        }
    }
    r.expect_end("span frame")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_decoder_synthetic() {
        // 3x2: row 0 = pixels 1..2, row 1 empty
        let d = [1, 0, 2, 0, 0x34, 0x12, 0x1f, 0x00, 0, 0, 0xff, 0xff];
        let mut out = vec![0; 6];
        decode_spans(&d, 3, 2, &mut out).unwrap();
        assert_eq!(out, vec![0, 0x1234, 0x001f, 0, 0, 0]);
        assert!(decode_spans(&d[..10], 3, 2, &mut out).is_err());
    }

    #[test]
    fn single_pixel_matches_full_decode() {
        let gd = game_data!();
        let bank = SpriteBank::open_game(&gd).unwrap();
        let raw = (0..bank.frames.len() as u32).find(|&i| bank.frames[i as usize].is_raw()).unwrap();
        for id in [0, 58_841, 300_000, raw] {
            let (w, h, px) = bank.decode_565(id).unwrap();
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    assert_eq!(bank.pixel(id, x, y), Some(px[(y * w as i32 + x) as usize]), "frame {id} ({x}, {y})");
                }
            }
            assert_eq!(bank.pixel(id, w as i32, 0), None);
            assert_eq!(bank.pixel(id, 0, -1), None);
        }
    }

    #[test]
    fn frame_dimensions_match_bank_index() {
        let gd = game_data!();
        let bytes = gd.read(&["DATA", "robinhood.dic"]).unwrap();
        let dimensions = SpriteBank::frame_dimensions(&bytes).unwrap();
        let bank = SpriteBank::open_game(&gd).unwrap();
        assert_eq!(dimensions.len(), bank.frames.len());
        assert_eq!(dimensions[58_841], (16, 20));
        assert_eq!(dimensions[0], (bank.frames[0].width, bank.frames[0].height));
        assert_eq!(
            dimensions[300_000],
            (bank.frames[300_000].width, bank.frames[300_000].height)
        );
    }

    #[test]
    fn real_bank_index_and_frames() {
        let gd = game_data!();
        let bank = SpriteBank::open_game(&gd).unwrap();
        assert_eq!(bank.palettes.len(), 134);
        assert_eq!(bank.frames.len(), 404_855);
        let raw: Vec<u32> = (0..bank.frames.len() as u32)
            .filter(|&i| bank.frames[i as usize].is_raw())
            .collect();
        assert_eq!(raw.len(), 10_134);
        // every raw frame consumes exactly byte_size
        for &i in &raw {
            bank.decode_565(i)
                .unwrap_or_else(|e| panic!("frame {i}: {e:#}"));
        }
        // paletted frames satisfy the size formula; decode a sample
        for (i, f) in bank.frames.iter().enumerate().filter(|(_, f)| !f.is_raw()) {
            assert_eq!(
                f.size as usize,
                (f.width as usize).div_ceil(4) * f.height as usize * 2,
                "frame {i}"
            );
        }
        for i in (0..bank.frames.len() as u32).step_by(997) {
            let f = bank.decode_rgba(i).unwrap();
            assert_eq!(f.rgba.len(), (f.width * f.height * 4) as usize);
        }
    }
}
