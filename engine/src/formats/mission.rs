//! Mission files (`.rhm`, root `DUTY` v2).
//!
//! Actor sub-chunks of `BOYZ` other than `SCOT` (OILE/BORG/BOOM/TOTO) are per-class virtual
//! serializations that are still being decoded; they are kept as [`RawChunk`]s in
//! [`Mission::actor_chunks`] so an actor parser can be slotted in later.

use super::chunk;
use super::level::{Patch, Point, RawChunk, read_patch, read_poly};
use super::reader::Reader;
use anyhow::{Context, Result};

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
}

#[derive(Debug, Clone)]
pub struct ScriptSector {
    pub poly: Vec<Point>,
    pub id: u16,
    pub layer: u16,
    pub name: Option<String>,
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
    pub script_points: Vec<(Point, i16, u16)>,
    pub script_sectors: Vec<ScriptSector>,
    /// Root chunks not decoded (HIRN, SKRO, TING, CAVE).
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
                                Ok(Waypoint { x, y, area, script })
                            })
                        })?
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
}
