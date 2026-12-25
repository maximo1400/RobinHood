//! Pure-Rust Bink 1 decoder for the game's two cinematics (`BIKi`, 640×320, 25 fps, Bink
//! DCT audio): container ([`BinkFile`]), video ([`video::VideoDecoder`]) and audio
//! ([`audio::AudioDecoder`]). Only what these files use is implemented: revision `i`, no alpha
//! plane, DCT audio. The constant tables come from the game's `binkw32.dll` ([`tables`]).
//!
//! Container layout (all little-endian): the 44-byte [`BinkHeader`]; per audio track a u32
//! (largest decoded packet), then `u16 sample_rate, u16 flags` per track, then a u32 id per
//! track; then `frame_count + 1` u32 frame offsets (bit 0 = keyframe; the last one is the
//! end of the file). Each frame packet holds, per audio track, a u32 size and that many bytes
//! of audio, and then the video data.

pub mod audio;
mod bits;
pub mod tables;
pub mod video;

use crate::formats::reader::Reader;
use crate::gamedata::GameData;
use anyhow::{Context, Result, bail};
use memmap2::Mmap;
use std::path::{Path, PathBuf};

/// Audio track flag: 16-bit source (irrelevant to decoding).
pub const AUDIO_16BIT: u16 = 0x4000;
/// Audio track flag: stereo.
pub const AUDIO_STEREO: u16 = 0x2000;
/// Audio track flag: DCT codec (otherwise RDFT, unsupported).
pub const AUDIO_DCT: u16 = 0x1000;
/// Video flag: an alpha plane precedes the colour planes (unsupported).
pub const VIDEO_ALPHA: u32 = 0x0010_0000;
/// Video flag: luma only (unsupported).
pub const VIDEO_GRAY: u32 = 0x0002_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinkHeader {
    pub signature: [u8; 4],
    /// Total file size minus 8 bytes.
    pub file_size_minus_8: u32,
    pub frame_count: u32,
    pub largest_frame_size: u32,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_flags: u32,
    pub audio_track_count: u32,
}

impl BinkHeader {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 44 {
            bail!("Bink header truncated ({} bytes, need 44)", bytes.len());
        }
        let mut r = Reader::new(bytes);
        let sig_slice = r.bytes(4)?;
        let signature: [u8; 4] = sig_slice.try_into().unwrap();
        if &signature[..3] != b"BIK" {
            bail!("not a Bink video file (magic {signature:?})");
        }
        let file_size_minus_8 = r.u32()?;
        let frame_count = r.u32()?;
        let largest_frame_size = r.u32()?;
        let _internal_frames = r.u32()?;
        let width = r.u32()?;
        let height = r.u32()?;
        let fps_num = r.u32()?;
        let fps_den = r.u32()?;
        let video_flags = r.u32()?;
        let audio_track_count = r.u32()?;

        if width == 0 || height == 0 || fps_num == 0 || fps_den == 0 {
            bail!("invalid Bink dimensions/fps: {width}x{height} @ {fps_num}/{fps_den}");
        }

        Ok(Self {
            signature,
            file_size_minus_8,
            frame_count,
            largest_frame_size,
            width,
            height,
            fps_num,
            fps_den,
            video_flags,
            audio_track_count,
        })
    }

    pub fn fps(&self) -> f64 {
        self.fps_num as f64 / self.fps_den as f64
    }

    pub fn duration_secs(&self) -> f64 {
        self.frame_count as f64 / self.fps()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioTrack {
    pub sample_rate: u32,
    pub channels: usize,
    pub flags: u16,
}

/// The frame data of one Bink frame.
pub struct FramePackets<'a> {
    /// The first audio track's packet (empty if none).
    pub audio: &'a [u8],
    pub video: &'a [u8],
    pub keyframe: bool,
}

/// A memory-mapped `.vid` file with its frame index.
pub struct BinkFile {
    map: Mmap,
    pub header: BinkHeader,
    /// The first audio track, if any.
    pub audio: Option<AudioTrack>,
    /// `(offset, keyframe)` per frame, plus the end offset.
    index: Vec<(usize, bool)>,
}

impl BinkFile {
    pub fn open(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        // SAFETY: the game files are not modified while they are played.
        let map = unsafe { Mmap::map(&file) }.with_context(|| format!("mapping {}", path.display()))?;
        Self::parse(map).with_context(|| format!("reading Bink file {}", path.display()))
    }

    fn parse(map: Mmap) -> Result<Self> {
        let header = BinkHeader::parse(&map)?;
        if header.signature[3] != b'i' {
            bail!("unsupported Bink revision {:?} (only BIKi)", header.signature[3] as char);
        }
        if header.video_flags & (VIDEO_ALPHA | VIDEO_GRAY) != 0 {
            bail!("unsupported Bink video flags {:#x}", header.video_flags);
        }
        let tracks = header.audio_track_count as usize;
        let mut r = Reader::new(&map);
        r.seek(44 + 4 * tracks);
        let mut audio = None;
        for t in 0..tracks {
            let sample_rate = r.u16()? as u32;
            let flags = r.u16()?;
            if t == 0 {
                if flags & AUDIO_DCT == 0 {
                    bail!("unsupported Bink audio (RDFT, flags {flags:#x})");
                }
                let channels = if flags & AUDIO_STEREO != 0 { 2 } else { 1 };
                audio = Some(AudioTrack { sample_rate, channels, flags });
            }
        }
        r.skip(4 * tracks)?;
        let mut index = Vec::with_capacity(header.frame_count as usize + 1);
        for _ in 0..=header.frame_count {
            let v = r.u32()? as usize;
            index.push((v & !1, v & 1 != 0));
        }
        if index.windows(2).any(|w| w[1].0 < w[0].0) || index.last().unwrap().0 > map.len() {
            bail!("corrupt frame index");
        }
        Ok(BinkFile { map, header, audio, index })
    }

    pub fn frame_count(&self) -> usize {
        self.index.len() - 1
    }

    pub fn frame(&self, i: usize) -> Result<FramePackets<'_>> {
        let (start, keyframe) = self.index[i];
        let end = self.index[i + 1].0;
        let data = &self.map[start..end];
        let mut pos = 0;
        let mut audio: &[u8] = &[];
        for t in 0..self.header.audio_track_count {
            let size = data.get(pos..pos + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
            let size = size.filter(|&s| pos + 4 + s <= data.len()).with_context(|| format!("frame {i}: bad audio packet size"))?;
            if t == 0 {
                audio = &data[pos + 4..pos + 4 + size];
            }
            pos += 4 + size;
        }
        Ok(FramePackets { audio, video: &data[pos..], keyframe })
    }
}

/// The Bink tables of the game installation `gd` (from its `binkw32.dll`).
pub fn load_tables(gd: &GameData) -> Result<tables::BinkTables> {
    tables::BinkTables::load(&gd.require(&["binkw32.dll"])?)
}

pub fn resolve_cinematic_path(gd: &GameData, name: &str) -> Result<PathBuf> {
    let direct = Path::new(name);
    if direct.is_file() {
        return Ok(direct.to_path_buf());
    }
    let filename = if name.to_ascii_lowercase().ends_with(".vid") {
        name.to_string()
    } else {
        format!("{name}.vid")
    };
    let parts: Vec<&str> = filename.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    if let Some(p) = gd.find(&parts) {
        return Ok(p);
    }
    let mut overlay = vec![gd.lang(), "data", "Cinematics"];
    overlay.extend_from_slice(&parts);
    if let Some(p) = gd.find(&overlay) {
        return Ok(p);
    }
    let mut base = vec!["DATA", "Cinematics"];
    base.extend_from_slice(&parts);
    gd.find(&base)
        .with_context(|| format!("cinematic {name:?} not found under {}", gd.root.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use std::sync::Arc;

    fn open(gd: &GameData, name: &str) -> BinkFile {
        BinkFile::open(&resolve_cinematic_path(gd, name).unwrap()).unwrap()
    }

    #[test]
    fn finds_the_tables_in_binkw32() {
        let Some(gd) = test_game_data() else { return };
        let t = load_tables(&gd).unwrap();
        assert_eq!(t.huff.len(), 16);
        assert_eq!(t.scan[..8], [0, 1, 8, 9, 2, 3, 10, 11]);
        assert_eq!(t.patterns[0][..4], [0, 8, 16, 24]);
        assert_eq!((t.intra_quant[0][0], t.intra_quant[15][0]), (0x10000, 0x2c0000));
        assert_eq!((t.intra_quant[0][1], t.inter_quant[0][1]), (0x16315, 0x17946));
    }

    #[test]
    fn parses_the_frame_index_and_audio_track() {
        let Some(gd) = test_game_data() else { return };
        for (name, frames, end) in [("Intro", 4292, 68_707_752), ("Outro", 2739, 45_827_336)] {
            let f = open(&gd, name);
            assert_eq!(f.frame_count(), frames);
            assert_eq!(f.index.last().unwrap().0, end, "{name}: index ends at the file end");
            assert_eq!(f.index.iter().filter(|e| e.1).count(), 1, "{name}: only frame 0 is a keyframe");
            let a = f.audio.unwrap();
            assert_eq!((a.sample_rate, a.channels), (44100, 2));
            assert_eq!(a.flags, AUDIO_16BIT | AUDIO_STEREO | AUDIO_DCT);
            let p = f.frame(0).unwrap();
            assert!(p.keyframe);
            // The first audio packet pre-buffers 18 blocks (34,560 stereo 16-bit samples).
            assert_eq!(u32::from_le_bytes(p.audio[..4].try_into().unwrap()), 138_240);
        }
    }

    /// CRC-32 of the first 50 decoded frames' Y, U and V planes. The expected values were taken
    /// once from ffmpeg's `yuv420p` output; the whole of both files was also compared frame by
    /// frame (MD5) and matched exactly.
    #[test]
    fn first_frames_match_the_reference_decoder() {
        let Some(gd) = test_game_data() else { return };
        let tables = Arc::new(load_tables(&gd).unwrap());
        for (name, crc) in [("Intro", 0xe715_0d04u32), ("Outro", 0xc378_264b)] {
            let f = open(&gd, name);
            let mut dec = video::VideoDecoder::new(Arc::clone(&tables), 640, 320).unwrap();
            let mut h = crc32fast::Hasher::new();
            for i in 0..50 {
                dec.decode(f.frame(i).unwrap().video).unwrap();
                let p = dec.planes();
                h.update(&p.y);
                h.update(&p.u);
                h.update(&p.v);
            }
            assert_eq!(h.finalize(), crc, "{name}");
        }
    }

    /// Whole-file audio: sample count and a few samples against ffmpeg's float output.
    #[test]
    fn audio_matches_the_reference_decoder() {
        let Some(gd) = test_game_data() else { return };
        let checks: [(&str, usize, &[(usize, f32)]); 2] = [
            ("Intro", 7_572_480, &[(1, 0.003_897_951), (1_000_000, -0.058_274_876), (3_000_001, 0.345_991_2)]),
            ("Outro", 4_832_640, &[(0, 3.098_417e-5), (200_001, -0.055_966_4), (3_000_001, 0.018_530_328)]),
        ];
        for (name, frames, samples) in checks {
            let f = open(&gd, name);
            let a = f.audio.unwrap();
            let mut dec = audio::AudioDecoder::new(a.sample_rate, a.channels).unwrap();
            let mut pcm = Vec::new();
            for i in 0..f.frame_count() {
                dec.decode_packet(f.frame(i).unwrap().audio, &mut pcm);
            }
            assert_eq!(pcm.len(), frames * 2, "{name}: stereo samples");
            let peak = pcm.iter().fold(0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.9 && peak < 1.2, "{name}: peak {peak}");
            for &(i, v) in samples {
                assert!((pcm[i] - v).abs() < 1e-6, "{name}[{i}]: {} vs {v}", pcm[i]);
            }
        }
    }

    #[test]
    fn parses_intro_and_outro_headers() {
        let Some(gd) = test_game_data() else { return };
        for (name, frames, w, h, fps) in [
            ("Intro", 4292, 640, 320, 25.0),
            ("Outro", 2739, 640, 320, 25.0),
        ] {
            let p = resolve_cinematic_path(&gd, name).unwrap();
            let head = std::fs::read(&p).map(|b| b[..64].to_vec()).unwrap();
            let hdr = BinkHeader::parse(&head).unwrap();
            assert_eq!(&hdr.signature, b"BIKi");
            assert_eq!((hdr.frame_count, hdr.width, hdr.height), (frames, w, h));
            assert!((hdr.fps() - fps).abs() < 1e-6);
            assert_eq!(hdr.audio_track_count, 1);
        }
    }
}

