//! Disposable cache of native-endian RGB565 pixels. Read dimensions and codecs
//! from the original asset on every load. A cache failure always falls back to it.

use super::{Image565, read_images, read_images_with};
use anyhow::{Result, ensure};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn root() -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(target_os = "windows")]
    let base = absolute("LOCALAPPDATA")?;
    #[cfg(target_os = "macos")]
    let base = absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|p| p.join("Library").join("Caches")))?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|p| p.join(".cache")))?;
    Some(base.join("robinhood").join("rgb565-v1"))
}

pub(super) fn load(path: &Path, data: &[u8]) -> Result<Vec<Image565>> {
    let Some(entry) = root().and_then(|dir| Entry::new(&dir, path, data)) else {
        return read_images(data);
    };
    if let Ok(images) = entry.read(data) {
        return Ok(images);
    }
    let images = read_images(data)?;
    let _ = entry.write(&images);
    Ok(images)
}

struct Entry {
    path: PathBuf,
    key: [u8; 8],
}

impl Entry {
    fn new(dir: &Path, source: &Path, data: &[u8]) -> Option<Self> {
        let mut name = DefaultHasher::new();
        source.canonicalize().ok()?.hash(&mut name);
        let path = dir.join(format!("{:016x}.rgb565", name.finish()));
        // One slot per path. Check the compressed bytes too, in case a mod
        // replaces an asset without changing its length or timestamp.
        let mut key = DefaultHasher::new();
        data.len().hash(&mut key);
        source.metadata().ok()?.modified().ok()?.hash(&mut key);
        crc32fast::hash(data).hash(&mut key);
        cfg!(target_endian = "little").hash(&mut key);
        Some(Self {
            path,
            key: key.finish().to_le_bytes(),
        })
    }

    fn read(&self, data: &[u8]) -> Result<Vec<Image565>> {
        let mut file = File::open(&self.path)?;
        let mut key = [0; 8];
        file.read_exact(&mut key)?;
        ensure!(key == self.key, "stale image cache");
        read_images_with(data, |_, _, n, _| {
            let mut crc = [0; 4];
            file.read_exact(&mut crc)?;
            let mut pixels = vec![0u16; n];
            let bytes = bytemuck::cast_slice_mut(&mut pixels);
            file.read_exact(bytes)?;
            ensure!(
                crc32fast::hash(bytes).to_le_bytes() == crc,
                "bad cached pixels"
            );
            Ok(pixels)
        })
    }

    fn write(&self, images: &[Image565]) -> std::io::Result<()> {
        // Concurrent viewers and tests may decode the same map. Only publish
        // complete files, and never truncate one another's open cache entries.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(self.path.parent().unwrap())?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .path
            .with_extension(format!("{}-{id}.tmp", std::process::id()));
        let mut file = File::create_new(&temp)?;
        let result = (|| {
            file.write_all(&self.key)?;
            for image in images {
                let bytes = bytemuck::cast_slice(&image.pixels);
                file.write_all(&crc32fast::hash(bytes).to_le_bytes())?;
                file.write_all(bytes)?;
            }
            drop(file);
            fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};

    #[test]
    fn validates_source_and_each_cached_frame() {
        let dir = std::env::temp_dir().join(format!("rh-image-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("source.pak");
        let mut data = Vec::new();
        for value in [123u16, 456] {
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(&value.to_le_bytes()).unwrap();
            let body = encoder.finish().unwrap();
            data.extend([1, 0, 1, 0, 1, 0, 0, 0]);
            data.extend((body.len() as u32).to_le_bytes());
            data.extend(body);
        }
        fs::write(&path, &data).unwrap();
        let entry = Entry::new(&dir, &path, &data).unwrap();
        let images = read_images(&data).unwrap();
        entry.write(&images).unwrap();
        let loaded = entry.read(&data).unwrap();
        assert_eq!(loaded[0].pixels, [123]);
        assert_eq!(loaded[1].pixels, [456]);

        let mut changed = data.clone();
        changed[12] ^= 1;
        assert!(
            Entry::new(&dir, &path, &changed)
                .unwrap()
                .read(&changed)
                .is_err()
        );
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        assert!(Entry::new(&dir, &path, &data).unwrap().read(&data).is_err());

        let mut damaged = fs::read(&entry.path).unwrap();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&entry.path, &damaged).unwrap();
        assert!(entry.read(&data).is_err());
        fs::write(&entry.path, &damaged[..10]).unwrap();
        assert!(entry.read(&data).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
