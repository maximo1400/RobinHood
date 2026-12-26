//! Local 2× character art. Group consecutive bank IDs into small files, but compress
//! each frame independently so drawing one pose never decodes a whole animation.
//! A fixed index allows sparse, overlapping selections and constant-time lookups.

use crate::formats::bank::SpriteBank;
use anyhow::{Context, Result, ensure};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const GROUP: u32 = 128;
const MAGIC: &[u8; 8] = b"RHCHAR01";
const ENTRY: usize = 16;
const HEADER: usize = MAGIC.len() + GROUP as usize * ENTRY;

pub fn path(root: &Path, id: u32) -> PathBuf {
    root.join("Characters").join(format!("{:05}.rhc", id / GROUP))
}

/// Check the actual decoded colours, including palette changes, without hashing
/// the entire bank on scene load. The dimensions are part of the identity.
pub fn source_crc(w: u32, h: u32, px: &[u16]) -> u32 {
    let mut crc = crc32fast::Hasher::new();
    crc.update(&w.to_le_bytes());
    crc.update(&h.to_le_bytes());
    crc.update(bytemuck::cast_slice(px));
    crc.finalize()
}

/// The frames held by all the files under `root`.
pub fn list(root: &Path) -> std::collections::HashSet<u32> {
    let files = std::fs::read_dir(root.join("Characters")).into_iter().flatten().flatten().map(|f| f.path());
    let mut out = std::collections::HashSet::new();
    for file in files.filter(|f| f.extension().is_some_and(|e| e == "rhc")) {
        let Some(group) = file.file_stem().and_then(|s| s.to_str()?.parse::<u32>().ok()) else { continue };
        let mut head = [0; HEADER];
        if std::fs::File::open(&file).and_then(|mut f| f.read_exact(&mut head)).is_err() {
            continue;
        }
        let Some(first) = group.checked_mul(GROUP) else { continue };
        out.extend((first..=first.saturating_add(GROUP - 1)).filter(|&id| read_entry(Cursor::new(&head), id).is_ok_and(|e| e[3] > 0)));
    }
    out
}

fn entry(id: u32) -> usize {
    MAGIC.len() + (id % GROUP) as usize * ENTRY
}

fn read_entry(mut file: impl Read + Seek, id: u32) -> Result<[u32; 4]> {
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    ensure!(&magic == MAGIC, "unsupported character pack");
    file.seek(SeekFrom::Start(entry(id) as u64))?;
    let mut fields = [0u32; 4];
    file.read_exact(bytemuck::cast_slice_mut(&mut fields))?;
    Ok(fields.map(u32::from_le))
}

/// Read exactly one frame. Never trust sizes in a player-supplied pack.
pub fn load(root: &Path, bank: &SpriteBank, id: u32) -> Result<(u32, u32, Vec<u16>)> {
    let mut f = std::fs::File::open(path(root, id))?;
    let [crc, _, offset, len] = read_entry(&mut f, id)?;
    ensure!(offset as usize >= HEADER && len > 0, "missing frame");
    let (w, h, src) = bank.decode_565(id)?;
    ensure!(source_crc(w, h, &src) == crc, "stale frame");
    f.seek(SeekFrom::Start(offset.into()))?;
    let mut dec = ZlibDecoder::new(f.take(len.into()));
    let mut pixels = vec![0u16; src.len() * 4];
    dec.read_exact(bytemuck::cast_slice_mut(&mut pixels))?;
    ensure!(
        dec.read(&mut [0])? == 0 && dec.total_in() == u64::from(len),
        "bad frame length"
    );
    Ok((2 * w, 2 * h, pixels))
}

/// A builder rewrites one group atomically, copying untouched entries verbatim.
pub struct Group {
    bytes: Vec<u8>,
}

impl Group {
    pub fn open(path: &Path) -> Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) if bytes.starts_with(MAGIC) && bytes.len() >= HEADER => bytes,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => vec![],
        };
        Ok(Self { bytes })
    }

    fn get(&self, id: u32) -> Option<(u32, u32, &[u8])> {
        let [src, model, off, len] = read_entry(Cursor::new(&self.bytes), id).ok()?;
        if (off as usize) < HEADER || len == 0 {
            return None;
        }
        Some((
            src,
            model,
            self.bytes.get(off as usize..off.checked_add(len)? as usize)?,
        ))
    }

    pub fn matches(&self, id: u32, src: u32, model: Option<u32>) -> bool {
        self.get(id)
            .is_some_and(|(s, m, _)| s == src && model.is_none_or(|v| v == m))
    }

    pub fn update(
        &self,
        path: &Path,
        first: u32,
        model: u32,
        frames: &std::collections::BTreeMap<u32, (u32, Vec<u16>)>,
    ) -> Result<()> {
        let mut bytes = vec![0; HEADER];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        for id in first..first + GROUP {
            let start = bytes.len();
            let (src, tag) = if let Some((crc, px)) = frames.get(&id) {
                let mut enc = ZlibEncoder::new(&mut bytes, Compression::fast());
                enc.write_all(bytemuck::cast_slice(px))?;
                enc.finish()?;
                (*crc, model)
            } else if let Some((src, tag, data)) = self.get(id) {
                bytes.extend_from_slice(data);
                (src, tag)
            } else {
                continue;
            };
            let fields = [src, tag, u32::try_from(start)?, u32::try_from(bytes.len() - start)?];
            for (dst, field) in bytes[entry(id)..][..ENTRY].chunks_exact_mut(4).zip(fields) {
                dst.copy_from_slice(&field.to_le_bytes());
            }
        }
        crate::save::paths::write_atomic(path, &bytes).with_context(|| format!("writing {}", path.display()))
    }
}
