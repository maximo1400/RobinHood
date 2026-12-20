//! Compressed RGB565 images (`.map`, `.min`, `.pak`), repeated: `u16 w, u16 h, u32 codec (2 bzip2, 1 zlib), u32
//! size, stream`.

mod cache;

use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct Image565 {
    pub width: u32,
    pub height: u32,
    /// Codec: 2 = bzip2, 1 = zlib.
    pub kind: u32,
    /// Row-major RGB565 pixels.
    pub pixels: Vec<u16>,
}

impl Image565 {

    /// Little-endian byte view of the pixels (for RGB565 texture uploads).
    pub fn as_le_bytes(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| p.to_le_bytes()).collect()
    }
}

/// Decode every image in a file.
pub fn read_images(data: &[u8]) -> Result<Vec<Image565>> {
    read_images_with(data, decode_pixels)
}

pub(crate) fn load_images(path: &Path) -> Result<Vec<Image565>> {
    #[cfg(test)]
    {
        use std::collections::HashMap;
        use std::path::PathBuf;
        static CACHE: OnceLock<Mutex<HashMap<PathBuf, Vec<Image565>>>> = OnceLock::new();
        let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(images) = lock.lock().unwrap().get(path) {
            return Ok(images.clone());
        }
        let images = cache::load(path, &std::fs::read(path)?)?;
        lock.lock().unwrap().entry(path.to_path_buf()).or_insert_with(|| images.clone());
        return Ok(images);
    }
    #[cfg(not(test))]
    cache::load(path, &std::fs::read(path)?)
}

fn read_images_with(
    data: &[u8],
    mut pixels_for: impl FnMut(u32, &[u8], usize, usize) -> Result<Vec<u16>>,
) -> Result<Vec<Image565>> {
    let mut out = Vec::new();
    let mut off = 0;
    while off + 12 <= data.len() {
        let w = u16::from_le_bytes([data[off], data[off + 1]]) as u32;
        let h = u16::from_le_bytes([data[off + 2], data[off + 3]]) as u32;
        let kind = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap());
        let csize = u32::from_le_bytes(data[off + 8..off + 12].try_into().unwrap()) as usize;
        let body = data
            .get(off + 12..off + 12 + csize)
            .with_context(|| format!("image at {off:#x} overruns file"))?;
        let n = (w * h) as usize;
        let pixels = pixels_for(kind, body, n, off)?;
        out.push(Image565 { width: w, height: h, kind, pixels });
        off += 12 + csize;
    }
    if off != data.len() {
        bail!("{} trailing bytes", data.len() - off);
    }
    Ok(out)
}

fn decode_pixels(kind: u32, body: &[u8], n: usize, off: usize) -> Result<Vec<u16>> {
    let raw = match kind {
        2 => decode_bzip2(body, n * 2).context("bzip2")?,
        1 => {
            let mut raw = Vec::with_capacity(n * 2);
            flate2::read::ZlibDecoder::new(body).read_to_end(&mut raw).context("zlib")?;
            raw
        }
        _ => bail!("image at {off:#x}: unsupported codec {kind}"),
    };
    if raw.len() != n * 2 {
        bail!("image at {off:#x}: {} bytes, expected {}", raw.len(), n * 2);
    }
    Ok(raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect())
}

/// Maps are single streams of several 900 KB bzip2 blocks. Decode independent
/// blocks concurrently, avoiding worker setup for small UI and minimap images.
fn decode_bzip2(body: &[u8], expected: usize) -> std::io::Result<Vec<u8>> {
    if body.len() >= 128 * 1024 {
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(expected.div_ceil(900_000))
            .min(12);
        let decoded = if workers > 1 {
            mibz2::decode_parallel(body, workers)
        } else {
            mibz2::decode(body)
        };
        if let Ok(bytes) = decoded
            && bytes.len() == expected
        {
            return Ok(bytes);
        }
        // Retain the original decoder's handling of legacy streams, trailing
        // data (it stops at the first stream), and malformed input.
    }
    let mut raw = Vec::with_capacity(expected);
    bzip2::read::BzDecoder::new(body).read_to_end(&mut raw)?;
    Ok(raw)
}

/// First image of a `.map` file.
pub fn read_backdrop(data: &[u8]) -> Result<Image565> {
    read_images(data)?.into_iter().next().context("empty image file")
}

#[cfg(not(test))]
struct CachedBackdrop {
    compressed: Vec<u8>,
    image: Arc<Image565>,
}

#[cfg(not(test))]
static LAST_BACKDROP: OnceLock<Mutex<Option<CachedBackdrop>>> = OnceLock::new();

#[cfg(test)]
fn test_backdrop_cache() -> &'static Mutex<std::collections::HashMap<std::path::PathBuf, Arc<Image565>>> {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<std::path::PathBuf, Arc<Image565>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub(crate) enum PendingBackdrop {
    Ready(Arc<Image565>),
    Decoding(std::thread::JoinHandle<Result<(std::path::PathBuf, Vec<u8>, Image565)>>),
}

impl PendingBackdrop {
    /// Keep the last decoded mission backdrop for restarts and save loads. Compare the
    /// compressed bytes so a replaced asset is decoded even if its path is unchanged.
    pub fn start(path: &Path) -> Result<Self> {
        #[cfg(test)]
        if let Some(image) = test_backdrop_cache().lock().unwrap().get(path).cloned() {
            return Ok(Self::Ready(image));
        }
        let compressed = std::fs::read(path)?;
        #[cfg(not(test))]
        if let Some(image) = LAST_BACKDROP
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| c.compressed == compressed)
            .map(|c| Arc::clone(&c.image))
        {
            return Ok(Self::Ready(image));
        }
        let path = path.to_owned();
        let worker = std::thread::Builder::new().spawn(move || {
            let image = cache::load(&path, &compressed)?.into_iter().next().context("empty image file")?;
            Ok((path, compressed, image))
        })?;
        Ok(Self::Decoding(worker))
    }

    pub fn finish(self) -> Result<Arc<Image565>> {
        let worker = match self {
            Self::Ready(image) => return Ok(image),
            Self::Decoding(worker) => worker,
        };
        let (path, compressed, decoded) = worker.join().unwrap_or_else(|e| std::panic::resume_unwind(e))?;
        let image = Arc::new(decoded);
        #[cfg(test)]
        {
            let _ = compressed;
            let mut guard = test_backdrop_cache().lock().unwrap();
            return Ok(Arc::clone(guard.entry(path).or_insert(image)));
        }
        #[cfg(not(test))]
        {
            let _ = path;
            *LAST_BACKDROP.get_or_init(|| Mutex::new(None)).lock().unwrap() =
                Some(CachedBackdrop { compressed, image: Arc::clone(&image) });
            Ok(image)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_block_map_matches_single_stream_decoder() {
        let gd = game_data!();
        let bytes = gd.read(&["DATA", "Levels", "Day", "Croisement01.map"]).unwrap();
        let img = read_backdrop(&bytes).unwrap();
        let mut reference = Vec::new();
        bzip2::read::BzDecoder::new(&bytes[12..]).read_to_end(&mut reference).unwrap();
        assert_eq!(img.as_le_bytes(), reference);

        // A concatenated stream must not change the first image.
        let mut extra = bytes[12..].to_vec();
        extra.extend_from_slice(&bytes[12..]);
        assert_eq!(decode_bzip2(&extra, reference.len()).unwrap(), reference);
    }

    #[test]
    fn decodes_real_backdrops() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let gd = game_data!();
        let mut entries = Vec::new();
        for e in std::fs::read_dir(gd.require(&["DATA", "Levels"]).unwrap()).unwrap().flatten() {
            if !e.path().is_dir() {
                continue;
            }
            let is_day = e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case("Day"));
            for f in std::fs::read_dir(e.path()).unwrap().flatten() {
                let p = f.path();
                let sz = std::fs::metadata(&p).map_or(0, |m| m.len());
                entries.push((sz, is_day, p));
            }
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.0));
        let saw = [const { AtomicBool::new(false) }; 4];
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, usize::from).min(4).min(entries.len().max(1));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some((_, is_day, path)) = entries.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let imgs = read_images(&std::fs::read(path).unwrap())
                            .unwrap_or_else(|err| panic!("{}: {err:#}", path.display()));
                        if !is_day {
                            continue;
                        }
                        let name = path.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
                        match name.as_str() {
                            "croisement01.map" => {
                                let img = &imgs[0];
                                assert_eq!(img.pixels.len(), (img.width * img.height) as usize);
                                saw[0].store(true, Ordering::Relaxed);
                            }
                            "nottingham.map" => {
                                let img = &imgs[0];
                                assert_eq!((img.width, img.height), (2304, 3520));
                                saw[1].store(true, Ordering::Relaxed);
                            }
                            "lincoln.min" => {
                                assert!(!imgs.is_empty());
                                saw[2].store(true, Ordering::Relaxed);
                            }
                            "sherwood.min" => {
                                assert_eq!(imgs[0].kind, 1);
                                saw[3].store(true, Ordering::Relaxed);
                            }
                            _ => {}
                        }
                    }
                });
            }
        });
        assert!(saw.iter().all(|b| b.load(Ordering::Relaxed)), "missing expected Day backdrop/minimap files");
    }
}
