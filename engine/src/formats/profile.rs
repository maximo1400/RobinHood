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
}

impl ProfileEntry {
    /// Soldier classes fighting for the player (merry men, trainer) **[inf]**.
    pub fn is_ally_soldier(&self) -> bool {
        matches!(self.code.as_str(), "SDMD" | "SDTM")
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
            r.skip(43 + 17 + 8 + 14)?;
            pcs.push(ProfileEntry { rhs, name_fr, label, code, kind: hero as u32 });
        }
        let mut soldiers = Vec::new();
        for _ in 0..r.u32()? {
            let (rhs, name_fr, label) = common(&mut r)?;
            r.skip(2 + 8 + 1 + 6 + 4)?;
            let code = code(&mut r)?;
            r.skip(2 + 1 + 8 + 8 + 1 + 17 + 8 + 10)?;
            soldiers.push(ProfileEntry { rhs, name_fr, label, code, kind: 0 });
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
            let (Ok(kind), Ok(_), Ok(code)) = (r.u32(), r.u32(), code(&mut r)) else { continue 'scan };
            if rhs.is_empty() || !rhs.chars().all(|c| (' '..='~').contains(&c)) {
                continue 'scan;
            }
            out.push(ProfileEntry { rhs, name_fr, label, code, kind });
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
        assert_eq!(p.civilians.len(), 24);
        for e in p.pcs.iter().chain(&p.soldiers).chain(&p.civilians) {
            assert!(gd.character_path(&e.rhs).is_some(), "missing {}.rhs", e.rhs);
        }
    }
}
