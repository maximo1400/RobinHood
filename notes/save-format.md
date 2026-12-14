# Persistence & Save Format (`engine/src/save/`)

This document specifies the clean-room persistence formats used by `rhviewer` (Workstream Y). The original 2002 retail `.sav` format is not reproduced; `robinhood-rs` uses its own versioned TOML and binary formats.

## 1. File Locations

Resolved via XDG Base Directory variables on Linux/Unix (and platform equivalents on macOS/Windows):

| Artifact | Path | Override env var |
| --- | --- | --- |
| Settings | `$XDG_CONFIG_HOME/robinhood-rs/settings.toml` (fallback `~/.config/robinhood-rs/settings.toml`) | `XDG_CONFIG_HOME` |
| Campaign progress | `$XDG_DATA_HOME/robinhood-rs/campaign.toml` (fallback `~/.local/share/robinhood-rs/campaign.toml`) | `XDG_DATA_HOME` |
| Quicksave (`F5`/`F9`) | `$XDG_DATA_HOME/robinhood-rs/saves/quicksave.rhsav` | `XDG_DATA_HOME` |
| Manual slots (`1..=8`) | `$XDG_DATA_HOME/robinhood-rs/saves/slot_01.rhsav` … `slot_08.rhsav` | `XDG_DATA_HOME` |

All writes go through `write_atomic` (sibling `.tmp` file + atomic `rename`).

---

## 2. Settings (`settings.toml`, version `1`)

Written whenever Options are changed/confirmed (`Command::ApplySettings`) and loaded at startup before `Menu` and `Audio` are initialized.

```toml
# robinhood-rs settings
version = 1
fx_volume = 0.8500
music_volume = 0.7000
dialogue_volume = 0.9000
transparent_shadows = true
alpha_fov = true
display_outlines = true
difficulty = "medium"   # "easy" | "medium" | "hard"
key_set = "default1"    # "default1" | "default2"
```

- Missing file or omitted keys fall back to `MenuSettings::default()`.
- Volumes are clamped to `[0.0, 1.0]`.
- `version > 1` is rejected with an error (falling back to defaults with a warning on startup).

---

## 3. Campaign Progress (`campaign.toml`, version `6`; older files are read/migrated on load — v5 adds the `profile.cpf` base levels to pre-v5 heroes' `exp`; v6 adds `relics = [i, ..]`, the royal treasures collected (`campaign+0x84`, relic indices `0..=6` in pickup order), and credits pre-v6 files with the relics of the relic missions already won — see `notes/campaign.md` "Royal treasures")

The v4→v5 migration cannot tell a hero's `[0, 0]`-based levels from absolute levels written by
`#242 SetExperiences`, but no shipped script calls `#242` (all 39 `.scb` under `DATA/Levels`
disassembled with `tools/rhscript.py`; the only experience native is H07's
`#241 SetProfileExperiences(3, 50, 0)`, a Merry Man, which the migration skips) **[obs]**. So adding the
base to every pre-v5 hero is safe for shipped content; a modded `#242` on a hero would be
double-counted **[eng]**.

Tracks `crate::campaign::Campaign` across sessions (`CAMPAIGN_VERSION = 3`):

```toml
# robinhood-rs campaign progress
version = 3
renown = 2
rng = 123456789
random_appearance = true
done = ["HA", "SA"]
expired = []
offer = ["EZ"]
defeated = []
blazons = 0
tactical = []
difficulty = 1

[age]
"HA" = 1
"SA" = 1

[failed]
"SA" = 1
```

- `done`: mission IDs won.
- `defeated`: strategic missions lost (defeat or expiry, offer state `2`; also satisfies `requires`).
- `expired`: strategic missions that timed out unplayed.
- `offer`: ordered list of mission IDs currently offered on this campaign turn (restored directly into `Campaign::offer`, avoiding re-rolling `rng` on load).
- `age`: turns each mission has spent on offer.
- `failed`: per-mission defeat counts recorded on `Outcome::Defeat`.
- `renown`: completed campaign mission counter.
- `rng`: 32-bit LCG state of `Campaign::rng`.
- `blazons`, `strategic`, `tactical`, `[price]`, `defence_result`, `difficulty`: strategic coat-of-arms state added in v3 (alongside v2 fields `chosen`, `current`, `previous`, `level`, `money`, `prepare`, `flag_1c0`, `current_over`, `history`, `band`, `lost`, `team`, `[values]`).
- When `Campaign::has_progress()` is true, the Main Menu replaces `"Play!"` with `"Continue"` and `"New game"`.

### 3.1 Mission campaign snapshot

Versions 33–36 read a sibling `<slot>.campaign.toml` (`MissionCampaign` in `engine/src/save/campaign.rs`) containing `mission` (`.rhm` stem), optional `[start]` (`Campaign.bck` snapshot taken when the mission started for defeat/retry restoration), and `[live]` (campaign state at save time). Loading the slot restores both, and `delete_slot` removes the sidecar together with the `.rhsav`.

---

Version 37 embeds the same text before the team in the compressed payload. A synced temporary file replaces the entire slot in one rename, followed on Unix by a directory sync. Any leftover sidecar is ignored until slot deletion.

## 4. Mission Savegames (`.rhsav`, versions `33`–`38`)

Binary little-endian stream (`engine/src/save/codec.rs`). Floating-point values (`f32`/`f64`) are encoded via `.to_bits()` / `f*::from_bits()` for bit-exact deterministic restoration.

### 4.1 Container Layout

Uncompressed header prefix (allows `list_slots()` to scan all slots without decompressing payloads):

| Offset / Field | Type | Description |
| --- | --- | --- |
| `magic` | `[u8; 6]` | `"RHSAV\0"` |
| `version` | `u16` | `38`, see `save/mission.rs` for changes since v19. Earlier history (v5: purse/apple/catapult/whistle/meat; v6: net/wasps/ale/strangle/items/missiles; v7: deployed `team` `.rhs` stem list in payload; v11: beggars; v12: `minimap_reveal` queue, `AiEvent::SearchNothingFound`, `seek_flags`, `seek_beggars`; v13: QuickAction slots in `SessionState`, patch `opening`; v15/16: cheat state, `Ai::stupid_melee` after the radio state and `Actions::invulnerable` after the disguises; v16 also: `Actions::experience` (per-sprite `[combat, archery]` level `i32` + progress `u32`) and `Actions::level_ups` `u32` after `invulnerable`; v17: shield `cover` flag; v18: phalanx state; v19: each wasp's heading `vel` (3 × `f32`) after its `pos`) |
| `mission_name` | `str` | `.rhm` stem (e.g. `"H01_Lin_VL"`), encoded as `u32 len + UTF-8` |
| `mission_title` | `str` | Localized title from `.red` for UI display |
| `timestamp_secs` | `u64` | Save wall-clock timestamp (Unix UTC seconds) |
| `sim_tick` | `u64` | Simulation tick at save time (`25 ticks/s`) |
| `in_campaign` | `bool` (`u8`) | Whether victory/defeat updates `Campaign` |
| `difficulty` | `u8` | `0 = Easy`, `1 = Medium`, `2 = Hard` |
| `header_crc32` | `u32` | Since v34, CRC32 of all bytes from magic through difficulty. Absent in v33. |
| `payload_raw_len` | `u32` | Uncompressed payload length in bytes (max 64 MiB) |
| `payload_crc32` | `u32` | IEEE 802.3 CRC32 of the uncompressed payload |
| `compressed_len` | `u32` | Zlib-compressed payload length |
| `compressed_bytes` | `[u8; compressed_len]` | Zlib stream (`flate2`) |

### 4.2 Compressed Payload Sections

On load, `decode_mission_save` verifies the CRC32 and reads the deployed `team` list (`Vec<String>`, empty when loaded with default SCOT heroes) from the start of the payload so the file is self-contained even without a `<slot>.campaign.toml` sidecar. `Scene::load_with_team` (passing `decoded.team_for_load()`) and `ScriptRuntime::load` (without `ScriptRuntime::start`) reconstruct all immutable level/mission/profile/script assets and per-hero item prop pools in deterministic order; the payload then restores every mutable runtime field in order:

1. **Campaign and deployed team**:
   - (v37) `Option<String>` with the mission campaign snapshot (§3.1).
   - (v38, in the AI part after the patrol groups) sword opponents, list of `(hero, NPC)` sprite index pairs.
   - (v39, next) dead or tied bodies a man has looked at, list of `(NPC index, body sprite index)`.
   - `team: Vec<String>` — `.rhs` hero stems passed to `Scene::load_with_team` (empty = default SCOT heroes).
2. **`SessionState`**:
   - `time_bits: u64`, `sim_tick: u64`
   - Camera `(cam_x, cam_y, cam_zoom)`, `script_focus: Option<(f32, f32)>`
   - `selected_heroes: Vec<usize>`, `armed: Option<Order>`
   - HUD toggles (`show_minimap`, `show_objectives`, `show_enemy_fov`) and beggar minimap reveal queue (`minimap_reveal`: `entries: Vec<(scroll, pos, shown)>`, `timer: u32`, `popped: bool`, v12)
   - Music resume state (`music_track: Option<String>`, `music_pos_secs: f64`)
   - (v13) `quick_actions` (`actions::quick::QuickActions::serialize_state`; the original saves the slots with the PC, `0x493da0`): per hero `usize` + 3 slots of `QuickCommand` lists (tag `0` Move `hero, target, run` / `1` Action `hero, Order tag, target` / `2` Context `hero, target, modifier` / `3` Collect `hero, scroll`), `planning: Option<usize>`, `fresh` heroes, `playback` queues per hero, `issued` heroes. The "Start QuickActions" double-tap window (wall clock) is not saved. Test: `actions::quick::tests::slots_plan_mode_and_playback_round_trip`, and `main.rs` `session_load_saved_restores_custom_campaign_team`.
3. **`Scene` runtime state**:
   - `sprites`: count-verified against `Scene::sprites.len()`; per sprite: `group`, `pos`, `origin`, `sort_y`, `anim`, `has_walk` (clears `walk` if false), `hidden`, `anim_start`, `anim_hold`, `motion: Option<Mover>` (`pos`, `area`, `layer`, `dir`, `path`, `next`, `running`, `anim`, `group`, `frame`, `frame_tick`, `anim_start`, `ticks`, `crouched`).
   - `nav`: `links[i].enabled` flags (`NavMesh`).
   - `ai` (`crate::ai::Ai`): `enabled`, `perception`, `range`, `forest`, `rng`, pending `events` (`AiEvent`, v12 adds tag 5 `SearchNothingFound`), all `npcs` (role, squad, patrol `path`/`path2`/`cursor`, `main`/`sub` state, `until` timer, `prog` `VecDeque<Cmd>`, `home`, `head`, `tracking`, `meter`, `body_meter`, `target`, `last_seen`, `lost`, `heard`, `goal`, `next_repath`, `locks`/`locked`, `fails`, `contact`, `ranged`, `body`, `known`, `next_act`, `noise`), `strike_fatigue`, `invisible`, `turn_wait`, `seek_queue`, `seek_points`, and (v12) `seek_flags` and `seek_beggars`, rebuilding `sprite_npc`.
   - `actions` (`crate::actions::Actions`): `now`, `rng`, `arrow_sprites`, `purse`, `stolen`, `items` (`pool`, `nets`, `wasps`, `nests`, `ales`, `coins`), sorted `heroes` (`ammo`, `carrying`, `health`, `max_health`, `ko`, `state`, `sword`, `recover_at`, `next_strike`, `steps`, `running`, `approaching`), sorted `npcs` (`health`, `max_health`, `ko`, `state`, `tied`, `carried_by`, `dir`, `last`, `vel`, `recover_at`, `sword`, `acts`, `running`, `netted`, `apple_until`, `drunk`), `projectiles`, `stimuli` (`noises`, `hits`), and queued `events` (`ActionEvent`, including armed `Order` tags `0..=17` and `Missile`/`Effect`/`NpcEffect` variants).
   - `world` (`crate::world::WorldObjects`): v11 appends `beggars` after `targets`: `paid_counts` (one `usize` per beggar, count checked on load), `holding`, `carried_scrolls`, `held` `(npc, scroll)`, `take_pending` `(hero, npc)`, `detached`, `script_sync` `(scroll, status)`; `events` are not saved (UI). `scrolls` (`status`, `collected`, `sprite`, `pending`, `events`), `carts` (`pos`, `facing`, `next_wp`, `speed`, `active`, `moving`, `anim_start`, `riders`), `patches` (`active`, `anim_active`, `flag_c`, `activated_at`, v13 `opening` = `patch+0xb`, then `mask_enabled`, `obstacle_enabled`, `door_enabled`, `door_flags`, alternate door flags).
4. **`Option<ScriptRuntime>`**:
   - `MissionVm`: `g_vars`, per-class `instances` (`class_index` + `h_vars`).
   - `EngineHost::world`: per-entity state (`pos`, `dir`, `layer`, `sprite`, `active`, `removed`, `invisible`, `blipped`, `dead`, `ko`, `tied`, `ai_locked`, `scripted`, `anim`, `path`, `walk_style`, `post`, sorted `properties`, sorted `custom`, `alert`, `ai_state`, `posture`, `action_state`, `attentive`, `emoticon`, `minimap`, `scroll_status`, `building`, `subordinates`, `character_available`, `moving`, `money`, `carried_scroll`, `forbidden_remarks`, `combat_trainer`, `take_target`), `temps`, `gates`, `patches`, `pcs`.
   - `EngineHost`: `camera`, `globals`, sorted `campaign`, `objectives`, `messages`, `new_sequences`, `ui_events`, `popups`, `mission_end_state`, `end_check_requested`, `outcome`, `user_locked`, `frozen`, `debrief_requested`, `ransom`, sorted `blazons`, `world_ops`, `sound_events`, `purse`, `campaign_current`, `campaign_flag_1c0`, `game_flag_57`, `engine_flag_4d84`, `context`, `self_object`, `current_handler`, `tick`, and private host fields (`popup_serial`, `rng`, `repulsors`, `selected`, `beam_me`).
   - `Player`: `finished`, `running` sequences (`Sequence` with all 44 `RecordedAction` variants, `level`, active `Wait` timers/popups/moves/camera).
   - `ScriptRuntime`: `tick`, `popup_auto_close`, `handler_calls`, `occupancy`, `popup_shown`, `started`.

---

## 5. Keybindings

- `F5`: Quicksave (`quicksave.rhsav`) during mission gameplay.
- `F9`: Quickload (`quicksave.rhsav`) from gameplay, Pause menu, or Main menu.
- Debug victory/defeat keys (behind `F12` debug toggle) were moved from `F5`/`F6` to `F7`/`F8` to avoid conflicting with `F5` quicksave.
