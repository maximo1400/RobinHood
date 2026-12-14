//! Actor voice barks ("exclamations"): `DATA/Sounds/Exclamations/actor*.dat` (`NEUF`),
//! `actors.res` (`SRES` `WAVE` tables), and `2047/data/Sounds/Exclamations/**/*.wav`.
//!
//! Primary entry points: [`Barks::load`] and [`Barks::pick`].

use crate::formats::reader::Reader;
use crate::formats::sres::{ResArchive, ResBody, ResTag};
use crate::gamedata::GameData;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Four-byte magic at offset `0x00` of every `actor*.dat` file.
pub const NEUF_MAGIC: &[u8; 4] = b"NEUF";
/// Supported `.dat` format version at offset `0x04`.
pub const NEUF_VERSION: u32 = 1;

/// High-level actor bark table category determined by the 2-letter code prefix
/// and confirmed by situation count (`14` / `28` / `32` / `78`) in `Game.exe` (`0x418d50`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BarkCategory {
    /// Player characters (`PC*`): 32 situations (`E00..E31`), 360-byte `.dat`.
    Pc,
    /// Soldiers (`SD*`): 78 situations (`E00..E77`), 680-byte `.dat`.
    Soldier,
    /// Civilians (`CV*`): 28 situations (`E00..E27`, global IDs `78..105`), 240-byte `.dat`.
    Civilian,
    /// VIPs & bosses (`VP*`): 14 situations (`E00..E13`, global IDs `106..119`), 204-byte `.dat`.
    Vip,
}

impl BarkCategory {
    pub fn from_code(code: &str) -> Option<Self> {
        let upper = code.to_ascii_uppercase();
        if upper.starts_with("PC") {
            Some(Self::Pc)
        } else if upper.starts_with("SD") {
            Some(Self::Soldier)
        } else if upper.starts_with("CV") {
            Some(Self::Civilian)
        } else if upper.starts_with("VP") {
            Some(Self::Vip)
        } else {
            None
        }
    }

}

/// Raw parsed `NEUF` exclamation table from a single `actor<code>.dat` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeufTable {
    pub version: u32,
    /// `WAVE` resource entry ID in `DATA/Sounds/Exclamations/actors.res` (`2_000_000..=2_000_033`).
    pub res_id: u32,
    /// Per-situation list of 0-based indices into that `WAVE` entry's path list.
    pub groups: Vec<Vec<u32>>,
}

impl NeufTable {
    /// Parse a `NEUF` binary table byte-exactly.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let magic = r.bytes(4)?;
        if magic != NEUF_MAGIC {
            bail!("expected NEUF magic, got {magic:?}");
        }
        let version = r.u32()?;
        if version != NEUF_VERSION {
            bail!("unsupported NEUF version {version} (expected {NEUF_VERSION})");
        }
        let res_id = r.u32()?;
        let situation_count = r.u32()? as usize;
        let mut groups = Vec::with_capacity(situation_count);
        for g in 0..situation_count {
            let count = r.u32()? as usize;
            let mut indices = Vec::with_capacity(count);
            for _ in 0..count {
                indices.push(r.u32()?);
            }
            if indices.is_empty() {
                bail!("NEUF group {g} has 0 variants");
            }
            groups.push(indices);
        }
        if r.remaining() != 0 {
            bail!("NEUF table has {} trailing bytes", r.remaining());
        }
        Ok(Self { version, res_id, groups })
    }

    /// Re-encode to the exact `NEUF` binary representation (used for round-trip verification).
    pub fn to_bytes(&self) -> Vec<u8> {
        let total_u32 = 4 + self.groups.len() + self.groups.iter().map(Vec::len).sum::<usize>();
        let mut out = Vec::with_capacity(total_u32 * 4);
        out.extend_from_slice(NEUF_MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.res_id.to_le_bytes());
        out.extend_from_slice(&(self.groups.len() as u32).to_le_bytes());
        for g in &self.groups {
            out.extend_from_slice(&(g.len() as u32).to_le_bytes());
            for &idx in g {
                out.extend_from_slice(&idx.to_le_bytes());
            }
        }
        out
    }
}

/// Loaded bark table for a single actor code (e.g. `"PCRH"`, `"SDHL"`, `"CVCH"`, `"VPGD"`).
#[derive(Debug, Clone)]
pub struct ActorBarks {
    pub code: String,
    pub category: BarkCategory,
    pub table: NeufTable,
    /// Raw relative WAV paths indexed by `table.groups` (including `X_Empty.wav`).
    pub wave_entries: Vec<String>,
    /// Per-situation resolved playable WAV paths on disk (`X_Empty.wav` filtered out).
    pub situations: Vec<Vec<PathBuf>>,
}

/// Loaded exclamation bark tables across all actor classes.
pub struct Barks {
    by_code: HashMap<String, ActorBarks>,
    rng_state: AtomicU64,
}

impl Barks {
    /// Load `DATA/Sounds/Exclamations/actors.res` and all `actor*.dat` tables from `gd`.
    pub fn load(gd: &GameData) -> Result<Self> {
        let res_bytes = gd
            .read(&["DATA", "Sounds", "Exclamations", "actors.res"])
            .context("reading actors.res")?;
        let res = ResArchive::parse(&res_bytes).context("parsing actors.res")?;

        let mut waves_by_id: HashMap<u32, &[String]> = HashMap::new();
        for entry in &res.entries {
            if entry.tag == ResTag::Wave
                && let ResBody::Wave(paths) = &entry.body
            {
                waves_by_id.insert(entry.id, paths.as_slice());
            }
        }

        let excl_dir = gd.require(&["DATA", "Sounds", "Exclamations"])?;
        let mut by_code = HashMap::new();

        let mut dat_paths: Vec<PathBuf> = std::fs::read_dir(&excl_dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        let lower = n.to_ascii_lowercase();
                        lower.starts_with("actor") && lower.ends_with(".dat")
                    })
            })
            .collect();
        dat_paths.sort();

        for path in dat_paths {
            let fname = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("non-UTF-8 .dat filename")?;
            let code = fname[5..].to_ascii_uppercase();
            let category = BarkCategory::from_code(&code)
                .with_context(|| format!("unknown actor bark category for {code:?}"))?;
            let raw = std::fs::read(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let table = NeufTable::parse(&raw)
                .with_context(|| format!("parsing {}", path.display()))?;

            let wave_list = waves_by_id
                .get(&table.res_id)
                .with_context(|| format!("{fname}.dat: WAVE res_id {} missing in actors.res", table.res_id))?;

            let mut situations = Vec::with_capacity(table.groups.len());
            for (sit_idx, indices) in table.groups.iter().enumerate() {
                let mut playable = Vec::new();
                for &idx in indices {
                    let rel = wave_list.get(idx as usize).with_context(|| {
                        format!(
                            "{fname}.dat sit {sit_idx}: wave index {idx} >= {}",
                            wave_list.len()
                        )
                    })?;
                    if is_empty_marker(rel) {
                        continue;
                    }
                    if let Some(resolved) = resolve_exclamation_wav(gd, rel) {
                        playable.push(resolved);
                    }
                }
                situations.push(playable);
            }

            by_code.insert(
                code.clone(),
                ActorBarks {
                    code,
                    category,
                    table,
                    wave_entries: (*wave_list).to_vec(),
                    situations,
                },
            );
        }

        if by_code.is_empty() {
            bail!("no actor*.dat files found in {}", excl_dir.display());
        }

        Ok(Self {
            by_code,
            rng_state: AtomicU64::new(0x9E37_79B9_7F4A_7C15),
        })
    }

    pub fn set_seed(&self, seed: u64) {
        self.rng_state.store(if seed == 0 { 1 } else { seed }, Ordering::Relaxed);
    }

    fn next_rand(&self) -> u64 {
        let mut cur = self.rng_state.load(Ordering::Relaxed);
        loop {
            let mut x = if cur == 0 { 1 } else { cur };
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match self.rng_state.compare_exchange_weak(
                cur,
                x,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return x,
                Err(observed) => cur = observed,
            }
        }
    }

    /// Pick a random WAV path for `(actor_code, situation)` where `situation` is the
    /// category-local 0-based index (`0..32` for `PC*`, `0..78` for `SD*`, `0..28` for `CV*`,
    /// `0..14` for `VP*`). Returns `None` if the code is unknown, situation is out of range,
    /// or the slot only references `X_Empty.wav`.
    pub fn pick(&self, actor_code: &str, situation: usize) -> Option<PathBuf> {
        let variants = self.variants(actor_code, situation);
        if variants.is_empty() {
            return None;
        }
        let idx = if variants.len() == 1 {
            0
        } else {
            (self.next_rand() as usize) % variants.len()
        };
        Some(variants[idx].clone())
    }

    /// Pick using `Game.exe`'s global NPC exclamation ID (`0..77` = SD, `78..105` = CV,
    /// `106..119` = VP) or PC exclamation ID (`0..31`).
    pub fn pick_global(&self, actor_code: &str, global_situation: usize) -> Option<PathBuf> {
        let table = self.table(actor_code)?;
        let local = match table.category {
            BarkCategory::Pc | BarkCategory::Soldier => global_situation,
            BarkCategory::Civilian => global_situation.checked_sub(78)?,
            BarkCategory::Vip => global_situation.checked_sub(106)?,
        };
        self.pick(actor_code, local)
    }

    /// All non-empty playable WAV paths for `(actor_code, situation)`.
    pub fn variants(&self, actor_code: &str, situation: usize) -> &[PathBuf] {
        let Some(actor) = self.table(actor_code) else {
            return &[];
        };
        actor.situations.get(situation).map_or(&[], Vec::as_slice)
    }

    /// Lookup a loaded actor bark table by 4-letter code (case-insensitive, e.g. `"PCRH"`).
    pub fn table(&self, actor_code: &str) -> Option<&ActorBarks> {
        if let Some(exact) = self.by_code.get(actor_code) {
            return Some(exact);
        }
        self.by_code.get(&actor_code.to_ascii_uppercase())
    }

    /// Sorted list of all loaded actor codes.
    pub fn codes(&self) -> Vec<&str> {
        let mut codes: Vec<&str> = self.by_code.keys().map(String::as_str).collect();
        codes.sort_unstable();
        codes
    }

}

fn is_empty_marker(rel: &str) -> bool {
    rel.rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("X_Empty.wav"))
}

fn resolve_exclamation_wav(gd: &GameData, rel: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = rel.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    let mut overlay = vec!["2047", "data", "Sounds", "Exclamations"];
    overlay.extend_from_slice(&parts);
    if let Some(p) = gd.find(&overlay) {
        return Some(p);
    }
    let mut base = vec!["DATA", "Sounds", "Exclamations"];
    base.extend_from_slice(&parts);
    gd.find(&base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::profile::Profiles;
    use crate::gamedata::test_game_data;

    #[test]
    fn neuf_synthetic_roundtrip_and_rejects_bad_magic() {
        let sample = NeufTable {
            version: 1,
            res_id: 2_000_000,
            groups: vec![vec![0], vec![1, 2], vec![3, 4, 5]],
        };
        let encoded = sample.to_bytes();
        assert_eq!(encoded.len(), 16 + 3 * 4 + 6 * 4);
        let parsed = NeufTable::parse(&encoded).unwrap();
        assert_eq!(parsed, sample);

        let mut bad = encoded.clone();
        bad[0] = b'X';
        assert!(NeufTable::parse(&bad).is_err());

        let mut extra = encoded;
        extra.extend_from_slice(&[0, 0, 0, 0]);
        assert!(NeufTable::parse(&extra).is_err());
    }

    #[test]
    fn all_34_dat_files_parse_byte_exact_and_resolve_to_wavs() {
        let Some(gd) = test_game_data() else { return };
        let barks = Barks::load(&gd).unwrap();
        let codes = barks.codes();
        assert_eq!(codes.len(), 34, "expected 34 actor*.dat tables, got {codes:?}");

        let excl_dir = gd.require(&["DATA", "Sounds", "Exclamations"]).unwrap();
        let mut counts = (0usize, 0usize, 0usize, 0usize);

        for code in &codes {
            let table = barks.table(code).unwrap();
            let raw_path = excl_dir.join(format!("actor{code}.dat"));
            let raw_bytes = std::fs::read(&raw_path).unwrap();

            // Byte-exact round-trip check
            assert_eq!(
                table.table.to_bytes(),
                raw_bytes,
                "round-trip mismatch for {}",
                raw_path.display()
            );

            // Size & structure invariants per category
            let expected_len = match table.category {
                BarkCategory::Vip => {
                    counts.0 += 1;
                    assert_eq!(table.table.groups.len(), 14);
                    204
                }
                BarkCategory::Civilian => {
                    counts.1 += 1;
                    assert_eq!(table.table.groups.len(), 28);
                    240
                }
                BarkCategory::Pc => {
                    counts.2 += 1;
                    assert_eq!(table.table.groups.len(), 32);
                    360
                }
                BarkCategory::Soldier => {
                    counts.3 += 1;
                    assert_eq!(table.table.groups.len(), 78);
                    680
                }
            };
            assert_eq!(raw_bytes.len(), expected_len, "unexpected byte size for {code}");

            // Every non-empty wave entry in actors.res must resolve to an existing file on disk
            for (sit, paths) in table.situations.iter().enumerate() {
                for p in paths {
                    assert!(
                        p.is_file(),
                        "{code} sit {sit}: missing wav {}",
                        p.display()
                    );
                }
            }
        }
        assert_eq!(counts, (7, 8, 9, 10));

        // Verify every non-empty profile.cpf actor code resolves to a bark table
        let prof = Profiles::open_game(&gd).unwrap();
        for p in prof.pcs.iter().chain(&prof.soldiers).chain(&prof.civilians) {
            if !p.code.is_empty() {
                assert!(
                    barks.table(&p.code).is_some(),
                    "profile {} ({}) has code {:?} with no .dat table",
                    p.rhs,
                    p.name_fr,
                    p.code
                );
            }
        }

        // Spot-check pick() and pick_global()
        let rh0 = barks.pick("PCRH", 0).unwrap();
        assert!(rh0.to_string_lossy().ends_with("X_PC_RH_E00_V00.wav"));
        assert!(barks.pick("pcrh", 1).is_some()); // case-insensitive
        assert!(barks.pick("PCST", 21).is_none()); // X_Empty.wav -> None
        assert!(barks.pick("PCRH", 999).is_none());
        assert!(barks.pick("UNKNOWN", 0).is_none());
        assert_eq!(barks.variants("VPGD", 5).len(), 9);
        assert!(barks.pick("VPGD", 5).is_some());
        assert!(barks.pick_global("CVCH", 78).is_some());
        assert!(barks.pick_global("CVCH", 77).is_none());
        assert!(barks.pick_global("VPGD", 106).is_some());
        assert!(barks.pick("SDHL", 77).is_some());
    }
}
