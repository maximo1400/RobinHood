//! Parsers for the game's data files. Pure Rust, no SDL.

pub mod actors;
pub mod backdrop;
pub mod bank;
pub mod bfn;
pub mod chunk;
pub mod fxg;
pub mod level;
pub mod loud;
pub mod mission;
pub mod profile;
pub mod reader;
pub mod red;
pub mod rhs;
pub mod sres;

/// Colour key for transparent pixels (the loader rewrites 0x07E0 to this).
pub const KEY_TRANSPARENT: u16 = 0x07C0;
/// Original transparent key before the loader rewrite; treated identically.
pub const KEY_TRANSPARENT_ALT: u16 = 0x07E0;
/// Shadow key (pure blue). Rendered as translucent black until the real blend is known.
pub const KEY_SHADOW: u16 = 0x001F;
/// Alpha used for shadow pixels.
pub const SHADOW_ALPHA: u8 = 110;

/// Expand RGB565 to 8-bit RGB with bit replication.
#[inline]
pub fn rgb565_to_rgb888(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u8;
    let g = ((c >> 5) & 63) as u8;
    let b = (c & 31) as u8;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// Sprite pixel (RGB565 with colour keys) to RGBA8888.
#[inline]
pub fn sprite_pixel_rgba(c: u16) -> [u8; 4] {
    match c {
        KEY_TRANSPARENT | KEY_TRANSPARENT_ALT => [0, 0, 0, 0],
        KEY_SHADOW => [0, 0, 0, SHADOW_ALPHA],
        _ => {
            let [r, g, b] = rgb565_to_rgb888(c);
            [r, g, b, 255]
        }
    }
}
