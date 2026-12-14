//! Persistent campaign progression (`campaign.toml` in the platform data directory).
//!
//! Version 2 (round 8) adds the HQ state: chosen / current / previous mission, strategic level,
//! money, the "Select team" flag (+0x57), flag +0x1c0, the band (members, lost members), the next
//! mission team and the campaign values (`SetCampaignValue`). A version 1 file loads with the band
//! rebuilt from the rescue missions it has won ([`Campaign::band_from_history`]).
//!
//! Version 3 adds the strategic state: missions lost (offer state 2), coats of arms (campaign
//! value 3), the active strategic mission, the ambush list, the coat prices, the last defence
//! result and the difficulty.
//!
//! Version 4 adds Sherwood production state (`RHSectorProduction`): per-sector rate, spawn-point
//! count, reserve stock, last turn's output, reserve-full flag, and assigned worker band indices,
//! plus each band member's sub-level experience progress (`0..100`) and carried slot ammunition.
//!
//! Version 6 adds the royal treasures collected (`campaign+0x84`, relic indices in collection
//! order); older files credit the relics of the relic missions already won
//! ([`Campaign::relics_from_history`]).
//!
//! A mission save (`.rhsav`) carries its campaign in the payload (before v37, in a sidecar `<slot>.campaign.toml`
//! via [`save_mission_campaign`]): the original's mission save holds both the campaign as it was when
//! the mission started (`Campaign.bck`) and the live one (`FUN_00511340`).

use crate::campaign::{Campaign, Member, MemberState, PRODUCTION_SECTOR_COUNT, ProductionKind, ProductionSector};
use crate::save::paths::{campaign_path, write_atomic};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

/// Version 5: band members' `exp` are absolute levels seeded from `profile.cpf` (`0x51d480`); older
/// files counted named heroes' trained levels from 0 and are migrated by adding the profile base.
/// Version 6: `relics` (royal treasures, `campaign+0x84`).
pub const CAMPAIGN_VERSION: u32 = 6;

/// Serializable snapshot of [`Campaign`] progression.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CampaignProgress {
    pub version: u32,
    pub done: Vec<String>,
    pub expired: Vec<String>,
    pub offer: Vec<String>,
    pub age: BTreeMap<String, u16>,
    pub failed: BTreeMap<String, u32>,
    pub renown: u32,
    pub rng: u32,
    pub random_appearance: bool,
    // ---- version 2 ----
    pub chosen: Option<String>,
    pub current: Option<String>,
    pub previous: Option<String>,
    pub level: Option<u8>,
    pub money: i32,
    pub prepare: bool,
    pub flag_1c0: bool,
    /// Band members as `profile:health:state:combat:archery` (state `R` ready, `W` wounded).
    pub band: Vec<String>,
    pub lost: Vec<String>,
    pub team: Vec<usize>,
    pub values: BTreeMap<i32, i32>,
    /// The current mission was won ([`Campaign::current_over`]).
    pub current_over: bool,
    /// Recently played missions ([`Campaign::history`]).
    pub history: Vec<String>,
    // ---- version 3 ----
    pub defeated: Vec<String>,
    pub blazons: i32,
    /// Absent in older files (= 0).
    pub clovers: i32,
    pub strategic: Option<String>,
    pub tactical: Vec<String>,
    pub price: BTreeMap<String, u16>,
    /// Last defence settled: `(id, won)`.
    pub defence_result: Option<(String, bool)>,
    pub difficulty: u8,
    // ---- version 4 ----
    /// Sherwood production sectors `0..13` keyed by sector index as
    /// `"rate:spawn_points:stock:last_produced:full:w0,w1,..."`.
    pub production: BTreeMap<usize, String>,
    // ---- version 6 ----
    /// Royal treasures collected: relic indices `0..=6` in collection order.
    pub relics: Vec<u16>,
    // ---- round 44 (no version bump: absent = defaults) ----
    /// Option "Auto-assign camp jobs" (`Campaign::auto_jobs`, default on) **[eng]**.
    pub auto_jobs: bool,
    /// Jobs given out on the last departure from Sherwood, `"band:sector"` **[eng]**.
    pub auto_assigned: Vec<String>,
}

fn fmt_member(m: &Member) -> String {
    let st = match m.state {
        MemberState::Ready => 'R',
        MemberState::Wounded => 'W',
    };
    let mut s = format!(
        "{}:{}:{st}:{}:{}:{}:{}",
        m.profile, m.health, m.exp[0], m.exp[1], m.exp_progress[0], m.exp_progress[1]
    );
    if let Some([a0, a1, a2]) = m.ammo {
        s.push_str(&format!(":{a0}:{a1}:{a2}"));
    }
    s
}

fn parse_member(s: &str) -> Option<Member> {
    let f: Vec<&str> = s.split(':').collect();
    if f.len() < 5 {
        return None;
    }
    let mut m = Member::new(f[0].parse().ok()?);
    m.health = f[1].parse().ok()?;
    m.state = if f[2] == "W" { MemberState::Wounded } else { MemberState::Ready };
    m.exp = [f[3].parse().ok()?, f[4].parse().ok()?];
    if f.len() >= 7 {
        m.exp_progress = [f[5].parse().ok()?, f[6].parse().ok()?];
    }
    if f.len() >= 10 {
        m.ammo = Some([f[7].parse().ok()?, f[8].parse().ok()?, f[9].parse().ok()?]);
    }
    Some(m)
}

fn fmt_sector(sec: &ProductionSector) -> String {
    let workers: Vec<String> = sec.workers.iter().map(|w| w.to_string()).collect();
    let full = u8::from(sec.reserve_full);
    format!("{}:{}:{}:{}:{full}:{}", sec.rate, sec.spawn_points, sec.stock, sec.last_produced, workers.join(","))
}

fn parse_sector(kind: ProductionKind, s: &str, band_len: usize) -> Option<ProductionSector> {
    let f: Vec<&str> = s.split(':').collect();
    if f.len() < 5 {
        return None;
    }
    let mut sec = ProductionSector::new(kind);
    sec.rate = f[0].parse().ok()?;
    sec.spawn_points = f[1].parse().ok()?;
    sec.stock = f[2].parse().ok()?;
    sec.last_produced = f[3].parse().ok()?;
    sec.reserve_full = f[4] == "1" || f[4] == "true";
    if let Some(wstr) = f.get(5)
        && !wstr.is_empty()
    {
        for tok in wstr.split(',') {
            if let Ok(b) = tok.trim().parse::<usize>()
                && b < band_len
                && !sec.workers.contains(&b)
            {
                sec.workers.push(b);
            }
        }
    }
    Some(sec)
}

impl CampaignProgress {
    pub fn from_campaign(c: &Campaign) -> Self {
        let mut done: Vec<String> = c.done.iter().cloned().collect();
        done.sort();
        let mut expired: Vec<String> = c.expired.iter().cloned().collect();
        expired.sort();
        let offer: Vec<String> = c.offer.iter().filter_map(|&i| c.missions.get(i).map(|m| m.id.clone())).collect();
        let age: BTreeMap<String, u16> = c.age.iter().map(|(k, &v)| (k.clone(), v)).collect();
        let failed: BTreeMap<String, u32> = c.failed.iter().map(|(k, &v)| (k.clone(), v)).collect();
        Self {
            version: CAMPAIGN_VERSION,
            done,
            expired,
            offer,
            age,
            failed,
            renown: c.renown,
            rng: c.rng_state(),
            random_appearance: c.random_appearance,
            chosen: c.chosen.clone(),
            current: c.current.clone(),
            previous: c.previous.clone(),
            level: c.level,
            money: c.money,
            prepare: c.prepare,
            flag_1c0: c.flag_1c0,
            band: c.band.iter().map(fmt_member).collect(),
            lost: c.lost.iter().map(fmt_member).collect(),
            team: c.team.clone(),
            values: c.values.clone(),
            current_over: c.current_over,
            history: c.history.clone(),
            defeated: {
                let mut v: Vec<String> = c.defeated.iter().cloned().collect();
                v.sort();
                v
            },
            blazons: c.blazons,
            clovers: c.clovers,
            strategic: c.strategic.clone(),
            tactical: c.tactical.iter().filter_map(|&i| c.missions.get(i).map(|m| m.id.clone())).collect(),
            price: c.price.iter().map(|(k, &v)| (k.clone(), v)).collect(),
            defence_result: c.defence_result.clone(),
            difficulty: c.difficulty,
            production: c.production.iter().enumerate().map(|(i, s)| (i, fmt_sector(s))).collect(),
            relics: c.relics.clone(),
            auto_jobs: c.auto_jobs,
            auto_assigned: c.auto_assigned.iter().map(|&(b, k)| format!("{b}:{}", k.index())).collect(),
        }
    }

    pub fn apply_to(&self, c: &mut Campaign) {
        c.done = self.done.iter().cloned().collect();
        c.expired = self.expired.iter().cloned().collect();
        c.age = self.age.iter().map(|(k, &v)| (k.clone(), v)).collect();
        c.failed = self.failed.iter().map(|(k, &v)| (k.clone(), v)).collect();
        c.renown = self.renown;
        c.set_rng_state(self.rng);
        c.random_appearance = self.random_appearance;
        c.offer = self
            .offer
            .iter()
            .filter_map(|id| c.missions.iter().position(|m| &m.id == id))
            .collect();
        if self.version >= 2 {
            c.chosen = self.chosen.clone();
            c.current = self.current.clone();
            c.previous = self.previous.clone();
            c.level = self.level;
            c.money = self.money.max(0);
            c.prepare = self.prepare;
            c.flag_1c0 = self.flag_1c0;
            let band: Vec<Member> = self.band.iter().filter_map(|s| parse_member(s)).collect();
            if !band.is_empty() {
                c.band = band;
            }
            c.lost = self.lost.iter().filter_map(|s| parse_member(s)).collect();
            if self.version < 5 {
                // Named heroes joined at `[0, 0]` before version 5; Merry Men got absolute levels
                // from #241, so only heroes take the profile base **[eng]**.
                let base: Vec<[i32; 2]> = c.band.iter().chain(&c.lost).map(|m| c.base_experience(m.profile)).collect();
                for (m, b) in c.band.iter_mut().chain(c.lost.iter_mut()).zip(base) {
                    if m.is_hero() {
                        m.exp = [(m.exp[0] + b[0]).min(100), (m.exp[1] + b[1]).min(100)];
                    }
                }
            }
            c.team.clear();
            for &b in &self.team {
                if b < c.band.len() && !c.team.contains(&b) {
                    c.team.push(b);
                }
            }
            c.values = self.values.clone();
            c.current_over = self.current_over;
            c.history = self.history.clone();
            if self.version >= 3 {
                c.defeated = self.defeated.iter().cloned().collect();
                c.blazons = self.blazons;
                c.clovers = self.clovers;
                c.strategic = self.strategic.clone();
                c.tactical = self.tactical.iter().filter_map(|id| c.missions.iter().position(|m| &m.id == id)).collect();
                c.price = self.price.iter().map(|(k, &v)| (k.clone(), v)).collect();
                c.defence_result = self.defence_result.clone();
                c.difficulty = self.difficulty;
                if self.version >= 4 {
                    c.production = ProductionKind::ALL.map(ProductionSector::new);
                    let band_len = c.band.len();
                    for (&idx, raw) in &self.production {
                        if let Some(kind) = ProductionKind::from_index(idx)
                            && let Some(sec) = parse_sector(kind, raw, band_len)
                        {
                            c.production[idx] = sec;
                        }
                    }
                }
            }
        } else {
            // Migration from version 1: no HQ state was kept; the band follows the rescues won.
            c.band_from_history();
        }
        c.auto_jobs = self.auto_jobs;
        c.auto_assigned = self
            .auto_assigned
            .iter()
            .filter_map(|t| {
                let (b, k) = t.split_once(':')?;
                let b: usize = b.parse().ok()?;
                let k = ProductionKind::from_index(k.parse().ok()?)?;
                (b < c.band.len()).then_some((b, k))
            })
            .collect();
        c.relics = if self.version >= 6 { self.relics.clone() } else { Vec::new() };
        if self.version < 6 {
            c.relics_from_history();
        }
        // Version 2 keeps the offer as it was (it may be empty: the only offered mission was picked);
        // rebuilding it here would re-offer the current mission and roll the random appearance again.
        if self.version < 2 && c.offer.is_empty() && !c.won() {
            c.refresh();
        }
    }
}

pub fn encode_campaign(p: &CampaignProgress) -> String {
    let mut out = String::new();
    out.push_str("# robinhood-rs campaign progress\n");
    out.push_str(&format!("version = {}\n", p.version.max(CAMPAIGN_VERSION)));
    out.push_str(&format!("renown = {}\n", p.renown));
    out.push_str(&format!("rng = {}\n", p.rng));
    out.push_str(&format!("random_appearance = {}\n", p.random_appearance));
    out.push_str(&format!("done = {}\n", fmt_str_list(&p.done)));
    out.push_str(&format!("expired = {}\n", fmt_str_list(&p.expired)));
    out.push_str(&format!("offer = {}\n", fmt_str_list(&p.offer)));
    for (k, v) in [("chosen", &p.chosen), ("current", &p.current), ("previous", &p.previous)] {
        if let Some(v) = v {
            out.push_str(&format!("{k} = {}\n", quote_str(v)));
        }
    }
    if let Some(l) = p.level {
        out.push_str(&format!("level = {l}\n"));
    }
    out.push_str(&format!("money = {}\n", p.money));
    out.push_str(&format!("prepare = {}\n", p.prepare));
    out.push_str(&format!("flag_1c0 = {}\n", p.flag_1c0));
    out.push_str(&format!("current_over = {}\n", p.current_over));
    out.push_str(&format!("history = {}\n", fmt_str_list(&p.history)));
    out.push_str(&format!("band = {}\n", fmt_str_list(&p.band)));
    out.push_str(&format!("lost = {}\n", fmt_str_list(&p.lost)));
    let team: Vec<String> = p.team.iter().map(|b| b.to_string()).collect();
    out.push_str(&format!("team = [{}]\n", team.join(", ")));
    out.push_str(&format!("defeated = {}\n", fmt_str_list(&p.defeated)));
    out.push_str(&format!("blazons = {}\n", p.blazons));
    out.push_str(&format!("clovers = {}\n", p.clovers));
    if let Some(s) = &p.strategic {
        out.push_str(&format!("strategic = {}\n", quote_str(s)));
    }
    out.push_str(&format!("tactical = {}\n", fmt_str_list(&p.tactical)));
    if let Some((id, won)) = &p.defence_result {
        out.push_str(&format!("defence_result = [{}, {}]\n", quote_str(id), quote_str(if *won { "won" } else { "lost" })));
    }
    out.push_str(&format!("difficulty = {}\n", p.difficulty));
    let relics: Vec<String> = p.relics.iter().map(|r| r.to_string()).collect();
    out.push_str(&format!("relics = [{}]\n", relics.join(", ")));
    out.push_str(&format!("auto_jobs = {}\n", p.auto_jobs));
    out.push_str(&format!("auto_assigned = {}\n", fmt_str_list(&p.auto_assigned)));
    out.push_str("\n[age]\n");
    for (k, v) in &p.age {
        out.push_str(&format!("{} = {}\n", quote_str(k), v));
    }
    out.push_str("\n[failed]\n");
    for (k, v) in &p.failed {
        out.push_str(&format!("{} = {}\n", quote_str(k), v));
    }
    out.push_str("\n[values]\n");
    for (k, v) in &p.values {
        out.push_str(&format!("{k} = {v}\n"));
    }
    out.push_str("\n[price]\n");
    for (k, v) in &p.price {
        out.push_str(&format!("{} = {}\n", quote_str(k), v));
    }
    out.push_str("\n[production]\n");
    for (k, v) in &p.production {
        out.push_str(&format!("{k} = {}\n", quote_str(v)));
    }
    out
}

pub fn decode_campaign(text: &str) -> Result<CampaignProgress> {
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Section {
        Root,
        Age,
        Failed,
        Values,
        Price,
        Production,
    }
    let mut out = CampaignProgress {
        version: 1,
        random_appearance: true,
        auto_jobs: true,
        ..Default::default()
    };
    let mut sec = Section::Root;
    for (line_no, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].trim();
            sec = match name {
                "age" => Section::Age,
                "failed" => Section::Failed,
                "values" => Section::Values,
                "price" => Section::Price,
                "production" => Section::Production,
                _ => Section::Root,
            };
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            bail!("campaign line {}: expected key = value", line_no + 1);
        };
        let key = unquote_str(k.trim());
        let val = v.trim();
        match sec {
            Section::Age => {
                let n: u16 = val.parse().with_context(|| format!("campaign line {}: invalid age", line_no + 1))?;
                out.age.insert(key, n);
            }
            Section::Failed => {
                let n: u32 = val.parse().with_context(|| format!("campaign line {}: invalid failed count", line_no + 1))?;
                out.failed.insert(key, n);
            }
            Section::Values => {
                let k: i32 = key.parse().with_context(|| format!("campaign line {}: invalid value key", line_no + 1))?;
                let n: i32 = val.parse().with_context(|| format!("campaign line {}: invalid value", line_no + 1))?;
                out.values.insert(k, n);
            }
            Section::Price => {
                let n: u16 = val.parse().with_context(|| format!("campaign line {}: invalid price", line_no + 1))?;
                out.price.insert(key, n);
            }
            Section::Production => {
                let idx: usize = key.parse().with_context(|| format!("campaign line {}: invalid production sector", line_no + 1))?;
                if idx < PRODUCTION_SECTOR_COUNT {
                    out.production.insert(idx, unquote_str(val));
                }
            }
            Section::Root => match key.as_str() {
                "version" => {
                    let ver: u32 = val.parse().with_context(|| format!("campaign line {}: invalid version", line_no + 1))?;
                    if ver > CAMPAIGN_VERSION {
                        bail!("unsupported campaign version {ver}");
                    }
                    out.version = ver;
                }
                "renown" => out.renown = val.parse().with_context(|| format!("campaign line {}: invalid renown", line_no + 1))?,
                "rng" => out.rng = val.parse().with_context(|| format!("campaign line {}: invalid rng", line_no + 1))?,
                "random_appearance" => {
                    out.random_appearance = val.parse().with_context(|| format!("campaign line {}: invalid bool", line_no + 1))?
                }
                "done" => out.done = parse_str_list(val, line_no + 1)?,
                "expired" => out.expired = parse_str_list(val, line_no + 1)?,
                "offer" => out.offer = parse_str_list(val, line_no + 1)?,
                "chosen" => out.chosen = Some(unquote_str(val)),
                "current" => out.current = Some(unquote_str(val)),
                "previous" => out.previous = Some(unquote_str(val)),
                "level" => out.level = Some(val.parse().with_context(|| format!("campaign line {}: invalid level", line_no + 1))?),
                "money" => out.money = val.parse().with_context(|| format!("campaign line {}: invalid money", line_no + 1))?,
                "prepare" => out.prepare = val.parse().with_context(|| format!("campaign line {}: invalid bool", line_no + 1))?,
                "flag_1c0" => out.flag_1c0 = val.parse().with_context(|| format!("campaign line {}: invalid bool", line_no + 1))?,
                "history" => out.history = parse_str_list(val, line_no + 1)?,
                "current_over" => out.current_over = val.parse().with_context(|| format!("campaign line {}: invalid bool", line_no + 1))?,
                "band" => out.band = parse_str_list(val, line_no + 1)?,
                "lost" => out.lost = parse_str_list(val, line_no + 1)?,
                "defeated" => out.defeated = parse_str_list(val, line_no + 1)?,
                "clovers" => out.clovers = val.parse().with_context(|| format!("campaign line {}: invalid clovers", line_no + 1))?,
                "blazons" => out.blazons = val.parse().with_context(|| format!("campaign line {}: invalid blazons", line_no + 1))?,
                "strategic" => out.strategic = Some(unquote_str(val)),
                "tactical" => out.tactical = parse_str_list(val, line_no + 1)?,
                "defence_result" => {
                    if let [id, r] = parse_str_list(val, line_no + 1)?.as_slice() {
                        out.defence_result = Some((id.clone(), r == "won"));
                    }
                }
                "auto_jobs" => out.auto_jobs = val.trim() != "false",
                "auto_assigned" => out.auto_assigned = parse_str_list(val, line_no + 1)?,
                "relics" => {
                    out.relics = parse_str_list(val, line_no + 1)?
                        .iter()
                        .map(|t| t.parse())
                        .collect::<Result<_, _>>()
                        .with_context(|| format!("campaign line {}: invalid relics", line_no + 1))?
                }
                "difficulty" => out.difficulty = val.parse().with_context(|| format!("campaign line {}: invalid difficulty", line_no + 1))?,
                "team" => {
                    out.team = parse_str_list(val, line_no + 1)?
                        .iter()
                        .map(|t| t.parse())
                        .collect::<Result<_, _>>()
                        .with_context(|| format!("campaign line {}: invalid team", line_no + 1))?
                }
                _ => {}
            },
        }
    }
    Ok(out)
}

fn quote_str(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn unquote_str(s: &str) -> String {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        inner.replace("\\\"", "\"").replace("\\\\", "\\")
    } else {
        t.to_string()
    }
}

fn fmt_str_list(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| quote_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

fn parse_str_list(val: &str, line: usize) -> Result<Vec<String>> {
    let inner = val
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .with_context(|| format!("campaign line {line}: expected [...] list"))?
        .trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut esc = false;
    for ch in inner.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            esc = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch == ',' && !in_quotes {
            let trimmed = cur.trim();
            if !trimmed.is_empty() {
                items.push(trimmed.to_string());
            }
            cur.clear();
            continue;
        }
        cur.push(ch);
    }
    let trimmed = cur.trim();
    if !trimmed.is_empty() {
        items.push(trimmed.to_string());
    }
    Ok(items)
}

fn strip_comment(raw: &str) -> &str {
    let mut in_quotes = false;
    let mut esc = false;
    for (idx, ch) in raw.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            esc = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == '#' && !in_quotes {
            return &raw[..idx];
        }
    }
    raw
}

pub fn load_campaign_from(path: &Path) -> Result<CampaignProgress> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    decode_campaign(&text)
}

pub fn save_campaign_to(path: &Path, c: &Campaign) -> Result<()> {
    let p = CampaignProgress::from_campaign(c);
    write_atomic(path, encode_campaign(&p).as_bytes()).with_context(|| format!("writing {}", path.display()))
}

pub fn load_campaign_progress() -> Option<CampaignProgress> {
    let path = campaign_path()?;
    if !path.exists() {
        return None;
    }
    match load_campaign_from(&path) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("warning: campaign save ({}): {e:#}", path.display());
            None
        }
    }
}

pub fn save_campaign_progress(c: &Campaign) -> Result<()> {
    let path = campaign_path().context("cannot determine data directory")?;
    save_campaign_to(&path, c)
}

pub fn delete_campaign_progress() -> Result<()> {
    let Some(path) = campaign_path() else { return Ok(()) };
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    Ok(())
}

/// Campaign state carried by a mission save (embedded or legacy sidecar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionCampaign {
    /// `.rhm` stem of the saved mission.
    pub mission: String,
    /// The campaign when the mission started (`Campaign.bck`, restored on defeat / restart).
    pub start: Option<CampaignProgress>,
    /// The campaign at the time of the save.
    pub live: CampaignProgress,
}

const START_MARK: &str = "#--- campaign at mission start ---";
const LIVE_MARK: &str = "#--- campaign now ---";

/// Sidecar path of a mission save: `<slot>.campaign.toml`.
pub fn mission_campaign_path(slot: &Path) -> std::path::PathBuf {
    let mut name = slot.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".campaign.toml");
    slot.with_file_name(name)
}

pub fn encode_mission_campaign(m: &MissionCampaign) -> String {
    let mut out = format!("# robinhood-rs mission save campaign\nmission = {}\n", quote_str(&m.mission));
    if let Some(start) = &m.start {
        out.push_str(&format!("{START_MARK}\n{}", encode_campaign(start)));
    }
    out.push_str(&format!("{LIVE_MARK}\n{}", encode_campaign(&m.live)));
    out
}

pub fn decode_mission_campaign(text: &str) -> Result<MissionCampaign> {
    let (head, live) = text.split_once(LIVE_MARK).context("mission campaign: no live campaign")?;
    let (head, start) = match head.split_once(START_MARK) {
        Some((h, s)) => (h, Some(decode_campaign(s)?)),
        None => (head, None),
    };
    let mission = head
        .lines()
        .filter_map(|l| strip_comment(l).split_once('='))
        .find(|(k, _)| k.trim() == "mission")
        .map(|(_, v)| unquote_str(v))
        .context("mission campaign: no mission name")?;
    Ok(MissionCampaign { mission, start, live: decode_campaign(live)? })
}

/// Write the campaign sidecar of mission save `slot`.
pub fn save_mission_campaign(slot: &Path, m: &MissionCampaign) -> Result<()> {
    let path = mission_campaign_path(slot);
    write_atomic(&path, encode_mission_campaign(m).as_bytes()).with_context(|| format!("writing {}", path.display()))
}

/// Read the campaign sidecar of mission save `slot` (`None` when the save has none).
pub fn load_mission_campaign(slot: &Path) -> Result<Option<MissionCampaign>> {
    let path = mission_campaign_path(slot);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    decode_mission_campaign(&text).map(Some)
}

/// Remove the campaign sidecar of mission save `slot` (a save outside the campaign has none).
pub fn delete_mission_campaign(slot: &Path) -> Result<()> {
    let path = mission_campaign_path(slot);
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign::{Member, MemberState, ProductionKind};
    use crate::gamedata::test_game_data;

    /// Round 44: the "Auto-assign camp jobs" option and the last departure's jobs are kept; a file
    /// without them (any older save) reads as option on, no jobs.
    #[test]
    fn auto_camp_jobs_round_trip_and_default_on() {
        let mut c = Campaign::new(Vec::new(), 3);
        c.band.push(Member::new(7));
        c.auto_jobs = false;
        c.auto_assigned = vec![(1, ProductionKind::Healing), (0, ProductionKind::Arrows)];
        let text = encode_campaign(&CampaignProgress::from_campaign(&c));
        assert!(text.contains("auto_jobs = false"), "{text}");
        let mut back = Campaign::new(Vec::new(), 3);
        decode_campaign(&text).unwrap().apply_to(&mut back);
        assert!(!back.auto_jobs);
        assert_eq!(back.auto_assigned, c.auto_assigned);
        let old: String = text.lines().filter(|l| !l.starts_with("auto_")).map(|l| format!("{l}\n")).collect();
        let mut back = Campaign::new(Vec::new(), 3);
        decode_campaign(&old).unwrap().apply_to(&mut back);
        assert!(back.auto_jobs && back.auto_assigned.is_empty());
    }

    #[test]
    fn campaign_v4_production_round_trips_and_v3_migrates() {
        let Some(gd) = test_game_data() else { return };
        let mut c = Campaign::load(&gd, 17).unwrap();
        c.band.push(Member::new(7)); // MerryManA (bow-capable)
        c.band.push(Member::new(8)); // MerryManB
        c.band[0].ammo = Some([9, 0, 4]);
        c.band[1].exp = [15, 22];
        c.band[1].exp_progress = [40, 75];
        c.band[2].health = 60;
        c.band[2].state = MemberState::Wounded;
        assert!(c.assign_production(1, Some(ProductionKind::Arrows)));
        assert!(c.assign_production(2, Some(ProductionKind::Healing)));
        c.production[ProductionKind::Arrows.index()].stock = 18;
        c.production[ProductionKind::Arrows.index()].last_produced = 6;
        c.production[ProductionKind::Arrows.index()].reserve_full = false;
        c.production[ProductionKind::Nets.index()].stock = 15;
        c.production[ProductionKind::Nets.index()].reserve_full = true;
        c.relics = vec![1, 0, 1];

        let encoded = encode_campaign(&CampaignProgress::from_campaign(&c));
        assert!(encoded.contains("version = 6"));
        assert!(encoded.contains("[production]"));
        assert!(encoded.contains("relics = [1, 0, 1]"));
        let decoded = decode_campaign(&encoded).unwrap();
        assert_eq!(decoded.version, 6);

        let mut back = Campaign::load(&gd, 99).unwrap();
        decoded.apply_to(&mut back);
        assert_eq!(back.band, c.band);
        assert_eq!(back.production, c.production);
        // Collection order and duplicates are kept (`campaign+0x84` is a plain vector).
        assert_eq!(back.relics, [1, 0, 1]);

        // Before version 6 the relics of the relic missions already won are credited.
        let s05 = back.by_file("S05_Yrk_EC").map(|m| m.id.clone()).unwrap();
        let mut v5 = CampaignProgress::from_campaign(&back);
        v5.version = 5;
        v5.relics.clear();
        v5.done = vec![s05];
        let mut old = Campaign::load(&gd, 99).unwrap();
        decode_campaign(&encode_campaign(&v5).replace("version = 6", "version = 5")).unwrap().apply_to(&mut old);
        assert_eq!(old.relics, [0]);

        // A version 3 file (5-field band entries, no [production] section) migrates cleanly.
        let v3 = "version = 3\nrenown = 1\nrng = 55\nrandom_appearance = true\n\
                  done = [\"HA\"]\nexpired = []\noffer = [\"SA\"]\n\
                  band = [\"0:100:R:12:34\", \"7:80:W:5:0\"]\nlost = []\nteam = [0]\n\
                  defeated = []\nblazons = 0\nclovers = 2\ntactical = []\ndifficulty = 1\n\
                  [age]\n[failed]\n[values]\n[price]\n";
        let p3 = decode_campaign(v3).unwrap();
        assert_eq!(p3.version, 3);
        let mut migrated = Campaign::load(&gd, 1).unwrap();
        p3.apply_to(&mut migrated);
        assert_eq!(migrated.band.len(), 2);
        // Robin's v3 levels count from 0: the profile base (combat 20, archery 100) is added.
        assert_eq!(migrated.band[0].exp, [32, 100]);
        // A Merry Man's levels were absolute (#241) and stay.
        assert_eq!(migrated.band[1].exp, [5, 0]);
        assert_eq!(migrated.band[0].exp_progress, [0, 0]);
        assert_eq!(migrated.band[0].ammo, None);
        assert_eq!(migrated.band[1].health, 80);
        assert_eq!(migrated.band[1].state, MemberState::Wounded);
        assert!(migrated.production.iter().all(|s| s.stock == 0 && s.workers.is_empty()));
    }
}
