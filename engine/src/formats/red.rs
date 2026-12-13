//! `.red` level briefing record parser (`DATA/Text/RHLevelXX.red`).
//!
//! All fields are little-endian `u32`; IDs reference `TEXT`, `WAVE`, and `PIC ` entries in `Level.res`.

use super::reader::Reader;
use anyhow::Result;

/// Speaker names indexed by `.red` speaker code (confirmed from dialogue `.wav` filenames).
pub const SPEAKERS: [&str; 21] = [
    "Robin",
    "Godwin",
    "Guisbourne",
    "Scarlet",
    "Knight",
    "LittleJohn",
    "Marian",
    "Prince",
    "Longchamps",
    "Sheriff",
    "Scathlock",
    "Ranulph",
    "Allan",
    "Stutely",
    "Tuck",
    "Richard",
    "PoorMan",
    "PoorWoman",
    "Child",
    "Officer",
    "Crossbowman",
];

pub fn speaker_name(code: u32) -> Option<&'static str> {
    SPEAKERS.get(code as usize).copied()
}

/// `DEFAULT.RES` `PICC` portrait resource id per `.red` speaker code `0..=15` (`Game.exe`
/// `RHMenuDialogue` `0x52b5dd..0x52b5f6`, table `0x6b0b6c`; codes above 15 clamp to 15) **[bin]**.
pub const SPEAKER_PORTRAITS: [u32; 16] = [
    0x102, // 0 Robin
    0x0fd, // 1 LittleJohn
    0x106, // 2 FriarTuck
    0x103, // 3 WillScarlet
    0x0ff, // 4 Stuteley
    0x100, // 5 LadyMarian
    0x101, // 6 Godwin
    0x108, // 7 Ranulph
    0x107, // 8 Sheriff
    0x10a, // 9 PrinceJohn
    0x109, // 10 Richard
    0x0fe, // 11 PoorMan
    0x0fc, // 12 PoorWoman
    0x104, // 13 Child
    0x105, // 14 Officer
    0x10b, // 15 Crossbowman
];

/// Dialogue portrait `PICC` id for `.red` speaker code `code` (`0x52b5dd..0x52b5f6`) **[bin]**.
pub fn speaker_portrait_id(code: u32) -> u32 {
    SPEAKER_PORTRAITS[(code as usize).min(SPEAKER_PORTRAITS.len() - 1)]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingDialog {
    pub text_id: u32,
    pub wave_id: u32,
    pub speakers: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingHints {
    pub count: u32,
    pub text_id: u32,
    pub picture_ids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRef {
    pub count: u32,
    pub text_id: u32,
}

/// Parsed `RHLevelXX.red` briefing record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingRecord {
    /// `TEXT` id containing `[level_name, subtitle, briefing_paragraph]`.
    pub title_text_id: u32,
    /// `PIC ` id for the briefing portrait.
    pub picture_id: u32,
    pub dialogs: Vec<BriefingDialog>,
    pub hints: BriefingHints,
    pub victory: TextRef,
    pub defeat: TextRef,
    pub objectives: TextRef,
}

impl BriefingRecord {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let title_text_id = r.u32()?;
        let picture_id = r.u32()?;
        let n_dialogs = r.u32()? as usize;
        let mut dialogs = Vec::with_capacity(n_dialogs);
        for _ in 0..n_dialogs {
            let text_id = r.u32()?;
            let wave_id = r.u32()?;
            let n_speakers = r.u32()? as usize;
            let mut speakers = Vec::with_capacity(n_speakers);
            for _ in 0..n_speakers {
                speakers.push(r.u32()?);
            }
            dialogs.push(BriefingDialog { text_id, wave_id, speakers });
        }
        let n_hints = r.u32()?;
        let hints_text_id = r.u32()?;
        let mut picture_ids = Vec::with_capacity(n_hints as usize);
        for _ in 0..n_hints {
            picture_ids.push(r.u32()?);
        }
        let hints = BriefingHints { count: n_hints, text_id: hints_text_id, picture_ids };
        let victory = TextRef { count: r.u32()?, text_id: r.u32()? };
        let defeat = TextRef { count: r.u32()?, text_id: r.u32()? };
        let objectives = TextRef { count: r.u32()?, text_id: r.u32()? };
        r.expect_end(".red")?;
        Ok(Self {
            title_text_id,
            picture_id,
            dialogs,
            hints,
            victory,
            defeat,
            objectives,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::sres::ResArchive;
    use crate::gamedata::test_game_data;

    #[test]
    fn parses_all_57_red_files_and_validates_level_res_refs() {
        let Some(gd) = test_game_data() else { return };
        let level = ResArchive::parse(&gd.read(&["2047", "data", "Text", "Level.res"]).unwrap()).unwrap();
        let text_dir = gd.require(&["DATA", "Text"]).unwrap();
        let mut count = 0;
        for entry in std::fs::read_dir(&text_dir).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("red")) {
                let red = BriefingRecord::parse(&std::fs::read(&p).unwrap())
                    .unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
                assert_eq!(level.text(red.title_text_id).unwrap().len(), 3, "{}", p.display());
                assert!(level.pic(red.picture_id).is_some(), "missing pic in {}", p.display());
                for d in &red.dialogs {
                    assert_eq!(level.text(d.text_id).unwrap().len(), d.speakers.len());
                    assert_eq!(level.wave(d.wave_id).unwrap().len(), d.speakers.len());
                }
                assert_eq!(level.text(red.hints.text_id).unwrap().len(), red.hints.count as usize);
                for &pid in &red.hints.picture_ids {
                    assert!(level.pic(pid).is_some());
                }
                assert_eq!(level.text(red.victory.text_id).unwrap().len(), red.victory.count as usize);
                assert_eq!(level.text(red.defeat.text_id).unwrap().len(), red.defeat.count as usize);
                assert_eq!(level.text(red.objectives.text_id).unwrap().len(), red.objectives.count as usize);
                count += 1;
            }
        }
        assert_eq!(count, 57);
    }
}
