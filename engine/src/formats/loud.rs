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
    /// `2`: periodic one-shot (`+0x44` min, `+0x46` max, `+0x48` = `count + 1`). Game.exe re-arms the
    /// countdown `+0x4a` when the sound ends (`0x5a7220`, type 2 at `0x5a724f`) with
    /// `min + rand()/32767 · (count+1) · (max − min) / (count+1)` — `count` cancels out, so it has no
    /// effect [bin] — and counts it down once per sound update (`0x5a9420`: `0x5a948a`) only while
    /// the source is silent, playing it at 0 (`0x5a7110`) [bin].
    Periodic { min_ticks: u16, max_ticks: u16, count: u16 },
    Unknown(u8),
}

#[derive(Debug, Clone)]
pub struct PositionalArea {
    /// Inner radius in backdrop pixels: full volume inside this distance.
    pub min_radius: u16,
    /// Outer radius in backdrop pixels: attenuated to zero at or beyond this distance.
    pub max_radius: u16,
    /// Byte read and discarded by the loader (`FUN_005b3f30`; uninitialised garbage in the data) [bin].
    pub unk: u8,
    /// Point (1 vertex) or polyline (≥2 vertices) in backdrop pixels.
    pub points: Vec<Point>,
    /// Volume percentage inside `min_radius` (`+0x18`, clamped to 100, stored ×2.55) [bin].
    pub volume: u16,
    /// `[outer_volume, deaf_radius]` [bin]:
    /// - `[0]` (`+0x1a`, clamped to 100, ×2.55): volume percentage at and **beyond** `max_radius`.
    ///   `FUN_005b2ff0` builds the rect `(max_r, outer/255, min_r, inner/255)` for `FUN_005b2510`,
    ///   a clamped lerp, so a source never fades below it (10 on `snd_075` / `snd_076`, else 0).
    /// - `[1]` (`+0x16`): hearing-deafness radius. `FUN_0048a830` (NPC deafness) takes the max over
    ///   sources of `FUN_005b3c40` = `+0x16 − distance` (`0x5b3c20`; not distance-reduced for global
    ///   sources). 0 in every shipped level, so ambient sources never deafen guards [bin + data].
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
    /// "Altitude" of the source (`+0x40`, `RHsoundgeometry.cpp` "Unknown altitude for sound source"):
    /// how its gain follows the camera zoom, see [`altitude_gain`] [bin]. Shipped: 0 (90 sources),
    /// 1 (28), 2 (1) [data].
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

    /// Gain at and beyond `max_radius` (`volume_extra[0]` %, see [`PositionalArea::volume_extra`]).
    pub fn outer_volume_scale(&self) -> f32 {
        match &self.area {
            Some(a) => (a.volume_extra[0] as f32 / 100.0).clamp(0.0, 1.0),
            None => 1.0,
        }
    }

    /// Hearing-deafness strength this source imposes at `dist` (`0x5b3c20`) [bin].
    pub fn deafness_at(&self, dist: u16) -> u16 {
        match &self.area {
            Some(a) => a.volume_extra[1].saturating_sub(dist),
            None => 0,
        }
    }
}

/// `FUN_005b32e0(gain, altitude)` with sound-manager zoom `z` (`+0x8`, set by `FUN_005b2f30`) [bin]:
/// - 0: `z · gain · 0.5` (every positional SFX / bark also passes altitude 0, `FUN_005b2ff0`);
/// - 1: `z > 1` → `(1 − (z − 1)/2) · gain`, else `z · gain`;
/// - 2: `z > 1` → `(0.5 − (z − 1)/4) · gain`, else `(0.5 / z) · gain`;
/// - 3: `gain`; anything else 0 (with a warning).
///
/// `z` is clamped to the retail range `0.5..=2.0` here **[eng]** (beyond 2 altitude 2 goes negative).
pub fn altitude_gain(gain: f32, altitude: u8, zoom: f32) -> f32 {
    let z = zoom.clamp(0.5, 2.0);
    match altitude {
        0 => z * gain * 0.5,
        3 => gain,
        1 if z > 1.0 => (1.0 - (z - 1.0) * 0.5) * gain,
        2 if z > 1.0 => (0.5 - (z - 1.0) * 0.25) * gain,
        1 => gain * z,
        2 => 0.5 / z * gain,
        _ => 0.0,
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
    fn altitude_gain_matches_fun_005b32e0() {
        assert_eq!(altitude_gain(1.0, 0, 1.0), 0.5);
        assert_eq!(altitude_gain(1.0, 1, 1.0), 1.0);
        assert_eq!(altitude_gain(1.0, 2, 1.0), 0.5);
        assert_eq!(altitude_gain(1.0, 3, 1.5), 1.0);
        assert_eq!(altitude_gain(1.0, 0, 2.0), 1.0);
        assert_eq!(altitude_gain(1.0, 1, 2.0), 0.5);
        assert_eq!(altitude_gain(1.0, 2, 2.0), 0.25);
        assert_eq!(altitude_gain(1.0, 2, 0.5), 1.0);
        assert_eq!(altitude_gain(1.0, 9, 1.0), 0.0);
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
