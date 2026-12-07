//! 2D positional audio attenuation and stereo panning relative to the camera centre.
//!
//! Decoded from `RHsoundgeometry.cpp` in `Game.exe` (`0x5b2410`, `0x5b2510`, `0x5b2560`,
//! `0x5b2f30`, `0x5b2ff0`, `0x5b33b0`, `0x5b3420`) **[obs]**:
//!
//! - Although `Game.exe` initializes FMOD 3D with `DistanceFactor = 1.0`, `RolloffFactor = 1.0`,
//!   and `MinMaxDistance = (2.0, 1000.0)` (`0x5a6dd7`, `0x5b1f1d`), it computes distance
//!   attenuation and stereo pan in software inside `RHsoundgeometry` and drives `FSOUND_SetVolume`
//!   (`vol * 255`) and either `FSOUND_SetPan` (`(pan + 1.0) * 127.5`) or unit-hemisphere
//!   `FSOUND_3D_SetAttributes` (`r <= 1.0 < min_distance = 2.0`, so FMOD applies panning only).
//! - World-plane distance scales the vertical screen delta by the isometric foreshortening factor
//!   `ISO_Y_SCALE = 1.7434468` (`1 / cos(55°)`, `0x6774ec` at `0x5b31cc`):
//!   `dist = hypot(dx, dy * ISO_Y_SCALE)`.
//! - Linear distance falloff (`FUN_005b2510`):
//!   - `dist <= min_radius`: `gain = max_vol` (`1.0`).
//!   - `dist > max_radius`: `gain = min_vol` (`0.0`).
//!   - `min_radius < dist <= max_radius`: linear ramp from `max_vol` down to `min_vol`.
//!   - Voices with `gain < CULL_VOLUME_THRESHOLD` (`0.01`, `0x6774f0`) are culled.
//! - Stereo pan (`FUN_005b2560`):
//!   - Dead zone inside `min_radius`: `|dx| < min_radius` → `pan = 0.0`.
//!   - Clamped at `±1.0` for `|dx| >= max_radius`.
//!   - Linear ramp in between: `sign(dx) * (|dx| - min_radius) / (max_radius - min_radius)`.
//! - Zoom-dependent radii (`FUN_005b2f30`, at `zoom = 1.0`):
//!   - Positional SFX (types 2..=4): `min = 240.0` px, `max = 800.0` px.
//!   - Positional barks/comments (type 5): `min = 240.0` px, `max = 640.0` px.

/// Isometric Y-axis foreshortening scale (`1 / cos(55°)`, `Game.exe` `0x6774ec` at `0x5b31cc`) **[obs]**.
pub const ISO_Y_SCALE: f32 = 1.743_446_8;
/// Default inner full-volume radius for positional SFX at `zoom = 1.0` (`Game.exe` `0x5b2f30`) **[obs]**.
pub const DEFAULT_SFX_MIN_RADIUS: f32 = 240.0;
/// Default outer audible cutoff radius for positional SFX at `zoom = 1.0` (`Game.exe` `0x5b2f30`) **[obs]**.
pub const DEFAULT_SFX_MAX_RADIUS: f32 = 800.0;
/// Default inner full-volume radius for positional barks at `zoom = 1.0` (`Game.exe` `0x5b2f30`) **[obs]**.
pub const DEFAULT_BARK_MIN_RADIUS: f32 = 240.0;
/// Default outer audible cutoff radius for positional barks at `zoom = 1.0` (`Game.exe` `0x5b2f30`) **[obs]**.
pub const DEFAULT_BARK_MAX_RADIUS: f32 = 640.0;
/// Volume threshold below which `RHsoundgeometry::Compute` (`0x5b30e4`, `0x5b3225`) culls a voice **[obs]**.
pub const CULL_VOLUME_THRESHOLD: f32 = 0.01;
/// Volume threshold below which `RHsoundgeometry` (`0x5b33b7`, `0x5b342d`) outputs silence/center **[obs]**.
pub const MUTE_VOLUME_THRESHOLD: f32 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialParams {
    /// Distance attenuation in `[0.0, 1.0]`.
    pub gain: f32,
    /// Stereo pan in `[-1.0, 1.0]` (`-1` = left, `0` = center, `+1` = right).
    pub pan: f32,
}

/// Highest zoom the positional radii follow (the retail zoom range ends at 2.0).
pub const MAX_RADII_ZOOM: f32 = 2.0;

/// Zoom-dependent `(min_radius, max_radius)` for positional SFX (`Game.exe` `0x5b2f30`) **[obs]**.
pub fn sfx_radii_for_zoom(zoom: f32) -> (f32, f32) {
    // The original zooms within `0.5..=2.0`; past 2.0 the linear formula collapses the radii
    // (to `(1, 2)` px at 4.0), so the engine's extra zoom keeps the 2.0 radii **[eng]**.
    let z = zoom.clamp(0.25, MAX_RADII_ZOOM);
    let (r0, r1) = if z < 1.0 {
        let t = 1.0 - 2.0 * z;
        (360.0 + 120.0 * t, 1200.0 + 400.0 * t)
    } else {
        let t = 1.0 - z;
        (240.0 + 80.0 * t, 800.0 + 400.0 * t)
    };
    let r0 = r0.max(1.0);
    (r0, r1.max(r0 + 1.0))
}

/// Zoom-dependent `(min_radius, max_radius)` for positional actor barks/comments (`Game.exe` `0x5b2f30`) **[obs]**.
pub fn bark_radii_for_zoom(zoom: f32) -> (f32, f32) {
    // The original zooms within `0.5..=2.0`; past 2.0 the linear formula collapses the radii
    // (to `(1, 2)` px at 4.0), so the engine's extra zoom keeps the 2.0 radii **[eng]**.
    let z = zoom.clamp(0.25, MAX_RADII_ZOOM);
    let (r0, r1) = if z < 1.0 {
        let t = 1.0 - 2.0 * z;
        (360.0 + 120.0 * t, 960.0 + 320.0 * t)
    } else {
        let t = 1.0 - z;
        (240.0 + 80.0 * t, 640.0 + 320.0 * t)
    };
    let r0 = r0.max(1.0);
    (r0, r1.max(r0 + 1.0))
}

/// Compute distance attenuation and stereo pan for `source` relative to `camera_center`
/// using `Game.exe`'s exact isometric distance (`0x5b31cc`), linear falloff (`0x5b2510`),
/// and dead-zone linear pan (`0x5b2560`) **[obs]**.
pub fn attenuate_2d(
    camera_center: (f32, f32),
    source: (f32, f32),
    min_radius: f32,
    max_radius: f32,
) -> SpatialParams {
    attenuate_2d_with_vols(camera_center, source, min_radius, max_radius, 0.0, 1.0)
}

/// General `FUN_005b2510` / `FUN_005b2560` attenuation with explicit `(min_vol, max_vol)` bounds **[obs]**.
pub fn attenuate_2d_with_vols(
    camera_center: (f32, f32),
    source: (f32, f32),
    min_radius: f32,
    max_radius: f32,
    min_vol: f32,
    max_vol: f32,
) -> SpatialParams {
    let dx = source.0 - camera_center.0;
    let dy_iso = (source.1 - camera_center.1) * ISO_Y_SCALE;
    let dist = dx.hypot(dy_iso);
    let r0 = min_radius.max(0.0);
    let r1 = max_radius.max(0.0);

    // FUN_005b2510: linear ramp from max_vol at r0 down to min_vol at r1.
    let gain = if r1 <= r0 {
        if dist <= r0 { max_vol } else { min_vol }
    } else if dist > r1 {
        min_vol
    } else if dist <= r0 {
        max_vol
    } else {
        let t = (dist - r0) / (r1 - r0);
        t * (min_vol - max_vol) + max_vol
    };

    // FUN_005b2560: zero pan inside r0, linear ramp across [r0, r1], clamped to +/-1.
    let ax = dx.abs();
    let pan = if dx == 0.0 || ax < r0 {
        0.0
    } else if r1 <= r0 || ax >= r1 {
        if dx < 0.0 { -1.0 } else { 1.0 }
    } else {
        let mag = (ax - r0) / (r1 - r0);
        if dx < 0.0 { -mag } else { mag }
    };

    SpatialParams { gain, pan }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radii_hold_past_retail_zoom_and_centered_sources_stay_centered() {
        for z in [2.5, 3.0, 4.0] {
            assert_eq!(sfx_radii_for_zoom(z), sfx_radii_for_zoom(2.0));
            assert_eq!(bark_radii_for_zoom(z), bark_radii_for_zoom(2.0));
        }
        assert!(sfx_radii_for_zoom(4.0).1 >= 400.0);
        // Zero radii: a source right at the camera x is centred, not hard right.
        assert_eq!(attenuate_2d((100.0, 100.0), (100.0, 300.0), 0.0, 0.0).pan, 0.0);
        assert_eq!(attenuate_2d((100.0, 100.0), (90.0, 100.0), 0.0, 0.0).pan, -1.0);
    }

    #[test]
    fn attenuation_and_pan_behavior() {
        let center = (500.0, 500.0);

        // At camera center: full gain, centered pan.
        let s0 = attenuate_2d(center, (500.0, 500.0), 240.0, 800.0);
        assert_eq!(s0.gain, 1.0);
        assert_eq!(s0.pan, 0.0);

        // Inside min_radius dead zone: full gain, zero pan (`FUN_005b2560`).
        let near = attenuate_2d(center, (650.0, 500.0), 240.0, 800.0);
        assert_eq!(near.gain, 1.0);
        assert_eq!(near.pan, 0.0);

        // Exact midpoint between r0=240 and r1=800 (dx = -520): linear gain = 0.5, pan = -0.5.
        let mid = attenuate_2d(center, (500.0 - 520.0, 500.0), 240.0, 800.0);
        assert!((mid.gain - 0.5).abs() < 1e-5, "gain={}", mid.gain);
        assert!((mid.pan + 0.5).abs() < 1e-5, "pan={}", mid.pan);

        // Vertical offset is scaled by ISO_Y_SCALE (`1.7434468`): dy=200 -> dist=348.69.
        let vert = attenuate_2d(center, (500.0, 700.0), 240.0, 800.0);
        let expected_gain = 1.0 - (200.0 * ISO_Y_SCALE - 240.0) / (800.0 - 240.0);
        assert!((vert.gain - expected_gain).abs() < 1e-5, "vert.gain={}", vert.gain);
        assert_eq!(vert.pan, 0.0);

        // Beyond max_radius: zero gain, full pan clamp +/-1.
        let far = attenuate_2d(center, (1400.0, 500.0), 240.0, 800.0);
        assert_eq!(far.gain, 0.0);
        assert_eq!(far.pan, 1.0);
    }

    #[test]
    fn zoom_radii_match_game_exe_formula() {
        assert_eq!(sfx_radii_for_zoom(1.0), (240.0, 800.0));
        assert_eq!(bark_radii_for_zoom(1.0), (240.0, 640.0));
        assert_eq!(sfx_radii_for_zoom(0.5), (360.0, 1200.0));
        assert_eq!(bark_radii_for_zoom(0.5), (360.0, 960.0));
        assert_eq!(sfx_radii_for_zoom(2.0), (160.0, 400.0));
        assert_eq!(bark_radii_for_zoom(2.0), (160.0, 320.0));
    }
}
