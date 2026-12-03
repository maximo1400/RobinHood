//! Level ambient sound source parser (`.rhp` `LOUD` chunk, `FUN_005a8470` → `FUN_005b4b50`).
//!
//! Each entry references `DATA/Sounds/snd_{sound_id:03}.wav`, carries a lighting-mode mask
//! (`modes & mission.mode`), playback type (looping / periodic / triggered), and optional
//! 2D positional geometry (point or polyline with inner/outer radii and percentage volume).

use super::level::{Point, RawChunk};
use super::reader::Reader;
use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// `0`: triggered / scripted (`PlaySoundSource` native).
    Triggered,
    /// `1`: continuous looping ambient.
    Looping,
    /// `2`: periodic / random-interval one-shot.
    Periodic { min_ticks: u16, max_ticks: u16, count: u16 },
    Unknown(u8),
}

#[derive(Debug, Clone)]
pub struct PositionalArea {
    /// Inner radius in backdrop pixels: full volume inside this distance.
    pub min_radius: u16,
    /// Outer radius in backdrop pixels: attenuated to zero at or beyond this distance.
    pub max_radius: u16,
    pub unk: u8,
    /// Point (1 vertex) or polyline (≥2 vertices) in backdrop pixels.
    pub points: Vec<Point>,
    /// Base volume percentage (`0..=100`).
    pub volume: u16,
    /// Additional volume-related fields (observed: `[0, 0]` or `[10, 0]`).
    pub volume_extra: [u16; 2],
}

impl PositionalArea {
    /// Closest point on the point/polyline to `target` in backdrop pixels.
    pub fn closest_point(&self, target: (f32, f32)) -> Option<(f32, f32)> {
        if self.points.is_empty() {
            return None;
        }
        if self.points.len() == 1 {
            let p = self.points[0];
            return Some((p.0 as f32, p.1 as f32));
        }
        let mut best_pt = (self.points[0].0 as f32, self.points[0].1 as f32);
        let mut best_d2 = f32::INFINITY;
        for w in self.points.windows(2) {
            let ax = w[0].0 as f32;
            let ay = w[0].1 as f32;
            let bx = w[1].0 as f32;
            let by = w[1].1 as f32;
            let dx = bx - ax;
            let dy = by - ay;
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((target.0 - ax) * dx + (target.1 - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let px = ax + dx * t;
            let py = ay + dy * t;
            let d2 = (px - target.0) * (px - target.0) + (py - target.1) * (py - target.1);
            if d2 < best_d2 {
                best_d2 = d2;
                best_pt = (px, py);
            }
        }
        Some(best_pt)
    }
}

#[derive(Debug, Clone)]
pub struct SoundSource {
    /// Sound number -> `DATA/Sounds/snd_{sound_id:03}.wav`.
    pub sound_id: u32,
    /// Enabled at level start (`0` = initially off, `1` = initially on).
    pub active: bool,
    pub kind: SourceKind,
    pub shape: u8,
    /// Positional area when `shape == 0`; `None` for global ambients (`shape == 1`).
    pub area: Option<PositionalArea>,
    pub unk_c: u8,
    /// Lighting mode bitmask (ANDed with `Mission::mode`).
    pub modes: u32,
}

impl SoundSource {
    pub fn sound_filename(&self) -> String {
        format!("snd_{:03}.wav", self.sound_id)
    }

    pub fn is_active_in_mode(&self, mode: u32) -> bool {
        self.modes & mode != 0
    }

    pub fn volume_scale(&self) -> f32 {
        match &self.area {
            Some(a) => (a.volume as f32 / 100.0).clamp(0.0, 1.0),
            None => 1.0,
        }
    }
}

pub fn parse_loud_chunk(raw: &RawChunk) -> Result<Vec<SoundSource>> {
    if raw.tag != "LOUD" {
        bail!("expected LOUD chunk, got {:?}", raw.tag);
    }
    parse_loud(&raw.data)
}

pub fn parse_loud(data: &[u8]) -> Result<Vec<SoundSource>> {
    let mut r = Reader::new(data);
    let out = r.list(|r| {
        let sound_id = r.u32()?;
        let active = r.u8()? != 0;
        let kind_tag = r.u8()?;
        let kind = match kind_tag {
            0 => SourceKind::Triggered,
            1 => SourceKind::Looping,
            2 => SourceKind::Periodic {
                min_ticks: r.u16()?,
                max_ticks: r.u16()?,
                count: r.u16()?,
            },
            other => SourceKind::Unknown(other),
        };
        let shape = r.u8()?;
        let area = if shape == 0 {
            let min_radius = r.u16()?;
            let max_radius = r.u16()?;
            let unk = r.u8()?;
            let points = r.list(|r| Ok((r.s16()?, r.s16()?)))?;
            let _pad = r.u8()?;
            let volume = r.u16()?;
            let volume_extra = [r.u16()?, r.u16()?];
            Some(PositionalArea { min_radius, max_radius, unk, points, volume, volume_extra })
        } else {
            None
        };
        let unk_c = r.u8()?;
        let modes = r.u32()?;
        Ok(SoundSource { sound_id, active, kind, shape, area, unk_c, modes })
    })?;
    r.expect_end("LOUD")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::level::Level;
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_all_real_level_loud_chunks() {
        let Some(gd) = test_game_data() else { return };
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut total_sources = 0usize;
        let mut levels = 0usize;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhp") {
                let lv = Level::parse(&std::fs::read(e.path()).unwrap()).unwrap();
                let raw = lv.raw_chunk("LOUD").expect("missing LOUD chunk");
                let sources = parse_loud_chunk(raw)
                    .unwrap_or_else(|err| panic!("{}: {err:#}", e.path().display()));
                for s in &sources {
                    assert!(
                        gd.find(&["DATA", "Sounds", &s.sound_filename()]).is_some(),
                        "missing {}",
                        s.sound_filename()
                    );
                }
                total_sources += sources.len();
                levels += 1;
            }
        }
        assert_eq!(levels, 9);
        assert!(total_sources > 100);
    }

    #[test]
    fn closest_point_on_polyline() {
        let area = PositionalArea {
            min_radius: 80,
            max_radius: 500,
            unk: 0,
            points: vec![(0, 0), (100, 0)],
            volume: 100,
            volume_extra: [0, 0],
        };
        assert_eq!(area.closest_point((50.0, 30.0)), Some((50.0, 0.0)));
        assert_eq!(area.closest_point((-20.0, 10.0)), Some((0.0, 0.0)));
        assert_eq!(area.closest_point((150.0, -10.0)), Some((100.0, 0.0)));
    }
}
