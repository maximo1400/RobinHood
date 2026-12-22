# Audio system

Rust and SDL3 replace FMOD 3 (`fmod.dll`).

Confidence tags: **[bin]** / **[obs]** observed in `Game.exe` code / imports / strings, **[data]** verified across
all shipped files, **[eng]** clean-room engine design.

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
- **Group types** (`FUN_005ae380`) **[bin]**: type 0 plays the child the caller names (ground material,
  `< 9`, `0x5ae56d`), type 1 a random one (above), type 2 is the sample itself.
- **`menu.fxg`** is 4 type-0 groups of 2 samples (2 → `fx_0003`/`0004`, 11 → `0012`/`0013`, 20 → `0021`/`0022`,
  42 → `0043`/`0044`). The original does not choose at random: each widget class picks a group (`0x5d56c0`) and maps
  its event codes to a child (`0x5d5790(event, state, force)` → `0x5a9170((group << 16) | child)`) **[bin]**:

  | Group | Widget (constructors) | child 1 (second sample) | child 0 (first sample) |
  |---|---|---|---|
  | 2 | button / switch (`0x5d1bf0`, `0x5d49b0`, `0x50b640`'s) | 0 hover | 2 click |
  | 11 | volume slider (`0x5d3cb0`, five in `RHMenuSound`) | 0 hover, 0x10 value changed | 2 release |
  | 20 | list (`0x5ccc00`, `0x5303a6`) | 0xe row under the pointer, 0xf row selected | 2 row used, 9 key bound |
  | 42 | name entry (`0x5d25c0`) | 0 hover | 2 |

  - Button state machine (`0x5d2000`, state `+0x7c`: 0 idle, 1 hover, 2 held outside, 3 held inside): hover (`0x5d2120`)
    sends 0, release inside (`0x5d21f0`, event flags `+0xa` & 9) sends 2; pressing and dragging send nothing. Keyboard
    focus (`0x5d2370`) sends 0 and keyboard activation (`0x5d1de0`) 2. A disabled widget (`+4` = 0) is silent.
  - `0x5d5790` plays once per widget state unless forced, so a slider drag sounds once for all its value changes;
    the list forces every message (`0x5d066f`).
  - Code 0 is not in the list's map and its scroll codes 0xd / 0xc (`0x532ec1..0x533707`) are in no map: scrolling
    is silent. The name entry's typing code 1 (`0x5d331d`) and 3 / 8 are unmapped too: typing is silent.
  - Engine (`ui/assets.rs` `SFX_*`, `ui/menu.rs`): the same group and child per event. Keyboard accelerators click
    like the button they stand for, and a right-click unbind clicks **[eng]**.
- **`LOUD` (`engine/src/formats/loud.rs`)**:
  - Parsed from `Level::raw_chunk("LOUD")` across all 9 `.rhp` files.
  - Every `sound_id` maps to `DATA/Sounds/snd_{sound_id:03}.wav` (`72/72` unique IDs present) **[data]**.
  - `active`: `true` when enabled on level load, `false` when script-triggered (`PlaySoundSource`).
  - `kind`: `0` Triggered, `1` Looping, `2` Periodic `(min_ticks, max_ticks, count)`. Note: `(0, 0, 0)` occurs twice (`leicester` #8 `snd_020.wav`, `lincoln` #6 `snd_044.wav`): `FUN_005b3f30` stores `count + 1 = 1` at `+0x48` (`0x5b3fb0`), `0x5a9471..0x5a94a2` holds countdown `+0x4a` while playing (`0x5a71f0`), and `0x5a7220` (`0x5a724f..0x5a72a0`) re-arms `+0x4a = 0` on completion (`0x5a97b3`) so it restarts on the next update — continuous back-to-back playback, never tick-rate retriggering **[bin]**; the engine plays `(0, 0, 0)` as a seamless loop **[eng]**.
  - `shape == 1`: global (non-positional) ambient. `shape == 0`: positional point or polyline (`points`), `min_radius` (40..120 px), `max_radius` (250..2500 px), `volume` (5..100 %).
  - `modes`: ANDed with `Mission::mode` (lighting bitmask).

## 3. Mixer, decoder, sound options, and 2D positional model [bin] [eng]

- **Decoder (`engine/src/audio/decode.rs`) [eng]**: sniffs `OggS` (decoded via `lewton` in pure Rust) vs `RIFF`/`WAVE` (PCM 8/16/24/32-bit, IEEE float 32/64-bit, `WAVE_FORMAT_EXTENSIBLE`, IMA ADPCM `0x0011`, MS ADPCM `0x0002`).
- **Sound options (`RHSoundConfig` `0x5b2120`–`0x5b2305`, `RHSoundManager::ApplyVolumes` `0x5a7660`, `RHMenuSound` `0x541680`–`0x543787`) [obs]**:
  - Stored at `profile+0x44` as five 10-step (`0..=9`) `u16` values (UI strings `Level.res TEXT 0xf443b[56..60]`):
    - `+0x00` Music volume (default `9`)
    - `+0x02` Dialogue volume (default `9`, scales spoken `DLG_*.wav` at `[geometry+0x1c]`)
    - `+0x04` FX volume (default `9`, scales SFX and level ambients)
    - `+0x06` Comments volume (default `9`, `[59]`, scales type-5 actor barks at `[geometry+0x0c]`)
    - `+0x08` Comments frequency (default `5`, `[60]`, PC bark tier filter `0..=9` at `0x49c029`; see `notes/barks.md`)
  - Each volume step maps linearly via `val / 9.0` (`* 0.11111111f`). Dialogue ducking (`ApplyVolumes(duck)` `0x5a7660`, `0x5a76f7..0x5a7714`) multiplies the FX (`+0x148`, from profile `+0x48` low), Music (`+0x14c`, profile `+0x44` low) and Comments (`+0x144`, profile `+0x48` high) gains by `0.3`; the Dialogue gain (`+0x154`, profile `+0x44` high) is never ducked. The new gains are written at once (dirty flags `+0x27c/+0x27d`, no ramp). The duck flag `+0x279` is set by `FUN_005a99b0` and cleared by `FUN_005a99c0`, whose only callers are the `RHMenuDialogue` ctor `FUN_0052a6e0` and dtor `FUN_0052a830`: ducking lasts the whole dialogue menu, not each voice; a sound-system reinit (`FUN_005a9260`) re-applies it **[bin]**. Engine: `Mixer::dialogue_duck` / `DIALOGUE_DUCK_GAIN`, `Audio::set_dialogue_ducking`, driven each frame from `Session::dialogue_menu_open`.
  - Persisted in `settings.cfg` v3 (`engine/src/save/settings.rs`) and exposed in the Options menu (`engine/src/ui/menu.rs`).
- **Mixer (`engine/src/audio/mixer.rs`) [eng]**: pure-Rust 44,100 Hz (matching `FSOUND_Init(0xac44, ...)` at `0x5a6d65` **[bin]**) stereo `f32` mixer feeding a single SDL3 `AudioStreamWithCallback` (`sdl3::audio`) with four independent gain buses (`sfx_volume`, `music_volume`, `dialogue_volume`, `comments_volume`) scaled by `master_volume`.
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

## 4. Playback

`Audio` supports SDL and offline WAV rendering. Update with camera centre and tick. Comment frequency: 0..=9. See [barks](barks.md) for situation IDs.

- **Jingles** `FUN_005a88e0(n)` **[bin]**: file `Jingle_0(n+1).wav` (table `0x6b79ac`), FX volume, cuts the jingle before it.
  0 reinforcement called (`0x4dc942`), 1 mission won (`0x50fdc9`) and 2 lost (`0x50fe46`), which stop the music, 3 the
  band's money went up in a mission (`0x450bc7`, `0x452111`), 4 a QuickAction was asked for and none could start
  (`0x51333c`), 6 native #251, 7 a hero's clover button came up (`0x5d9e28`); 5 is never played. Engine: `audio::jingle`.
- **Sound scene** `FUN_005a7b40(mode)` **[bin]**: 2 = main menu, pause menu and mission statistics: every channel pauses and
  `Musics/Menu.wav` loops; 3 = back in the mission: that track stops and the others go on; 0 / 1 = all channels pause / go
  on, around a movie and while the window is in the background. The debriefing text (`0x529ab0`) comes before the switch,
  so the jingle is heard there. Engine: `Audio::set_scene`; in the background it plays on **[eng]**, as the game does.
- `triggers::GameplayAudio`: observes animation frame `flags`, AI state transitions, hero orders, and `ActionEvent`s to drive footsteps, combat/item SFX, and rate-limited voice barks.
- **Mission music** **[bin]** (`music::MissionMusic`): the mission's three tracks (`CampaignMission::music`: calm, alarm,
  fight; without a profile record `level_music_tracks`). Every soldier has an alert level (AI `+0x18`, set by the state
  setter `0x4352fd`, #123 and the knock-out `0x41088a` / `0x48b510`): 0 none / default / under a net, 2 attacking, else 1.
  `0x413640` counts them (`0x6c07e4`, `0x6c07e6`); the mood is 2 or 1 if anybody is there, else 0. When it changes the new
  mood is asked for (`0x5a7ef0`): its weight (`+0x288..+0x290`) grows by 0x80 up to 0x100, and a worse mood than the
  track's own picks a track at once. Calm after a knock-out clears the other weights and picks at once (`0x5a7fb0`).
  When a track ends, the present mood is asked for and picked (`0x5a7750`). Weights lose 1 a tick; the pick (`0x5a953f`) is
  the heaviest, calm before alarm before fight on a tie. The old track is cut, the new one starts from its beginning, no fade. In
  the forest calm counts as alarm (`+0x213` = `game+0x4aa8`), so the calm track is heard once. The weights are saved (v64).

## 5. Decoded combat, projectile, and frame-flag SFX (`Game.exe`) [obs]

- **Animation frame-flag SFX (`FUN_005bb5f0` → `FUN_0045abf0` → `FUN_005ae380`) [obs]**:
  - `RhsFrame::flags` stores a `.fxg` SFX ID played when the frame starts, passed with the character's ground material (`0..=8`, `Materials::at` from `.rhp` `TEXT`) to `play_sfx_material`.
  - Covers footsteps across walk (`6`), run (`10`), crouch-walk (`16`), stairs (`7`), ladders (`20/21`: `191`/`192`), plus frame-baked action SFX: bow release (`93/94`: `178`, `205`), punch (`123`: `199`), throw net (`168`: `209`), throw apple (`218`: `210`), drink ale (`165`: `182`), eat meat (`238`: `182`/`219`), set ale (`241`: `468`), whistle (`254`: `220`/`403`), body fall (`44/102`: `368`/`378`), and hit/death (`40/41`: `472`/`375`/`440`) **[data]**.
- **Hard-coded melee clash & armor impact tables (`0x5abc90..0x5ac920`, `0x5a8220`, `0x5a8330`) [obs]**:
  - **Weapon clash / parry (`0x5a8220`, called from `0x47347c`)**: 10 symmetric weapon pairs at `0x6b8100` (`wowo`, `wost`, `woci`, `wosw`, `stst`, `stci`, `stsw`, `cici`, `cisw`, `swsw`) indexed via 4×4 matrix at `0x6b793c` (`0=wo`, `1=st`, `2=ci`, `3=sw`), prefixed by `ssw` (`0`, swing/clash), `slp` (`1`, light parry), or `shp` (`2`, heavy parry) + random variant `1`/`2` (60 WAVs).
  - **Weapon-vs-armor impact (`0x5a8330`, called from `0x47340c`)**: 12 pairs at `0x6b8128` (`{wo,st,ci,sw} × {lt,cm,pl}` indexed by `weapon * 3 + armor` via `0x6b797c`), prefixed by `ila_` (light) or `iha_` (heavy) (24 WAVs).
  - Actor-to-`WeaponKind`/`ArmorKind` mapping (WP-8, **[bin + data]**): `0x47340c` passes the attacker's vfunc `+0x110` (weapon) and the victim's `+0x114` (armor); `0x47347c` both sides' `+0x110`. PC `0x48f9f0` / `0x48fa00` read the section-3 profile record (`+0x5fc`) u32 `+0x94` / `+0x98`; soldier `0x4a1d90` / `0x4a1da0` read the section-4 record (`+0xa1c`) u32 `+0x80` / `+0x84`; civilian `0x486790` returns 0 for both. The values index the string tables directly (`0x5ab960` builds `0x6b8128[i % 12]`): weapon `0 wo, 1 st, 2 ci, 3 sw`, armor `0 lt, 1 cm, 2 pl`. Data: Robin / Little John / Tuck / MerryManC 0, RobinTown / Marian / MerryManA 1, Stuteley / Will 2, MerryManB 3, all PCs armor 0; Guard A (SDHL) 3/2, Soldier A (SDSW) 1/1, archers 0/0, officers 1/1, Soldier B (SDKN) 2/2, Guard B (SDLN) 3/0, crossbowmen 0/1, merry-men soldiers and trainer 0/0, knights 2/2, Guisbourne 1/2, Longchamp 1/0, Scatlock 2/1, sheriff 1/0. The material glosses (`wo` = wood, …) are only guesses at the WAV suffixes. Engine: `ProfileEntry::{weapon_class, armor_class}`, `triggers.rs` (the code/stem guess is now only a fallback without `profile.cpf`).
- **Projectile impact SFX (`0x4b8860` → `0x5a8070` `RHSoundManager::PlaySFX`) [obs]**:
  - Water (`0x4b8868`): `0x1d6 = 470` (`fx_0470.wav`); hits use the missile's own sound: apple 509, stone 508; arrows and coins are silent (`0x4a6ff0` never reaches its 510, `0x4b8da0`) [bin].
  - Ground landing via projectile `vtable+0x74`: purse `0x1fa = 506` (`0x4b9200`), stone `0x1fc = 508` (`0x4ba970`), apple `0x1fd = 509` (`0x4a6370`), wasps' nest `0x1fb = 507` (`0x4be1c5`).
  - Purse bursting, by ground material (`0x4b9706`, `0x4b9990`, jump table `0x4b9a20`): mat `0` → `481` (`0x1e1`), mat `1` → `500` (`0x1f4`), mat `2` → `493` (`0x1ed`), mat `7` → `487` (`0x1e7`), mat `3..=6`/other → `474` (`0x1da`).
- **Spoken mission dialogues (`2047/data/Text/Dialogues/*.wav`) [data]**:
  - `BriefingRecord::dialogs[idx].wave_id` resolves in `Level.res` `WAVE` (`166/166` paths present on disk) and plays on the dialogue bus during `ShowDialogBox` (#17), `UiEvent::Dialog`, and fallback `UiEvent::Speech`.

## 6. Sound selection

- **`.fxg` node `unk` u16** (after the id): read and discarded by both bank loaders (`FUN_005ab960` and
  `FUN_005adb20`, `local_86` / `local_fa`) **[bin]**. No meaning.
- **`LOUD` record (`FUN_005b3f30`) [bin]**: u32 sound `+0xc`, u8 active `+0x4c`, u8 type `+0x8`; type 2: u16 min
  `+0x44`, max `+0x46`, count `+0x48` (stored + 1); u8 shape `+0x10`; shape 0: u16 min radius `+0x12`, max radius
  `+0x14`, **u8 discarded**, u16 n + n × (i16, i16) points, **u8 discarded** (both discarded bytes are
  uninitialised garbage in the shipped files), u16 inner volume `+0x18` and u16 outer volume `+0x1a` (each clamped
  to 100 and stored × 2.55), u16 deafness radius `+0x16`; then u8 altitude `+0x40` and u32 modes `+0x4`.
  - Gain (`FUN_005b2ff0` type 1): rect `(max_r, outer/255, min_r, inner/255)` into `FUN_005b2510`, a clamped lerp:
    inner volume inside `min_r`, **outer volume at and beyond `max_r`** (the level never drops below it; 10 % on
    two sources, else 0), then `FUN_005b32e0(gain, altitude)` × the master. Global sources skip the lerp.
  - Altitude `FUN_005b32e0` with sound-manager zoom `z` (`FUN_005b2f30`): 0 → `0.5 z`; 1 → `z` (z ≤ 1) or
    `1 − (z − 1)/2`; 2 → `0.5 / z` or `0.5 − (z − 1)/4`; 3 → 1; else 0 with "Unknown altitude for sound source".
    Every positional SFX / bark passes altitude 0. Shipped sources: altitude 0 × 90, 1 × 28, 2 × 1 [data].
  - Periodic timing: when the sound ends `0x5a7220` re-arms the countdown `+0x4a` with
    `min + rand()/32767 · (count + 1) · (max − min) / (count + 1)` (`0x5a724f`; `count` cancels out, so it has no
    effect), and the per-update loop `0x5a9420` decrements it only while the sound is not playing, playing it at 0
    (`0x5a7110`). Units: sound-manager updates, one per 40 ms game frame (main loop `FUN_0050f710` calls `0x5a9420` at `0x50ff3e`, paced to `0x28` ms via `GetTickCount` at `0x50f994` and `0x510114..0x510124`; the only other caller `0x5a7d0b` runs on unpausing) **[bin]**.
  - Deafness: `+0x16 − distance` (`0x5b3c20` via `FUN_005b3c40`) feeds NPC hearing deafness `FUN_0048a830`; 0 on
    every shipped source [data].
  - Engine (`audio/mod.rs` `source_gain_pan`, `formats::loud::altitude_gain`): outer-volume floor, altitude
    factor divided by the altitude-0 factor (the engine omits that common `0.5 z` on all positional sounds)
    **[eng: normalisation]**, periodic countdown held while playing and re-armed on end.
- **Weapon / armor classes**: see §5 above.
- **NPC bark labels `CV_ALE` (88), `CV_GOLD` (96), `VP_CRUSH` (108) [bin]:** the AI speech call `FUN_00418c40(id,
  flags)` takes global ids (soldiers `< 0x4e`, civilians `0x4e..0x69`, VIPs `≥ 0x6a`; the wrong category is
  rejected with an "AI error"). A scan of its 115 call sites (immediate and computed ids) finds:
  - `0x6c` VP_CRUSH only at `FUN_0042fe00` `0x42ff35` (entering `(4, 0xa0)` SWORDFIGHT, element 0x32, timer 20):
    armoured (`vfunc +0xf8`) speakers say `0x6c`, others `0x05` (SD_DEFEND). Engine: both on the SWORDFIGHT
    entry transition (`audio/triggers.rs`).
  - `0x58` and `0x60` are never passed: the civilian ale / coin lines exist only in the `0x420d40` debug-name table.
    Civilians do not run the ale / money reactions in Game.exe, so the engine no longer triggers them.
