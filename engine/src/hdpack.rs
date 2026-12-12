//! Optional "HD backgrounds" packs **[eng]**: AI-upscaled (2×) copies of the level backdrops,
//! built on the player's machine by `rhhdpack` from their own game data and drawn by
//! [`crate::render::SceneRenderer`] instead of the original backdrop when the option is on.
//!
//! Layout under the pack root (`$RH_HD_DIR`, else `<data_dir>/hd`, e.g.
//! `~/.local/share/robinhood-rs/hd`): one directory per backdrop file, named after the
//! lighting-mode folder and the file stem as they are on disk (`Day/Lincoln/`, `Night/sherwood/`):
//!
//! - `manifest.txt` — `key = value` lines: format version, source file (`Day/Lincoln.map`), its
//!   CRC-32 and size (a pack whose source differs is stale and ignored), backdrop size, scale, tile
//!   size, border and the upscaler model.
//! - `tile_CC_RR.png` — 8-bit RGB, the source tile at column `CC`, row `RR` of the
//!   [`HD_TILE`]-pixel grid scaled by [`HD_SCALE`], plus [`HD_BORDER`] texels of true neighbours on
//!   every side (so bilinear filtering is seamless across tiles). A missing tile falls back to the
//!   original pixels for that tile.
//!
//! World coordinates never change: an HD tile covers the same backdrop rectangle as the original,
//! with `HD_SCALE` texels per backdrop pixel. Gameplay, picking and collision do not see packs.

use anyhow::{Context, Result, bail};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

/// Pack format version (`manifest.txt` `version`). 2: tiles are colour-fixed (`rhhdpack`); version-1
/// packs (darker than the original) are ignored and rebuilt.
pub const HD_VERSION: u32 = 2;
/// HD texels per backdrop pixel.
pub const HD_SCALE: u32 = 2;
/// Source tile size in backdrop pixels (same grid as the original backdrop textures).
pub const HD_TILE: u32 = 1024;
/// Extra HD texels stored on each side of a tile (one backdrop pixel).
pub const HD_BORDER: u32 = HD_SCALE;
/// Manifest file name inside a pack directory.
pub const MANIFEST: &str = "manifest.txt";

/// Default pack root: `$RH_HD_DIR`, else `<data_dir>/hd`.
pub fn default_root() -> Option<PathBuf> {
    std::env::var_os("RH_HD_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::save::paths::data_dir().map(|d| d.join("hd")))
}

/// `Day/Lincoln.map` for `<game>/DATA/Levels/Day/Lincoln.map` (`Lincoln.map` for a backdrop
/// directly under `Levels/`).
pub fn source_key(backdrop: &Path) -> String {
    let file = backdrop.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    match backdrop.parent().and_then(|p| p.file_name()).map(|d| d.to_string_lossy().into_owned()) {
        Some(d) if !d.eq_ignore_ascii_case("Levels") => format!("{d}/{file}"),
        _ => file,
    }
}

/// Pack directory for a backdrop file: `<root>/<ModeDir>/<stem>`.
pub fn pack_dir(root: &Path, backdrop: &Path) -> PathBuf {
    let key = source_key(backdrop);
    let stem = key.strip_suffix(".map").unwrap_or(&key);
    root.join(stem)
}

/// Identity of a source `.map` file: CRC-32 of its bytes and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceId {
    pub crc32: u32,
    pub size: u64,
}

impl SourceId {
    pub fn of(bytes: &[u8]) -> SourceId {
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        SourceId { crc32: crc.sum(), size: bytes.len() as u64 }
    }
}

/// One tile of the grid: column/row and backdrop rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRect {
    pub col: u32,
    pub row: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl TileRect {
    pub fn file_name(&self) -> String {
        format!("tile_{:02}_{:02}.png", self.col, self.row)
    }

    /// Stored PNG size: the scaled tile plus the border on every side.
    pub fn hd_size(&self) -> (u32, u32) {
        (self.w * HD_SCALE + 2 * HD_BORDER, self.h * HD_SCALE + 2 * HD_BORDER)
    }
}

/// Row-major tile grid of a `width × height` backdrop (the order `render.rs` uploads tiles in).
pub fn tile_grid(width: u32, height: u32) -> Vec<TileRect> {
    let mut v = Vec::new();
    for (row, y) in (0..height).step_by(HD_TILE as usize).enumerate() {
        for (col, x) in (0..width).step_by(HD_TILE as usize).enumerate() {
            v.push(TileRect { col: col as u32, row: row as u32, x, y, w: HD_TILE.min(width - x), h: HD_TILE.min(height - y) });
        }
    }
    v
}

/// `manifest.txt` contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    pub source: String,
    pub source_id: SourceId,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub tile: u32,
    pub border: u32,
    pub model: String,
}

impl Manifest {
    pub fn new(source: String, source_id: SourceId, width: u32, height: u32, model: &str) -> Manifest {
        Manifest {
            version: HD_VERSION,
            source,
            source_id,
            width,
            height,
            scale: HD_SCALE,
            tile: HD_TILE,
            border: HD_BORDER,
            model: model.to_string(),
        }
    }

    pub fn encode(&self) -> String {
        format!(
            "# robinhood-rs HD backdrop pack (built by rhhdpack from local game data; do not redistribute)\n\
             version = {}\nsource = \"{}\"\nsource_crc32 = \"{:08x}\"\nsource_size = {}\nwidth = {}\nheight = {}\n\
             scale = {}\ntile = {}\nborder = {}\nmodel = \"{}\"\n",
            self.version,
            self.source,
            self.source_id.crc32,
            self.source_id.size,
            self.width,
            self.height,
            self.scale,
            self.tile,
            self.border,
            self.model
        )
    }

    pub fn decode(text: &str) -> Result<Manifest> {
        let mut m = Manifest::new(String::new(), SourceId { crc32: 0, size: 0 }, 0, 0, "");
        m.version = 0;
        for (n, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (k, v) = line.split_once('=').with_context(|| format!("manifest line {}: expected key = value", n + 1))?;
            let v = v.trim();
            let s = v.trim_matches('"');
            let num = || -> Result<u64> { s.parse().with_context(|| format!("manifest line {}: bad number {s:?}", n + 1)) };
            match k.trim() {
                "version" => m.version = num()? as u32,
                "source" => m.source = s.to_string(),
                "source_crc32" => {
                    m.source_id.crc32 = u32::from_str_radix(s, 16).with_context(|| format!("manifest line {}: bad crc", n + 1))?
                }
                "source_size" => m.source_id.size = num()?,
                "width" => m.width = num()? as u32,
                "height" => m.height = num()? as u32,
                "scale" => m.scale = num()? as u32,
                "tile" => m.tile = num()? as u32,
                "border" => m.border = num()? as u32,
                "model" => m.model = s.to_string(),
                _ => {}
            }
        }
        Ok(m)
    }

    pub fn load(dir: &Path) -> Result<Manifest> {
        let p = dir.join(MANIFEST);
        Manifest::decode(&std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?)
    }

    pub fn write(&self, dir: &Path) -> Result<()> {
        let p = dir.join(MANIFEST);
        std::fs::write(&p, self.encode()).with_context(|| format!("writing {}", p.display()))
    }

    /// Why this manifest does not describe a pack for `expected` (`None` = usable).
    pub fn mismatch(&self, expected: &Manifest) -> Option<String> {
        if self.version != HD_VERSION {
            return Some(format!("pack version {} (engine reads {HD_VERSION})", self.version));
        }
        if self.source_id != expected.source_id {
            return Some(format!(
                "stale pack: built from {:08x}/{} bytes, the game file is {:08x}/{} bytes",
                self.source_id.crc32, self.source_id.size, expected.source_id.crc32, expected.source_id.size
            ));
        }
        if (self.width, self.height, self.scale, self.tile, self.border)
            != (expected.width, expected.height, expected.scale, expected.tile, expected.border)
        {
            return Some(format!(
                "layout {}x{} scale {} tile {} border {} does not match {}x{} scale {} tile {} border {}",
                self.width,
                self.height,
                self.scale,
                self.tile,
                self.border,
                expected.width,
                expected.height,
                expected.scale,
                expected.tile,
                expected.border
            ));
        }
        None
    }
}

/// A validated pack for one backdrop: where its tiles live. Tiles are read on demand.
#[derive(Debug, Clone)]
pub struct HdPack {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub tiles: Vec<TileRect>,
}

impl HdPack {
    /// Open the pack for `backdrop` (a `.map` file of `width × height`) under `root`.
    /// `Ok(None)` when no pack was built for it; `Err` when one exists but is stale or broken.
    pub fn open(root: &Path, backdrop: &Path, width: u32, height: u32) -> Result<Option<HdPack>> {
        let dir = pack_dir(root, backdrop);
        if !dir.join(MANIFEST).is_file() {
            return Ok(None);
        }
        let manifest = Manifest::load(&dir)?;
        let bytes = std::fs::read(backdrop).with_context(|| format!("reading {}", backdrop.display()))?;
        let expected = Manifest::new(source_key(backdrop), SourceId::of(&bytes), width, height, "");
        if let Some(why) = manifest.mismatch(&expected) {
            bail!("{}: {why}", dir.display());
        }
        Ok(Some(HdPack { dir, manifest, tiles: tile_grid(width, height) }))
    }

    pub fn tile_path(&self, i: usize) -> PathBuf {
        self.dir.join(self.tiles[i].file_name())
    }

    /// Tiles present on disk.
    pub fn present(&self) -> usize {
        (0..self.tiles.len()).filter(|&i| self.tile_path(i).is_file()).count()
    }

    /// Bytes of GPU memory with every tile loaded (4 bytes per texel).
    pub fn full_texture_bytes(&self) -> u64 {
        self.tiles.iter().map(|t| t.hd_size()).map(|(w, h)| w as u64 * h as u64 * 4).sum()
    }
}

/// Decode an 8-bit RGB or RGBA PNG to packed RGB.
pub fn read_png_rgb(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    read_png(path, None)
}

/// [`read_png_rgb`] of an image that must be `size`: checked in the header, before the pixel buffer
/// is allocated (a corrupted tile can claim 2³¹ rows).
pub fn read_png_rgb_sized(path: &Path, size: (u32, u32)) -> Result<Vec<u8>> {
    read_png(path, Some(size)).map(|r| r.2)
}

fn read_png(path: &Path, expected: Option<(u32, u32)>) -> Result<(u32, u32, Vec<u8>)> {
    let file = std::io::BufReader::new(std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?);
    let mut dec = png::Decoder::new(file);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().with_context(|| format!("reading {}", path.display()))?;
    let (iw, ih) = reader.info().size();
    if let Some(want) = expected.filter(|&want| want != (iw, ih)) {
        bail!("{}: {iw}x{ih}, expected {want:?}", path.display());
    }
    let mut buf = vec![0; reader.output_buffer_size().context("png too large")?];
    let info = reader.next_frame(&mut buf).with_context(|| format!("decoding {}", path.display()))?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf,
        png::ColorType::Rgba => buf.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g]).collect(),
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0]]).collect(),
        other => bail!("{}: unsupported PNG colour type {other:?}", path.display()),
    };
    Ok((w, h, rgb))
}

/// PNG size from its header only (cheap check that a tile is complete).
pub fn png_size(path: &Path) -> Option<(u32, u32)> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let reader = png::Decoder::new(file).read_info().ok()?;
    let i = reader.info();
    Some((i.width, i.height))
}

/// Write packed RGB as PNG (to a temporary name, then renamed, so a crash never leaves a
/// half-written tile under the final name).
pub fn write_png_rgb(path: &Path, w: u32, h: u32, rgb: &[u8], compression: png::Compression) -> Result<()> {
    let tmp = path.with_extension("png.part");
    {
        let file = BufWriter::new(std::fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?);
        let mut enc = png::Encoder::new(file, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(compression);
        let mut wr = enc.write_header()?;
        wr.write_image_data(rgb)?;
        wr.finish()?;
    }
    std::fs::rename(&tmp, path).with_context(|| format!("renaming {}", tmp.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_covers_the_backdrop() {
        let g = tile_grid(2304, 3520);
        assert_eq!(g.len(), 3 * 4);
        assert_eq!(g[2], TileRect { col: 2, row: 0, x: 2048, y: 0, w: 256, h: 1024 });
        assert_eq!(g[11].hd_size(), (256 * 2 + 4, 448 * 2 + 4));
        let area: u32 = g.iter().map(|t| t.w * t.h).sum();
        assert_eq!(area, 2304 * 3520);
    }

    /// Review R44: a corrupted tile header must not make the decoder allocate its claimed size.
    #[test]
    fn tile_of_the_wrong_size_is_refused_by_its_header() {
        let p = std::env::temp_dir().join(format!("rh-hd-header-{}.png", std::process::id()));
        write_png_rgb(&p, 4, 4, &[7; 48], png::Compression::Fast).unwrap();
        assert_eq!(read_png_rgb_sized(&p, (4, 4)).unwrap().len(), 48);
        let mut b = std::fs::read(&p).unwrap();
        // IHDR height (offset 20) = 2^30, with the chunk CRC fixed.
        b[20..24].copy_from_slice(&[0x40, 0, 0, 0]);
        let mut crc = flate2::Crc::new();
        crc.update(&b[12..29]);
        b[29..33].copy_from_slice(&crc.sum().to_be_bytes());
        std::fs::write(&p, b).unwrap();
        let e = read_png_rgb_sized(&p, (4, 4)).unwrap_err();
        std::fs::remove_file(&p).unwrap();
        assert!(format!("{e:#}").contains("4x1073741824, expected"), "{e:#}");
    }

    #[test]
    fn manifest_round_trips_and_detects_stale_sources() {
        let m = Manifest::new("Day/Lincoln.map".into(), SourceId::of(b"abc"), 10, 20, "realesrgan-x4plus");
        let d = Manifest::decode(&m.encode()).unwrap();
        assert_eq!(d, m);
        assert_eq!(d.mismatch(&m), None);
        let other = Manifest::new("Day/Lincoln.map".into(), SourceId::of(b"abd"), 10, 20, "");
        assert!(d.mismatch(&other).unwrap().contains("stale"));
    }

    /// With a pack built (`RH_HD_DIR` or the default root; skipped otherwise), the HD tiles box-
    /// filtered back to 1x match the original backdrop, and are no worse along FACE-mask edges (the
    /// 1x cut-outs that hide characters behind backdrop scenery) than elsewhere: the upscaler did
    /// not move the scenery edges the masks were drawn for.
    #[test]
    fn built_packs_line_up_with_the_backdrop_and_its_masks() {
        use crate::formats::backdrop::read_backdrop;
        use crate::formats::level::Level;
        use crate::formats::mission::Mission;
        use crate::occlusion::DecodedMask;
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let Some(root) = default_root() else { return };
        for mission in ["H01_Lin_VL", "Sherwood", "Emb01_FoA_EC", "H05_Lin_EC"] {
            let m = Mission::parse(&gd.read(&["DATA", "Levels", &format!("{mission}.rhm")]).unwrap()).unwrap();
            let path = gd.backdrop_path(&m.level, m.mode).unwrap();
            let img = read_backdrop(&std::fs::read(&path).unwrap()).unwrap();
            let Ok(Some(pack)) = HdPack::open(&root, &path, img.width, img.height) else { continue };
            let level = Level::parse(&gd.read(&["DATA", "Levels", &format!("{}.rhp", m.level)]).unwrap()).unwrap();
            // Mask-edge pixels: set bits with a clear 4-neighbour inside the mask rectangle.
            let mut edge = vec![false; (img.width * img.height) as usize];
            for dm in level.masks.iter().filter_map(|f| DecodedMask::new(f).ok()) {
                for my in 0..dm.h {
                    for mx in 0..dm.w {
                        let on = |x: i32, y: i32| x >= 0 && y >= 0 && x < dm.w && y < dm.h && dm.bit(x, y);
                        let (x, y) = (dm.x + mx, dm.y + my);
                        if on(mx, my)
                            && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dy)| !on(mx + dx, my + dy))
                            && x >= 0 && y >= 0 && (x as u32) < img.width && (y as u32) < img.height
                        {
                            edge[(y as u32 * img.width + x as u32) as usize] = true;
                        }
                    }
                }
            }
            // Error of the HD tiles (box-filtered to 1x) against the original shifted by (sx, sy):
            // the pack is aligned when no shift beats (0, 0). Edge statistics at (0, 0).
            let (mut e_sum, mut e_n) = (0u64, 0u64);
            let mut shifted = [[(0u64, 0u64); 3]; 3];
            for (i, t) in pack.tiles.iter().enumerate() {
                let Ok((w, _, rgb)) = read_png_rgb(&pack.tile_path(i)) else { continue };
                for y in 0..t.h {
                    for x in 0..t.w {
                        let mut hd = [0i64; 3];
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let o = (((HD_BORDER + y * HD_SCALE + dy) * w + HD_BORDER + x * HD_SCALE + dx) * 3) as usize;
                            (0..3).for_each(|c| hd[c] += rgb[o + c] as i64);
                        }
                        let (gx, gy) = ((t.x + x) as i64, (t.y + y) as i64);
                        for (sy, row) in shifted.iter_mut().enumerate() {
                            for (sx, acc) in row.iter_mut().enumerate() {
                                let (ox, oy) = (gx + sx as i64 - 1, gy + sy as i64 - 1);
                                if ox < 1 || oy < 1 || ox >= img.width as i64 - 1 || oy >= img.height as i64 - 1 {
                                    continue;
                                }
                                let k = (oy as u32 * img.width + ox as u32) as usize;
                                let orig = crate::formats::rgb565_to_rgb888(img.pixels[k]);
                                let d: u64 = (0..3).map(|c| (hd[c] / 4 - orig[c] as i64).unsigned_abs()).sum();
                                *acc = (acc.0 + d, acc.1 + 3);
                                if (sx, sy) == (1, 1) && edge[k] {
                                    (e_sum, e_n) = (e_sum + d, e_n + 3);
                                }
                            }
                        }
                    }
                }
            }
            let mae = |a: (u64, u64)| a.0 as f64 / a.1.max(1) as f64;
            if shifted[1][1].1 == 0 || e_n == 0 {
                continue;
            }
            let (e, o) = (e_sum as f64 / e_n as f64, mae(shifted[1][1]));
            let best = shifted.iter().flatten().map(|&a| mae(a)).fold(f64::MAX, f64::min);
            eprintln!(
                "{mission}: {} HD vs 1x mean abs error {o:.2}/255 (best +-1 px shift {best:.2}), at {} mask-edge px {e:.2}/255",
                pack.dir.display(),
                e_n / 3
            );
            assert!(o <= best, "{mission}: HD pack is shifted against the backdrop ({o:.2} vs {best:.2})");
            assert!(e < o * 1.6 + 2.0, "{mission}: HD pack drifts at mask edges ({e:.2} vs {o:.2})");
        }
    }

    #[test]
    fn pack_dirs_follow_the_mode_folder() {
        let b = Path::new("/g/DATA/Levels/Night/sherwood.map");
        assert_eq!(source_key(b), "Night/sherwood.map");
        assert_eq!(pack_dir(Path::new("/hd"), b), Path::new("/hd/Night/sherwood"));
        assert_eq!(source_key(Path::new("/g/DATA/Levels/x.map")), "x.map");
    }
}
