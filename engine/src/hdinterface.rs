//! Local 2x interface pictures and fonts **[eng]** (`rhhdpack --interface`), one file per distinct image.
//! The name is the size and CRC-32 of the original RGBA pixels, so a picture is found wherever it is
//! drawn from, and one from another game version simply is not found.

use anyhow::{Result, ensure};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"RHIMAG01";

pub fn path(root: &Path, w: u32, h: u32, rgba: &[u8]) -> PathBuf {
    root.join("Interface").join(format!("{w}x{h}-{:08x}.rhi", crc32fast::hash(rgba)))
}

/// The `2w x 2h` RGBA pixels for the original `w x h` ones; `None` without a usable file.
pub fn load(root: &Path, w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let file = std::fs::read(path(root, w, h, rgba)).ok()?;
    let data = file.strip_prefix(MAGIC)?.get(4..)?;
    let mut out = Vec::with_capacity(rgba.len() * 4);
    // One byte more than expected, to notice a file that is too long without unpacking all of it.
    ZlibDecoder::new(data).take(rgba.len() as u64 * 4 + 1).read_to_end(&mut out).ok()?;
    (out.len() == rgba.len() * 4).then_some(out)
}

/// The model tag an existing file was built with.
pub fn tag(path: &Path) -> Option<u32> {
    let mut head = [0; 12];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    let (magic, tag) = head.split_at(8);
    (magic == MAGIC).then(|| u32::from_le_bytes(tag.try_into().unwrap()))
}

pub fn save(path: &Path, tag: u32, hd: &[u8]) -> Result<()> {
    ensure!(hd.len().is_multiple_of(16), "not a 2x RGBA image");
    let mut out = MAGIC.to_vec();
    out.extend(tag.to_le_bytes());
    let mut enc = ZlibEncoder::new(out, Compression::default());
    enc.write_all(hd)?;
    crate::save::paths::write_atomic(path, &enc.finish()?)?;
    Ok(())
}

/// RGB565 pictures without a key colour, as [`load`] and the builder identify them.
pub fn opaque_rgba(px: &[u16]) -> Vec<u8> {
    px.iter()
        .flat_map(|&c| {
            let [r, g, b] = crate::formats::rgb565_to_rgb888(c);
            [r, g, b, 255]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_the_same_picture_and_rejects_damage() {
        let root = std::env::temp_dir().join(format!("rh-hd-ui-{}", std::process::id()));
        let (src, hd) = ([1, 2, 3, 255, 4, 5, 6, 0], [9; 32]);
        let file = path(&root, 2, 1, &src);
        assert_eq!(load(&root, 2, 1, &src), None);
        save(&file, 5, &hd).unwrap();
        assert_eq!((load(&root, 2, 1, &src), tag(&file)), (Some(hd.to_vec()), Some(5)));
        assert_eq!(load(&root, 1, 2, &src), None);
        assert_eq!(load(&root, 2, 1, &[0; 8]), None);
        save(&file, 5, &[9; 48]).unwrap();
        assert_eq!(load(&root, 2, 1, &src), None, "wrong size");
        std::fs::write(&file, b"RHIMAG01").unwrap();
        assert_eq!(load(&root, 2, 1, &src), None, "truncated");
        std::fs::remove_dir_all(root).unwrap();
    }
}
