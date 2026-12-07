# Audio system (workstream O, round 4)

Clean-room replacement for FMOD 3 (`fmod.dll`), implemented in Rust + SDL3 (`engine/src/audio/`,
`engine/src/formats/fxg.rs`, `engine/src/formats/loud.rs`, `engine/src/bin/rhaudio.rs`).

Confidence tags: **[obs]** observed in `Game.exe` imports / strings, **[data]** verified across
all shipped files, **[inf]** inferred or chosen clean-room design.

## 1. Shipped audio inventory [data]

2,088 `.wav` files exist across the installation; **file extensions cannot be trusted** — 196 of
them are actually Ogg Vorbis streams (`OggS` magic):

| Location | Count | Actual format |
|---|---|---|
| `DATA/Sounds/fx_*.wav` | 367 | RIFF PCM 16-bit mono, 22,050 Hz |
| `DATA/Sounds/Menu/fx_*.wav` | 8 | RIFF PCM 16-bit mono, 22,050 Hz |
| `DATA/Sounds/snd_001..074.wav` | 70 | RIFF PCM 16-bit mono, 44,100 Hz |
| `DATA/Sounds/snd_075..076.wav` | 2 | Ogg Vorbis mono, 44,100 Hz |
| `DATA/Sounds/jingle_01..08.wav` | 8 | Ogg Vorbis, 3 mono (01, 04, 08) + 5 stereo, 44,100 Hz |
| `DATA/Sounds/{iha,ila,shp,slp,ssw}*.wav` | 84 | RIFF PCM 16-bit mono, 22,050 Hz |
| `DATA/Musics/*.wav` (20 tracks) | 20 | Ogg Vorbis stereo, 44,100 Hz |
| `DATA/Musics/The_Last_Dance.wav` | 1 | RIFF PCM 8-bit unsigned mono, 11,025 Hz |
| `2047/data/Sounds/Exclamations/**/*.wav` | 1,362 | RIFF PCM 16-bit mono, 22,050 Hz |
| `2047/data/Text/Dialogues/*.wav` | 166 | Ogg Vorbis mono, 44,100 Hz |

Leftover `.sfk` files (8 total) are Sony Sound Forge peak files ignored by the engine.

## 2. Sound banks (`.fxg`) and `LOUD` level ambients

- **`.fxg` (`FXBK`, `engine/src/formats/fxg.rs`)**:
  - `DATA/Sounds/Robin Hood.fxg`: 417 nodes (50 groups + 367 samples, 1-to-1 with `fx_*.wav` on disk).
  - `DATA/Sounds/Menu/menu.fxg`: 12 nodes (4 groups + 8 samples, 1-to-1 with `Menu/fx_*.wav` on disk).
  - Note: IDs in `menu.fxg` overlap with `Robin Hood.fxg` (e.g. `12` exists in both), so the two banks are kept separate.
  - In `Robin Hood.fxg`, all 24 `type=0` groups have 8 children and `param=0` — matching the ground material footstep slots (`FUN_005ae380`, `notes/animation.md`) **[obs]**. All 26 `type=1` groups have 1–6 children (`param` in `{0, 3, 5, 7}`): `param` is the number of **silent random slots** (`0x5ae40b..0x5ae43c` draws uniformly over `0 .. children.len() + param` and plays nothing when the index is `>= children.len()`) **[obs]**.
- **`LOUD` (`engine/src/formats/loud.rs`)**:
  - Parsed from `Level::raw_chunk("LOUD")` across all 9 `.rhp` files.
  - Every `sound_id` maps to `DATA/Sounds/snd_{sound_id:03}.wav` (`72/72` unique IDs present) **[data]**.
  - `active`: `true` when enabled on level load, `false` when script-triggered (`PlaySoundSource`).
  - `kind`: `0` Triggered, `1` Looping, `2` Periodic `(min_ticks, max_ticks, count)`. Note: `(0, 0, 0)` occurs twice (`leicester`, `lincoln`) and is treated as continuous looping to prevent tick-rate retriggering **[inf]**.
  - `shape == 1`: global (non-positional) ambient. `shape == 0`: positional point or polyline (`points`), `min_radius` (40..120 px), `max_radius` (250..2500 px), `volume` (5..100 %).
  - `modes`: ANDed with `Mission::mode` (lighting bitmask).

## 3. Mixer, decoder, sound options, and 2D positional model [obs] [inf]

- **Decoder (`engine/src/audio/decode.rs`) [inf]**: sniffs `OggS` (decoded via `lewton` in pure Rust) vs `RIFF`/`WAVE` (PCM 8/16/24/32-bit, IEEE float 32/64-bit, `WAVE_FORMAT_EXTENSIBLE`, IMA ADPCM `0x0011`, MS ADPCM `0x0002`).
- **Sound options (`RHSoundConfig` `0x5b2120`–`0x5b2305`, `RHSoundManager::ApplyVolumes` `0x5a7660`, `RHMenuSound` `0x541680`–`0x543787`) [obs]**:
  - Stored at `profile+0x44` as five 10-step (`0..=9`) `u16` values (UI strings `Level.res TEXT 0xf443b[56..60]`):
    - `+0x00` Music volume (default `9`)
    - `+0x02` Dialogue volume (default `9`, scales spoken `DLG_*.wav` at `[geometry+0x1c]`)
    - `+0x04` FX volume (default `9`, scales SFX and level ambients)
    - `+0x06` Comments volume (default `9`, `[59]`, scales type-5 actor barks at `[geometry+0x0c]`)
    - `+0x08` Comments frequency (default `5`, `[60]`, PC bark tier filter `0..=9` at `0x49c029`; see `notes/barks.md`)
  - Each volume step maps linearly via `val / 9.0` (`* 0.11111111f`). Dialogue ducking (`ApplyVolumes(duck)` `0x5a7660`, `0x5a76f7..0x5a7714`) multiplies the FX (`+0x148`, from profile `+0x48` low), Music (`+0x14c`, profile `+0x44` low) and Comments (`+0x144`, profile `+0x48` high) gains by `0.3`; the Dialogue gain (`+0x154`, profile `+0x44` high) is never ducked. The new gains are written at once (dirty flags `+0x27c/+0x27d`, no ramp). The duck flag `+0x279` is set by `FUN_005a99b0` and cleared by `FUN_005a99c0`, whose only callers are the `RHMenuDialogue` ctor `FUN_0052a6e0` and dtor `FUN_0052a830`: ducking lasts the whole dialogue menu, not each voice; a sound-system reinit (`FUN_005a9260`) re-applies it **[bin]**. Engine: `Mixer::dialogue_duck` / `DIALOGUE_DUCK_GAIN`, `Audio::set_dialogue_ducking`, driven each frame from `Session::dialogue_menu_open` (round 32).
  - Persisted in `settings.cfg` v3 (`engine/src/save/settings.rs`) and exposed in the Options menu (`engine/src/ui/menu.rs`).
- **Mixer (`engine/src/audio/mixer.rs`) [inf]**: pure-Rust 44,100 Hz stereo `f32` mixer feeding a single SDL3 `AudioStreamWithCallback` (`sdl3::audio`) with four independent gain buses (`sfx_volume`, `music_volume`, `dialogue_volume`, `comments_volume`) scaled by `master_volume`.
  - Resampling via fractional linear interpolation (`src_rate / 44100`).
  - Music tracks using Ogg Vorbis stream incrementally packet-by-packet (`StreamingOgg`) with seamless looping and linear fade-in/fade-out crossfades (default 1.5 s).
  - Soft-knee master limiter above `0.90` keeps dense mixes inside `[-1.0, 1.0]`.
- **Exact 2D attenuation & panning (`RHsoundgeometry.cpp`, `0x5b2410`–`0x5b3485`; `engine/src/audio/spatial.rs`) [obs]**:
  - FMOD 3D init (`0x5a6dd7`, `0x5a86bc`, `0x5b1f1d`): `DistanceFactor = 1.0`, `RolloffFactor = 1.0`, `MinMaxDistance = (2.0, 1000.0)`, listener `(0, 0, 0)` forward `(0, 0, -1)` up `(0, 1, 0)`. Active 3D voices are placed on the unit hemisphere (`r <= 1.0 < min_distance = 2.0`), so FMOD 3D only pans; muted voices (`vol < 0.02`, `0x679e10`) are parked at `(0, 10000, 0)`. All distance rolloff is computed in software:
  - Isometric Y-foreshortening (`0x5b31cc`, constant `0x6774ec`): `dy_iso = (sy - cy) * 1.7434468` (`1 / cos(55°)`), `dist = hypot(sx - cx, dy_iso)` from `camera_center` to closest point on point/polyline.
  - Linear falloff (`FUN_005b2510`):
    - `dist <= r0`: `gain = 1.0`
    - `dist > r1`: `gain = 0.0`
    - `r0 < dist <= r1`: `gain = (r1 - dist) / (r1 - r0)`
    - Voices with `gain < 0.01` (`0x6774f0`) are culled; `gain < 0.02` (`0x679e10`) are muted.
  - Dead-zone linear pan (`FUN_005b2560`):
    - `|dx| < r0`: `pan = 0.0`
    - `r0 <= |dx| < r1`: `pan = sign(dx) * (|dx| - r0) / (r1 - r0)`
    - `|dx| >= r1`: `pan = sign(dx)` (`±1.0`)
  - Zoom-dependent default radii (`FUN_005b2f30`):
    - At `zoom = 1.0`: SFX `(240, 800)` px, Barks `(240, 640)` px.
    - For `zoom < 1.0` (`t = 1 - 2*zoom`): `r0 = 360 + 120*t`, `sfx_r1 = 1200 + 400*t`, `bark_r1 = 960 + 320*t`.
    - For `zoom >= 1.0` (`t = 1 - zoom`): `r0 = 240 + 80*t`, `sfx_r1 = 800 + 400*t`, `bark_r1 = 640 + 320*t`.

## 4. Public API (`rhviewer::audio`)

- `Audio::new(&GameData)` / `Audio::with_sdl(&Sdl, &GameData)` / `Audio::new_offline(&GameData)`
- `set_master_volume` / `set_sfx_volume` / `set_music_volume` / `set_dialogue_volume` / `set_comments_volume`
- `set_comments_frequency(0..=9)` / `comments_frequency()`
- `set_camera_zoom(zoom)` / `camera_zoom()` / `is_bark_audible(pos)`
- `play_sfx(id, Option<(f32, f32)>)` and `play_sfx_material(id, material, Option<(f32, f32)>)`
- `play_menu_sfx(id)` / `play_file(path, volume, pan, looping)` / `play_dialogue_file(path, volume, pan)` / `play_comment_file(path, volume, pan)`
- `play_bark(code, sit, pos)` / `play_bark_global(code, global_sit, pos)` / `play_dialog_wav(rel_or_name)`
- `play_weapon_clash(kind, weapon_a, weapon_b, pos)` / `play_armor_impact(heavy, weapon, armor, pos)`
- `play_music(name)` / `play_music_with_crossfade(name, crossfade_secs, looping)` / `stop_music(fade_secs)`
- `set_level_sources(&[SoundSource])` / `set_level_sources_for_mode(&[SoundSource], mode)`
- `update(camera_center: (f32, f32), tick: u64)`
- `render_to_wav(out_path, duration_secs, camera_center, start_tick)`
- `triggers::GameplayAudio`: observes animation frame `flags`, AI state transitions, hero orders, and `ActionEvent`s to drive footsteps, combat/item SFX, and rate-limited voice barks.
- `music::MissionMusic` (`engine/src/audio/music.rs`): resolves `CampaignMission::music` `[ambient, alarm, fight]` from `profile.cpf` (falling back per-slot via `level_music_tracks(level, mode)`) and drives dynamic mission crossfades between `Ambient` (`music[0]`), `Alarm` (`music[1]`, when active guards are `SEEKING` or an NPC is in `RUN_TO_ALERT_SOLDIERS`), and `Fight` (`music[2]`, when a hero is in swordfight or an active guard is `ATTACKING` / `MENACING`). Uses asymmetric hysteresis (`5` ticks / 0.2 s escalate, `125` ticks / 5.0 s de-escalate) and switch cooldowns (`25` ticks escalate, `75` ticks de-escalate) with `0.8 s` / `2.0 s` crossfades, avoids restarting identical tracks (e.g. `Sherwood`), and respects saved/restored tracks on mission load **[eng]**.

## 5. Decoded combat, projectile, and frame-flag SFX (`Game.exe`) [obs]

- **Animation frame-flag SFX (`FUN_005bb5f0` → `FUN_0045abf0` → `FUN_005ae380`) [obs]**:
  - `RhsFrame::flags` stores a `.fxg` SFX ID played when the frame starts, passed with the character's ground material (`0..=8`, `Materials::at` from `.rhp` `TEXT`) to `play_sfx_material`.
  - Covers footsteps across walk (`6`), run (`10`), crouch-walk (`16`), stairs (`7`), ladders (`20/21`: `191`/`192`), plus frame-baked action SFX: bow release (`93/94`: `178`, `205`), punch (`123`: `199`), throw net (`168`: `209`), throw apple (`218`: `210`), drink ale (`165`: `182`), eat meat (`238`: `182`/`219`), set ale (`241`: `468`), whistle (`254`: `220`/`403`), body fall (`44/102`: `368`/`378`), and hit/death (`40/41`: `472`/`375`/`440`) **[data]**.
- **Hard-coded melee clash & armor impact tables (`0x5abc90..0x5ac920`, `0x5a8220`, `0x5a8330`) [obs]**:
  - **Weapon clash / parry (`0x5a8220`, called from `0x47347c`)**: 10 symmetric weapon pairs at `0x6b8100` (`wowo`, `wost`, `woci`, `wosw`, `stst`, `stci`, `stsw`, `cici`, `cisw`, `swsw`) indexed via 4×4 matrix at `0x6b793c` (`0=wo`, `1=st`, `2=ci`, `3=sw`), prefixed by `ssw` (`0`, swing/clash), `slp` (`1`, light parry), or `shp` (`2`, heavy parry) + random variant `1`/`2` (60 WAVs).
  - **Weapon-vs-armor impact (`0x5a8330`, called from `0x47340c`)**: 12 pairs at `0x6b8128` (`{wo,st,ci,sw} × {lt,cm,pl}` indexed by `weapon * 3 + armor` via `0x6b797c`), prefixed by `ila_` (light) or `iha_` (heavy) (24 WAVs).
  - Actor-to-`WeaponKind`/`ArmorKind` mapping in `triggers.rs` is **[inf]** from actor codes and `.rhs` stems.
- **Projectile impact SFX (`0x4b8860` → `0x5a8070` `RHSoundManager::PlaySFX`) [obs]**:
  - Hit character (`0x4b8868`): `0x1d6 = 470` (`fx_0470.wav`).
  - Ground landing via projectile `vtable+0x74`: purse `0x1fa = 506` (`0x4b9200`), stone `0x1fc = 508` (`0x4ba970`), apple `0x1fd = 509` (`0x4a6370`), wasps' nest `0x1fb = 507` (`0x4be1c5`).
  - Material-dependent arrow ground landing (`0x4b9990`, jump table `0x4b9a20`): mat `0` → `481` (`0x1e1`), mat `1` → `500` (`0x1f4`), mat `2` → `493` (`0x1ed`), mat `7` → `487` (`0x1e7`), mat `3..=6`/other → `474` (`0x1da`).
- **Spoken mission dialogues (`2047/data/Text/Dialogues/*.wav`) [data]**:
  - `BriefingRecord::dialogs[idx].wave_id` resolves in `Level.res` `WAVE` (`166/166` paths present on disk) and plays on the dialogue bus during `ShowDialogBox` (#17), `UiEvent::Dialog`, and fallback `UiEvent::Speech`.

## 6. Open questions

- Exact meaning of `.fxg` `unk` (`a`) field.
- Exact units of `LOUD` `timing` `(min, max, count)` (currently interpreted as 40 ms ticks; `count` unused) and `volume_extra` (`[10, 0]` on `snd_075`/`snd_076`).
- Exact `vtable+0x110` (weapon class) and `vtable+0x114` (armor class) fields in `profile.cpf` for every actor.
