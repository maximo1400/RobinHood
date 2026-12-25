# Persistence & Save Format (`engine/src/save/`)

The engine uses versioned TOML and binary saves, incompatible with retail `.sav`.

## 1. File Locations

The active profile stores settings.toml, campaign.toml and saves/ under `$XDG_DATA_HOME/robinhood-rs/profiles/Profile_%03i/`. The index is profiles.toml. Without an active profile use these legacy paths (platform equivalents on macOS/Windows).

| Artifact | Path | Override env var |
| --- | --- | --- |
| Settings | `$XDG_CONFIG_HOME/robinhood-rs/settings.toml` (fallback `~/.config/robinhood-rs/settings.toml`) | `XDG_CONFIG_HOME` |
| Campaign progress | `$XDG_DATA_HOME/robinhood-rs/campaign.toml` (fallback `~/.local/share/robinhood-rs/campaign.toml`) | `XDG_DATA_HOME` |
| Quicksave (`F5`/`F9`) | `$XDG_DATA_HOME/robinhood-rs/saves/quicksave.rhsav` | `XDG_DATA_HOME` |
| Autosave **[eng]** | `$XDG_DATA_HOME/robinhood-rs/saves/autosave.rhsav` (written by the engine: 5 s of game time into a mission, then every 180 s, only in plain play: no popup, dialogue or outcome; loadable, not a save target) | `XDG_DATA_HOME` |
| Manual slots (`1..=8`) | `$XDG_DATA_HOME/robinhood-rs/saves/slot_01.rhsav` … `slot_08.rhsav` | `XDG_DATA_HOME` |

All writes go through `write_atomic` (sibling `.tmp` file + atomic `rename`).

---

## 2. Settings (`settings.toml`, v10)

Written whenever Options are changed/confirmed (`Command::ApplySettings`) and loaded at startup before `Menu` and `Audio` are initialized.

Legacy v1 keys include `fx_volume`, `music_volume`, `dialogue_volume`, `transparent_shadows`, `alpha_fov`, `display_outlines`, `difficulty` (easy/medium/hard) and `key_set` (default1/default2).

- Missing file or omitted keys fall back to `MenuSettings::default()`.
- Volumes are clamped to `[0.0, 1.0]`.
- Reject versions above 10 (warn and use defaults). Before v2, default1 migrates to WASD. Before v5, enable both animation toggles. Before v7, use wide zoom and Auto UI scale. Version 8 adds `hd_characters`, off by default and independent of `hd_backgrounds`. Version 9 adds the accessibility options (off), version 10 `gamepad` and `gamepad_cursor_speed` (on, 1.0).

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

## 4. Mission saves (`.rhsav`, versions 33–53)

Binary little-endian stream (`engine/src/save/codec.rs`). Floating-point values (`f32`/`f64`) are encoded via `.to_bits()` / `f*::from_bits()` for bit-exact deterministic restoration.

### 4.1 Container Layout

Uncompressed header prefix (allows `list_slots()` to scan all slots without decompressing payloads):

| Offset / Field | Type | Description |
| --- | --- | --- |
| `magic` | `[u8; 6]` | `"RHSAV\0"` |
| `version` | `u16` | 53. Readers accept 33–53; 51 and 52 are reserved. |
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

Check CRC32, read the optional campaign snapshot and deployed team, then reconstruct immutable assets and item pools in deterministic order. Load scripts without starting them. Restore mutable state in stream order.

1. **Campaign and deployed team**:
   - (v37) `Option<String>` with the mission campaign snapshot (§3.1).

   - `team: Vec<String>` — `.rhs` hero stems passed to `Scene::load_with_team` (empty = default SCOT heroes).
   - v64 appends the reinforcements: `seen`, `offered` (hero sprites), `called` `(hero, tick)`, `joined` `(rhs, sprite, fallen)`. The men who joined are added to the scene and script before the state is read. Older saves read none.
2. **`SessionState`**:
   - `time_bits: u64`, `sim_tick: u64`
   - Camera `(cam_x, cam_y, cam_zoom)`, `script_focus: Option<(f32, f32)>`
   - `selected_heroes: Vec<usize>`, `armed: Option<Order>`
   - HUD toggles (`show_minimap`, `show_objectives`, `show_enemy_fov`) and beggar minimap reveal queue (`minimap_reveal`: `entries: Vec<(scroll, pos, shown)>`, `timer: u32`, `popped: bool`, v12)
   - Music resume state (`music_track: Option<String>`, `music_pos_secs: f64`)
   - (v13) `quick_actions` (`actions::quick::QuickActions::serialize_state`; the original saves the slots with the PC, `0x493da0`): per hero `usize` + 3 slots of `QuickCommand` lists (tag `0` Move `hero, target, run` / `1` Action `hero, Order tag, target` / `2` Context `hero, target, modifier` / `3` Collect `hero, scroll`), `planning: Option<usize>`, `fresh` heroes, `playback` queues per hero, `issued` heroes.
3. **`Scene` runtime state**:
   - v48 appends `victims` (indices of the men a charging knight still has to run down) to `AiNpc`; older saves read it empty.
   - v49 appends the `CheckFor` state (`charly`) to `AiNpc` and the last alarm tick (`alarmed_at`).
   - v51 appends `swings` to the actions: sword blows whose blade still travels (`by`, `slot`, `start`, `pending: Vec<(victim, tick)>`, `spin: Option<(dir, step, end)>`). Older saves read it empty.
     Then `legup_turns` (Little John → the direction he still turns to with a rider on his hands).
   - v54 appends `dazed` to the actions: the sprites that play 103 after the get-up 110. Older saves read it empty.
   - v50 appends `shield_aim` (shield target between clicks) to the session state; QuickCommand tag 13 is `Protect`.
   - v53 appends the head `marker` (`kind`, `until`, applied `state`) to `AiNpc`; older saves read none.
   - Up to v54 a save may hold fewer nav links than the scene: the overlapping jump links came later, at the end of the list, and keep their loaded state.
   - v55 appends `ClimbState::fall` (the fall that waits for the end of a crossing), the input lock `lock_idle` / `lost_unlock` (older saves: a stale lock ends on the first tick), `zone_pos` and `placed` of the script zones, and script steps: `Entity::turn_to`, `Movement::direct`, `camera.ramp`, `camera.serial`, `stopped`; `Wait` tags `4` Anim `e, tick` / `5` Loop `e` / `6` Scroll `serial`. Tag `3` (Camera) is only read from older saves.
   - v57 appends `hero_track` to the actions (each hero's last feet and step, the lead of an arrow shot at him). Older saves read it empty; the climb state appends `glow` (door outline: ticks left, length), a running sequence `held` (steps waiting for a mover's last leg), a scripted move `protected`.
   - v56 was never used.
   - v58 appends `turning` to the actions: NPCs turning on the spot → the direction to reach. Older saves read it empty (the turn is over). An `AiNpc` gets `object_meter`, `object_input` and `blows` (the last blows he met; 0 in older saves), an action `Npc` `unnoted` (false), `Stimuli` `blows` and `met` (empty); `NpcEffect` tag 10 = `Parry { until }`.
   - v61 appends `stances` to the actions (fighters in the sword stance: enemy, turn, duck, the act under way), to an `AiNpc` `placing`, `rushes`, `bodies` and `loot`, to an action `Npc` `bow_up`, to `Stimuli` `recovered`; action event tag 21 = `Clash`. Older saves read them empty: a fighter takes the stance anew on the first tick, an archer raises his bow again. The substates 0x9f, 0xa6..0xa8 and 0xbf..0xc3 are new, without fields of their own.
   - v63: a mover appends `avoid` (the detour of the current leg round others); the climb state gets the drop off a ladder or wall and the vault over a parapet. Older saves read none of them.
   - v65: an `AiNpc` appends `beside` (left and right neighbour in the battle line), a patrol group `reported`. Older saves read none.
   - v67: a hero has his `name` (two list indices, none before); a world operation may be House (11), Unlocked (12) or Tenant (13).
   - A band member in the campaign file may end in `:pSPOT` (his start point in Sherwood) and `:nFIRST.LAST` (his name); members without a name get one on loading, a band without places stands in its own order.
   - v67 appends `music_weights` to the session state (0 in older saves).
   - v67 appends `accel` and `target_speed` to a cart (0: even speed). Walking holes switched by patches follow the patches' states and are not saved.
   - v69: `avoid` appends whether the walk is to a place only (whoever stands there is in the way); older saves read `false`.
   - v70: the script runtime appends who was inside a building at the last zone pass; older saves read nobody. The beggars part loses the list of NPCs who had just handed a scroll over (they keep it).
   - v47 stores the soldier’s actual weapon stance in `Mover` and the requested stance and AlwaysAttentive flag in `AiNpc`. Older layouts default these to false. The current animation and its clock preserve an unfinished raise or lower.
   - `sprites`: count-verified against `Scene::sprites.len()`; per sprite: `group`, `pos`, `origin`, `sort_y`, `anim`, `has_walk` (clears `walk` if false), `hidden`, `anim_start`, `anim_hold`, `motion: Option<Mover>` (`pos`, `area`, `layer`, `dir`, `path`, `next`, `running`, `anim`, `group`, `frame`, `frame_tick`, `anim_start`, `ticks`, `crouched`).
   - `nav`: `links[i].enabled` flags (`NavMesh`).
   - `ai` (`crate::ai::Ai`): `enabled`, `perception`, `range`, `forest`, `rng`, pending `events` (`AiEvent`, v12 adds tag 5 `SearchNothingFound`), all `npcs` (role, squad, patrol `path`/`path2`/`cursor`, `main`/`sub` state, `until` timer, `prog` `VecDeque<Cmd>`, `home`, `head`, `tracking`, `meter`, `body_meter`, `target`, `last_seen`, `lost`, `heard`, `goal`, `next_repath`, `locks`/`locked`, `fails`, `contact`, `ranged`, `body`, `known`, `next_act`, `noise`), `strike_fatigue`, `invisible`, `turn_wait`, `seek_queue`, `seek_points`, and (v12) `seek_flags` and `seek_beggars`, rebuilding `sprite_npc`. After patrol groups: v38 sword opponents as (hero, NPC) sprite indices, then v39 examined bodies as (NPC index, body sprite index).
   - `actions` (`crate::actions::Actions`): `now`, `rng`, `arrow_sprites`, `purse`, `stolen`, `items` (`pool`, `nets`, `wasps`, `nests`, `ales`, `coins`), sorted `heroes` (`ammo`, `carrying`, `health`, `max_health`, `ko`, `state`, `sword`, `recover_at`, `next_strike`, `steps`, `running`, `approaching`), sorted `npcs` (`health`, `max_health`, `ko`, `state`, `tied`, `carried_by`, `dir`, `last`, `vel`, `recover_at`, `sword`, `acts`, `running`, `netted`, `apple_until`, `drunk`), `projectiles`, `stimuli` (`noises`, `hits`), and queued `events` (`ActionEvent`, including armed `Order` tags `0..=17` and `Missile`/`Effect`/`NpcEffect` variants). v44 appends `contest_posture` (heroes in sprite posture 0x17 from `SetPosture(pc, 100)`; empty in older saves).
   - `world` (`crate::world::WorldObjects`): v11 appends `beggars` after `targets`: `paid_counts` (one `usize` per beggar, count checked on load), `holding`, `carried_scrolls`, `held` `(npc, scroll)`, `take_pending` `(hero, npc)`, `detached`, `script_sync` `(scroll, status)`; `events` are not saved (UI). `scrolls` (`status`, `collected`, `sprite`, `pending`, `events`; `pending` is one `(hero, scroll)` order per hero: the first as an `Option`, v40 appends the rest; target pending orders likewise; bonus pending orders the same way after `clovers`, `lucky`, from v41, then the bonus `events`), `carts` (`pos`, `facing`, `next_wp`, `speed`, `active`, `moving`, `anim_start`, `riders`), `patches` (`active`, `anim_active`, `flag_c`, `activated_at`, v13 `opening` = `patch+0xb`, then `mask_enabled`, `obstacle_enabled`, `door_enabled`, `door_flags`, alternate door flags).
4. **`Option<ScriptRuntime>`**:
   - `MissionVm`: `g_vars`, per-class `instances` (`class_index` + `h_vars`).
   - `EngineHost::world`: per-entity state (`pos`, `dir`, `layer`, `sprite`, `active`, `removed`, `invisible`, `blipped`, `dead`, `ko`, `tied`, `ai_locked`, `scripted`, `anim`, `path`, `walk_style`, `post`, sorted `properties`, sorted `custom`, `alert`, `ai_state`, `posture`, `action_state`, `attentive`, `emoticon`, `minimap`, `scroll_status`, `building`, `subordinates`, `character_available`, `moving`, `money`, `carried_scroll`, `forbidden_remarks`, `combat_trainer`, `take_target`), `temps`, `gates`, `patches`, `pcs`.
   - `EngineHost`: `camera`, `globals`, sorted `campaign`, `objectives`, `messages`, `new_sequences`, `ui_events`, `popups`, `mission_end_state`, `end_check_requested`, `outcome`, `user_locked`, `frozen`, `debrief_requested`, `ransom`, sorted `blazons`, `world_ops`, `sound_events`, `purse`, `campaign_current`, `campaign_flag_1c0`, `game_flag_57`, `engine_flag_4d84`, `context`, `self_object`, `current_handler`, `tick`, and private host fields (`popup_serial`, `rng`, `repulsors`, `selected`, `beam_me`). v46 appends `frozen_zones` (zone location → occupants it kept when #25 `ForceEmergencyBox` took it off the zone tracker; empty in older saves).
   - `Player`: `finished`, `running` sequences (`Sequence` with all 44 `RecordedAction` variants, `level`, active `Wait` timers/popups/moves/camera).
   - `ScriptRuntime`: `tick`, `popup_auto_close`, `handler_calls`, `occupancy`, `popup_shown`, `started`.

---

## 5. Keybindings

- `F5`: Quicksave (`quicksave.rhsav`) during mission gameplay.
- `F9`: Quickload (`quicksave.rhsav`) from gameplay, Pause menu, or Main menu.
- F12 enables debug victory/defeat (F7/F8).

## Rewind (F6) **[eng]**

`Session::keep_history` encodes the same bytes as a save (`mission::encode_snapshot`) every 10 s of game time in plain
play and keeps the last 12 (2 minutes) in memory. F6 (`UiAction::Rewind` → `Command::Rewind`) loads the newest one at
least 3 s old through the ordinary save loader and drops it and anything newer; the older ones pass to the new session,
so F6 again goes further back. Nothing of it is written to disk.
