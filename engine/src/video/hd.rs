//! HD copy of a cutscene's pictures **[eng]**: JPEG frames made by `tools/colab/video.py`. The original `.vid`
//! still gives the sound and the timing.

use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use std::path::Path;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

const HEADER: usize = 24;

pub struct HdMovie {
    map: Mmap,
    pub width: u32,
    pub height: u32,
    frames: usize,
}

impl HdMovie {
    /// The pack of `movie` under `root`; fails unless it was made from a file of this length and frame count.
    pub fn open(root: &Path, movie: &Path, frames: usize) -> Result<Self> {
        let stem = movie.file_stem().context("movie name")?;
        let path = root.join("Cinematics").join(stem).with_extension("rhm");
        let file = std::fs::File::open(&path).with_context(|| format!("opening {}", path.display()))?;
        // SAFETY: the pack is not modified while it is played.
        let map = unsafe { Mmap::map(&file) }?;
        ensure!(map.starts_with(b"RHMOVI01") && map.len() >= HEADER + 4 * (frames + 1), "not an HD movie");
        let this = Self { width: word(&map, 2), height: word(&map, 3), frames, map };
        let source = std::fs::metadata(movie)?.len();
        ensure!(
            u64::from(word(&this.map, 0)) == source && word(&this.map, 1) as usize == frames,
            "made from another version of the movie"
        );
        ensure!((1..=8192).contains(&this.width) && (1..=8192).contains(&this.height), "bad size");
        Ok(this)
    }

    pub fn frame(&self, i: usize) -> Result<Vec<u8>> {
        ensure!(i < self.frames, "no frame {i}");
        let (from, to) = (word(&self.map, 4 + i) as usize, word(&self.map, 5 + i) as usize);
        let data = self.map.get(from..to).context("damaged HD movie")?;
        let options = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut dec = JpegDecoder::new_with_options(ZCursor::new(data), options);
        let rgba = dec.decode().map_err(|e| anyhow::anyhow!("HD movie frame {i}: {e:?}"))?;
        ensure!(rgba.len() == self.width as usize * self.height as usize * 4, "HD movie frame {i} has another size");
        Ok(rgba)
    }
}

/// The `i`th u32 after the magic.
fn word(map: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(map[8 + 4 * i..][..4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8 x 8 pixels of red.
    const RED: &str = "ffd8ffe000104a46494600010100000100010000ffdb0043000d090a0b0a080d0b0a0b0e0e0d0f13201513121213271c1e17\
        202e2931302e292d2c333a4a3e333646372c2d405741464c4e525352323e5a615a50604a51524fffdb0043010e0e0e131113\
        261515264f352d354f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f4f\
        4f4f4f4f4f4f4f4fffc00011080008000803011100021101031101ffc40014000100000000000000000000000000000005ff\
        c40014100100000000000000000000000000000000ffc4001501010100000000000000000000000000000406ffc400141101\
        00000000000000000000000000000000ffda000c03010002110311003f00180573ffd9";

    #[test]
    fn reads_frames_and_rejects_another_movie() {
        let jpeg: Vec<u8> = (0..RED.len()).step_by(2).map(|i| u8::from_str_radix(&RED[i..i + 2], 16).unwrap()).collect();
        let root = std::env::temp_dir().join(format!("rh-hd-movie-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Cinematics")).unwrap();
        let movie = root.join("Test.vid");
        std::fs::write(&movie, [0; 50]).unwrap();
        let (at, len) = (8 + 4 * 7, jpeg.len() as u32);
        let mut pack = b"RHMOVI01".to_vec();
        for v in [50, 2, 8, 8, at, at + len, at + len] {
            pack.extend(v.to_le_bytes());
        }
        pack.extend(&jpeg);
        std::fs::write(root.join("Cinematics/Test.rhm"), &pack).unwrap();
        let hd = HdMovie::open(&root, &movie, 2).unwrap();
        let px = hd.frame(0).unwrap();
        assert_eq!(px.len(), 8 * 8 * 4);
        assert!(px[0].abs_diff(200) < 8 && px[1].abs_diff(40) < 8 && px[3] == 255, "{:?}", &px[..4]);
        assert!(hd.frame(1).is_err() && hd.frame(2).is_err());
        assert!(HdMovie::open(&root, &movie, 3).is_err());
        std::fs::write(&movie, [0; 51]).unwrap();
        assert!(HdMovie::open(&root, &movie, 2).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
