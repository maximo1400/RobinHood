//! SRES archives (`.res`, `0x5fd5c0` / `0x5fd710`): `"SRES", u32 0x100, u32 count`, entries `tag[4], u32 id, u32
//! flags, body`, optional offset table.

use super::reader::Reader;
use super::sprite_pixel_rgba;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::Read;

const CP1252_80_9F: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Decode Windows-1252 bytes into a UTF-8 `String`.
pub fn decode_cp1252(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => CP1252_80_9F[(b - 0x80) as usize],
            _ => b as char,
        })
        .collect()
}

/// Resource entry type tag in an `SRES` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResTag {
    Pic,
    Picc,
    Cur,
    Bttn,
    Slid,
    Nptf,
    Rdo,
    Togl,
    Text,
    Wave,
}

impl ResTag {
    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        match b {
            b"PIC " => Ok(Self::Pic),
            b"PICC" => Ok(Self::Picc),
            b"CUR " => Ok(Self::Cur),
            b"BTTN" => Ok(Self::Bttn),
            b"SLID" => Ok(Self::Slid),
            b"NPTF" => Ok(Self::Nptf),
            b"RDO " => Ok(Self::Rdo),
            b"TOGL" => Ok(Self::Togl),
            b"TEXT" => Ok(Self::Text),
            b"WAVE" => Ok(Self::Wave),
            _ => bail!("unknown SRES entry tag {:?}", super::reader::latin1(b)),
        }
    }

    pub fn mask_slots(self) -> Option<u32> {
        match self {
            Self::Bttn => Some(4),
            Self::Slid | Self::Nptf => Some(6),
            Self::Rdo | Self::Togl => Some(32),
            _ => None,
        }
    }
}

/// Cursor metadata from a `CUR ` entry (`a` is always 2; `hot_x`/`hot_y` hotspot; `delay` 0 or 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorMeta {
    pub a: u16,
    pub hot_x: u16,
    pub hot_y: u16,
    pub delay: u16,
}

/// Compressed RGB565 image stored in an `SRES` entry.
#[derive(Debug, Clone)]
pub struct ResImage {
    pub width: u16,
    pub height: u16,
    /// Codec: 0 = raw RGB565, 1 = zlib, 2 = bzip2.
    pub codec: u32,
    pub compressed: Vec<u8>,
}

impl ResImage {
    fn read(r: &mut Reader) -> Result<Self> {
        let width = r.u16()?;
        let height = r.u16()?;
        let codec = r.u32()?;
        let size = r.u32()? as usize;
        let compressed = r.bytes(size)?.to_vec();
        Ok(Self { width, height, codec, compressed })
    }

    /// To RGB565. Five `PICC` 0x10b frames inflate to 1.5×; only the first `w*h*2` bytes are read, as in Game.exe.
    pub fn decode_rgb565(&self) -> Result<Vec<u16>> {
        let n = self.width as usize * self.height as usize;
        let need = n * 2;
        let mut raw = Vec::with_capacity(need);
        match self.codec {
            0 => raw.extend_from_slice(&self.compressed),
            1 => {
                flate2::read::ZlibDecoder::new(self.compressed.as_slice())
                    .read_to_end(&mut raw)
                    .context("SRES zlib image")?;
            }
            2 => {
                bzip2::read::BzDecoder::new(self.compressed.as_slice())
                    .read_to_end(&mut raw)
                    .context("SRES bzip2 image")?;
            }
            c => bail!("unknown SRES image codec {c}"),
        }
        if raw.len() < need {
            bail!("SRES image {}x{}: got {} bytes, expected at least {need}", self.width, self.height, raw.len());
        }
        Ok(raw[..need]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect())
    }

    /// Decode to RGBA8888, mapping `0x07C0`/`0x07E0` to transparent and `0x001F` to translucent shadow.
    pub fn decode_rgba(&self) -> Result<Vec<u8>> {
        let px = self.decode_rgb565()?;
        let mut out = Vec::with_capacity(px.len() * 4);
        for c in px {
            out.extend_from_slice(&sprite_pixel_rgba(c));
        }
        Ok(out)
    }

}

/// Tag-specific body of an `SRES` entry.
#[derive(Debug, Clone)]
pub enum ResBody {
    Pic(ResImage),
    Picc(Vec<ResImage>),
    Cur { meta: CursorMeta, frames: Vec<ResImage> },
    Masked { mask: u32, slots: Vec<(u8, ResImage)> },
    Text(Vec<String>),
    Wave(Vec<String>),
}

impl ResBody {
    pub fn images(&self) -> Vec<(u8, &ResImage)> {
        match self {
            Self::Pic(im) => vec![(0, im)],
            Self::Picc(v) | Self::Cur { frames: v, .. } => {
                v.iter().enumerate().map(|(i, im)| (i as u8, im)).collect()
            }
            Self::Masked { slots, .. } => slots.iter().map(|(s, im)| (*s, im)).collect(),
            Self::Text(_) | Self::Wave(_) => Vec::new(),
        }
    }
}

/// Single resource entry inside an `SRES` archive.
#[derive(Debug, Clone)]
pub struct ResEntry {
    pub offset: usize,
    pub tag: ResTag,
    pub id: u32,
    pub flags: u32,
    pub body: ResBody,
}

/// Parsed `SRES` archive with O(1) lookup index by resource id.
#[derive(Debug, Clone)]
pub struct ResArchive {
    pub version: u32,
    pub entries: Vec<ResEntry>,
    pub offset_table: Option<Vec<u32>>,
    by_id: HashMap<u32, usize>,
}

impl ResArchive {
    /// Parse an entire `SRES` archive, verifying optional trailing offset table and exact end.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.bytes(4)? != b"SRES" {
            bail!("not an SRES archive");
        }
        let version = r.u32()?;
        if version != 0x100 {
            bail!("unsupported SRES version {version:#x}");
        }
        let count = r.u32()? as usize;
        let mut entries = Vec::with_capacity(count);
        let mut by_id = HashMap::with_capacity(count);

        for idx in 0..count {
            let offset = r.pos();
            let tag = ResTag::from_bytes(r.bytes(4)?)?;
            let id = r.u32()?;
            let flags = r.u32()?;
            let body = match tag {
                ResTag::Text => {
                    let n = r.u16()? as usize;
                    let mut strings = Vec::with_capacity(n);
                    for _ in 0..n {
                        let chars = r.u16()? as usize;
                        let raw = r.bytes(chars * 2)?;
                        let units: Vec<u16> = raw
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|c| u16::from_le_bytes(*c))
                            .collect();
                        strings.push(
                            String::from_utf16(&units)
                                .with_context(|| format!("invalid UTF-16LE in TEXT {id:#x}"))?,
                        );
                    }
                    ResBody::Text(strings)
                }
                ResTag::Wave => {
                    let n = r.u16()? as usize;
                    let mut strings = Vec::with_capacity(n);
                    for _ in 0..n {
                        let len = r.u16()? as usize;
                        strings.push(decode_cp1252(r.bytes(len)?));
                    }
                    ResBody::Wave(strings)
                }
                ResTag::Pic => ResBody::Pic(ResImage::read(&mut r)?),
                ResTag::Picc => {
                    let n = r.u32()? as usize;
                    let mut frames = Vec::with_capacity(n);
                    for _ in 0..n {
                        frames.push(ResImage::read(&mut r)?);
                    }
                    ResBody::Picc(frames)
                }
                ResTag::Cur => {
                    let meta = CursorMeta {
                        a: r.u16()?,
                        hot_x: r.u16()?,
                        hot_y: r.u16()?,
                        delay: r.u16()?,
                    };
                    let n = r.u32()? as usize;
                    let mut frames = Vec::with_capacity(n);
                    for _ in 0..n {
                        frames.push(ResImage::read(&mut r)?);
                    }
                    ResBody::Cur { meta, frames }
                }
                t if t.mask_slots().is_some() => {
                    let max_slots = t.mask_slots().unwrap();
                    let mask = r.u32()?;
                    let mut slots = Vec::new();
                    for bit in 0..max_slots {
                        if (mask >> bit) & 1 != 0 {
                            slots.push((bit as u8, ResImage::read(&mut r)?));
                        }
                    }
                    ResBody::Masked { mask, slots }
                }
                _ => unreachable!(),
            };
            by_id.insert(id, idx);
            entries.push(ResEntry { offset, tag, id, flags, body });
        }

        let offset_table = if r.remaining() > 0 {
            let table_off = r.pos();
            let rem = r.remaining();
            if rem != (count + 1) * 4 {
                bail!(
                    "SRES trailing data at {table_off:#x}: {rem} bytes (expected {})",
                    (count + 1) * 4
                );
            }
            let mut table = Vec::with_capacity(count + 1);
            for _ in 0..=count {
                table.push(r.u32()?);
            }
            for (e, &off) in entries.iter().zip(table.iter()) {
                if off as usize != e.offset {
                    bail!("SRES offset table mismatch for id {:#x}: {off:#x} != {:#x}", e.id, e.offset);
                }
            }
            if table[count] as usize != table_off {
                bail!("SRES offset table end mismatch: {:#x} != {table_off:#x}", table[count]);
            }
            Some(table)
        } else {
            None
        };
        r.expect_end("SRES")?;
        Ok(Self { version, entries, offset_table, by_id })
    }

    pub fn get(&self, id: u32) -> Option<&ResEntry> {
        self.by_id.get(&id).map(|&i| &self.entries[i])
    }

    pub fn text(&self, id: u32) -> Option<&[String]> {
        match &self.get(id)?.body {
            ResBody::Text(v) => Some(v),
            _ => None,
        }
    }

    pub fn wave(&self, id: u32) -> Option<&[String]> {
        match &self.get(id)?.body {
            ResBody::Wave(v) => Some(v),
            _ => None,
        }
    }

    pub fn pic(&self, id: u32) -> Option<&ResImage> {
        match &self.get(id)?.body {
            ResBody::Pic(im) => Some(im),
            _ => None,
        }
    }

    pub fn picc(&self, id: u32) -> Option<&[ResImage]> {
        match &self.get(id)?.body {
            ResBody::Picc(frames) => Some(frames),
            _ => None,
        }
    }

    pub fn cursors(&self) -> impl Iterator<Item = (u32, CursorMeta, &[ResImage])> {
        self.entries.iter().filter_map(|e| match &e.body {
            ResBody::Cur { meta, frames } => Some((e.id, *meta, frames.as_slice())),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_real_res_archives_byte_exact() {
        let gd = game_data!();
        let paths = [
            gd.require(&["DATA", "Interface", "DEFAULT.RES"]).unwrap(),
            gd.require(&["2047", "data", "Text", "Level.res"]).unwrap(),
            gd.require(&["DATA", "Sounds", "Exclamations", "actors.res"]).unwrap(),
            gd.require(&["DATA", "Text", "actors.res"]).unwrap(),
        ];
        let expected = [(292, false), (508, true), (34, true), (34, true)];
        use std::sync::atomic::{AtomicUsize, Ordering};
        let mut archives = Vec::with_capacity(paths.len());
        for (path, (cnt, has_table)) in paths.iter().zip(expected) {
            let bytes = std::fs::read(path).unwrap();
            let res = ResArchive::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            assert_eq!(res.entries.len(), cnt, "{}", path.display());
            assert_eq!(res.offset_table.is_some(), has_table, "{}", path.display());
            archives.push((path, res));
        }
        let images: Vec<_> = archives
            .iter()
            .flat_map(|(path, res)| {
                res.entries.iter().flat_map(move |entry| {
                    entry.body.images().into_iter().map(move |(slot, im)| (*path, entry.tag, entry.id, slot, im))
                })
            })
            .collect();
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, usize::from).min(4).min(images.len().max(1));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some((path, tag, id, slot, im)) = images.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let rgba = im.decode_rgba().unwrap_or_else(|e| {
                            panic!("{} {:?} {:#x}[{slot}]: {e:#}", path.display(), tag, id)
                        });
                        assert_eq!(rgba.len(), im.width as usize * im.height as usize * 4);
                    }
                });
            }
        });
        let total_images = images.len();
        assert!(total_images >= 1294, "decoded {total_images} images");
    }

    #[test]
    fn resolves_level_and_default_text() {
        let gd = game_data!();
        let level = ResArchive::parse(&gd.read(&["2047", "data", "Text", "Level.res"]).unwrap()).unwrap();
        let t = level.text(0xf4240).unwrap();
        assert_eq!(t[0], "Free Lincoln");
        assert_eq!(level.text(0xf443b).unwrap()[0], "Play!");
        let def = ResArchive::parse(&gd.read(&["DATA", "Interface", "DEFAULT.RES"]).unwrap()).unwrap();
        assert_eq!(def.text(0x25).unwrap()[0], "Mission Failed");
        assert_eq!(def.cursors().count(), 79);
    }
}
