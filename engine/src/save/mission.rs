//! Full mission state serialization and restoration (versioned `.rhsav` files).

use crate::actions::Order;
use crate::ai::rail::Cmd;
use crate::ai::{AiEvent, Npc as AiNpc, Role};
use crate::nav::PathPoint;
use crate::orders::Mover;
use crate::save::campaign::{MissionCampaign, encode_mission_campaign, decode_mission_campaign};
use crate::save::codec::{BinReader, BinWriter, crc32};
use crate::save::paths::{SaveSlot, slot_path, write_atomic};
use crate::script::ScriptRuntime;
use crate::script::host::{Message, Outcome, SoundEvent, UiEvent, WorldOp};
use crate::script::world::{AnimMode, AnimState, Arrival, Entity, Gate, Movement, Objective, PatchState};
use crate::ui::Difficulty;
use crate::world::{BonusEvent, ScrollEvent, TargetEvent, TargetInteractKind};
use anyhow::{Context, Result, bail};
use flate2::{Compression, Decompress, FlushDecompress, Status};
use flate2::write::ZlibEncoder;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// v32 lacks the nested AI and projectile state introduced in v33.
pub const MIN_SAVE_VERSION: u16 = 33;
pub const SAVE_MAGIC: &[u8; 6] = b"RHSAV\0";
/// v17: shield state `cover` flag (order 319, `actions::shield`).
/// v18: soldier shield lines and archer cover (`ai::phalanx`).
/// v19: wasp headings (`actions::items::Wasp::vel`).
/// v20: script `ActionChange` last action id per entity (`ScriptRuntime` private state).
/// v21: `SetAIState` 7 holds (`Ai::script_hold`) and the `Finalize` flag (`ScriptRuntime`).
/// v22: the victory "leave now?" gate (`EngineHost::victory`, `game+0x4a50/+0x4a51`).
/// v23: Game.exe noise type on each pending noise stimulus (`Stimuli::noises`, `noise_type`).
/// v24: one hidden interior node per building (`NavMesh::add_interior`): saved nav area / link
/// indices of older saves point elsewhere.
/// v25: archers on their shooting paths (`ai::archery`); `Npc::noise` dropped.
/// v26: trajectory of each arrow in flight (`actions::flight::Flight`).
/// v27: queue flag of a script's AI lock (`Entity::ai_lock_queues`) and what held NPCs saw (`Ai::queued_views`).
/// v28: lock being picked (`climb::Pick`), seek steps inside houses (`ai::SeekStep::house`).
/// v29: thrown items' flight, bouncing nets / nests, soldiers' arrows (round 46).
/// v30: noise heights (`actions::Noise::z`, `Heard::z`, `WorldOp::Noise` area/layer, temp location layer).
/// v31: who pulls a net away and its slide (`items::NetItem::taker` / `slide`), `Order::Finish`, and the
/// hero effects `Finish` / `PickUp` (round 48).
/// v32: full queued script-held AI event FIFO (`Ai::queued_events` replacing `queued_views`: views, noises, apples, bodies, comrade calls).
/// v33: guards' attention ranks (`Ai::attention`), queued shots (`ai::QueuedEvent::Shot`), the launch point
/// of arrows (`Projectile::origin`) and pending arrow hits (`Stimuli::arrow_hits`).
/// v34: header CRC32 after difficulty. The compressed payload is unchanged.
/// v35: patrol groups (`Ai::patrols`), relayed marks of queued events (`ai::Queued::relayed`) and the
/// stride factor of a move (`orders::Mover::speed`).
/// v36: tick a hero last aimed his walk at a target (`actions::Approaching::aimed_tick`) and archers
/// bent over a parapet (`actions::Npc::bent`).
/// v37: optional MissionCampaign text before the team, covered by the payload CRC.
/// v38: sword opponents (`Ai::fights`).
/// v39: bodies a man has looked at (`Ai::examined`).
pub const SAVE_VERSION: u16 = 39;

/// Lightweight metadata stored in the uncompressed save header for slot listings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveHeader {
    pub version: u16,
    pub mission_name: String,
    pub mission_title: String,
    pub timestamp_secs: u64,
    pub sim_tick: u64,
    pub in_campaign: bool,
    pub difficulty: Difficulty,
}

/// Slot status returned by [`list_slots`].
#[derive(Debug, Clone)]
pub struct SaveSlotInfo {
    pub slot: SaveSlot,
    pub header: Option<SaveHeader>,
    pub error: Option<String>,
}

impl SaveSlotInfo {
    pub fn occupied(&self) -> bool {
        self.header.is_some() || self.error.is_some()
    }
}

/// Window/session state outside [`crate::scene::Scene`] and [`ScriptRuntime`].
#[derive(Debug, Clone, PartialEq)]
pub struct SessionState {
    pub time_bits: u64,
    pub sim_tick: u64,
    pub cam_x: f32,
    pub cam_y: f32,
    pub cam_zoom: f32,
    pub selected_heroes: Vec<usize>,
    pub armed: Option<Order>,
    pub script_focus: Option<(f32, f32)>,
    pub show_minimap: bool,
    pub show_objectives: bool,
    pub show_enemy_fov: bool,
    pub minimap_reveal: crate::ui::hud::MinimapReveal,
    pub music_track: Option<String>,
    pub music_pos_secs: f64,
    /// Every hero's three QuickAction slots, plan mode and running sequences (v13).
    pub quick_actions: crate::actions::quick::QuickActions,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            time_bits: 0,
            sim_tick: 0,
            cam_x: 0.0,
            cam_y: 0.0,
            cam_zoom: 1.0,
            selected_heroes: Vec::new(),
            armed: None,
            script_focus: None,
            show_minimap: true,
            show_objectives: true,
            show_enemy_fov: false,
            minimap_reveal: crate::ui::hud::MinimapReveal::default(),
            music_track: None,
            music_pos_secs: 0.0,
            quick_actions: Default::default(),
        }
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Format Unix UTC seconds as `YYYY-MM-DD HH:MM`.
pub fn format_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    // Howard Hinnant's civil_from_days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}")
}

/// Encode the full mission state into versioned `.rhsav` bytes (default SCOT heroes).
pub fn encode_mission_save(
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
) -> Result<Vec<u8>> {
    encode_mission_save_with_team(header, session, scene, script, &[])
}

/// Encode the full mission state into versioned `.rhsav` bytes, recording the deployed hero `.rhs`
/// stem list (`team`, empty when loaded with default SCOT heroes) inside the CRC-verified payload.
pub fn encode_mission_save_with_team(
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
) -> Result<Vec<u8>> {
    encode_with(BinWriter::new(), SAVE_VERSION, header, session, scene, script, team, None)
}

/// A save as version `version` wrote it, for the compatibility tests.
#[cfg(test)]
pub(crate) fn encode_old_save(version: u16, header: &SaveHeader, session: &SessionState, scene: &crate::scene::Scene, script: Option<&ScriptRuntime>) -> Result<Vec<u8>> {
    encode_with(BinWriter::with_layout(version), version, header, session, scene, script, &[], None)
}

fn encode_with(
    mut pw: BinWriter,
    version: u16,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
    campaign: Option<&MissionCampaign>,
) -> Result<Vec<u8>> {
    pw.since(37, |w| w.opt(campaign, |w, c| w.str(&encode_mission_campaign(c))));
    pw.vec(team, |w, s| w.str(s));
    write_session(&mut pw, session);
    write_scene(&mut pw, scene);
    pw.opt(script.as_ref(), |w, rt| write_script(w, rt));
    let payload = pw.into_bytes();
    let checksum = crc32(&payload);

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&payload)?;
    let compressed = enc.finish()?;

    let mut fw = BinWriter::new();
    fw.raw(SAVE_MAGIC);
    fw.u16(version);
    fw.str(&header.mission_name);
    fw.str(&header.mission_title);
    fw.u64(header.timestamp_secs);
    fw.u64(header.sim_tick);
    fw.bool(header.in_campaign);
    fw.u8(match header.difficulty {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    });
    if version >= 34 {
        fw.u32(crc32(fw.as_bytes()));
    }
    fw.u32(payload.len() as u32);
    fw.u32(checksum);
    fw.u32(compressed.len() as u32);
    fw.raw(&compressed);
    Ok(fw.into_bytes())
}

/// Read only the save header from `.rhsav` bytes (no decompression).
pub fn decode_save_header(bytes: &[u8]) -> Result<SaveHeader> {
    read_header(bytes).map(|(header, _)| header)
}

fn read_header(bytes: &[u8]) -> Result<(SaveHeader, BinReader<'_>)> {
    let mut r = BinReader::new(bytes);
    let magic = r.bytes(SAVE_MAGIC.len())?;
    if magic != SAVE_MAGIC {
        bail!("not an RHSAV file");
    }
    let version = r.read_version()?;
    if version < MIN_SAVE_VERSION {
        bail!("Save v{version} is too old (minimum v{MIN_SAVE_VERSION})");
    }
    if version > SAVE_VERSION {
        bail!("Save v{version} is too new (maximum v{SAVE_VERSION})");
    }
    let mission_name = r.str()?;
    let mission_title = r.str()?;
    let timestamp_secs = r.u64()?;
    let sim_tick = r.u64()?;
    let in_campaign = r.bool()?;
    let difficulty = match r.u8()? {
        0 => Difficulty::Easy,
        1 => Difficulty::Medium,
        2 => Difficulty::Hard,
        d => bail!("unknown difficulty tag {d}"),
    };
    let header_len = bytes.len() - r.remaining();
    // v33 has only the payload checksum.
    if let Some(expected) = r.since(34, BinReader::u32)?
        && expected != crc32(&bytes[..header_len])
    {
        bail!("save header CRC32 mismatch");
    }
    let header = SaveHeader {
        version,
        mission_name,
        mission_title,
        timestamp_secs,
        sim_tick,
        in_campaign,
        difficulty,
    };
    Ok((header, r))
}

/// Decoded save payload ready to restore onto a freshly loaded `Scene` and `Option<ScriptRuntime>`.
pub struct DecodedSave {
    pub header: SaveHeader,
    /// Deployed hero `.rhs` stems passed to `Scene::load_with_team` (empty = default SCOT heroes).
    pub team: Vec<String>,
    pub campaign: Option<MissionCampaign>,
    state_offset: usize,
    payload: Vec<u8>,
}

/// Decode and CRC-verify a `.rhsav` byte buffer.
pub fn decode_mission_save(bytes: &[u8]) -> Result<DecodedSave> {
    let (header, mut r) = read_header(bytes)?;
    let raw_len = r.u32()? as usize;
    let expected_crc = r.u32()?;
    let comp_len = r.u32()? as usize;
    if raw_len > 64 * 1024 * 1024 {
        bail!("save payload too large ({raw_len} bytes)");
    }
    let comp = r.bytes(comp_len)?;
    if r.remaining() != 0 {
        bail!("trailing bytes after compressed save");
    }
    // Require the zlib trailer even if a truncated stream yielded all raw bytes.
    let mut dec = Decompress::new(true);
    let mut payload = Vec::with_capacity(raw_len + 1);
    let status = dec.decompress_vec(comp, &mut payload, FlushDecompress::Finish)
        .context("decompressing save payload")?;
    if status != Status::StreamEnd || dec.total_in() != comp_len as u64 || payload.len() != raw_len {
        bail!("incomplete save stream or payload length mismatch");
    }
    let actual_crc = crc32(&payload);
    if actual_crc != expected_crc {
        bail!("save CRC32 mismatch ({actual_crc:#010x} != {expected_crc:#010x})");
    }
    let mut pr = BinReader::for_version(&payload, header.version);
    let campaign = pr.since(37, |r| r.opt(|r| decode_mission_campaign(&r.str()?)))?.flatten();
    if let Some(c) = &campaign
        && (!header.in_campaign || !c.mission.eq_ignore_ascii_case(&header.mission_name))
    {
        bail!("campaign does not match mission header");
    }
    let team = pr.vec(|r| r.str())?;
    let state_offset = payload.len() - pr.remaining();
    Ok(DecodedSave { header, team, campaign, state_offset, payload })
}

impl DecodedSave {
    /// Deployed team slice for `Scene::load_with_team` (`None` when loaded with default SCOT heroes).
    pub fn team_for_load(&self) -> Option<&[String]> {
        (!self.team.is_empty()).then_some(self.team.as_slice())
    }

    /// Apply the decoded save onto a freshly loaded `scene` and `script` for `header.mission_name`.
    /// Discard these fresh objects on error. Only install the session after success.
    pub fn restore(
        &self,
        scene: &mut crate::scene::Scene,
        script: Option<&mut ScriptRuntime>,
    ) -> Result<SessionState> {
        if !scene.mission_name.eq_ignore_ascii_case(&self.header.mission_name) {
            bail!(
                "save is for mission {:?}, but loaded scene is {:?}",
                self.header.mission_name,
                scene.mission_name
            );
        }
        let mut r = BinReader::for_version(&self.payload[self.state_offset..], self.header.version);
        let session = read_session(&mut r)?;
        read_scene(&mut r, scene)?;
        let has_script = r.bool()?;
        match (has_script, script) {
            (true, Some(rt)) => {
                read_script(&mut r, rt)?;
                // The scene's copy of who is revealed decides what the first step's guards see.
                for e in &rt.host.world.entities {
                    if let Some(si) = e.sprite {
                        scene.set_blipped(si, e.blipped);
                    }
                }
            }
            (true, None) => bail!("save has script VM state, but ScriptRuntime was not loaded"),
            (false, Some(_)) => {}
            (false, None) => {}
        }
        if r.remaining() != 0 {
            bail!("trailing {} bytes in save payload", r.remaining());
        }
        Ok(session)
    }
}

pub fn save_mission_to(
    path: &Path,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
) -> Result<()> {
    save_mission_to_with_team(path, header, session, scene, script, &[])
}

pub fn save_mission_to_with_team(
    path: &Path,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
) -> Result<()> {
    save_snapshot(path, header, session, scene, script, team, None)
}

pub fn save_snapshot(
    path: &Path,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
    campaign: Option<&MissionCampaign>,
) -> Result<()> {
    let bytes = encode_with(BinWriter::new(), SAVE_VERSION, header, session, scene, script, team, campaign)?;
    write_atomic(path, &bytes).with_context(|| format!("writing {}", path.display()))
}

pub fn load_mission_from(path: &Path) -> Result<DecodedSave> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut save = decode_mission_save(&bytes)?;
    // Never consult a stale sidecar once a slot has been upgraded.
    if save.header.version < 37 && save.header.in_campaign {
        match crate::save::campaign::load_mission_campaign(path) {
            Ok(c) => save.campaign = c.filter(|c| c.mission.eq_ignore_ascii_case(&save.header.mission_name)),
            Err(e) => eprintln!("warning: mission save campaign: {e:#}"),
        }
    }
    Ok(save)
}

pub fn save_to_slot(
    slot: SaveSlot,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
) -> Result<()> {
    save_to_slot_with_team(slot, header, session, scene, script, &[])
}

pub fn save_to_slot_with_team(
    slot: SaveSlot,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
) -> Result<()> {
    let path = slot_path(slot).context("cannot determine save directory")?;
    save_mission_to_with_team(&path, header, session, scene, script, team)
}

pub fn load_from_slot(slot: SaveSlot) -> Result<DecodedSave> {
    let path = slot_path(slot).context("cannot determine save directory")?;
    load_mission_from(&path)
}

pub fn delete_slot(slot: SaveSlot) -> Result<()> {
    let Some(path) = slot_path(slot) else { return Ok(()) };
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    crate::save::campaign::delete_mission_campaign(&path)?;
    Ok(())
}

/// Scan all slots in the platform saves directory and read their headers.
pub fn list_slots() -> Vec<SaveSlotInfo> {
    SaveSlot::all()
        .into_iter()
        .map(|slot| {
            let result = slot_path(slot)
                .filter(|p| p.exists())
                .map(|p| decode_save_header(&std::fs::read(p)?))
                .transpose();
            match result {
                Ok(header) => SaveSlotInfo { slot, header, error: None },
                Err(e) => SaveSlotInfo { slot, header: None, error: Some(e.to_string()) },
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------

fn write_session(w: &mut BinWriter, s: &SessionState) {
    w.u64(s.time_bits);
    w.u64(s.sim_tick);
    w.f32(s.cam_x);
    w.f32(s.cam_y);
    w.f32(s.cam_zoom);
    w.vec(&s.selected_heroes, |w, &h| w.usize(h));
    w.opt(s.armed.as_ref(), |w, o| {
        w.u8(o.tag());
    });
    w.opt(s.script_focus.as_ref(), |w, &p| w.f32_pair(p));
    w.bool(s.show_minimap);
    w.bool(s.show_objectives);
    w.bool(s.show_enemy_fov);
    // Beggar minimap reveal queue (v12, `FUN_00549650`).
    w.vec(&s.minimap_reveal.entries, |w, e| {
        w.usize(e.scroll);
        w.f32_pair(e.pos);
        w.bool(e.shown);
    });
    w.u32(s.minimap_reveal.timer);
    w.bool(s.minimap_reveal.popped);
    w.opt(s.music_track.as_ref(), |w, t| w.str(t));
    w.u64(s.music_pos_secs.to_bits());
    // QuickAction slots (v13, saved with the PC by `0x493da0`).
    s.quick_actions.serialize_state(w);
}

fn read_session(r: &mut BinReader<'_>) -> Result<SessionState> {
    Ok(SessionState {
        time_bits: r.u64()?,
        sim_tick: r.u64()?,
        cam_x: r.f32()?,
        cam_y: r.f32()?,
        cam_zoom: r.f32()?,
        selected_heroes: r.vec(|r| r.usize())?,
        armed: r.opt(|r| Order::from_tag(r.u8()?))?,
        script_focus: r.opt(|r| r.f32_pair())?,
        show_minimap: r.bool()?,
        show_objectives: r.bool()?,
        show_enemy_fov: r.bool()?,
        minimap_reveal: crate::ui::hud::MinimapReveal {
            entries: r.vec(|r| {
                Ok(crate::ui::hud::RevealEntry {
                    scroll: r.usize()?,
                    pos: r.f32_pair()?,
                    shown: r.bool()?,
                })
            })?,
            timer: r.u32()?,
            popped: r.bool()?,
        },
        music_track: r.opt(|r| r.str())?,
        music_pos_secs: f64::from_bits(r.u64()?),
        quick_actions: crate::actions::quick::QuickActions::deserialize_state(r)?,
    })
}

// ---------------------------------------------------------------------------
// Scene (Sprites, Nav, Ai, Actions, WorldObjects)
// ---------------------------------------------------------------------------

fn write_scene(w: &mut BinWriter, s: &crate::scene::Scene) {
    w.vec(&s.sprites, |w, sp| {
        w.usize(sp.group);
        w.i32(sp.pos.0);
        w.i32(sp.pos.1);
        w.i32(sp.origin.0);
        w.i32(sp.origin.1);
        w.i32(sp.sort_y);
        w.u16(sp.anim);
        w.bool(sp.walk.is_some());
        w.bool(sp.hidden);
        w.u64(sp.anim_start);
        w.bool(sp.anim_hold);
        w.opt(sp.motion.as_deref(), write_mover);
    });
    w.opt(s.nav.as_ref(), |w, nav| {
        w.vec(&nav.links, |w, l| {
            w.bool(l.enabled);
            w.bool(l.door_active);
            for f in l.door_flags {
                w.bool(f);
            }
        });
    });
    write_ai(w, &s.ai);
    s.actions.serialize_state(w);
    write_world_objects(w, &s.world);
}

fn read_scene(r: &mut BinReader<'_>, s: &mut crate::scene::Scene) -> Result<()> {
    let n_sprites = r.u32()? as usize;
    if n_sprites != s.sprites.len() {
        bail!("sprite count mismatch (save {n_sprites}, scene {})", s.sprites.len());
    }
    for sp in &mut s.sprites {
        sp.group = r.usize()?;
        sp.pos = (r.i32()?, r.i32()?);
        sp.origin = (r.i32()?, r.i32()?);
        sp.sort_y = r.i32()?;
        sp.anim = r.u16()?;
        let has_walk = r.bool()?;
        if !has_walk {
            sp.walk = None;
        }
        sp.hidden = r.bool()?;
        sp.anim_start = r.u64()?;
        sp.anim_hold = r.bool()?;
        sp.motion = r.opt(|r| read_mover(r).map(Box::new))?;
    }
    let nav_links = r.opt(|r| {
        r.vec(|r| {
            Ok((
                r.bool()?,
                r.bool()?,
                [r.bool()?, r.bool()?, r.bool()?, r.bool()?],
            ))
        })
    })?;
    if let (Some(nav), Some(links)) = (s.nav.as_mut(), nav_links) {
        if links.len() != nav.links.len() {
            bail!("nav link count mismatch (save {}, scene {})", links.len(), nav.links.len());
        }
        for (l, (en, active, flags)) in nav.links.iter_mut().zip(links) {
            l.enabled = en;
            l.door_active = active;
            l.door_flags = flags;
        }
    }
    read_ai(r, &mut s.ai)?;
    if s.ai.npcs.iter().any(|n| n.sprite >= n_sprites)
        || s.ai.fights.iter().any(|&(h, g)| h >= n_sprites || g >= n_sprites)
        || s.ai.examined.iter().any(|&(_, b)| b >= n_sprites)
    {
        bail!("AI references a missing sprite");
    }
    s.actions.restore_state(r)?;
    read_world_objects(r, &mut s.world)?;
    // Door trigger activation (`SetDoorActivation` #191) lives in `PatchSystem::door_enabled`.
    if let Some(nav) = s.nav.as_mut() {
        for (d, &on) in s.world.patches.door_enabled.iter().enumerate() {
            nav.set_door_trigger(d, on);
        }
    }
    Ok(())
}

fn write_mover(w: &mut BinWriter, m: &Mover) {
    w.f32_pair(m.pos);
    w.opt(m.area.as_ref(), |w, &a| w.usize(a));
    w.u16(m.layer);
    w.u8(m.dir);
    w.vec(&m.path, |w, pt| {
        w.f32_pair(pt.pos);
        w.usize(pt.area);
        w.u16(pt.layer);
        w.opt(pt.link.as_ref(), |w, &l| w.usize(l));
    });
    w.usize(m.next);
    w.bool(m.running);
    w.u16(m.anim);
    w.usize(m.group);
    w.usize(m.frame);
    w.u16(m.frame_tick);
    w.u64(m.anim_start);
    w.u64(m.ticks);
    w.bool(m.crouched);
    m.climb.serialize_state(w);
    w.since(35, |w| w.f32(m.speed));
}

fn read_mover(r: &mut BinReader<'_>) -> Result<Mover> {
    Ok(Mover {
        pos: r.f32_pair()?,
        area: r.opt(|r| r.usize())?,
        layer: r.u16()?,
        dir: r.u8()?,
        path: r.vec(|r| {
            Ok(PathPoint {
                pos: r.f32_pair()?,
                area: r.usize()?,
                layer: r.u16()?,
                link: r.opt(|r| r.usize())?,
            })
        })?,
        next: r.usize()?,
        running: r.bool()?,
        anim: r.u16()?,
        group: r.usize()?,
        frame: r.usize()?,
        frame_tick: r.u16()?,
        anim_start: r.u64()?,
        ticks: r.u64()?,
        crouched: r.bool()?,
        climb: crate::climb::ClimbState::restore_state(r)?,
        speed: r.since(35, |r| r.f32())?.unwrap_or(crate::orders::SPEED),
    })
}

// ---------------------------------------------------------------------------
// AI
// ---------------------------------------------------------------------------

fn write_ai(w: &mut BinWriter, ai: &crate::ai::Ai) {
    w.bool(ai.enabled);
    w.bool(ai.perception);
    w.f32(ai.range);
    w.bool(ai.forest);
    w.u32(ai.rng_state());
    w.vec(&ai.events, |w, ev| match *ev {
        AiEvent::ReachPoint { sprite, path, wp } => {
            w.u8(0);
            w.usize(sprite);
            w.usize(path);
            w.usize(wp);
        }
        AiEvent::Detected { npc, hero } => {
            w.u8(1);
            w.usize(npc);
            w.usize(hero);
        }
        AiEvent::Alert { npc, pos } => {
            w.u8(2);
            w.usize(npc);
            w.f32_pair(pos);
        }
        AiEvent::ReachedHero { npc, hero } => {
            w.u8(3);
            w.usize(npc);
            w.usize(hero);
        }
        AiEvent::AdversaryWeak { npc, target } => {
            w.u8(4);
            w.usize(npc);
            w.usize(target);
        }
        AiEvent::SearchNothingFound { npc } => {
            w.u8(5);
            w.usize(npc);
        }
    });
    w.vec(&ai.npcs, write_ai_npc);
    w.vec(&ai.strike_fatigue_entries(), |w, &(k, sf)| {
        w.usize(k);
        for v in sf {
            w.u16(v);
        }
    });
    w.vec(&ai.invisible_sprites(), |w, &s| w.usize(s));
    w.vec(&ai.turn_wait_entries(), |w, &(k, t)| {
        w.usize(k);
        w.u64(t);
    });
    w.vec(&ai.seek_queue_entries(), |w, (k, steps)| {
        w.usize(*k);
        w.vec(steps, |w, st| {
            w.f32_pair(st.pos);
            w.u16(st.layer);
            w.deque(&st.dirs, |w, &d| w.u8(d));
            w.opt(st.point.as_ref(), |w, &k| w.usize(k));
            w.bool(st.active);
            w.opt(st.house.as_ref(), |w, &a| w.usize(a));
        });
    });
    w.vec(&ai.seek_point_states(), |w, &(busy, taken)| {
        w.u64(busy);
        w.bool(taken);
    });
    // v12: `FUN_0043a220` search flags (`[esi+0x134]`) and intel beggar-inspection queue (`[esi+0x78]`).
    w.vec(&ai.seek_flags_entries(), |w, &(k, f)| {
        w.usize(k);
        w.u16(f);
    });
    w.vec(&ai.seek_beggars_entries(), |w, (k, list)| {
        w.usize(*k);
        w.vec(list, |w, &b| w.usize(b));
    });
    // Officer reports and bush checks (`crate::ai::radio`, `crate::ai::ambush`).
    ai.serialize_radio(w);
    // Cheat PAM (`DAT_006c07de`, saved by `0x4148b0`).
    w.bool(ai.stupid_melee);
    // v18: phalanx links, slots and archer pairs (`ai::phalanx`).
    ai.phalanx.serialize(w);
    // v25: archers on `NLIP` paths (`ai::archery`).
    ai.archery.serialize(w);
    // v21: NPCs held in SCRIPT-DRIVEN by `SetAIState(npc, 7)`.
    w.vec(&ai.script_hold_entries(), |w, &s| w.usize(s));
    // v27: what script-held NPCs saw.
    ai.serialize_script_watch(w);
    // v35: patrol groups.
    w.since(35, |w| ai.patrols.serialize(w));
    // v38: sword opponents.
    let fights: Vec<_> = ai.fights.iter().copied().collect();
    let pair = |w: &mut BinWriter, &(a, b): &(usize, usize)| {
        w.usize(a);
        w.usize(b);
    };
    w.since(38, |w| w.vec(&fights, pair));
    // v39: bodies looked at.
    let examined: Vec<_> = ai.examined.iter().copied().collect();
    w.since(39, |w| w.vec(&examined, pair));
}

fn read_ai(r: &mut BinReader<'_>, ai: &mut crate::ai::Ai) -> Result<()> {
    ai.enabled = r.bool()?;
    ai.perception = r.bool()?;
    ai.range = r.f32()?;
    ai.forest = r.bool()?;
    ai.set_rng_state(r.u32()?);
    ai.events = r.vec(|r| {
        Ok(match r.u8()? {
            0 => AiEvent::ReachPoint {
                sprite: r.usize()?,
                path: r.usize()?,
                wp: r.usize()?,
            },
            1 => AiEvent::Detected {
                npc: r.usize()?,
                hero: r.usize()?,
            },
            2 => AiEvent::Alert {
                npc: r.usize()?,
                pos: r.f32_pair()?,
            },
            3 => AiEvent::ReachedHero {
                npc: r.usize()?,
                hero: r.usize()?,
            },
            4 => AiEvent::AdversaryWeak {
                npc: r.usize()?,
                target: r.usize()?,
            },
            5 => AiEvent::SearchNothingFound {
                npc: r.usize()?,
            },
            t => bail!("unknown AiEvent tag {t}"),
        })
    })?;
    ai.npcs = r.vec(read_ai_npc)?;
    let strike_fatigue = r.vec(|r| {
        Ok((
            r.usize()?,
            [
                r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?,
                r.u16()?,
            ],
        ))
    })?;
    let invisible = r.vec(|r| r.usize())?;
    let turn_wait = r.vec(|r| Ok((r.usize()?, r.u64()?)))?;
    let seek_queue = r.vec(|r| {
        let k = r.usize()?;
        let steps = r.vec(|r| {
            Ok(crate::ai::SeekStep {
                pos: r.f32_pair()?,
                layer: r.u16()?,
                dirs: r.deque(|r| r.u8())?,
                point: r.opt(|r| r.usize())?,
                active: r.bool()?,
                house: r.opt(|r| r.usize())?,
            })
        })?;
        Ok((k, steps))
    })?;
    let seek_points = r.vec(|r| Ok((r.u64()?, r.bool()?)))?;
    let seek_flags = r.vec(|r| Ok((r.usize()?, r.u16()?)))?;
    let seek_beggars = r.vec(|r| Ok((r.usize()?, r.vec(|r| r.usize())?)))?;
    ai.deserialize_radio(r)?;
    ai.stupid_melee = r.bool()?;
    ai.phalanx = crate::ai::phalanx::Phalanx::restore(r)?;
    ai.archery = crate::ai::archery::Archery::restore(r)?;
    let script_hold = r.vec(|r| r.usize())?;
    ai.restore_script_watch(r)?;
    // Older saves: the groups form at the next step.
    ai.patrols = r.since(35, crate::ai::patrol::Patrols::restore)?.unwrap_or_default();
    // Older saves: the pairs still fighting are found again at the next step.
    ai.fights = r.since(38, |r| r.vec(|r| Ok((r.usize()?, r.usize()?))))?.unwrap_or_default().into_iter().collect();
    // Older saves: a man sent to a body he knows looks at it again.
    ai.examined = r.since(39, |r| r.vec(|r| Ok((r.usize()?, r.usize()?))))?.unwrap_or_default().into_iter().collect();
    ai.rebuild_sprite_index();
    ai.restore_script_hold(script_hold);
    ai.restore_strike_fatigue(strike_fatigue);
    ai.restore_invisible(invisible);
    ai.restore_turn_wait(turn_wait);
    ai.restore_seek_queue(seek_queue);
    ai.restore_seek_point_states(&seek_points);
    ai.restore_seek_flags(seek_flags);
    ai.restore_seek_beggars(seek_beggars);
    Ok(())
}

fn write_ai_npc(w: &mut BinWriter, n: &AiNpc) {
    w.usize(n.sprite);
    w.usize(n.actor);
    w.u8(match n.role {
        Role::Guard => 0,
        Role::Friendly => 1,
        Role::Civilian => 2,
    });
    w.vec(&n.squad, |w, &s| w.usize(s));
    w.opt(n.path.as_ref(), |w, &p| w.usize(p));
    w.opt(n.path2.as_ref(), |w, &p| w.usize(p));
    w.usize(n.cursor.index);
    w.usize(n.cursor.prev);
    w.bool(n.cursor.forward);
    w.u8(n.main);
    w.u8(n.sub);
    w.u64(n.until);
    w.deque(&n.prog, write_rail_cmd);
    w.u8(n.advance);
    w.bool(n.posted);
    w.f32_pair(n.home.0);
    w.u8(n.home.1);
    w.bool(n.running);
    w.f32(n.head);
    w.bool(n.tracking);
    w.f32(n.meter);
    w.f32(n.score);
    w.u32(n.idle_ticks);
    w.opt(n.target.as_ref(), |w, &t| w.usize(t));
    w.f32_pair(n.last_seen);
    w.u32(n.lost);
    w.bool(n.heard);
    w.opt(n.goal.as_ref(), |w, &g| w.f32_pair(g));
    w.u64(n.next_repath);
    w.bool(n.locked);
    w.u8(n.locks);
    w.u32(n.fails);
    w.bool(n.contact);
    w.bool(n.ranged);
    w.opt(n.body.as_ref(), |w, &b| w.usize(b));
    w.vec(&n.known, |w, &k| w.usize(k));
    w.f32(n.body_meter);
    w.u64(n.next_act);
}

fn read_ai_npc(r: &mut BinReader<'_>) -> Result<AiNpc> {
    Ok(AiNpc {
        sprite: r.usize()?,
        actor: r.usize()?,
        role: match r.u8()? {
            0 => Role::Guard,
            1 => Role::Friendly,
            2 => Role::Civilian,
            t => bail!("unknown Role tag {t}"),
        },
        squad: r.vec(|r| r.usize())?,
        path: r.opt(|r| r.usize())?,
        path2: r.opt(|r| r.usize())?,
        cursor: crate::ai::rail::Cursor {
            index: r.usize()?,
            prev: r.usize()?,
            forward: r.bool()?,
        },
        main: r.u8()?,
        sub: r.u8()?,
        until: r.u64()?,
        prog: r.deque(read_rail_cmd)?,
        advance: r.u8()?,
        posted: r.bool()?,
        home: (r.f32_pair()?, r.u8()?),
        running: r.bool()?,
        head: r.f32()?,
        tracking: r.bool()?,
        meter: r.f32()?,
        score: r.f32()?,
        idle_ticks: r.u32()?,
        target: r.opt(|r| r.usize())?,
        last_seen: r.f32_pair()?,
        lost: r.u32()?,
        heard: r.bool()?,
        goal: r.opt(|r| r.f32_pair())?,
        next_repath: r.u64()?,
        locked: r.bool()?,
        locks: r.u8()?,
        fails: r.u32()?,
        contact: r.bool()?,
        ranged: r.bool()?,
        body: r.opt(|r| r.usize())?,
        known: r.vec(|r| r.usize())?,
        body_meter: r.f32()?,
        next_act: r.u64()?,
    })
}

fn write_rail_cmd(w: &mut BinWriter, c: &Cmd) {
    match *c {
        Cmd::Reverse => w.u8(0),
        Cmd::Skip => w.u8(1),
        Cmd::Goto(a) => { w.u8(2); w.u16(a); }
        Cmd::Face(a) => { w.u8(3); w.u16(a); }
        Cmd::Wait(a) => { w.u8(4); w.u16(a); }
        Cmd::CheckFor(a, b) => { w.u8(5); w.u16(a); w.u16(b); }
        Cmd::CheckForSync(a, b, c) => { w.u8(6); w.u16(a); w.u16(b); w.u16(c); }
        Cmd::Post => w.u8(7),
        Cmd::SetPath(a) => { w.u8(8); w.u16(a); }
        Cmd::Run => w.u8(9),
        Cmd::Walk => w.u8(10),
        Cmd::LookLeft => w.u8(11),
        Cmd::LookRight => w.u8(12),
        Cmd::Bend(a) => { w.u8(13); w.u16(a); }
        Cmd::PatrolStop => w.u8(14),
        Cmd::PatrolDirection(a) => { w.u8(15); w.u16(a); }
        Cmd::PatrolStart => w.u8(16),
        Cmd::End(a) => { w.u8(17); w.u8(a); }
    }
}

fn read_rail_cmd(r: &mut BinReader<'_>) -> Result<Cmd> {
    Ok(match r.u8()? {
        0 => Cmd::Reverse,
        1 => Cmd::Skip,
        2 => Cmd::Goto(r.u16()?),
        3 => Cmd::Face(r.u16()?),
        4 => Cmd::Wait(r.u16()?),
        5 => Cmd::CheckFor(r.u16()?, r.u16()?),
        6 => Cmd::CheckForSync(r.u16()?, r.u16()?, r.u16()?),
        7 => Cmd::Post,
        8 => Cmd::SetPath(r.u16()?),
        9 => Cmd::Run,
        10 => Cmd::Walk,
        11 => Cmd::LookLeft,
        12 => Cmd::LookRight,
        13 => Cmd::Bend(r.u16()?),
        14 => Cmd::PatrolStop,
        15 => Cmd::PatrolDirection(r.u16()?),
        16 => Cmd::PatrolStart,
        17 => Cmd::End(r.u8()?),
        t => bail!("unknown Cmd tag {t}"),
    })
}

// ---------------------------------------------------------------------------
// WorldObjects (scrolls, carts, patches)
// ---------------------------------------------------------------------------

fn write_world_objects(w: &mut BinWriter, wo: &crate::world::WorldObjects) {
    w.vec(&wo.scrolls.scrolls, |w, s| {
        w.u8(s.status);
        w.bool(s.collected);
        w.opt(s.sprite.as_ref(), |w, &sp| w.usize(sp));
    });
    w.opt(wo.scrolls.pending.as_ref(), |w, &(h, sc)| {
        w.usize(h);
        w.usize(sc);
    });
    w.vec(&wo.scrolls.events, |w, ev| match *ev {
        ScrollEvent::Collected { scroll, hero, text_id, consumable } => {
            w.usize(scroll);
            w.usize(hero);
            w.opt(text_id.as_ref(), |w, &id| w.i32(id));
            w.bool(consumable);
        }
    });

    w.vec(&wo.carts.carts, |w, c| {
        w.f32_pair(c.pos);
        w.u8(c.facing);
        w.usize(c.next_wp);
        w.f32(c.speed);
        w.bool(c.active);
        w.bool(c.moving);
        w.u64(c.anim_start);
        w.vec(&c.riders, |w, &r| w.usize(r));
    });

    w.vec(&wo.patches.patches, |w, p| {
        w.bool(p.active);
        w.bool(p.anim_active);
        w.bool(p.flag_c);
        w.u64(p.activated_at);
        // v13: activation animation still playing (`patch+0xb`).
        w.bool(p.opening);
    });
    w.vec(&wo.patches.mask_enabled, |w, &b| w.bool(b));
    w.vec(&wo.patches.obstacle_enabled, |w, &b| w.bool(b));
    w.vec(&wo.patches.door_enabled, |w, &b| w.bool(b));
    w.vec(&wo.patches.door_flags, |w, f| {
        for &b in f {
            w.bool(b);
        }
    });
    w.vec(wo.patches.door_alt_flags(), |w, f| {
        for &b in f {
            w.bool(b);
        }
    });

    let base_bonuses = wo.bonuses.base_count();
    w.vec(&wo.bonuses.bonuses[..base_bonuses], |w, b| {
        w.bool(b.collected);
        w.opt(b.sprite.as_ref(), |w, &sp| w.usize(sp));
        w.u16(b.value);
    });
    w.vec(&wo.bonuses.bonuses[base_bonuses..], |w, b| {
        w.u16(b.kind);
        w.u16(b.value);
        w.u16(b.x);
        w.u16(b.y);
        w.u8(b.facing);
        w.u16(b.layer);
        w.i16(b.area);
        w.bool(b.collected);
        w.opt(b.sprite.as_ref(), |w, &sp| w.usize(sp));
    });
    w.i32(wo.bonuses.clovers);
    let lucky: Vec<usize> = wo.bonuses.lucky.iter().copied().collect();
    w.vec(&lucky, |w, &h| w.usize(h));
    w.opt(wo.bonuses.pending.as_ref(), |w, &(h, bi)| {
        w.usize(h);
        w.usize(bi);
    });
    w.vec(&wo.bonuses.events, write_bonus_event);
    w.vec(wo.bonuses.pending_action_effects(), write_bonus_event);

    w.vec(&wo.targets.targets, |w, t| {
        w.u32(t.flags);
        w.bool(t.active);
        w.opt(t.sprite.as_ref(), |w, &sp| w.usize(sp));
    });
    w.opt(wo.targets.pending.as_ref(), |w, &(h, ti, kind)| {
        w.usize(h);
        w.usize(ti);
        w.u8(target_interact_tag(kind));
    });
    w.vec(&wo.targets.events, write_target_event);

    // Beggars (v11): payments per beggar (`+0x704`), NPC-held scrolls and the take-scroll order.
    let bg = &wo.beggars;
    w.vec(&bg.paid_counts(), |w, &n| w.usize(n));
    w.vec(&bg.holding, |w, &s| w.usize(s));
    w.vec(&bg.carried_scrolls, |w, &s| w.usize(s));
    w.vec(&bg.held, |w, &(n, s)| {
        w.usize(n);
        w.usize(s);
    });
    w.opt(bg.take_pending.as_ref(), |w, &(h, n)| {
        w.usize(h);
        w.usize(n);
    });
    w.vec(&bg.detached, |w, &s| w.usize(s));
    w.vec(&bg.script_sync, |w, &(s, st)| {
        w.usize(s);
        w.u8(st);
    });
}

fn read_world_objects(r: &mut BinReader<'_>, wo: &mut crate::world::WorldObjects) -> Result<()> {
    let n_scrolls = r.u32()? as usize;
    if n_scrolls != wo.scrolls.scrolls.len() {
        bail!("scroll count mismatch (save {n_scrolls}, scene {})", wo.scrolls.scrolls.len());
    }
    for s in &mut wo.scrolls.scrolls {
        s.status = r.u8()?;
        s.collected = r.bool()?;
        s.sprite = r.opt(|r| r.usize())?;
    }
    wo.scrolls.pending = r.opt(|r| Ok((r.usize()?, r.usize()?)))?;
    wo.scrolls.events = r.vec(|r| {
        Ok(ScrollEvent::Collected {
            scroll: r.usize()?,
            hero: r.usize()?,
            text_id: r.opt(|r| r.i32())?,
            consumable: r.bool()?,
        })
    })?;

    let n_carts = r.u32()? as usize;
    if n_carts != wo.carts.carts.len() {
        bail!("cart count mismatch (save {n_carts}, scene {})", wo.carts.carts.len());
    }
    for c in &mut wo.carts.carts {
        c.pos = r.f32_pair()?;
        c.facing = r.u8()?;
        c.next_wp = r.usize()?;
        c.speed = r.f32()?;
        c.active = r.bool()?;
        c.moving = r.bool()?;
        c.anim_start = r.u64()?;
        c.riders = r.vec(|r| r.usize())?;
    }

    let n_patches = r.u32()? as usize;
    if n_patches != wo.patches.patches.len() {
        bail!("patch count mismatch (save {n_patches}, scene {})", wo.patches.patches.len());
    }
    for p in &mut wo.patches.patches {
        p.active = r.bool()?;
        p.anim_active = r.bool()?;
        p.flag_c = r.bool()?;
        p.activated_at = r.u64()?;
        p.opening = r.bool()?;
    }
    wo.patches.mask_enabled = r.vec(|r| r.bool())?;
    wo.patches.obstacle_enabled = r.vec(|r| r.bool())?;
    wo.patches.door_enabled = r.vec(|r| r.bool())?;
    wo.patches.door_flags = r.vec(|r| Ok([r.bool()?, r.bool()?, r.bool()?, r.bool()?]))?;
    let alt_flags = r.vec(|r| Ok([r.bool()?, r.bool()?, r.bool()?, r.bool()?]))?;
    wo.patches.set_door_alt_flags(alt_flags);

    let n_bonuses = r.u32()? as usize;
    let base_bonuses = wo.bonuses.base_count();
    if n_bonuses != base_bonuses {
        bail!("bonus count mismatch (save {n_bonuses}, scene {base_bonuses})");
    }
    for b in &mut wo.bonuses.bonuses[..base_bonuses] {
        b.collected = r.bool()?;
        b.sprite = r.opt(|r| r.usize())?;
        b.value = r.u16()?;
    }
    let extra_bonuses = r.vec(|r| {
        Ok(crate::world::BonusItem {
            index: 0,
            kind: r.u16()?,
            value: r.u16()?,
            x: r.u16()?,
            y: r.u16()?,
            facing: r.u8()?,
            layer: r.u16()?,
            area: r.i16()?,
            collected: r.bool()?,
            sprite: r.opt(|r| r.usize())?,
        })
    })?;
    wo.bonuses.restore_dynamic_bonuses(extra_bonuses);
    wo.bonuses.clovers = r.i32()?;
    wo.bonuses.lucky = r.vec(|r| r.usize())?.into_iter().collect();
    wo.bonuses.pending = r.opt(|r| Ok((r.usize()?, r.usize()?)))?;
    wo.bonuses.events = r.vec(read_bonus_event)?;
    let action_effects = r.vec(read_bonus_event)?;
    wo.bonuses.restore_pending_action_effects(action_effects);

    let n_targets = r.u32()? as usize;
    if n_targets != wo.targets.targets.len() {
        bail!("target count mismatch (save {n_targets}, scene {})", wo.targets.targets.len());
    }
    for t in &mut wo.targets.targets {
        t.flags = r.u32()?;
        t.active = r.bool()?;
        t.sprite = r.opt(|r| r.usize())?;
    }
    wo.targets.pending = r.opt(|r| Ok((r.usize()?, r.usize()?, read_target_interact(r)?)))?;
    wo.targets.events = r.vec(read_target_event)?;

    let paid = r.vec(|r| r.usize())?;
    if paid.len() != wo.beggars.beggars.len() {
        bail!("beggar count mismatch (save {}, scene {})", paid.len(), wo.beggars.beggars.len());
    }
    let bg = &mut wo.beggars;
    bg.set_paid_counts(&paid);
    bg.holding = r.vec(|r| r.usize())?;
    bg.carried_scrolls = r.vec(|r| r.usize())?;
    bg.held = r.vec(|r| Ok((r.usize()?, r.usize()?)))?;
    bg.take_pending = r.opt(|r| Ok((r.usize()?, r.usize()?)))?;
    bg.detached = r.vec(|r| r.usize())?;
    bg.script_sync = r.vec(|r| Ok((r.usize()?, r.u8()?)))?;
    bg.events.clear();
    Ok(())
}

fn write_bonus_event(w: &mut BinWriter, ev: &BonusEvent) {
    match *ev {
        BonusEvent::Collected { bonus, hero, kind, value } => {
            w.usize(bonus);
            w.usize(hero);
            w.u16(kind);
            w.u16(value);
        }
    }
}

fn read_bonus_event(r: &mut BinReader<'_>) -> Result<BonusEvent> {
    Ok(BonusEvent::Collected {
        bonus: r.usize()?,
        hero: r.usize()?,
        kind: r.u16()?,
        value: r.u16()?,
    })
}

fn target_interact_tag(k: TargetInteractKind) -> u8 {
    match k {
        TargetInteractKind::Skill17 => 0,
        TargetInteractKind::Kick => 1,
        TargetInteractKind::Lever => 2,
        TargetInteractKind::Search => 3,
        TargetInteractKind::Take => 4,
        TargetInteractKind::ArmourHandle => 5,
    }
}

fn read_target_interact(r: &mut BinReader<'_>) -> Result<TargetInteractKind> {
    Ok(match r.u8()? {
        0 => TargetInteractKind::Skill17,
        1 => TargetInteractKind::Kick,
        2 => TargetInteractKind::Lever,
        3 => TargetInteractKind::Search,
        4 => TargetInteractKind::Take,
        5 => TargetInteractKind::ArmourHandle,
        t => bail!("unknown TargetInteractKind tag {t}"),
    })
}

fn write_target_event(w: &mut BinWriter, ev: &TargetEvent) {
    match *ev {
        TargetEvent::Interact { target, hero, kind } => {
            w.u8(0);
            w.usize(target);
            w.usize(hero);
            w.u8(target_interact_tag(kind));
        }
        TargetEvent::Arrow { target, hero } => {
            w.u8(1);
            w.usize(target);
            w.usize(hero);
        }
        TargetEvent::Stone { target, hero } => {
            w.u8(2);
            w.usize(target);
            w.usize(hero);
        }
        TargetEvent::Apple { target, hero } => {
            w.u8(3);
            w.usize(target);
            w.usize(hero);
        }
        TargetEvent::Heal { target, hero } => {
            w.u8(4);
            w.usize(target);
            w.usize(hero);
        }
        TargetEvent::Listen { target, hero } => {
            w.u8(5);
            w.usize(target);
            w.usize(hero);
        }
    }
}

fn read_target_event(r: &mut BinReader<'_>) -> Result<TargetEvent> {
    Ok(match r.u8()? {
        0 => TargetEvent::Interact {
            target: r.usize()?,
            hero: r.usize()?,
            kind: read_target_interact(r)?,
        },
        1 => TargetEvent::Arrow { target: r.usize()?, hero: r.usize()? },
        2 => TargetEvent::Stone { target: r.usize()?, hero: r.usize()? },
        3 => TargetEvent::Apple { target: r.usize()?, hero: r.usize()? },
        4 => TargetEvent::Heal { target: r.usize()?, hero: r.usize()? },
        5 => TargetEvent::Listen { target: r.usize()?, hero: r.usize()? },
        t => bail!("unknown TargetEvent tag {t}"),
    })
}

// ---------------------------------------------------------------------------
// ScriptRuntime (VM + EngineHost + Player)
// ---------------------------------------------------------------------------

fn write_script(w: &mut BinWriter, rt: &ScriptRuntime) {
    // VM
    w.vec(&rt.vm.g_vars, |w, &v| w.u32(v));
    let mut class_index = 0;
    w.vec(&rt.vm.instances, |w, inst| {
        w.usize(class_index);
        w.vec(&inst.h_vars, |w, &v| w.u32(v));
        class_index += 1;
    });

    // Host World
    let hw = &rt.host.world;
    w.vec(&hw.entities, write_entity);
    w.vec(&hw.temps, |w, &(p, layer)| {
        w.f32_pair(p);
        w.u16(layer);
    });
    w.vec(&hw.gates, |w, g| {
        for b in g.flags {
            w.bool(b);
        }
        w.bool(g.activation);
    });
    w.vec(&hw.patches, |w, p| {
        w.bool(p.active);
        w.bool(p.anim_active);
        w.bool(p.flag_c);
        w.opt(p.entity.as_ref(), |w, &e| w.usize(e));
    });
    w.vec(&hw.pcs, |w, &e| w.usize(e));

    // Host State
    let h = &rt.host;
    w.opt(h.camera.pos.as_ref(), |w, &p| w.f32_pair(p));
    w.opt(h.camera.moving.as_ref(), |w, &(p, s)| {
        w.f32_pair(p);
        w.f32(s);
    });
    w.opt(h.camera.lock.as_ref(), |w, &e| w.usize(e));
    w.opt(h.camera.zoom.as_ref(), |w, &z| w.f32(z));
    w.u32(h.camera.jumps);

    w.vec(&h.globals, |w, &v| w.i32(v));
    w.hash_map_sorted(&h.campaign, |w, &k| w.i32(k), |w, &v| w.i32(v));
    w.vec(&h.objectives, |w, o| {
        w.i32(o.text);
        w.bool(o.primary);
        w.bool(o.done);
    });
    w.deque(&h.messages, |w, m| {
        w.opt(m.target.as_ref(), |w, &t| w.usize(t));
        w.i32(m.msg);
        w.i32(m.a1);
        w.i32(m.a2);
    });
    w.vec(&h.new_sequences, crate::save::codec::write_sequence);
    w.vec(&h.ui_events, write_ui_event);
    w.deque(&h.popups, |w, &(ser, txt)| {
        w.u64(ser);
        w.i32(txt);
    });
    w.i32(h.mission_end_state);
    w.bool(h.end_check_requested);
    w.opt(h.outcome.as_ref(), |w, o| {
        w.u8(match o {
            Outcome::Victory => 0,
            Outcome::Defeat => 1,
        });
    });
    h.victory.serialize(w);
    w.bool(h.user_locked);
    w.bool(h.frozen);
    w.bool(h.debrief_requested);
    w.i32(h.ransom);
    w.hash_map_sorted(&h.blazons, |w, &k| w.usize(k), |w, &v| w.bool(v));
    w.vec(&h.world_ops, write_world_op);
    w.vec(&h.sound_events, write_sound_event);
    w.i32(h.purse);
    w.i32(h.campaign_current);
    w.bool(h.campaign_flag_1c0);
    w.bool(h.game_flag_57);
    w.bool(h.engine_flag_4d84);
    w.opt(h.context.as_ref(), |w, &c| w.usize(c));
    w.opt(h.self_object.as_ref(), |w, &c| w.usize(c));
    w.str(&h.current_handler);
    w.u64(h.tick);
    w.btree_map(&h.production, |w, &k| w.i32(k), |w, (kind, sector, pts)| {
        w.u32(*kind);
        w.i32(*sector);
        w.vec(pts, |w, &p| w.u32(p));
    });
    w.opt(h.screen_effect.as_ref(), |w, &(t0, n)| {
        w.u64(t0);
        w.u32(n);
    });
    w.vec(&h.dialog_boxes, |w, &d| w.i32(d));
    h.serialize_private_state(w);

    // Player & Runtime
    rt.player.serialize_state(w);
    w.u64(rt.tick);
    w.opt(rt.popup_auto_close.as_ref(), |w, &t| w.u64(t));
    w.u64(rt.handler_calls);
    rt.serialize_private_state(w);
}

fn read_script(r: &mut BinReader<'_>, rt: &mut ScriptRuntime) -> Result<()> {
    rt.vm.g_vars = r.vec(|r| r.u32())?;
    let n_inst = r.u32()? as usize;
    if n_inst != rt.vm.instances.len() {
        bail!("VM instance count mismatch (save {n_inst}, script {})", rt.vm.instances.len());
    }
    for (class_index, inst) in rt.vm.instances.iter_mut().enumerate() {
        let ci = r.usize()?;
        if ci != class_index {
            bail!("VM instance class index mismatch ({ci} != {class_index})");
        }
        inst.h_vars = r.vec(|r| r.u32())?;
    }

    let hw = &mut rt.host.world;
    let n_ent = r.u32()? as usize;
    if n_ent != hw.entities.len() {
        bail!("script entity count mismatch (save {n_ent}, scene {})", hw.entities.len());
    }
    for en in &mut hw.entities {
        read_entity(r, en)?;
    }
    hw.temps = r.vec(|r| Ok((r.f32_pair()?, r.u16()?)))?;
    hw.gates = r.vec(|r| {
        Ok(Gate {
            flags: [r.bool()?, r.bool()?, r.bool()?, r.bool()?],
            activation: r.bool()?,
        })
    })?;
    hw.patches = r.vec(|r| {
        Ok(PatchState {
            active: r.bool()?,
            anim_active: r.bool()?,
            flag_c: r.bool()?,
            entity: r.opt(|r| r.usize())?,
        })
    })?;
    hw.pcs = r.vec(|r| r.usize())?;

    let h = &mut rt.host;
    h.camera.pos = r.opt(|r| r.f32_pair())?;
    h.camera.moving = r.opt(|r| Ok((r.f32_pair()?, r.f32()?)))?;
    h.camera.lock = r.opt(|r| r.usize())?;
    h.camera.zoom = r.opt(|r| r.f32())?;
    h.camera.jumps = r.u32()?;

    h.globals = r.vec(|r| r.i32())?;
    h.campaign = r.hash_map(|r| r.i32(), |r| r.i32())?;
    h.objectives = r.vec(|r| {
        Ok(Objective {
            text: r.i32()?,
            primary: r.bool()?,
            done: r.bool()?,
        })
    })?;
    h.messages = r.deque(|r| {
        Ok(Message {
            target: r.opt(|r| r.usize())?,
            msg: r.i32()?,
            a1: r.i32()?,
            a2: r.i32()?,
        })
    })?;
    h.new_sequences = r.vec(crate::save::codec::read_sequence)?;
    h.ui_events = r.vec(read_ui_event)?;
    h.popups = r.deque(|r| Ok((r.u64()?, r.i32()?)))?;
    h.mission_end_state = r.i32()?;
    h.end_check_requested = r.bool()?;
    h.outcome = r.opt(|r| {
        Ok(match r.u8()? {
            0 => Outcome::Victory,
            1 => Outcome::Defeat,
            t => bail!("unknown Outcome tag {t}"),
        })
    })?;
    h.victory = crate::script::host::VictoryGate::restore(r)?;
    h.user_locked = r.bool()?;
    h.frozen = r.bool()?;
    h.debrief_requested = r.bool()?;
    h.ransom = r.i32()?;
    h.blazons = r.hash_map(|r| r.usize(), |r| r.bool())?;
    h.world_ops = r.vec(read_world_op)?;
    h.sound_events = r.vec(read_sound_event)?;
    h.purse = r.i32()?;
    h.campaign_current = r.i32()?;
    h.campaign_flag_1c0 = r.bool()?;
    h.game_flag_57 = r.bool()?;
    h.engine_flag_4d84 = r.bool()?;
    h.context = r.opt(|r| r.usize())?;
    h.self_object = r.opt(|r| r.usize())?;
    h.current_handler = r.str()?;
    h.tick = r.u64()?;
    h.production = r.btree_map(
        |r| r.i32(),
        |r| Ok((r.u32()?, r.i32()?, r.vec(|r| r.u32())?)),
    )?;
    h.screen_effect = r.opt(|r| Ok((r.u64()?, r.u32()?)))?;
    h.dialog_boxes = r.vec(|r| r.i32())?;
    h.restore_private_state(r)?;

    rt.player.restore_state(r)?;
    rt.tick = r.u64()?;
    rt.popup_auto_close = r.opt(|r| r.u64())?;
    rt.handler_calls = r.u64()?;
    rt.restore_private_state(r)?;
    Ok(())
}

fn write_entity(w: &mut BinWriter, e: &Entity) {
    w.f32_pair(e.pos);
    w.u8(e.dir);
    w.u16(e.layer);
    w.opt(e.sprite.as_ref(), |w, &s| w.usize(s));
    w.bool(e.active);
    w.bool(e.removed);
    w.bool(e.invisible);
    w.bool(e.blipped);
    w.bool(e.dead);
    w.bool(e.ko);
    w.bool(e.tied);
    w.bool(e.ai_locked);
    w.bool(e.ai_lock_queues);
    w.bool(e.scripted);
    w.opt(e.anim.as_ref(), |w, a| {
        w.u16(a.id);
        w.u64(a.start);
        w.u8(match a.mode {
            AnimMode::Loop => 0,
            AnimMode::Once => 1,
            AnimMode::Freeze => 2,
        });
    });
    w.opt(e.path.as_ref(), |w, &p| w.u16(p));
    w.i32(e.walk_style);
    w.opt(e.post.as_ref(), |w, &(p, d)| {
        w.f32_pair(p);
        w.u8(d);
    });
    w.hash_map_sorted(&e.properties, |w, &k| w.i32(k), |w, &v| w.i32(v));
    w.hash_map_sorted(&e.custom, |w, &k| w.i32(k), |w, &v| w.i32(v));
    w.i32(e.alert);
    w.i32(e.ai_state);
    w.i32(e.posture);
    w.i32(e.action_state);
    w.bool(e.attentive);
    w.opt(e.emoticon.as_ref(), |w, &(a, b)| {
        w.i32(a);
        w.i32(b);
    });
    w.i32(e.minimap);
    w.i32(e.scroll_status);
    w.opt(e.building.as_ref(), |w, &b| w.usize(b));
    w.vec(&e.subordinates, |w, &s| w.usize(s));
    w.bool(e.character_available);
    w.opt(e.moving.as_ref(), |w, m| {
        w.f32_pair(m.target);
        w.f32(m.near);
        w.f32(m.speed);
        w.u16(m.anim);
        match m.arrival {
            Arrival::Stand => w.u8(0),
            Arrival::Face(d) => { w.u8(1); w.u8(d); }
            Arrival::EnterBuilding => w.u8(2),
            Arrival::Message(t, msg, a1, a2) => {
                w.u8(3);
                w.opt(t.as_ref(), |w, &x| w.usize(x));
                w.i32(msg);
                w.i32(a1);
                w.i32(a2);
            }
        }
        w.bool(m.delegated);
    });
    w.i32(e.money);
    w.opt(e.carried_scroll.as_ref(), |w, &s| w.usize(s));
    w.vec(&e.forbidden_remarks, |w, &rm| w.i32(rm));
    w.bool(e.combat_trainer);
    w.bool(e.take_target);
}

fn read_entity(r: &mut BinReader<'_>, e: &mut Entity) -> Result<()> {
    e.pos = r.f32_pair()?;
    e.dir = r.u8()?;
    e.layer = r.u16()?;
    e.sprite = r.opt(|r| r.usize())?;
    e.active = r.bool()?;
    e.removed = r.bool()?;
    e.invisible = r.bool()?;
    e.blipped = r.bool()?;
    e.dead = r.bool()?;
    e.ko = r.bool()?;
    e.tied = r.bool()?;
    e.ai_locked = r.bool()?;
    e.ai_lock_queues = r.bool()?;
    e.scripted = r.bool()?;
    e.anim = r.opt(|r| {
        Ok(AnimState {
            id: r.u16()?,
            start: r.u64()?,
            mode: match r.u8()? {
                0 => AnimMode::Loop,
                1 => AnimMode::Once,
                2 => AnimMode::Freeze,
                t => bail!("unknown AnimMode tag {t}"),
            },
        })
    })?;
    e.path = r.opt(|r| r.u16())?;
    e.walk_style = r.i32()?;
    e.post = r.opt(|r| Ok((r.f32_pair()?, r.u8()?)))?;
    e.properties = r.hash_map(|r| r.i32(), |r| r.i32())?;
    e.custom = r.hash_map(|r| r.i32(), |r| r.i32())?;
    e.alert = r.i32()?;
    e.ai_state = r.i32()?;
    e.posture = r.i32()?;
    e.action_state = r.i32()?;
    e.attentive = r.bool()?;
    e.emoticon = r.opt(|r| Ok((r.i32()?, r.i32()?)))?;
    e.minimap = r.i32()?;
    e.scroll_status = r.i32()?;
    e.building = r.opt(|r| r.usize())?;
    e.subordinates = r.vec(|r| r.usize())?;
    e.character_available = r.bool()?;
    e.moving = r.opt(|r| {
        Ok(Movement {
            target: r.f32_pair()?,
            near: r.f32()?,
            speed: r.f32()?,
            anim: r.u16()?,
            arrival: match r.u8()? {
                0 => Arrival::Stand,
                1 => Arrival::Face(r.u8()?),
                2 => Arrival::EnterBuilding,
                3 => Arrival::Message(r.opt(|r| r.usize())?, r.i32()?, r.i32()?, r.i32()?),
                t => bail!("unknown Arrival tag {t}"),
            },
            delegated: r.bool()?,
        })
    })?;
    e.money = r.i32()?;
    e.carried_scroll = r.opt(|r| r.usize())?;
    e.forbidden_remarks = r.vec(|r| r.i32())?;
    e.combat_trainer = r.bool()?;
    e.take_target = r.bool()?;
    Ok(())
}

fn write_ui_event(w: &mut BinWriter, ev: &UiEvent) {
    match *ev {
        UiEvent::Popup { text } => { w.u8(0); w.i32(text); }
        UiEvent::Speech { speaker, text } => {
            w.u8(1);
            w.opt(speaker.as_ref(), |w, &s| w.usize(s));
            w.i32(text);
        }
        UiEvent::Dialog { text } => { w.u8(2); w.i32(text); }
        UiEvent::ObjectiveAdded { text, primary } => { w.u8(3); w.i32(text); w.bool(primary); }
        UiEvent::ObjectiveDone { text } => { w.u8(4); w.i32(text); }
    }
}

fn read_ui_event(r: &mut BinReader<'_>) -> Result<UiEvent> {
    Ok(match r.u8()? {
        0 => UiEvent::Popup { text: r.i32()? },
        1 => UiEvent::Speech { speaker: r.opt(|r| r.usize())?, text: r.i32()? },
        2 => UiEvent::Dialog { text: r.i32()? },
        3 => UiEvent::ObjectiveAdded { text: r.i32()?, primary: r.bool()? },
        4 => UiEvent::ObjectiveDone { text: r.i32()? },
        t => bail!("unknown UiEvent tag {t}"),
    })
}

fn write_world_op(w: &mut BinWriter, op: &WorldOp) {
    match *op {
        WorldOp::Patch { patch, active } => { w.u8(0); w.usize(patch); w.bool(active); }
        WorldOp::PatchAnim { patch, active } => { w.u8(1); w.usize(patch); w.bool(active); }
        WorldOp::PatchFlagC { patch, value } => { w.u8(2); w.usize(patch); w.bool(value); }
        WorldOp::Door { gate, open } => { w.u8(3); w.usize(gate); w.bool(open); }
        WorldOp::ScrollStatus { scroll, status } => { w.u8(4); w.usize(scroll); w.u8(status); }
        WorldOp::Noise { pos, area, layer, radius } => { w.u8(5); w.f32_pair(pos); w.i16(area); w.u16(layer); w.f32(radius); }
        WorldOp::Stare { entity, at, ticks } => { w.u8(6); w.usize(entity); w.f32_pair(at); w.u64(ticks); }
        WorldOp::AlertPath { entity } => { w.u8(7); w.usize(entity); }
    }
}

fn read_world_op(r: &mut BinReader<'_>) -> Result<WorldOp> {
    Ok(match r.u8()? {
        0 => WorldOp::Patch { patch: r.usize()?, active: r.bool()? },
        1 => WorldOp::PatchAnim { patch: r.usize()?, active: r.bool()? },
        2 => WorldOp::PatchFlagC { patch: r.usize()?, value: r.bool()? },
        3 => WorldOp::Door { gate: r.usize()?, open: r.bool()? },
        4 => WorldOp::ScrollStatus { scroll: r.usize()?, status: r.u8()? },
        5 => WorldOp::Noise { pos: r.f32_pair()?, area: r.i16()?, layer: r.u16()?, radius: r.f32()? },
        6 => WorldOp::Stare { entity: r.usize()?, at: r.f32_pair()?, ticks: r.u64()? },
        7 => WorldOp::AlertPath { entity: r.usize()? },
        t => bail!("unknown WorldOp tag {t}"),
    })
}

fn write_sound_event(w: &mut BinWriter, ev: &SoundEvent) {
    match *ev {
        SoundEvent::Play(s) => { w.u8(0); w.usize(s); }
        SoundEvent::Stop(s) => { w.u8(1); w.usize(s); }
        SoundEvent::Destroy(s) => { w.u8(2); w.usize(s); }
        SoundEvent::StopAll => w.u8(3),
        SoundEvent::RestartAmbient => w.u8(4),
        SoundEvent::Effect { id, pos } => {
            w.u8(5);
            w.u32(id);
            w.opt(pos.as_ref(), |w, &p| w.f32_pair(p));
        }
        SoundEvent::Jingle(id) => { w.u8(6); w.u8(id); }
    }
}

fn read_sound_event(r: &mut BinReader<'_>) -> Result<SoundEvent> {
    Ok(match r.u8()? {
        0 => SoundEvent::Play(r.usize()?),
        1 => SoundEvent::Stop(r.usize()?),
        2 => SoundEvent::Destroy(r.usize()?),
        3 => SoundEvent::StopAll,
        4 => SoundEvent::RestartAmbient,
        5 => SoundEvent::Effect { id: r.u32()?, pos: r.opt(|r| r.f32_pair())? },
        6 => SoundEvent::Jingle(r.u8()?),
        t => bail!("unknown SoundEvent tag {t}"),
    })
}
