//! Character type tables, `DATA/Configuration/profile.cpf` (RHProfileManager, `FUN_00564580`).
//!
//! Six sections, each `u32 count` + records: (1) 348-byte records, (2) 81-byte records, (3) player
//! characters, (4) soldier types, (5) not decoded, (6) civilian types running to EOF. Section 6 is found
//! by scanning for a count whose records end exactly at EOF (as `tools/rhlevel.py` does).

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
    /// Soldier profile `+0x42` (`FUN_0056a7d0`): flailing orders (0xa6) queued per wasp sting
    /// (doubled if apple-marked; 0 for non-soldiers) [bin].
    pub wasp_stings: u16,
    /// Soldier profile `+0x50` (`FUN_0056a7d0`): drunkenness added to `+0x4c0` per ale drunk,
    /// capped at 100 (0 for non-soldiers) [bin].
    pub ale_drunk: u16,
    /// Soldier profile `+0x5c` flags byte (`FUN_0056a7d0`): bit 1 = rider (`vfunc 0xf4`, `0x4a5680`),
    /// bit 2 = `vfunc 0xf0` (`0x4a5670`), bit 3 = armoured/boss (`vfunc 0xf8`, `0x4a5690`) [bin].
    pub flags: u8,
    /// Melee weapon class for clash / impact sounds (`vtable+0x110`) [bin]: PC section-3 u32 `+0x94`
    /// (`0x48f9f0`), soldier section-4 u32 `+0x80` (`0x4a1d90`); civilians 0 (`0x486790`).
    /// Indexes `0=wo 1=st 2=ci 3=sw` of the `0x6b8100`/`0x6b8128` tables (`0x5a8220`, `0x5a8330`).
    pub weapon_class: u32,
    /// Armor class (`vtable+0x114`) [bin]: PC u32 `+0x98` (`0x48fa00`), soldier u32 `+0x84`
    /// (`0x4a1da0`); civilians 0. `0=lt 1=cm 2=pl` (`0x5a8330`: `0x6b797c[weapon*3 + armor]`).
    pub armor_class: u32,
    /// Civilian profile `+0x34` is 0: he is on the sheriff's side (`0x470460`, vfunc `+0x130`) [bin].
    /// Always false for PCs and soldiers (those: [`ProfileEntry::is_ally_soldier`]).
    pub sheriff_civilian: bool,
}

impl ProfileEntry {
    /// Soldier classes fighting for the player (merry men, trainer) **[inf]**.
    pub fn is_ally_soldier(&self) -> bool {
        matches!(self.code.as_str(), "SDMD" | "SDTM")
    }

    /// Mounted knight / rider (`vfunc 0xf4` = `0x4a5680`: `(profile[+0x5c] >> 1) & 1`) [bin].
    pub fn is_rider(&self) -> bool {
        self.flags & 0x02 != 0
    }

    /// Armoured / boss soldier (`vfunc 0xf8` = `0x4a5690`: `(profile[+0x5c] >> 3) & 1`),
    /// immune to wasp stings, Stuteley's net and catapult stones [bin].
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
            // `FUN_00565490`: … bound (17), point (8), u16 +0x8e (KO period), u32 +0x94 (weapon
            // class), u32 +0x98 (armor class), u16 +0x92, u16 +0x90 [bin].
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
            // `FUN_0056a7d0` field order after class code `+0x44`:
            // u16 +0x42 (wasp stings), u8 +0x5c (flags), u16 +0x54, u16 +0x52, u16 +0x50 (ale drunk),
            // u16 +0x56, u32 +0x48 (sword), u32 +0x4c (ranged), u8 +0x5d, bound (17), point (8),
            // u16 +0x7c (ko_period), u32 +0x80, u32 +0x84.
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
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_real_profiles() {
        let Some(gd) = test_game_data() else { return };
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
        for e in p.pcs.iter().chain(&p.soldiers).chain(&p.civilians) {
            assert!(gd.character_path(&e.rhs).is_some(), "missing {}.rhs", e.rhs);
        }
    }
}
