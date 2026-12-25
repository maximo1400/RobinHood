//! The speakers' portraits without their square of paper, at twice the size **[eng]** (Options → *Remade textures*,
//! `tools/art/cut_faces.py`): the five mouths under each other, and the opacity they share.

use anyhow::{Result, ensure};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Size of the original portraits, and their frames.
pub const SIZE: (u32, u32) = (120, 160);
const MOUTHS: usize = 5;

macro_rules! faces {
    ($($id:literal)*) => {
        [$((
            u32::from_str_radix($id, 16),
            include_bytes!(concat!("../../art/remade/faces/", $id, ".jpg")),
            include_bytes!(concat!("../../art/remade/faces/", $id, ".png")),
        )),*]
    };
}

type File = (Result<u32, std::num::ParseIntError>, &'static [u8], &'static [u8]);

const FACES: [File; 15] = faces!["0fc" "0fd" "0fe" "0ff" "100" "101" "102" "103" "104" "105" "106" "107" "108" "109" "10a"];

pub fn has(id: u32) -> bool {
    FACES.iter().any(|f| f.0 == Ok(id))
}

/// RGBA of mouth `frame` of portrait `id`, `2 * SIZE`.
pub fn pixels(id: u32, frame: usize) -> Result<Vec<u8>> {
    let Some((_, colours, opacity)) = FACES.iter().find(|f| f.0 == Ok(id)) else { anyhow::bail!("no new portrait {id:#x}") };
    let options = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let px = JpegDecoder::new_with_options(ZCursor::new(colours), options).decode()?;
    let mut mask = png::Decoder::new(std::io::Cursor::new(opacity)).read_info()?;
    let n = (4 * SIZE.0 * SIZE.1) as usize;
    let mut cover = vec![0; n];
    ensure!(mask.output_buffer_size() == Some(n) && px.len() == 4 * n * MOUTHS, "portrait {id:#x} has another size");
    mask.next_frame(&mut cover)?;
    let mut px = px[4 * n * frame.min(MOUTHS - 1)..][..4 * n].to_vec();
    for (p, a) in px.as_chunks_mut::<4>().0.iter_mut().zip(cover) {
        p[3] = a;
    }
    Ok(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each speaker has his new face: the original's colours where it is opaque, and nothing in the corners.
    #[test]
    fn faces_are_the_originals_cut_out() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let sys = crate::text::TextSystem::load(&gd).unwrap();
        for id in crate::formats::red::SPEAKER_PORTRAITS {
            // The last one is a leftover: a skull.
            assert_eq!(has(id), id != 0x10b, "{id:#x}");
            for frame in (0..MOUTHS).filter(|_| has(id)) {
                let old = sys.portrait_frame(id, frame).unwrap();
                assert_eq!((u32::from(old.width), u32::from(old.height)), SIZE);
                let (old, new) = (old.decode_rgba().unwrap(), pixels(id, frame).unwrap());
                let w = SIZE.0 as usize;
                let at = |x: usize, y: usize| &new[(2 * y * 2 * w + 2 * x) * 4..][..4];
                assert_eq!([at(0, 0)[3], at(0, 159)[3], at(w - 1, 159)[3]], [0; 3], "{id:#x}");
                let (mut n, mut off) = (0, 0);
                for (i, p) in old.as_chunks::<4>().0.iter().enumerate().filter(|(i, _)| at(i % w, i / w)[3] == 255) {
                    n += 1;
                    off += (0..3).map(|c| p[c].abs_diff(at(i % w, i / w)[c]) as usize).sum::<usize>();
                }
                assert!(n > 4000, "{id:#x}: {n} opaque");
                assert!(off < 45 * n, "{id:#x} frame {frame}: {off} over {n}");
            }
        }
    }
}
