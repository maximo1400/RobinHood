//! Actor placements from the `.rhm` BOYZ sub-chunks (layouts in `notes/levels.md`, "BOYZ sub-chunks").
//!
//! [`Mission::parse`] keeps OILE/TOTO/BORG/BOOM raw; [`parse_actors`] decodes them with the
//! [`Profiles`] tables (OILE needs the civilian kind to know the record length) into one list.

use super::level::{Point, read_poly};
use super::mission::Mission;
use super::profile::Profiles;
use super::reader::Reader;
use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    /// SCOT start point.
    Hero,
    /// TOTO: extra player character.
    Pc,
    /// OILE.
    Civilian,
    /// BORG (enemy or ally, see [`Actor::ally`]).
    Soldier,
    /// BOOM: target / destructible prop with its own sprite.
    Target,
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub kind: ActorKind,
    /// Index inside its sub-chunk.
    pub index: usize,
    pub x: i16,
    pub y: i16,
    /// 0..15, 0 = up, clockwise (= index among the 16 groups of an animation).
    pub facing: u8,
    pub action: u32,
    pub area: i16,
    pub layer: u16,
    /// Profile table index (PCs/civilians/soldiers).
    pub type_idx: Option<u32>,
    /// Sprite file stem (Characters/ for people; targets may live in Animations/).
    pub rhs: Option<String>,
    /// Object inside the .rhs (targets only; characters use object 0).
    pub object: Option<String>,
    /// Target animation id (BOOM `anim`).
    pub anim: u16,
    pub class_code: Option<String>,
    pub ally: bool,
    /// Civilian on the sheriff's side ([`crate::formats::profile::ProfileEntry::sheriff_civilian`]).
    pub sheriff_civilian: bool,
    /// Civilian kind (`profile+0x30`: 0 man, 1 woman, 3 child `0x470cc0`, 4 beggar `0x470ca0`, 5 VIP) [bin].
    pub civilian_kind: u32,
    /// Projection sight-obstacle index (`BOYZ` `sight_area`, `-1` if none).
    pub sight_area: i16,
    /// Money carried (OILE / BORG `wealth`, actor+0x4f0: script property 1, `ConfiscateMoney`).
    pub wealth: u32,
    pub path: Option<u16>,
    pub path2: Option<u16>,
    pub squad: Vec<u16>,
    pub script: Option<String>,
    /// BOOM outline (depth line = min y).
    pub poly: Vec<Point>,
    /// BOOM interaction bitmask (`target+0x168`, loaded by `FUN_004bb820` at `0x4bb903`; 0 for
    /// non-targets): `0x0001` shootable arrow target, `0x0002` lever/mechanism, `0x0004` handle /
    /// search, `0x0008` armoured handle, `0x0010` kick/push (skill `0x09`), `0x0020` stone,
    /// `0x0040` apple, `0x0080` heal, `0x0100` skill `0x17`, `0x0200` listenable, `0x0400` take
    /// target (toggled from `0x0004` via `#247 TransformHandleTargetToTakeTarget`).
    pub target_flags: u32,
    /// Beggars only (civilian kind 4, OILE, read by `FUN_00470a10` into `+0x700`): ten lists of
    /// `SKRO` scroll indices. Payment `n` (`+0x704`) reveals list `n` (`FUN_00471090`).
    pub beggar_info: Vec<Vec<u16>>,
}

impl Actor {
    fn new(kind: ActorKind, index: usize) -> Actor {
        Actor {
            kind,
            index,
            x: 0,
            y: 0,
            facing: 0,
            action: 0,
            area: -1,
            layer: 0,
            type_idx: None,
            rhs: None,
            object: None,
            anim: 0,
            class_code: None,
            ally: false,
            sheriff_civilian: false,
            civilian_kind: 0,
            sight_area: -1,
            wealth: 0,
            path: None,
            path2: None,
            squad: Vec::new(),
            script: None,
            poly: Vec::new(),
            target_flags: 0,
            beggar_info: Vec::new(),
        }
    }
}

/// Common 30-byte character header (TOTO/OILE/BORG).
fn head(r: &mut Reader, a: &mut Actor) -> Result<()> {
    a.x = r.s16()?;
    a.y = r.s16()?;
    a.facing = (r.u32()? & 15) as u8;
    a.action = r.u32()?;
    a.sight_area = r.s16()?;
    a.area = r.s16()?;
    a.layer = r.u16()?;
    r.u32()?; // light
    a.type_idx = Some(r.u32()?);
    Ok(())
}

fn script(r: &mut Reader) -> Result<Option<String>> {
    Ok(if r.u8()? != 0 { Some(r.str16()?) } else { None })
}

fn path(v: i16) -> Option<u16> {
    (v >= 0).then_some(v as u16)
}

fn lookup<'a>(table: &'a [super::profile::ProfileEntry], a: &Actor) -> Result<&'a super::profile::ProfileEntry> {
    let t = a.type_idx.unwrap_or(0) as usize;
    table.get(t).with_context(|| format!("{:?} {}: profile type {t} out of range", a.kind, a.index))
}

/// All actors of a mission: SCOT, TOTO, OILE, BORG, BOOM, each in file order.
pub fn parse_actors(m: &Mission, prof: &Profiles) -> Result<Vec<Actor>> {
    let mut out = Vec::new();
    for (i, h) in m.heroes.iter().enumerate() {
        let mut a = Actor::new(ActorKind::Hero, i);
        (a.x, a.y, a.facing, a.action) = (h.x, h.y, (h.dir & 15) as u8, h.b);
        (a.area, a.layer, a.script) = (h.area as i16, h.layer, h.name.clone());
        a.sight_area = h.c;
        out.push(a);
    }
    for tag in ["TOTO", "OILE", "BORG", "BOOM"] {
        let Some(c) = m.actor_chunk(tag) else { continue };
        let mut r = Reader::new(&c.data);
        let n = r.u16()? as usize;
        for i in 0..n {
            let a = match tag {
                "TOTO" => {
                    let mut a = Actor::new(ActorKind::Pc, i);
                    head(&mut r, &mut a)?;
                    r.u32()?;
                    a.script = script(&mut r)?;
                    let p = lookup(&prof.pcs, &a)?;
                    (a.rhs, a.class_code) = (Some(p.rhs.clone()), Some(p.code.clone()));
                    a
                }
                "OILE" => {
                    let mut a = Actor::new(ActorKind::Civilian, i);
                    head(&mut r, &mut a)?;
                    a.path = path(r.s16()?);
                    // Civilian purse (`+0x4f0`, `Game.exe` `0x4705f3` [bin]): read right after
                    // `path`, same field as soldier `BORG` wealth (`0x4a1f77`), used for
                    // pickpocketing and beggar alms (`FUN_0048e670` >= 200).
                    a.wealth = r.u32()?;
                    let p = lookup(&prof.civilians, &a)?;
                    if p.kind == 4 {
                        for _ in 0..10 {
                            a.beggar_info.push(r.list(|r| r.u16())?);
                        }
                    }
                    a.script = script(&mut r)?;
                    a.sheriff_civilian = p.sheriff_civilian;
                    a.civilian_kind = p.kind;
                    (a.rhs, a.class_code) = (Some(p.rhs.clone()), Some(p.code.clone()));
                    a
                }
                "BORG" => {
                    let mut a = Actor::new(ActorKind::Soldier, i);
                    head(&mut r, &mut a)?;
                    r.skip(1 + 4 + 4)?;
                    a.wealth = r.u32()?;
                    a.squad = r.list(|r| r.u16())?;
                    a.path = path(r.s16()?);
                    a.path2 = path(r.s16()?);
                    a.script = script(&mut r)?;
                    let p = lookup(&prof.soldiers, &a)?;
                    (a.rhs, a.class_code, a.ally) = (Some(p.rhs.clone()), Some(p.code.clone()), p.is_ally_soldier());
                    a
                }
                _ => {
                    let mut a = Actor::new(ActorKind::Target, i);
                    a.x = r.s16()?;
                    a.y = r.s16()?;
                    r.s16()?; // z
                    a.facing = (r.u32()? & 15) as u8;
                    a.anim = r.u32()? as u16;
                    a.sight_area = r.s16()?;
                    a.area = r.s16()?;
                    a.layer = r.u16()?;
                    a.rhs = Some(r.str16()?);
                    a.object = Some(r.str16()?);
                    a.target_flags = r.u32()?;
                    r.skip(8)?; // 4 × u16 target offsets/bounds (`0x4bb913..0x4bb94a`)
                    a.poly = read_poly(&mut r)?;
                    r.u8()?;
                    a.script = script(&mut r)?;
                    a
                }
            };
            out.push(a);
        }
        if r.remaining() != 0 {
            bail!("BOYZ/{tag}: {} bytes left", r.remaining());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_actors_of_all_missions() {
        let Some(gd) = test_game_data() else { return };
        let prof = Profiles::open_game(&gd).unwrap();
        let dir = gd.require(&["DATA", "Levels"]).unwrap();
        let mut counts = [0usize; 5];
        let mut sheriff = std::collections::BTreeMap::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rhm") {
                let m = Mission::parse(&std::fs::read(e.path()).unwrap()).unwrap();
                let acts = parse_actors(&m, &prof).unwrap_or_else(|err| panic!("{}: {err:#}", e.path().display()));
                for a in acts {
                    counts[a.kind as usize] += 1;
                    if a.sheriff_civilian {
                        assert_eq!(a.kind, ActorKind::Civilian);
                        let name = e.path().file_stem().unwrap().to_string_lossy().into_owned();
                        *sheriff.entry(name.split('_').next().unwrap().to_owned()).or_insert(0) += 1;
                    }
                }
            }
        }
        // Civilians on the sheriff's side (profile `+0x34` = 0) [data].
        let sheriff: Vec<String> = sheriff.iter().map(|(m, n)| format!("{m} {n}")).collect();
        assert_eq!(
            sheriff.join(", "),
            "Emb02 1, Emb07 1, Emb08 1, H01 1, H02 6, H03 1, H04 2, H07 11, H09 3, H12 5, S01 5, S02 3, S05 13, Str03 15, Tac21 1"
        );
        // totals from notes/levels.md (39 missions)
        assert_eq!(counts, [218, 27, 427, 2463, 478]);
        let m = Mission::parse(&gd.read(&["DATA", "Levels", "H01_Lin_VL.rhm"]).unwrap()).unwrap();
        let acts = parse_actors(&m, &prof).unwrap();
        let s = acts.iter().find(|a| a.kind == ActorKind::Soldier).unwrap();
        assert_eq!((s.x, s.y, s.facing, s.rhs.as_deref()), (1211, 989, 12, Some("Guard A00")));
        let cible1 = acts
            .iter()
            .find(|a| a.kind == ActorKind::Target && a.script.as_deref().is_some_and(|n| n.starts_with("Cible1_")))
            .expect("H01 Cible1 target");
        assert_eq!(cible1.target_flags, 0x0001);
        let drawbridge = acts
            .iter()
            .find(|a| a.kind == ActorKind::Target && a.script.as_deref().is_some_and(|n| n.starts_with("mecanisme_pont_levis")))
            .expect("H01 drawbridge mechanism target");
        assert_eq!(drawbridge.target_flags, 0x0002);

        let h07 = Mission::parse(&gd.read(&["DATA", "Levels", "H07_Not_MK.rhm"]).unwrap()).unwrap();
        let h07_acts = parse_actors(&h07, &prof).unwrap();
        let concours = h07_acts
            .iter()
            .find(|a| a.kind == ActorKind::Target && a.script.as_deref().is_some_and(|n| n.starts_with("Target_concours_01")))
            .expect("H07 Target_concours_01");
        assert_eq!(concours.target_flags, 0x0001);
        let silver_arrow = h07_acts
            .iter()
            .find(|a| a.kind == ActorKind::Target && a.script.as_deref().is_some_and(|n| n.starts_with("Fleche_d_argent")))
            .expect("H07 Fleche_d_argent");
        assert_eq!(silver_arrow.target_flags, 0x0004);
    }
}
