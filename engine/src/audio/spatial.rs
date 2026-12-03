//! 2D positional audio attenuation and stereo panning relative to the camera centre.
//!
//! The original engine used FMOD 3 3D sound (`FSOUND_Sample_SetMinMaxDistance`,
//! `FSOUND_3D_SetAttributes`, `FSOUND_3D_Listener_*`). Exact FMOD `DistanceFactor` /
//! `RolloffFactor` constants from `Game.exe` have not been extracted yet, so we use
//! a clean 2D backdrop-pixel falloff:
//!
//! - Inside `min_radius` (`r0`): `gain = 1.0`.
//! - Beyond `max_radius` (`r1`): `gain = 0.0` (silenced / culled cleanly with no pop).
//! - Between `r0` and `r1`: smooth quadratic falloff `(1.0 - t)^2` where
//!   `t = (distance - r0) / (r1 - r0)`, approximating inverse-distance rolloff near
//!   the source while reaching exact zero at `r1`.
//! - Stereo pan: `pan = ((source_x - camera_x) / pan_scale).clamp(-0.85, 0.85)`, where
//!   `pan_scale = (max_radius * 0.75).max(DEFAULT_PAN_WIDTH)`.

/// Default inner full-volume radius for positional SFX (backdrop pixels).
pub const DEFAULT_SFX_MIN_RADIUS: f32 = 80.0;
/// Default outer audible cutoff radius for positional SFX (backdrop pixels).
pub const DEFAULT_SFX_MAX_RADIUS: f32 = 750.0;
/// Minimum horizontal span (pixels) corresponding to full pan clamp.
pub const DEFAULT_PAN_WIDTH: f32 = 450.0;
/// Maximum pan magnitude (leaves a subtle bleed in the far ear on headphones).
pub const MAX_PAN: f32 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialParams {
    /// Distance attenuation in `[0.0, 1.0]`.
    pub gain: f32,
    /// Stereo pan in `[-1.0, 1.0]` (`-1` = left, `0` = center, `+1` = right).
    pub pan: f32,
}

/// Compute distance attenuation and stereo pan for `source` relative to `camera_center`.
pub fn attenuate_2d(
    camera_center: (f32, f32),
    source: (f32, f32),
    min_radius: f32,
    max_radius: f32,
) -> SpatialParams {
    let dx = source.0 - camera_center.0;
    let dy = source.1 - camera_center.1;
    let dist = dx.hypot(dy);
    let r0 = min_radius.max(0.0);
    let r1 = max_radius.max(0.0);

    let gain = if r1 <= r0 {
        if dist <= r0 { 1.0 } else { 0.0 }
    } else if dist <= r0 {
        1.0
    } else if dist >= r1 {
        0.0
    } else {
        let t = (dist - r0) / (r1 - r0);
        let inv = 1.0 - t;
        inv * inv
    };

    let pan_scale = (r1 * 0.75).max(DEFAULT_PAN_WIDTH);
    let pan = (dx / pan_scale).clamp(-MAX_PAN, MAX_PAN);

    SpatialParams { gain, pan }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attenuation_and_pan_behavior() {
        let center = (500.0, 500.0);
        let s0 = attenuate_2d(center, (500.0, 500.0), 80.0, 500.0);
        assert_eq!(s0.gain, 1.0);
        assert_eq!(s0.pan, 0.0);

        let near = attenuate_2d(center, (550.0, 500.0), 80.0, 500.0);
        assert_eq!(near.gain, 1.0);
        assert!(near.pan > 0.0);

        let mid = attenuate_2d(center, (500.0 - 290.0, 500.0), 80.0, 500.0);
        assert!((mid.gain - 0.25).abs() < 1e-4);
        assert!(mid.pan < 0.0);

        let far = attenuate_2d(center, (1100.0, 500.0), 80.0, 500.0);
        assert_eq!(far.gain, 0.0);
    }
}
