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
  - In `Robin Hood.fxg`, all 24 `type=0` groups have 8 children and `param=0` — matching the ground material footstep slots (`FUN_005ae380`, `notes/animation.md`). All 26 `type=1` groups have 1–6 children (`param` in `{0, 3, 5, 7}`) for random SFX variation **[inf]**.
- **`LOUD` (`engine/src/formats/loud.rs`)**:
  - Parsed from `Level::raw_chunk("LOUD")` across all 9 `.rhp` files.
  - Every `sound_id` maps to `DATA/Sounds/snd_{sound_id:03}.wav` (`72/72` unique IDs present) **[data]**.
  - `active`: `true` when enabled on level load, `false` when script-triggered (`PlaySoundSource`).
  - `kind`: `0` Triggered, `1` Looping, `2` Periodic `(min_ticks, max_ticks, count)`. Note: `(0, 0, 0)` occurs twice (`leicester`, `lincoln`) and is treated as continuous looping to prevent tick-rate retriggering **[inf]**.
  - `shape == 1`: global (non-positional) ambient. `shape == 0`: positional point or polyline (`points`), `min_radius` (40..120 px), `max_radius` (250..2500 px), `volume` (5..100 %).
  - `modes`: ANDed with `Mission::mode` (lighting bitmask).

## 3. Mixer, decoder, and 2D positional model [inf]

- **Decoder (`engine/src/audio/decode.rs`)**: sniffs `OggS` (decoded via `lewton` in pure Rust) vs `RIFF`/`WAVE` (PCM 8/16/24/32-bit, IEEE float 32/64-bit, `WAVE_FORMAT_EXTENSIBLE`, IMA ADPCM `0x0011`, MS ADPCM `0x0002`).
- **Mixer (`engine/src/audio/mixer.rs`)**: pure-Rust 44,100 Hz stereo `f32` mixer feeding a single SDL3 `AudioStreamWithCallback` (`sdl3::audio`).
  - Resampling via fractional linear interpolation (`src_rate / 44100`).
  - Music tracks using Ogg Vorbis stream incrementally packet-by-packet (`StreamingOgg`) with seamless looping and linear fade-in/fade-out crossfades (default 1.5 s).
  - Soft-knee master limiter above `0.90` keeps dense mixes inside `[-1.0, 1.0]`.
- **2D attenuation & panning (`engine/src/audio/spatial.rs`)**:
  - Distance `d = hypot(sx - cx, sy - cy)` from `camera_center` to closest point on point/polyline:
    - `d <= r0`: `gain = 1.0`
    - `d >= r1`: `gain = 0.0` (voice stopped/culled)
    - `r0 < d < r1`: `t = (d - r0) / (r1 - r0)`, `gain = (1.0 - t)^2`
  - Stereo pan: `pan = ((sx - cx) / max(r1 * 0.75, 450.0)).clamp(-0.85, 0.85)`, equal-power pan law normalized to `1.0` at center.
  - Default positional SFX radii: `r0 = 80.0` px, `r1 = 750.0` px.

## 4. Public API (`rhviewer::audio`)

- `Audio::new(&GameData)` / `Audio::with_sdl(&Sdl, &GameData)` / `Audio::new_offline(&GameData)`
- `play_sfx(id, Option<(f32, f32)>)` and `play_sfx_material(id, material, Option<(f32, f32)>)`
- `play_menu_sfx(id)` / `play_file(path, volume, pan, looping)`
- `play_music(name)` / `play_music_with_crossfade(name, crossfade_secs, looping)` / `stop_music(fade_secs)`
- `set_level_sources(&[SoundSource])` / `set_level_sources_for_mode(&[SoundSource], mode)`
- `update(camera_center: (f32, f32), tick: u64)`
- `render_to_wav(out_path, duration_secs, camera_center, start_tick)`

## 5. Open questions

- Exact `FSOUND_3D_Listener_SetDistanceFactor` / `SetRolloffFactor` and z-offset passed to `FSOUND_3D_*` in `Game.exe` (`FUN_005a8470`, `FUN_005b3f30`).
- Exact meaning of `.fxg` `param` values (`0, 3, 5, 7`) and `unk` (`a`).
- Exact units of `LOUD` `timing` `(min, max, count)` (currently interpreted as 40 ms ticks; `count` unused) and `volume_extra` (`[10, 0]` on `snd_075`/`snd_076`).
- Hard-coded weapon/impact sound tables at `0x6b8100` / `0x6b8128` (`iha_*`, `ila_*`, `shp*`, `slp*`, `ssw*`) and `NEUF` exclamation `.dat` integration.
