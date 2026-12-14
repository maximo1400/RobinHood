use anyhow::Result;
use sdl3::surface::Surface;
use std::path::Path;

/// Write an RGBA32 surface as a PNG file and say so.
pub fn write_png(path: &Path, shot: &Surface) -> Result<()> {
    let (w, h, pitch) = (shot.width(), shot.height(), shot.pitch() as usize);
    let rgba: Vec<u8> =
        shot.with_lock(|px| (0..h as usize).flat_map(|y| px[y * pitch..y * pitch + w as usize * 4].to_vec()).collect());
    rhviewer::text::write_rgba_png(path, w, h, &rgba)?;
    eprintln!("  wrote {}", path.display());
    Ok(())
}
