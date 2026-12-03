//! Chunk container used by .rhp (`MEUH`) and .rhm (`DUTY`) files.
//!
//! ```text
//! chunk: char tag[4]; u32 size (bytes after this field, version included); u32 version; payload
//! ```

use anyhow::{Result, bail};

#[derive(Debug, Clone)]
pub struct Chunk {
    pub tag: [u8; 4],
    pub version: u32,
    /// Absolute payload range (after the version field).
    pub start: usize,
    pub end: usize,
}

impl Chunk {
    pub fn tag_str(&self) -> String {
        super::reader::latin1(&self.tag)
    }
    pub fn payload<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start..self.end]
    }
}

/// Walk a flat run of chunks in `data[off..end]`.
pub fn walk(data: &[u8], mut off: usize, end: usize) -> Result<Vec<Chunk>> {
    let mut out = Vec::new();
    while off < end {
        if off + 12 > end {
            bail!("truncated chunk header at {off:#x}");
        }
        let tag = [data[off], data[off + 1], data[off + 2], data[off + 3]];
        let size = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap()) as usize;
        let version = u32::from_le_bytes(data[off + 8..off + 12].try_into().unwrap());
        let cend = off + 8 + size;
        if size < 4 || cend > end {
            bail!("chunk {:?} at {off:#x} overruns its parent", super::reader::latin1(&tag));
        }
        out.push(Chunk { tag, version, start: off + 12, end: cend });
        off = cend;
    }
    Ok(out)
}

/// Parse the root chunk of a file; returns (root chunk, children).
pub fn read_container(data: &[u8], expect: &[u8; 4]) -> Result<(Chunk, Vec<Chunk>)> {
    let roots = walk(data, 0, data.len())?;
    let [root] = roots.as_slice() else {
        bail!("expected exactly one root chunk, found {}", roots.len());
    };
    if &root.tag != expect {
        bail!("root tag {:?}, expected {:?}", root.tag_str(), super::reader::latin1(expect));
    }
    let children = walk(data, root.start, root.end)?;
    Ok((root.clone(), children))
}

/// `u16 count` followed by that many real sub-chunks (BOYZ, HIRN).
pub fn subchunks(data: &[u8], start: usize, end: usize) -> Result<Vec<Chunk>> {
    if end < start + 2 {
        bail!("sub-chunk list too short");
    }
    let n = u16::from_le_bytes([data[start], data[start + 1]]) as usize;
    let subs = walk(data, start + 2, end)?;
    if subs.len() != n {
        bail!("expected {n} sub-chunks, found {}", subs.len());
    }
    Ok(subs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(tag: &[u8; 4], ver: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = tag.to_vec();
        v.extend(((payload.len() + 4) as u32).to_le_bytes());
        v.extend(ver.to_le_bytes());
        v.extend(payload);
        v
    }

    #[test]
    fn walks_nested_container() {
        let mut inner = chunk(b"SPOK", 3, &[1, 2, 3]);
        inner.extend(chunk(b"FLIM", 2, &[0, 0]));
        let file = chunk(b"MEUH", 2, &inner);
        let (root, kids) = read_container(&file, b"MEUH").unwrap();
        assert_eq!(root.version, 2);
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].tag_str(), "SPOK");
        assert_eq!(kids[0].payload(&file), &[1, 2, 3]);
        assert_eq!(kids[1].version, 2);
        assert!(read_container(&file, b"DUTY").is_err());
    }
}
