//! Persistent campaign progression (`campaign.toml` in the platform data directory).

use crate::campaign::Campaign;
use crate::save::paths::{campaign_path, write_atomic};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

pub const CAMPAIGN_VERSION: u32 = 1;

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
        if c.offer.is_empty() && !c.won() {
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
    out.push_str("\n[age]\n");
    for (k, v) in &p.age {
        out.push_str(&format!("{} = {}\n", quote_str(k), v));
    }
    out.push_str("\n[failed]\n");
    for (k, v) in &p.failed {
        out.push_str(&format!("{} = {}\n", quote_str(k), v));
    }
    out
}

pub fn decode_campaign(text: &str) -> Result<CampaignProgress> {
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Section {
        Root,
        Age,
        Failed,
    }
    let mut out = CampaignProgress {
        version: CAMPAIGN_VERSION,
        random_appearance: true,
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
