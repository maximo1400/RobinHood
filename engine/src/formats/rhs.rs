//! `.rhs` animation sets over the sprite bank.
//! `u32 magic 0x0003EBC9, u16 objects`; object: `name[32], u16 groups, u16 max_w, max_h, u32 anchor_x, anchor_y`;
//! group: `u16 frames, u16 key_frame, u32 point_x, point_y, u16 anim_id`; frame: `u32 bank_frame, u16 duration
//! (ticks - 1), i16 extra (px moved), u16 x, y, flags (sfx id)`. Character canvases are mostly 300×300 with the
//! feet at the anchor, groups in blocks of 16 facings. Frame `extra` and group `unk` are not understood.

use super::reader::{Reader, latin1};
use anyhow::{Result, bail};

#[derive(Debug, Clone)]
pub struct RhsFrame {
    pub bank_frame: u32,
    pub duration: u16,
    /// Unknown signed value (nonzero on ~29 % of frames).
    pub extra: i16,
    pub x: u16,
    pub y: u16,
    pub flags: u16,
}

#[derive(Debug, Clone)]
pub struct RhsGroup {
    pub unk: u16,
    /// Canvas point; the head on lying anims (48, 0x6c; `0x478e50`), else the anchor or (0,0) [bin + data].
    pub point: (u32, u32),
    pub anim_id: u16,
    pub frames: Vec<RhsFrame>,
}

impl RhsGroup {
    /// Sum of frame durations in ticks (each frame lasts at least one tick).
    pub fn total_ticks(&self) -> u64 {
        self.frames.iter().map(|f| f.duration as u64 + 1).sum()
    }

    /// Frame shown at `tick` when looping.
    pub fn frame_at(&self, tick: u64) -> Option<&RhsFrame> {
        let total = self.total_ticks();
        if total == 0 {
            return None;
        }
        let mut t = tick % total;
        for f in &self.frames {
            let d = f.duration as u64 + 1;
            if t < d {
                return Some(f);
            }
            t -= d;
        }
        self.frames.last()
    }
}

#[derive(Debug, Clone)]
pub struct RhsObject {
    pub name: String,
    pub max_size: (u16, u16),
    pub anchor: (u32, u32),
    pub groups: Vec<RhsGroup>,
    anim_table: std::sync::OnceLock<crate::anim::AnimTable>,
}

impl RhsObject {
    pub fn anim_table(&self) -> &crate::anim::AnimTable {
        self.anim_table.get_or_init(|| crate::anim::AnimTable::new(self))
    }

    /// Group for animation `anim_id` facing `dir` (0..15): the `dir`-th group with that anim_id.
    pub fn group_for(&self, anim_id: u16, dir: usize) -> Option<&RhsGroup> {
        let gs: Vec<&RhsGroup> = self.groups.iter().filter(|g| g.anim_id == anim_id).collect();
        if gs.is_empty() {
            return None;
        }
        Some(gs[dir % gs.len()])
    }
}

#[derive(Debug, Clone)]
pub struct Rhs {
    pub objects: Vec<RhsObject>,
}

impl Rhs {
    pub fn load_shared(path: &std::path::Path) -> Result<std::sync::Arc<Rhs>> {
        #[cfg(test)]
        {
            use std::collections::HashMap;
            use std::path::PathBuf;
            use std::sync::{Arc, Mutex, OnceLock};
            static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Rhs>>>> = OnceLock::new();
            let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Some(cached) = lock.lock().unwrap().get(path) {
                return Ok(Arc::clone(cached));
            }
            let parsed = Arc::new(Self::parse(&std::fs::read(path)?)?);
            let mut guard = lock.lock().unwrap();
            return Ok(Arc::clone(guard.entry(path.to_path_buf()).or_insert(parsed)));
        }
        #[cfg(not(test))]
        Ok(std::sync::Arc::new(Self::parse(&std::fs::read(path)?)?))
    }

    pub fn parse(d: &[u8]) -> Result<Rhs> {
        let mut r = Reader::new(d);
        let magic = r.u32()?;
        if magic != super::bank::MAGIC {
            bail!("bad .rhs magic {magic:#x}");
        }
        let objects = r.list(|r| {
            let raw = r.bytes(32)?;
            let name = latin1(raw.split(|&c| c == 0).next().unwrap_or(&[]));
            let ng = r.u16()?;
            let max_size = (r.u16()?, r.u16()?);
            let anchor = (r.u32()?, r.u32()?);
            let mut groups = Vec::with_capacity(ng as usize);
            for _ in 0..ng {
                let nf = r.u16()?;
                let unk = r.u16()?;
                let point = (r.u32()?, r.u32()?);
                let anim_id = r.u16()?;
                let mut frames = Vec::with_capacity(nf as usize);
                for _ in 0..nf {
                    frames.push(RhsFrame {
                        bank_frame: r.u32()?,
                        duration: r.u16()?,
                        extra: r.s16()?,
                        x: r.u16()?,
                        y: r.u16()?,
                        flags: r.u16()?,
                    });
                }
                groups.push(RhsGroup { unk, point, anim_id, frames });
            }
            Ok(RhsObject { name, max_size, anchor, groups, anim_table: Default::default() })
        })?;
        r.expect_end(".rhs")?;
        Ok(Rhs { objects })
    }

    pub fn object(&self, name: &str) -> Option<&RhsObject> {
        self.objects.iter().find(|o| o.name == name).or_else(|| {
            self.objects.iter().find(|o| o.name.eq_ignore_ascii_case(name))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_timing_loops() {
        let mk = |d: u16| RhsFrame { bank_frame: d as u32, duration: d, extra: 0, x: 0, y: 0, flags: 0 };
        let g = RhsGroup { unk: 0, point: (0, 0), anim_id: 0, frames: vec![mk(2), mk(0), mk(3)] };
        // a frame lasts duration + 1 ticks (FUN_005b7820)
        assert_eq!(g.total_ticks(), 8);
        let seq: Vec<u32> = (0..9).map(|t| g.frame_at(t).unwrap().bank_frame).collect();
        assert_eq!(seq, vec![2, 2, 2, 0, 3, 3, 3, 3, 2]);
    }

    #[test]
    fn parses_all_real_rhs_files() {
        let gd = game_data!();
        let mut files = Vec::new();
        for dir in [vec!["DATA", "Characters"], vec!["DATA", "Animations", "Day"], vec!["DATA", "Animations", "Fog"], vec!["DATA", "Animations", "Night"]] {
            let Some(p) = gd.find(&dir) else { continue };
            for e in std::fs::read_dir(p).unwrap().flatten() {
                if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("rhs")) {
                    files.push(e.path());
                }
            }
        }
        assert!(files.len() >= 200, "found only {} .rhs files", files.len());
        let mut objects = 0;
        for f in &files {
            let rhs = Rhs::parse(&std::fs::read(f).unwrap()).unwrap_or_else(|e| panic!("{}: {e:#}", f.display()));
            objects += rhs.objects.len();
        }
        assert!(objects > 1000);
        let robin = Rhs::parse(&std::fs::read(gd.character_path("RobinHood").unwrap()).unwrap()).unwrap();
        let o = &robin.objects[0];
        assert_eq!(o.anchor, (150, 150));
        assert_eq!(o.groups.iter().filter(|g| g.anim_id == 0).count(), 16);
        // durations are small tick counts (u16 + i16 extra, not one u32)
        assert!(o.groups.iter().flat_map(|g| &g.frames).all(|f| f.duration < 1000));
    }
}
