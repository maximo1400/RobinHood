//! Mission files (`.rhm`, root `DUTY` v2).
//!
//! Actor sub-chunks of `BOYZ` other than `SCOT` (OILE/BORG/BOOM/TOTO) are per-class virtual
//! serializations that are still being decoded; they are kept as [`RawChunk`]s in
//! [`Mission::actor_chunks`] so an actor parser can be slotted in later.

use super::chunk;
use super::level::{Element, Patch, Point, RawChunk, SightObstacle, read_element, read_patch, read_poly, read_woaw_obstacles};
use super::reader::Reader;
use anyhow::{Context, Result, bail};

/// Player hero start point (BOYZ/SCOT, `FUN_004c2200`).
#[derive(Debug, Clone)]
pub struct HeroStart {
    pub x: i16,
    pub y: i16,
    /// Facing, 0..15 = one of the 16 sprite directions.
    pub dir: u32,
    pub b: u32,
    pub c: i16, // sight_area (-1 none)
    pub area: u16,
    pub layer: u16,
    pub light: u32,
    pub flags: [u8; 10],
    pub name: Option<String>,
}

fn read_scot(r: &mut Reader) -> Result<HeroStart> {
    let x = r.s16()?;
    let y = r.s16()?;
    let dir = r.u32()?;
    let b = r.u32()?;
    let c = r.s16()?;
    let area = r.u16()?;
    let layer = r.u16()?;
    let light = r.u32()?;
    let mut flags = [0; 10];
    flags.copy_from_slice(r.bytes(10)?);
    let name = if r.u8()? != 0 { Some(r.str16()?) } else { None };
    r.u8()?;
    Ok(HeroStart { x, y, dir, b, c, area, layer, light, flags, name })
}

#[derive(Debug, Clone)]
pub struct Bonus {
    pub kind: u16,
    pub value: u16,
    pub x: u16,
    pub y: u16,
    pub dir: u32,
    pub area: i16,
    pub layer: u16,
}

#[derive(Debug, Clone)]
pub struct Waypoint {
    pub x: i16,
    pub y: i16,
    pub area: u16,
    pub script: Option<String>,
    /// Speed command (`0x81 <f32>`) extracted from non-script cart RAIL programs, if present.
    pub cart_speed: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct ScriptSector {
    pub poly: Vec<Point>,
    pub id: u16,
    pub layer: u16,
    pub name: Option<String>,
}

/// Readable scroll / parchment (`SKRO`, `RHElementScroll.cpp`).
#[derive(Debug, Clone)]
pub struct ScrollRecord {
    pub x: i16,
    pub y: i16,
    pub facing: u8,
    pub action: u32,
    pub sight_area: i16,
    pub area: i16,
    pub layer: u16,
    pub b16c: [u8; 3],
    pub b16f: u8,
    pub flag: u8,
    pub script: Option<String>,
}

/// Mobile object / cart (`TING`, `RHelementmobile.cpp`).
#[derive(Debug, Clone)]
pub struct CartRecord {
    pub elements: Vec<Element>,
    pub sight_obstacles: Vec<SightObstacle>,
    pub poly: Vec<Point>,
    pub pos: Point,
    pub pos_a: Option<Point>,
    pub pos_b: Option<Point>,
    pub path: u16,
    pub path_start: u32,
    pub u: u32,
    pub sight_area: i16,
}

/// Bush hiding spot (`HIRN/BUSH`, `FUN_005215f0`).
#[derive(Debug, Clone, Copy)]
pub struct BushRecord {
    pub x: i16,
    pub y: i16,
    pub area: i16,
    pub layer: u16,
}

/// Guard search look-point (`HIRN/HOLE`, `FUN_004fb1d0` → `FUN_005223f0` → `RHSeekPoint`
/// `0x418390`) [obs]. Records within 10 px on the same layer are merged into one `RHSeekPoint`
/// holding all deduplicated look directions (`dir & 15`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekPointRecord {
    pub x: i16,
    pub y: i16,
    pub area: i16,
    pub layer: u16,
    pub dir: u16,
}

/// Point along an archery path (`HIRN/NLIP`, `FUN_005225a0`).
#[derive(Debug, Clone, Copy)]
pub struct ArcheryPoint {
    pub x: u16,
    pub y: u16,
    pub area: i16,
    pub u: u16,
    pub shoot: bool,
    /// Facing on the point, in sixteenths (it points at the path's polygon in the shipped data).
    pub u2: u16,
}

/// Archery patrol path (`HIRN/NLIP`, `FUN_0057f360`).
#[derive(Debug, Clone)]
pub struct ArcheryPath {
    pub area: i16,
    pub u: u16,
    pub poly: Vec<Point>,
    pub points: Vec<ArcheryPoint>,
}

/// Reinforcement / map-exit point (`HIRN/POW `, `FUN_004faaa0` → `level+0x4104`) [bin].
///
/// `(x, y)` is the on-map point on `(area, layer)` (`+0x20/+0x24`, `+0x10`, `+0x16`), and `dir` is
/// the 16-way facing pointing **into** the map (`FUN_004fc8f0` steps along `-dir` past the map
/// border to compute the off-map run target `+0x18/+0x1c`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitPoint {
    pub x: i16,
    pub y: i16,
    pub dir: u32,
    pub area: i16,
    pub layer: u16,
}

fn read_nested_chunk<'a>(r: &mut Reader<'a>) -> Result<([u8; 4], Reader<'a>, usize)> {
    let tag: [u8; 4] = r.bytes(4)?.try_into().unwrap();
    let size = r.u32()? as usize;
    let _version = r.u32()?;
    if size < 4 || r.pos() - 4 + size > r.end() {
        bail!("nested chunk {:?} overruns TING", super::reader::latin1(&tag));
    }
    let start = r.pos();
    let end = start - 4 + size;
    r.seek(end);
    Ok((tag, Reader::range(r.data(), start, end), end))
}

fn read_scrolls(r: &mut Reader) -> Result<Vec<ScrollRecord>> {
    r.list(|r| {
        let (x, y) = (r.s16()?, r.s16()?);
        let facing = (r.u32()? & 15) as u8;
        let action = r.u32()?;
        let sight_area = r.s16()?;
        let area = r.s16()?;
        let layer = r.u16()?;
        let b16c = [r.u8()?, r.u8()?, r.u8()?];
        let b16f = r.u8()?;
        let flag = r.u8()?;
        let script = if r.u8()? != 0 { Some(r.str16()?) } else { None };
        Ok(ScrollRecord { x, y, facing, action, sight_area, area, layer, b16c, b16f, flag, script })
    })
}

fn read_carts(r: &mut Reader) -> Result<Vec<CartRecord>> {
    r.list(|r| {
        let mut elements = Vec::new();
        let mut sight_obstacles = Vec::new();
        for _ in 0..2 {
            let (tag, mut sub, _) = read_nested_chunk(r)?;
            match &tag {
                b"FLIM" => elements = sub.list(read_element)?,
                b"WOAW" => sight_obstacles = read_woaw_obstacles(&mut sub)?,
                _ => bail!("unexpected nested chunk {:?} in TING", super::reader::latin1(&tag)),
            }
            sub.expect_end("TING nested chunk")?;
        }
        let poly = read_poly(r)?;
        let pos = (r.s16()?, r.s16()?);
        let pos_a = if r.u8()? != 0 { Some((r.s16()?, r.s16()?)) } else { None };
        let pos_b = if r.u8()? != 0 { Some((r.s16()?, r.s16()?)) } else { None };
        let path = r.u16()?;
        let path_start = r.u32()?;
        let u = r.u32()?;
        let sight_area = r.s16()?;
        Ok(CartRecord { elements, sight_obstacles, poly, pos, pos_a, pos_b, path, path_start, u, sight_area })
    })
}

fn read_hirn(
    data: &[u8],
    start: usize,
    end: usize,
) -> Result<(Vec<BushRecord>, Vec<ArcheryPath>, Vec<SeekPointRecord>, Vec<ExitPoint>)> {
    let mut bushes = Vec::new();
    let mut archery = Vec::new();
    let mut seek_points = Vec::new();
    let mut exits = Vec::new();
    for sub in chunk::subchunks(data, start, end)? {
        let mut sr = Reader::range(data, sub.start, sub.end);
        let tag = sub.tag_str();
        match &sub.tag {
            b"BUSH" => {
                bushes = sr.list(|r| Ok(BushRecord { x: r.s16()?, y: r.s16()?, area: r.s16()?, layer: r.u16()? }))?;
            }
            b"NLIP" => {
                archery = sr.list(|r| {
                    let area = r.s16()?;
                    let u = r.u16()?;
                    let poly = read_poly(r)?;
                    let points = r.list(|r| {
                        Ok(ArcheryPoint {
                            x: r.u16()?,
                            y: r.u16()?,
                            area: r.s16()?,
                            u: r.u16()?,
                            shoot: r.u8()? != 0,
                            u2: r.u16()?,
                        })
                    })?;
                    Ok(ArcheryPath { area, u, poly, points })
                })?;
            }
            b"HOLE" => {
                seek_points = sr.list(|r| {
                    Ok(SeekPointRecord {
                        x: r.s16()?,
                        y: r.s16()?,
                        area: r.s16()?,
                        layer: r.u16()?,
                        dir: r.u16()?,
                    })
                })?;
            }
            b"POW " => {
                exits = sr.list(|r| {
                    let x = r.s16()?;
                    let y = r.s16()?;
                    let dir = r.u32()?;
                    r.skip(4 + 2)?; // u32 + u16 (`0x4fab1f..0x4fab3a`)
                    let area = r.s16()?;
                    let layer = r.u16()?;
                    Ok(ExitPoint { x, y, dir, area, layer })
                })?;
            }
            _ => continue,
        }
        sr.expect_end(&format!("HIRN/{tag}"))?;
    }
    Ok((bushes, archery, seek_points, exits))
}

fn extract_cart_speed(prog: &[u8]) -> Option<f32> {
    let mut r = Reader::new(prog);
    let nb = r.u16().ok()? as usize;
    if nb == 0 {
        return None;
    }
    let _cond = r.u8().ok()?;
    let off = r.u16().ok()? as usize;
    r.seek(off);
    let nopt = r.u16().ok()? as usize;
    if nopt == 0 {
        return None;
    }
    let _pct = r.u8().ok()?;
    let cmd_off = r.u16().ok()? as usize;
    r.seek(cmd_off);
    let len = r.u16().ok()? as usize;
    let bytes = r.bytes(len).ok()?;
    if bytes.len() >= 5 && bytes[0] == 0x81 {
        Some(f32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]))
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct Mission {
    pub proto_id: u32,
    /// Lighting bitmask (1 Day, 2 Fog, 4 Night, 8 Attack, 0x10.. Custom1..4).
    pub mode: u32,
    pub level: String,
    pub number: u32,
    pub patches: Vec<Patch>,
    pub heroes: Vec<HeroStart>,
    /// BOYZ sub-chunks not decoded yet (MEOW, OILE, TOTO, BORG, BOOM).
    pub actor_chunks: Vec<RawChunk>,
    pub bonuses: Vec<Bonus>,
    pub paths: Vec<Vec<Waypoint>>,
    pub scrolls: Vec<ScrollRecord>,
    pub carts: Vec<CartRecord>,
    pub bushes: Vec<BushRecord>,
    pub archery: Vec<ArcheryPath>,
    /// Guard search look-points (`HIRN/HOLE`, `FUN_004fb1d0` → `RHSeekPoint`).
    pub seek_points: Vec<SeekPointRecord>,
    /// Reinforcement / map-exit points (`HIRN/POW `, `FUN_004faaa0` → `level+0x4104`).
    pub exits: Vec<ExitPoint>,
    pub script_points: Vec<(Point, i16, u16)>,
    pub script_sectors: Vec<ScriptSector>,
    /// Root chunks kept raw (including SKRO/TING copies for script world binding, and CAVE).
    pub raw: Vec<RawChunk>,
}

impl Mission {
    pub fn parse(data: &[u8]) -> Result<Mission> {
        let (_, chunks) = chunk::read_container(data, b"DUTY")?;
        let mut m = Mission::default();
        for c in &chunks {
            let mut r = Reader::range(data, c.start, c.end);
            let tag = c.tag_str();
            let res: Result<bool> = (|| {
                match &c.tag {
                    b"FOOT" => {
                        m.proto_id = r.u32()?;
                        m.mode = r.u32()?;
                        m.level = r.str16()?;
                        m.number = r.u32()?;
                    }
                    b"POUF" => m.patches = r.list(read_patch)?,
                    b"BOYZ" => {
                        for sub in chunk::subchunks(data, c.start, c.end)? {
                            if &sub.tag == b"SCOT" {
                                let mut sr = Reader::range(data, sub.start, sub.end);
                                m.heroes = sr.list(read_scot)?;
                                sr.expect_end("BOYZ/SCOT")?;
                            } else {
                                m.actor_chunks.push(RawChunk::from_chunk(&sub, data));
                            }
                        }
                        return Ok(true);
                    }
                    b"ZORG" => {
                        m.bonuses = r.list(|r| {
                            let b = Bonus {
                                kind: r.u16()?,
                                value: r.u16()?,
                                x: r.u16()?,
                                y: r.u16()?,
                                dir: r.u32()?,
                                area: {
                                    r.skip(4 + 2)?;
                                    r.s16()?
                                },
                                layer: r.u16()?,
                            };
                            Ok(b)
                        })?
                    }
                    b"RAIL" => {
                        m.paths = r.list(|r| {
                            r.list(|r| {
                                let x = r.s16()?;
                                let y = r.s16()?;
                                let area = r.u16()?;
                                r.u16()?;
                                let is_script = r.u8()? != 0;
                                let n = r.u16()? as usize;
                                let b = r.bytes(n)?;
                                let script = is_script.then(|| super::reader::latin1(b));
                                let cart_speed = if !is_script { extract_cart_speed(b) } else { None };
                                Ok(Waypoint { x, y, area, script, cart_speed })
                            })
                        })?
                    }
                    b"SKRO" => {
                        m.scrolls = read_scrolls(&mut r)?;
                        m.raw.push(RawChunk::from_chunk(c, data));
                    }
                    b"TING" => {
                        m.carts = read_carts(&mut r)?;
                        m.raw.push(RawChunk::from_chunk(c, data));
                    }
                    b"HIRN" => {
                        let (bushes, archery, seek_points, exits) = read_hirn(data, c.start, c.end)?;
                        m.bushes = bushes;
                        m.archery = archery;
                        m.seek_points = seek_points;
                        m.exits = exits;
                        return Ok(true);
                    }
                    b"GULP" => {
                        m.script_points = r.list(|r| Ok(((r.s16()?, r.s16()?), r.s16()?, r.u16()?)))?;
                        m.script_sectors = r.list(|r| {
                            Ok(ScriptSector {
                                poly: read_poly(r)?,
                                id: r.u16()?,
                                layer: r.u16()?,
                                name: if r.u8()? != 0 { Some(r.str16()?) } else { None },
                            })
                        })?;
                    }
                    _ => return Ok(false),
                }
                r.expect_end(&tag)?;
                Ok(true)
            })();
            if !res.with_context(|| format!("chunk {tag:?}"))? {
                m.raw.push(RawChunk::from_chunk(c, data));
            }
        }
        Ok(m)
    }

    pub fn actor_chunk(&self, tag: &str) -> Option<&RawChunk> {
        self.actor_chunks.iter().find(|c| c.tag == tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_all_real_missions() {
        let Some(gd) = test_game_data() else { return };
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhm") {
                let m = Mission::parse(&std::fs::read(e.path()).unwrap())
                    .unwrap_or_else(|err| panic!("{}: {err:#}", e.path().display()));
                assert!(!m.level.is_empty());
                assert!(gd.find(&["DATA", "Levels", &format!("{}.rhp", m.level)]).is_some(), "{}", m.level);
                n += 1;
            }
        }
        assert_eq!(n, 39);
        let m = Mission::parse(&gd.read(&["DATA", "Levels", "Emb01_FoA_EC.rhm"]).unwrap()).unwrap();
        assert_eq!((m.proto_id, m.mode, m.level.as_str()), (100, 1, "Croisement01"));
        assert_eq!(m.heroes.len(), 5);
        assert_eq!((m.heroes[0].x, m.heroes[0].y, m.heroes[0].dir), (1007, 862, 14));
        assert_eq!(m.heroes[1].name.as_deref(), Some("hidden_pc01_800000c1"));
        let tags: Vec<&str> = m.actor_chunks.iter().map(|c| c.tag.as_str()).collect();
        assert_eq!(tags, ["MEOW", "OILE", "TOTO", "BORG", "BOOM"]);
    }

    #[test]
    fn parses_world_chunks_across_all_missions() {
        let Some(gd) = test_game_data() else { return };
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let (mut scrolls, mut carts, mut bushes, mut archery, mut patches) = (0, 0, 0, 0, 0);
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhm") {
                let m = Mission::parse(&std::fs::read(e.path()).unwrap()).unwrap();
                scrolls += m.scrolls.len();
                carts += m.carts.len();
                bushes += m.bushes.len();
                archery += m.archery.len();
                patches += m.patches.len();
                for c in &m.carts {
                    assert!((c.path as usize) < m.paths.len(), "{}: cart path {}", e.path().display(), c.path);
                    assert!((c.path_start as usize) < m.paths[c.path as usize].len());
                }
            }
        }
        assert_eq!((scrolls, carts, bushes, archery, patches), (242, 10, 5498, 39, 349));
    }
}
