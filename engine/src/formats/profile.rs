//! Character types, `profile.cpf` (`0x564580`): six sections of `u32 count` + records: 348-byte, 81-byte, PCs,
//! soldiers, not decoded, civilians to EOF (found by scanning, as `tools/rhlevel.py`).

use super::reader::{Reader, latin1};
use anyhow::{Result, bail};

#[derive(Debug, Clone)]
pub struct ProfileEntry {
    /// Character `.rhs` stem in `DATA/Characters/`.
    pub rhs: String,
    pub name_fr: String,
    pub label: String,
    /// Four-character class code, e.g. `PCRH`, `SDOF`, `CVPM`.
    pub code: String,
    /// PCs: hero flag; civilians: kind (0 man, 1 woman, 3 child, 4 beggar, 5 VIP); soldiers: 0.
    pub kind: u32,
    /// Soldier `+0x42`: flailing orders per wasp sting [bin].
    pub wasp_stings: u16,
    /// Soldier `+0x50`: drunkenness per ale [bin].
    pub ale_drunk: u16,
    /// Soldier `+0x5c`: bit 0 opposing/enemy side (`0x4a5d30`), bit 1 rider (`0x4a5680`), bit 2 (`0x4a5670`),
    /// bit 3 armoured/boss (`0x4a5690`) [bin].
    pub flags: u8,
    /// Weapon class for impact sounds (PC `+0x94`, soldier `+0x80`; `0=wo 1=st 2=ci 3=sw`, tables
    /// `0x6b8100`/`0x6b8128`) [bin].
    pub weapon_class: u32,
    /// Armor class (PC `+0x98`, soldier `+0x84`; `0=lt 1=cm 2=pl`, `0x6b797c`) [bin].
    pub armor_class: u32,
    /// Civilian `+0x34` == 0: on the sheriff's side (`0x470460`) [bin].
    pub sheriff_civilian: bool,
}

impl ProfileEntry {
    /// Soldier on the player's side (`RHSoldier::vfunc+0x130` `0x4a5d30`: `profile+0x5c & 1 == 0`) [bin].
    /// Covers `SDMD` merry men, `*05` ("Vert", King Richard's / Ranulph's green soldiers in H05 and Str01–Str03),
    /// and allied `Knight02`. `SDTM` `Trainer` has bit 0 set (`0xd1`, opposing side so soldier AI spars with PCs).
    pub fn is_ally_soldier(&self) -> bool {
        self.flags & 0x01 == 0
    }

    /// Mounted knight / rider (`vfunc 0xf4` = `0x4a5680`: `(profile[+0x5c] >> 1) & 1`) [bin].
    pub fn is_rider(&self) -> bool {
        self.flags & 0x02 != 0
    }

    /// Armoured / boss soldier (`0x4a5690`): immune to wasps, net and catapult [bin].
    pub fn is_armoured(&self) -> bool {
        self.flags & 0x08 != 0
    }
}

#[derive(Debug, Clone, Default)]
pub struct Profiles {
    pub pcs: Vec<ProfileEntry>,
    pub soldiers: Vec<ProfileEntry>,
    pub civilians: Vec<ProfileEntry>,
}

fn common(r: &mut Reader) -> Result<(String, String, String)> {
    Ok((r.str16()?, r.str16()?, r.str16()?))
}

fn code(r: &mut Reader) -> Result<String> {
    Ok(latin1(r.bytes(4)?).trim_end_matches('\0').to_string())
}

impl Profiles {
    pub fn parse(d: &[u8]) -> Result<Profiles> {
        let mut r = Reader::new(d);
        let n = r.u32()? as usize;
        r.skip(n * 348)?;
        let n = r.u32()? as usize;
        r.skip(n * 81)?;
        let mut pcs = Vec::new();
        for _ in 0..r.u32()? {
            let (rhs, name_fr, label) = common(&mut r)?;
            r.u8()?;
            let hero = r.u8()?;
            r.skip(6)?;
            let code = code(&mut r)?;
            // `0x565490`: … bound (17), point (8), u16 +0x8e (KO period), u32 +0x94, u32 +0x98, u16 +0x92, u16
            // +0x90 [bin].
            r.skip(43 + 17 + 8 + 2)?;
            let weapon_class = r.u32()?;
            let armor_class = r.u32()?;
            r.skip(4)?;
            pcs.push(ProfileEntry {
                rhs,
                name_fr,
                label,
                code,
                kind: hero as u32,
                wasp_stings: 0,
                ale_drunk: 0,
                flags: 0,
                weapon_class,
                armor_class,
                sheriff_civilian: false,
            });
        }
        let mut soldiers = Vec::new();
        for _ in 0..r.u32()? {
            let (rhs, name_fr, label) = common(&mut r)?;
            r.skip(2 + 8 + 1 + 6 + 4)?;
            let code = code(&mut r)?;
            // `0x56a7d0` after `+0x44`: u16 +0x42, u8 +0x5c, u16 +0x54, +0x52, +0x50, +0x56, u32 +0x48 (sword),
            // u32 +0x4c (ranged), u8 +0x5d, bound (17), point (8), u16 +0x7c, u32 +0x80, u32 +0x84.
            let wasp_stings = r.u16()?;
            let flags = r.u8()?;
            r.skip(2 + 2)?; // +0x54, +0x52
            let ale_drunk = r.u16()?; // +0x50
            r.skip(2 + 8 + 1 + 17 + 8 + 2)?; // +0x56, sword+ranged, +0x5d, bound, point, ko_period
            let weapon_class = r.u32()?; // +0x80
            let armor_class = r.u32()?; // +0x84
            soldiers.push(ProfileEntry {
                rhs,
                name_fr,
                label,
                code,
                kind: 0,
                wasp_stings,
                ale_drunk,
                flags,
                weapon_class,
                armor_class,
                sheriff_civilian: false,
            });
        }
        let civilians = find_civilians(d, r.pos())?;
        Ok(Profiles { pcs, soldiers, civilians })
    }

    pub fn open_game(gd: &crate::gamedata::GameData) -> Result<Profiles> {
        #[cfg(test)]
        {
            use std::collections::HashMap;
            use std::path::PathBuf;
            use std::sync::{Mutex, OnceLock};
            static CACHE: OnceLock<Mutex<HashMap<PathBuf, Profiles>>> = OnceLock::new();
            let lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Some(cached) = lock.lock().unwrap().get(&gd.root) {
                return Ok(cached.clone());
            }
            let parsed = Self::parse(&gd.read(&["DATA", "Configuration", "profile.cpf"])?)?;
            lock.lock().unwrap().entry(gd.root.clone()).or_insert_with(|| parsed.clone());
            return Ok(parsed);
        }
        #[cfg(not(test))]
        Self::parse(&gd.read(&["DATA", "Configuration", "profile.cpf"])?)
    }
}

fn find_civilians(d: &[u8], start: usize) -> Result<Vec<ProfileEntry>> {
    'scan: for off in start..d.len().saturating_sub(4) {
        let n = u32::from_le_bytes(d[off..off + 4].try_into().unwrap());
        if !(1..200).contains(&n) {
            continue;
        }
        let mut r = Reader::range(d, off + 4, d.len());
        let mut out = Vec::new();
        for _ in 0..n {
            let Ok((rhs, name_fr, label)) = common(&mut r) else { continue 'scan };
            let (Ok(kind), Ok(side), Ok(code)) = (r.u32(), r.u32(), code(&mut r)) else { continue 'scan };
            if rhs.is_empty() || !rhs.chars().all(|c| (' '..='~').contains(&c)) {
                continue 'scan;
            }
            out.push(ProfileEntry {
                rhs,
                name_fr,
                label,
                code,
                kind,
                wasp_stings: 0,
                ale_drunk: 0,
                flags: 0,
                weapon_class: 0,
                armor_class: 0,
                sheriff_civilian: side == 0,
            });
        }
        if r.remaining() == 0 {
            return Ok(out);
        }
    }
    bail!("civilian table not found in profile.cpf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_profiles() {
        let gd = game_data!();
        let p = Profiles::open_game(&gd).unwrap();
        assert_eq!(p.pcs.len(), 10);
        assert_eq!(p.pcs[0].rhs, "RobinHood");
        assert_eq!(p.soldiers.len(), 68);
        assert_eq!(p.soldiers[0].rhs, "Guard A00");
        assert_eq!(p.soldiers[0].code, "SDHL");
        assert_eq!(p.soldiers[0].wasp_stings, 3);
        assert_eq!(p.soldiers[0].ale_drunk, 75);
        assert!(!p.soldiers[0].is_rider());
        assert!(!p.soldiers[0].is_armoured());
        assert_eq!(p.soldiers[18].rhs, "Officier B00");
        assert_eq!(p.soldiers[18].wasp_stings, 7);
        assert_eq!(p.soldiers[18].ale_drunk, 25);
        assert_eq!(p.soldiers[30].rhs, "Guard B00");
        assert_eq!(p.soldiers[30].wasp_stings, 3);
        assert_eq!(p.soldiers[30].ale_drunk, 100);
        assert_eq!(p.soldiers[52].rhs, "Knight02");
        assert_eq!(p.soldiers[52].wasp_stings, 15);
        assert_eq!(p.soldiers[52].ale_drunk, 0);
        assert!(p.soldiers[52].is_rider());
        assert!(!p.soldiers[52].is_armoured());
        assert_eq!(p.soldiers[59].rhs, "Guisbourne");
        assert_eq!(p.soldiers[59].wasp_stings, 10);
        assert!(p.soldiers[59].is_armoured());
        assert!(!p.soldiers[59].is_rider());
        assert_eq!(p.soldiers[62].rhs, "sherif");
        assert!(p.soldiers[62].is_armoured());
        // Weapon / armor classes (`+0x94/+0x98` PCs, `+0x80/+0x84` soldiers) [bin + data].
        let wa = |e: &ProfileEntry| (e.weapon_class, e.armor_class);
        assert_eq!(wa(&p.pcs[0]), (0, 0)); // RobinHood
        assert_eq!(wa(&p.pcs[1]), (1, 0)); // RobinTown
        assert_eq!(wa(&p.pcs[4]), (2, 0)); // Stuteley
        assert_eq!(wa(&p.pcs[8]), (3, 0)); // MerryManB
        assert_eq!(wa(&p.soldiers[0]), (3, 2)); // Guard A00 (SDHL)
        assert_eq!(wa(&p.soldiers[6]), (1, 1)); // Soldier A00 (SDSW)
        assert_eq!(wa(&p.soldiers[24]), (2, 2)); // Soldier B00 (SDKN)
        assert_eq!(wa(&p.soldiers[30]), (3, 0)); // Guard B00 (SDLN)
        assert_eq!(wa(&p.soldiers[52]), (2, 2)); // Knight02 (SDRD)
        assert_eq!(wa(&p.soldiers[59]), (1, 2)); // Guisbourne
        assert!(p.pcs.iter().chain(&p.soldiers).all(|e| e.weapon_class < 4 && e.armor_class < 3));
        assert_eq!(p.civilians.len(), 24);
        let sheriff: Vec<&str> = p.civilians.iter().filter(|e| e.sheriff_civilian).map(|e| e.rhs.as_str()).collect();
        assert_eq!(sheriff, ["TaxeCollector", "ManCivilianRich", "WomanCivilianRich", "Friar Tuck"]);
        assert!(p.pcs.iter().chain(&p.soldiers).all(|e| !e.sheriff_civilian));
        // Soldier side (`0x4a5d30`: `profile+0x5c & 1 == 0` = player side): *05 green allies, SDMD, Knight02;
        // `Trainer` (`SDTM`, flags `0xd1`) is opposing side (1) so soldier AI spars with PCs.
        let allies: Vec<&str> = p.soldiers.iter().filter(|e| e.is_ally_soldier()).map(|e| e.rhs.as_str()).collect();
        assert!(allies.contains(&"MerryManBow") && allies.contains(&"MerryManStaff"));
        assert!(allies.contains(&"Soldier A05") && allies.contains(&"Archer05") && allies.contains(&"Officer05"));
        assert!(!allies.contains(&"Trainer"));
        for e in p.pcs.iter().chain(&p.soldiers).chain(&p.civilians) {
            assert!(gd.character_path(&e.rhs).is_some(), "missing {}.rhs", e.rhs);
        }
    }
}
