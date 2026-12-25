//! Full mission state serialization and restoration (versioned `.rhsav` files).

use crate::actions::Order;
use crate::ai::rail::{Cmd, Cursor};
use crate::ai::SeekStep;
use crate::ai::{AiEvent, Npc as AiNpc, Role};
use crate::scene::Sprite;
use crate::nav::PathPoint;
use crate::orders::Mover;
use crate::save::campaign::{MissionCampaign, encode_mission_campaign, decode_mission_campaign};
use crate::save::codec::{Bin, BinReader, BinWriter, Part, crc32, part, record, tagged};
use crate::save::paths::{SaveSlot, slot_path, write_atomic};
use crate::script::ScriptRuntime;
use crate::script::host::{Message, Outcome, SoundEvent, UiEvent, WorldOp};
use crate::script::world::{AnimMode, AnimState, Arrival, Entity, Gate, Movement, Objective, PatchState};
use crate::ui::Difficulty;
use crate::ui::hud::{MinimapReveal, RevealEntry};
use crate::world::{BonusEvent, BonusItem as Bonus, Cart, Scroll, ScrollEvent, TargetEvent, TargetInteractKind, TargetItem as Target};
use anyhow::{Context, Result, bail};
use flate2::{Compression, Decompress, FlushDecompress, Status};
use flate2::write::ZlibEncoder;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// v32 lacks the nested AI and projectile state introduced in v33.
pub const MIN_SAVE_VERSION: u16 = 33;
pub const SAVE_MAGIC: &[u8; 6] = b"RHSAV\0";
/// Changes per version (older saves: see the `since` / `version()` branches):
/// 17 shield cover; 18 shield lines, archer cover; 19 wasp headings; 20 `ActionChange` last action; 21
/// `SetAIState` 7 holds, `Finalize`; 22 victory gate; 23 noise types; 24 hidden interior nav nodes; 25 archer
/// paths; 26 arrow flights; 27 AI lock queue, queued views; 28 lock picking, seek in houses; 29 thrown items,
/// nets, soldiers' arrows; 30 noise heights; 31 net taker, `Finish` / `PickUp`; 32 queued AI events; 33 attention
/// ranks, queued shots, arrow origin and hits; 34 header CRC32 (payload unchanged); 35 patrol groups, relayed
/// marks, stride; 36 `aimed_tick`, `bent`; 37 campaign in payload; 38 sword opponents; 39 examined bodies.
/// 40 concurrent scroll and target orders (one per hero); 41 concurrent bonus orders.
/// 42 officer turn and point directions (NpcEffect tag 7).
/// 43 perception item cache (`FUN_00488f60` `item+0x10`).
/// 44 heroes in posture 0x17 (`SetPosture(pc, 100)`).
/// 45 brawl and loot effects, missing men, meeting points and staggered house exits.
/// 46 zones frozen by `ForceEmergencyBox` (#25).
/// 47 requested and actual soldier weapon stance, SetAlwaysAttentive.
/// 48 the victims of a knight's charge.
/// 49 `CheckFor` state (the man checked, sync waypoint, meters, route) and the last alarm tick.
/// 50 shield target between clicks and QuickCommand::Protect.
/// 51 sword blows whose blade still travels, Little John's turn under a rider.
/// 53 the icon over a soldier's head (52 was never used).
/// 54 whom a daze awaits after the get-up.
/// 55 falls after a crossing, the input lock; script steps: turning actors, entering walks, camera ramp and serial,
/// cancelled orders.
/// 57 the heroes' last steps, for the lead of arrows, and the door outline. 56 was never used.
/// 58 NPCs turning on the spot, the sight meter of objects.
/// 61 places in a fight, the sword stance. 59, 60 and 62 were never released.
/// 63 the drop off a ladder, walkers' detours round each other.
/// 65 neighbours in the battle line, a patrol chief's last report. 64 and 66 were never released.
/// 67 reinforcements for fallen merry men, the weights of the music, the names of merry men, the speed of carts.
/// 69 whether a walk is to a place only. 68 is taken by another branch.
pub const SAVE_VERSION: u16 = 70;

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
    pub shield_aim: Option<(usize, usize)>,
    pub script_focus: Option<(f32, f32)>,
    pub show_minimap: bool,
    pub show_objectives: bool,
    pub show_enemy_fov: bool,
    pub minimap_reveal: crate::ui::hud::MinimapReveal,
    pub music_track: Option<String>,
    pub music_pos_secs: f64,
    /// `MissionMusic::weights`.
    pub music_weights: [u16; 3],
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
            shield_aim: None,
            script_focus: None,
            show_minimap: true,
            show_objectives: true,
            show_enemy_fov: false,
            minimap_reveal: crate::ui::hud::MinimapReveal::default(),
            music_track: None,
            music_pos_secs: 0.0,
            music_weights: [0; 3],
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

/// Encode the mission state as `.rhsav` bytes (default heroes, no campaign).
pub fn encode_mission_save(
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
) -> Result<Vec<u8>> {
    encode_mission_save_with_team(header, session, scene, script, &[])
}

/// The same with the deployed hero `.rhs` stems.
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
    pw.since(67, |w| w.put(&scene.reinforce));
    pw.put(session);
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
    fw.put(&header.difficulty);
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
    let difficulty = r.get()?;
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
    /// Men who joined since the mission began: `crate::reinforce::restore` puts them back before [`Self::restore`].
    pub reinforce: crate::reinforce::Reinforcements,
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
    let reinforce = pr.since(67, |r| r.get())?.unwrap_or_default();
    let state_offset = payload.len() - pr.remaining();
    Ok(DecodedSave { header, team, campaign, reinforce, state_offset, payload })
}

impl DecodedSave {
    /// Deployed team slice for `Scene::load_with_team` (`None` when loaded with default SCOT heroes).
    pub fn team_for_load(&self) -> Option<&[String]> {
        (!self.team.is_empty()).then_some(self.team.as_slice())
    }

    /// Apply the save onto a freshly loaded `scene` and `script`; discard them on error.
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
        let session = r.get()?;
        read_scene(&mut r, scene)?;
        scene.reinforce = self.reinforce.clone();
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

pub fn save_snapshot(
    path: &Path,
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
    campaign: Option<&MissionCampaign>,
) -> Result<()> {
    let bytes = encode_snapshot(header, session, scene, script, team, campaign)?;
    write_atomic(path, &bytes).with_context(|| format!("writing {}", path.display()))
}

/// The bytes [`save_snapshot`] writes, kept in memory (the rewind) **[eng]**.
pub fn encode_snapshot(
    header: &SaveHeader,
    session: &SessionState,
    scene: &crate::scene::Scene,
    script: Option<&ScriptRuntime>,
    team: &[String],
    campaign: Option<&MissionCampaign>,
) -> Result<Vec<u8>> {
    encode_with(BinWriter::new(), SAVE_VERSION, header, session, scene, script, team, campaign)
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

// ------ Session ------

/// Fields written by their owners' own serializers.
macro_rules! foreign {
    ($($t:ty: $save:ident, $restore:ident;)*) => {$(
        impl Bin for $t {
            fn write(&self, w: &mut BinWriter) {
                self.$save(w);
            }
            fn read(r: &mut BinReader<'_>) -> Result<Self> {
                Self::$restore(r)
            }
        }
    )*};
}
foreign! {
    crate::actions::quick::QuickActions: serialize_state, deserialize_state;
    crate::climb::ClimbState: serialize_state, restore_state;
}

tagged!(Difficulty, "difficulty" { 0 => Easy, 1 => Medium, 2 => Hard });

impl Bin for Order {
    fn write(&self, w: &mut BinWriter) {
        w.u8(self.tag());
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        Order::from_tag(r.u8()?)
    }
}

record!(RevealEntry { scroll, pos, shown });
record!(MinimapReveal { entries, timer, popped });
// `minimap_reveal`: v12, `0x549650`. `quick_actions`: v13, `0x493da0`.
record!(SessionState {
    time_bits, sim_tick, cam_x, cam_y, cam_zoom, selected_heroes, armed, script_focus, show_minimap, show_objectives,
    show_enemy_fov, minimap_reveal, music_track, music_pos_secs, quick_actions, shield_aim since 50 = None,
    music_weights since 67 = [0; 3],
});

// ------ Scene ------

impl Part for Sprite {
    fn save(&self, w: &mut BinWriter) {
        w.put(&self.group);
        w.put(&self.pos);
        w.put(&self.origin);
        w.put(&self.sort_y);
        w.put(&self.anim);
        w.put(&self.walk.is_some());
        w.put(&self.hidden);
        w.put(&self.anim_start);
        w.put(&self.anim_hold);
        w.put(&self.motion);
    }
    fn load(&mut self, r: &mut BinReader<'_>) -> Result<()> {
        self.group = r.get()?;
        self.pos = r.get()?;
        self.origin = r.get()?;
        self.sort_y = r.get()?;
        self.anim = r.get()?;
        if !r.bool()? {
            self.walk = None;
        }
        self.hidden = r.get()?;
        self.anim_start = r.get()?;
        self.anim_hold = r.get()?;
        self.motion = r.get()?;
        Ok(())
    }
}

record!(crate::reinforce::Reinforcements { seen, offered, called, joined });
record!(crate::reinforce::Joined { rhs, sprite, fallen });
record!(PathPoint { pos, area, layer, link });
record!(Mover {
    pos, area, layer, dir, path, next, running, anim, group, frame, frame_tick, anim_start, ticks, crouched, climb,
    speed since 35 = crate::orders::SPEED, weapon_ready since 47 = false,
    avoid since 63 = Default::default(),
});

impl Bin for crate::avoid::Avoid {
    fn write(&self, w: &mut BinWriter) {
        w.put(&(self.on, self.tries));
        w.put(&(self.seen, self.heading));
        w.put(&self.to_place);
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        let ((on, tries), (seen, heading)) = (r.get()?, r.get()?);
        let to_place = r.version() >= 69 && r.get()?;
        Ok(Self { on, tries, seen, heading, to_place, ..Default::default() })
    }
}

/// Per nav link: enabled, door active, door lock flags.
type NavLinks = Vec<(bool, bool, [bool; 4])>;

fn write_scene(w: &mut BinWriter, s: &crate::scene::Scene) {
    w.vec(&s.sprites, |w, sp| sp.save(w));
    let links: Option<NavLinks> =
        s.nav.as_ref().map(|nav| nav.links.iter().map(|l| (l.enabled, l.door_active, l.door_flags)).collect());
    w.put(&links);
    write_ai(w, &s.ai);
    s.actions.serialize_state(w);
    write_world_objects(w, &s.world);
}

/// Load into the scene's existing items, which must be as many as the save has.
fn load_each<T: Part>(r: &mut BinReader<'_>, items: &mut [T], what: &str, side: &str) -> Result<()> {
    let n = r.u32()? as usize;
    if n != items.len() {
        bail!("{what} count mismatch (save {n}, {side} {})", items.len());
    }
    items.iter_mut().try_for_each(|item| item.load(r))
}

fn read_scene(r: &mut BinReader<'_>, s: &mut crate::scene::Scene) -> Result<()> {
    load_each(r, &mut s.sprites, "sprite", "scene")?;
    let n_sprites = s.sprites.len();
    let nav_links: Option<NavLinks> = r.get()?;
    if let (Some(nav), Some(links)) = (s.nav.as_mut(), nav_links) {
        // Saves up to v54 may predate the overlapping jump links, which `NavMesh::add_jumps` appends after
        // all others: those keep their loaded state.
        if links.len() > nav.links.len() || (links.len() < nav.links.len() && r.version() > 54) {
            bail!("nav link count mismatch (save {}, scene {})", links.len(), nav.links.len());
        }
        for (l, (en, active, flags)) in nav.links.iter_mut().zip(links) {
            (l.enabled, l.door_active, l.door_flags) = (en, active, flags);
        }
    }
    read_ai(r, &mut s.ai)?;
    if s.ai.npcs.iter().any(|n| n.sprite >= n_sprites)
        || s.ai.fights.iter().any(|&(h, g)| h >= n_sprites || g >= n_sprites)
        || s.ai.examined.iter().any(|&(_, b)| b >= n_sprites)
        || s.ai.sight_cache.keys().any(|&(o, t)| o >= n_sprites || t >= n_sprites)
    {
        bail!("AI references a missing sprite");
    }
    s.actions.restore_state(r)?;
    if s.actions.turning.keys().chain(s.actions.stances.keys()).any(|&k| k >= n_sprites) {
        bail!("Actions reference a missing sprite");
    }
    read_world_objects(r, &mut s.world)?;
    s.world.bonuses.restore_clovers(&mut s.sprites);
    // Door trigger activation (`SetDoorActivation` #191) lives in `PatchSystem::door_enabled`.
    if let Some(nav) = s.nav.as_mut() {
        for (d, &on) in s.world.patches.door_enabled.iter().enumerate() {
            nav.set_door_trigger(d, on);
        }
        s.world.patches.sync_holes(nav);
    }
    Ok(())
}

// ------ AI ------

tagged!(AiEvent, "AiEvent" {
    0 => ReachPoint { sprite, path, wp },
    1 => Detected { npc, hero },
    2 => Alert { npc, pos },
    3 => ReachedHero { npc, hero },
    4 => AdversaryWeak { npc, target },
    5 => SearchNothingFound { npc },
});
record!(SeekStep { pos, layer, dirs, point, active, house });
tagged!(Role, "Role" { 0 => Guard, 1 => Friendly, 2 => Civilian });
record!(Cursor { index, prev, forward });
record!(AiNpc {
    sprite, actor, role, squad, path, path2, cursor, main, sub, until, prog, advance, posted, home, running, head,
    tracking, meter, score, idle_ticks, target, last_seen, lost, heard, goal, next_repath, locked, locks, fails,
    contact, ranged, body, known, body_meter, next_act, loot_before since 45 = 0,
    attentive since 47 = false, weapon_wanted since 47 = false, victims since 48 = Vec::new(),
    charly since 49 = Default::default(), alarmed_at since 49 = None, marker since 53 = Default::default(),
    object_meter since 58 = 0.0, object_input since 58 = 0.0,
    blows since 58 = [0; 3], placing since 61 = 0, bodies since 61 = Vec::new(), loot since 61 = Vec::new(), rushes since 61 = false,
    beside since 65 = [None; 2],
});
record!(crate::ai::marker::Marker { kind, until, state });
record!(crate::ai::charly::Charly { npc, sync, acc, step, meter, score, route });
tagged!(Cmd, "Cmd" {
    0 => Reverse, 1 => Skip, 2 => Goto(a), 3 => Face(a), 4 => Wait(a), 5 => CheckFor(a, b),
    6 => CheckForSync(a, b, c), 7 => Post, 8 => SetPath(a), 9 => Run, 10 => Walk, 11 => LookLeft, 12 => LookRight,
    13 => Bend(a), 14 => PatrolStop, 15 => PatrolDirection(a), 16 => PatrolStart, 17 => End(a),
});

record!(crate::ai::Queued { ev, relayed since 35 = false });
record!(crate::ai::radio::Radio {
    link, pos, kind, route, group, since, missing since 45 = None, meeting since 45 = None, facing since 45 = None,
});
record!(crate::ai::house::Exit { door, at, place, opponent });
record!(crate::ai::patrol::TrailPoint { pos, area, layer, dir, dist });
record!(crate::ai::patrol::Group { men, absent, stopped, trail, back, reported since 65 = false });
record!(crate::ai::patrol::Patrols { groups, chief, facing, last_event, formed });
record!(crate::ai::phalanx::Phalanx { prev, next, slot, bearer_of, retired, advanced });
record!(crate::ai::archery::Archery { posts, barred, quiver });
part!(crate::ai::Ai {
    enabled, perception, range, forest, rng, events, npcs, strike_fatigue, invisible, turn_wait, seek_queue,
});

fn write_ai(w: &mut BinWriter, ai: &crate::ai::Ai) {
    ai.save(w);
    w.vec(&ai.seek_points, |w, p| w.put(&(p.busy, p.taken)));
    // v12: search flags (`[esi+0x134]`) and beggar-inspection queue (`[esi+0x78]`) of `0x43a220`.
    w.put(&ai.seek_flags);
    w.put(&ai.seek_beggars);
    // Officer reports and bush checks.
    ai.serialize_radio(w);
    // Cheat PAM (`0x6c07de`).
    w.put(&ai.stupid_melee);
    // v18 phalanx, v25 archers on `NLIP` paths, v21 `SetAIState(npc, 7)` holds, v27 what held NPCs saw.
    w.put(&ai.phalanx);
    w.put(&ai.archery);
    w.put(&ai.script_hold);
    ai.serialize_script_watch(w);
    w.since(35, |w| w.put(&ai.patrols));
    // v38 sword opponents, v39 bodies looked at, v43 perception item cache.
    w.since(38, |w| w.put(&ai.fights));
    w.since(39, |w| w.put(&ai.examined));
    w.since(43, |w| w.put(&ai.sight_cache));
    w.since(45, |w| {
        w.put(&ai.brawl_rivals);
        w.put(&ai.brawl_victims);
        w.put(&ai.house_exits);
    });
}

fn read_ai(r: &mut BinReader<'_>, ai: &mut crate::ai::Ai) -> Result<()> {
    ai.load(r)?;
    ai.restore_seek_point_states(&r.get::<Vec<_>>()?);
    ai.seek_flags = r.get()?;
    ai.seek_beggars = r.get()?;
    ai.deserialize_radio(r)?;
    ai.stupid_melee = r.get()?;
    ai.phalanx = r.get()?;
    ai.archery = r.get()?;
    ai.script_hold = r.get()?;
    ai.restore_script_watch(r)?;
    // Older saves: the groups form, the fighting pairs are found and bodies are looked at again.
    ai.patrols = r.since(35, |r| r.get())?.unwrap_or_default();
    ai.fights = r.since(38, |r| r.get())?.unwrap_or_default();
    ai.examined = r.since(39, |r| r.get())?.unwrap_or_default();
    ai.sight_cache = r.since(43, |r| r.get())?.unwrap_or_default();
    ai.brawl_rivals = r.since(45, |r| r.get())?.unwrap_or_default();
    ai.brawl_victims = r.since(45, |r| r.get())?.unwrap_or_default();
    ai.house_exits = r.since(45, |r| r.get())?.unwrap_or_default();
    ai.rebuild_sprite_index();
    Ok(())
}

// ------ WorldObjects ------

part!(Scroll { status, collected, sprite });
record!(ScrollEvent => Self::Collected { scroll, hero, text_id, consumable });
part!(Cart { pos, facing, next_wp, speed, accel since 67 = 0.0, target_speed since 67 = 0.0, active, moving, anim_start, riders });
// `opening`: v13, activation animation still playing (`patch+0xb`).
part!(crate::world::patches::PatchState { active, anim_active, flag_c, activated_at, opening });
part!(Bonus { collected, sprite, value });
record!(BonusEvent => Self::Collected { bonus, hero, kind, value });
part!(Target { flags, active, sprite });
tagged!(TargetInteractKind, "TargetInteractKind" {
    0 => Skill17, 1 => Kick, 2 => Lever, 3 => Search, 4 => Take, 5 => NamedHandle,
});
tagged!(TargetEvent, "TargetEvent" {
    0 => Interact { target, hero, kind },
    1 => Arrow { target, hero },
    2 => Stone { target, hero },
    3 => Apple { target, hero },
    4 => Heal { target, hero },
    5 => Listen { target, hero },
});

/// A bonus dropped during the mission (`index` is not saved).
struct Dropped(Bonus);

impl Bin for Dropped {
    fn write(&self, w: &mut BinWriter) {
        let b = &self.0;
        w.put(&b.kind);
        w.put(&b.value);
        w.put(&b.x);
        w.put(&b.y);
        w.put(&b.facing);
        w.put(&b.layer);
        w.put(&b.area);
        w.put(&b.collected);
        w.put(&b.sprite);
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        Ok(Dropped(Bonus {
            index: 0,
            kind: r.get()?,
            value: r.get()?,
            x: r.get()?,
            y: r.get()?,
            facing: r.get()?,
            layer: r.get()?,
            area: r.get()?,
            collected: r.get()?,
            sprite: r.get()?,
        }))
    }
}

part!(crate::world::patches::PatchSystem { mask_enabled, obstacle_enabled, door_enabled, door_flags });
part!(crate::world::bonuses::BonusSystem { clovers, lucky });
impl Part for crate::world::beggars::BeggarSystem {
    fn save(&self, w: &mut BinWriter) {
        w.put(&self.holding);
        w.put(&self.carried_scrolls);
        w.put(&self.held);
        w.put(&self.take_pending);
        // The NPCs who had just handed theirs over.
        w.until(70, |w| w.put(&Vec::<usize>::new()));
        w.put(&self.script_sync);
    }
    fn load(&mut self, r: &mut BinReader<'_>) -> Result<()> {
        self.holding = r.get()?;
        self.carried_scrolls = r.get()?;
        self.held = r.get()?;
        self.take_pending = r.get()?;
        if r.version() < 70 {
            let _: Vec<usize> = r.get()?;
        }
        self.script_sync = r.get()?;
        Ok(())
    }
}

fn write_world_objects(w: &mut BinWriter, wo: &crate::world::WorldObjects) {
    w.vec(&wo.scrolls.scrolls, |w, s| s.save(w));
    w.put(&wo.scrolls.pending.first().copied());
    w.since(40, |w| w.vec(wo.scrolls.pending.get(1..).unwrap_or_default(), |w, p| w.put(p)));
    w.put(&wo.scrolls.events);
    w.vec(&wo.carts.carts, |w, c| c.save(w));
    w.vec(&wo.patches.patches, |w, p| p.save(w));
    wo.patches.save(w);
    w.vec(wo.patches.door_alt_flags(), |w, f| w.put(f));

    let (base, dropped) = wo.bonuses.bonuses.split_at(wo.bonuses.base_count());
    w.vec(base, |w, b| b.save(w));
    w.vec(dropped, |w, b| Dropped(b.clone()).write(w));
    wo.bonuses.save(w);
    w.put(&wo.bonuses.pending.first().copied());
    w.since(41, |w| w.vec(wo.bonuses.pending.get(1..).unwrap_or_default(), |w, p| w.put(p)));
    w.put(&wo.bonuses.events);
    w.vec(wo.bonuses.pending_action_effects(), |w, e| w.put(e));

    w.vec(&wo.targets.targets, |w, t| t.save(w));
    w.put(&wo.targets.pending.first().copied());
    w.since(40, |w| w.vec(wo.targets.pending.get(1..).unwrap_or_default(), |w, p| w.put(p)));
    w.put(&wo.targets.events);

    // Beggars (v11): payments per beggar (`+0x704`), NPC-held scrolls and the take-scroll order.
    let bg = &wo.beggars;
    w.put(&bg.paid_counts());
    bg.save(w);
}

fn read_world_objects(r: &mut BinReader<'_>, wo: &mut crate::world::WorldObjects) -> Result<()> {
    load_each(r, &mut wo.scrolls.scrolls, "scroll", "scene")?;
    let first: Option<(usize, usize)> = r.get()?;
    wo.scrolls.pending = first.into_iter().collect();
    if let Some(rest) = r.since(40, |r| r.get::<Vec<(usize, usize)>>())? {
        wo.scrolls.pending.extend(rest);
    }
    wo.scrolls.events = r.get()?;
    load_each(r, &mut wo.carts.carts, "cart", "scene")?;
    load_each(r, &mut wo.patches.patches, "patch", "scene")?;
    wo.patches.load(r)?;
    wo.patches.set_door_alt_flags(r.get()?);

    let base = wo.bonuses.base_count();
    load_each(r, &mut wo.bonuses.bonuses[..base], "bonus", "scene")?;
    let dropped: Vec<Dropped> = r.get()?;
    wo.bonuses.restore_dynamic_bonuses(dropped.into_iter().map(|d| d.0).collect());
    wo.bonuses.load(r)?;
    let first: Option<(usize, usize)> = r.get()?;
    wo.bonuses.pending = first.into_iter().collect();
    if let Some(rest) = r.since(41, |r| r.get::<Vec<(usize, usize)>>())? {
        wo.bonuses.pending.extend(rest);
    }
    wo.bonuses.events = r.get()?;
    wo.bonuses.restore_pending_action_effects(r.get()?);

    load_each(r, &mut wo.targets.targets, "target", "scene")?;
    let first: Option<(usize, usize, crate::world::TargetInteractKind)> = r.get()?;
    wo.targets.pending = first.into_iter().collect();
    if let Some(rest) = r.since(40, |r| r.get::<Vec<(usize, usize, crate::world::TargetInteractKind)>>())? {
        wo.targets.pending.extend(rest);
    }
    wo.targets.events = r.get()?;

    let paid: Vec<usize> = r.get()?;
    if paid.len() != wo.beggars.beggars.len() {
        bail!("beggar count mismatch (save {}, scene {})", paid.len(), wo.beggars.beggars.len());
    }
    let bg = &mut wo.beggars;
    bg.set_paid_counts(&paid);
    bg.load(r)?;
    bg.events.clear();
    Ok(())
}

// ------ ScriptRuntime ------

record!(Gate { flags, activation });
record!(PatchState { active, anim_active, flag_c, entity });
record!(Objective { text, primary, done });
record!(Message { target, msg, a1, a2 });
tagged!(Outcome, "Outcome" { 0 => Victory, 1 => Defeat });
tagged!(AnimMode, "AnimMode" { 0 => Loop, 1 => Once, 2 => Freeze });
record!(AnimState { id, start, mode });
tagged!(Arrival, "Arrival" { 0 => Stand, 1 => Face(d), 2 => EnterBuilding, 3 => Message(t, msg, a1, a2) });
record!(Movement { target, near, speed, anim, arrival, delegated, direct since 55 = false, protected since 57 = false });
part!(Entity {
    pos, dir, layer, sprite, active, removed, invisible, blipped, dead, ko, tied, ai_locked, ai_lock_queues, scripted,
    anim, path, walk_style, post, properties, custom, alert, ai_state, posture, action_state, attentive, emoticon,
    minimap, scroll_status, building, subordinates, character_available, moving, money, carried_scroll,
    forbidden_remarks, combat_trainer, take_target, turn_to since 55 = None,
});
tagged!(UiEvent, "UiEvent" {
    0 => Popup { text },
    1 => Speech { speaker, text },
    2 => Dialog { text },
    3 => ObjectiveAdded { text, primary },
    4 => ObjectiveDone { text },
});
tagged!(WorldOp, "WorldOp" {
    0 => Patch { patch, active },
    1 => PatchAnim { patch, active },
    2 => PatchFlagC { patch, value },
    3 => Door { gate, open },
    4 => ScrollStatus { scroll, status },
    5 => Noise { pos, area, layer, radius },
    6 => Stare { entity, at, ticks },
    7 => AlertPath { entity },
    8 => Pain { entity, health, ko },
    9 => AbortOrder { entity },
    10 => Place { entity, pos, area, layer },
    11 => House { entity, building },
    12 => Unlocked { entity },
    13 => Tenant { entity, building },
});
tagged!(SoundEvent, "SoundEvent" {
    0 => Play(s), 1 => Stop(s), 2 => Destroy(s), 3 => StopAll, 4 => RestartAmbient, 5 => Effect { id, pos },
    6 => Jingle(id),
});

record!(crate::script::host::VictoryGate { reached, ask, prompt, leave_button, leave, end });
record!(crate::script::host::RepulsivePoint { pos, radius, strength, kind });
record!(crate::script::host::Spar { opponent, phase, until, strike });
part!(crate::script::world::World { temps, gates, patches, pcs });

fn write_script(w: &mut BinWriter, rt: &ScriptRuntime) {
    w.put(&rt.vm.g_vars);
    w.u32(rt.vm.instances.len() as u32);
    for (class, i) in rt.vm.instances.iter().enumerate() {
        w.put(&class);
        w.put(&i.h_vars);
    }

    let hw = &rt.host.world;
    w.vec(&hw.entities, |w, e| e.save(w));
    hw.save(w);

    rt.host.save(w);

    rt.player.save(w);
    rt.save(w);
    w.put(&rt.host.spars);
}

fn read_script(r: &mut BinReader<'_>, rt: &mut ScriptRuntime) -> Result<()> {
    rt.vm.g_vars = r.get()?;
    let n = r.u32()? as usize;
    if n != rt.vm.instances.len() {
        bail!("VM instance count mismatch (save {n}, script {})", rt.vm.instances.len());
    }
    for (class, i) in rt.vm.instances.iter_mut().enumerate() {
        let ci: usize = r.get()?;
        if ci != class {
            bail!("VM instance class index mismatch ({ci} != {class})");
        }
        i.h_vars = r.get()?;
    }

    let hw = &mut rt.host.world;
    load_each(r, &mut hw.entities, "script entity", "scene")?;
    hw.load(r)?;

    rt.host.load(r)?;

    rt.player.load(r)?;
    rt.load(r)?;
    // Older saves end before sparring bouts.
    rt.host.spars = if r.remaining() > 0 { r.get()? } else { Default::default() };
    Ok(())
}
