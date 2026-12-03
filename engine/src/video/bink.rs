//! Bink 1 (`.vid`) container header parser and cinematic file lookup.

use crate::formats::reader::Reader;
use crate::gamedata::GameData;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// Parsed Bink 1 (`BIKi` / `BIK*`) file header.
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

/// Resolve a cinematic name (e.g. `"Intro"`, `"Intro.vid"`, or an explicit file path)
/// inside `2047/data/Cinematics/` or `DATA/Cinematics/`.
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
    let mut overlay = vec!["2047", "data", "Cinematics"];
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
