# Cinematic Video Player

Clean-room Bink 1 (`.vid`) playback in Rust + SDL3: a built-in decoder (`engine/src/video/bink/`),
the player (`engine/src/video/mod.rs`), the stand-alone `engine/src/bin/rhvideo.rs`, and the
engine's pure-Rust [`Audio`](../engine/src/audio/mod.rs) mixer. No external tools are needed.

Confidence tags: **[bin]** decoded from `Game.exe` / `binkw32.dll` instructions, **[obs]** observed
in `Game.exe` or `ffmpeg` probe output, **[data]** verified across all shipped files, **[eng]**
clean-room engine design.

## 1. Shipped cinematics inventory [data]

`Game.exe` references `Data\Cinematics\Intro.vid` and `Data\Cinematics\Outro.vid` (`binkw32.dll`,
`0x6a70a0`–`0x6a70f0`) **[obs]**. In the GOG English distribution, both live under the `2047`
patch overlay (`game/2047/data/Cinematics/`):

| File | Size | Header | Resolution | FPS | Frames | Duration | Audio stream |
|---|---|---|---|---|---|---|---|
| `Intro.vid` | 68,707,752 B | `BIKi` | `640×320` | `25.000` (`25/1`) | `4,292` | `171.68 s` (`02:51.68`) | `binkaudio_dct`, 44,100 Hz, stereo, `fltp` |
| `Outro.vid` | 45,827,336 B | `BIKi` | `640×320` | `25.000` (`25/1`) | `2,739` | `109.56 s` (`01:49.56`) | `binkaudio_dct`, 44,100 Hz, stereo, `fltp` |

- Video codec: `binkvideo (BIKi / 0x694B4942)`, `yuv420p(tv)` **[obs]**.
- Bink 1 header layout parsed by `BinkHeader::parse` (`engine/src/video/bink/mod.rs`, 44 bytes):
  `magic[4]` (`"BIKi"`), `file_size_minus_8: u32`, `frame_count: u32`, `largest_frame_size: u32`,
  `internal_frames: u32`, `width: u32`, `height: u32`, `fps_num: u32`, `fps_den: u32`,
  `video_flags: u32`, `audio_track_count: u32` **[data]**.

## 2. Subtitles, credits, and slideshows [data] [obs]

- **Subtitles / movie credits**: All 317 `TEXT` entries in `2047/data/Text/Level.res` and both
  `TEXT` entries in `DATA/Interface/DEFAULT.RES` were searched; **no time-coded subtitle or
  in-movie credit overlay tables exist** for `Intro.vid` or `Outro.vid` **[data]**.
  - `Level.res` `TEXT 0xf443b[3]` is simply the main-menu button label `"Credits"`, and
    `0xf4279[0]` (`"outro"`) is the level title for `SherwoodOutro.rhm` **[data]**.
  - Both movies have burned-in voiceover/visuals; inspecting late frames of `Outro.vid` (e.g.
    `t = 90s`, `105s`) confirms no separate subtitle overlay is needed **[data]**.
- **Startup / exit slideshows and unused `TEXT 0xa3`**: `Slideshow_in.pak` and `SlideShow_out.pak`
  (`Game.exe` `0x6a7084`, `0x6a70ec`) are **not** `.vid` fallbacks and do **not** use `DEFAULT.RES`
  `TEXT 0xa3` **[bin]**. `WinMain` (`0x40b020..0x40b107`) switches to `640×480×16`, unconditionally
  calls `FUN_005e27e0("Slideshow_in.pak", 4)` (`0x40b08b`, 4 s per slide), and then unconditionally
  calls `FUN_004013a0("Data\\Cinematics\\Intro.vid")` (`0x40b0f9`); on exit (`0x40b78f..0x40b87b`)
  it calls `FUN_005e27e0("SlideShow_out.pak", 30)` (`0x40b876`, 30 s per slide) **[bin]**.
  `FUN_005e27e0` opens `Data\Interface\<name>` (`0x6b9228`), decodes sequential `Image565` frames
  (`FUN_00611710`, same header as `Loading.pak`), and displays each for `seconds` (ms × `0.001f` at
  `0x67a664`), advancing on any key/click and aborting on `Esc` **[bin]**. Shipped
  `2047/data/Interface/Slideshow_in.pak` (61,681 B) holds two `640×480` bzip2 `Image565` splash
  screens; `SlideShow_out.pak` is absent (open fails silently) **[data]**. `DEFAULT.RES` `TEXT 0xa3`
  (an unlocalized French backstory crawl, `"L'histoire se situe en Angleterre, à la fin du 12e
  siècle..."`) has no code references in `Game.exe` (the only two `push 0xa3` sites in `.text`,
  `0x42cf3c` and `0x43dc5d`, pass AI substate `0xa3`) **[bin]**. The engine starts directly at
  `Intro.vid` without playing `Slideshow_in.pak` **[eng]**.

## 3. Built-in decoder [data] [bin]

Only what the two files use is implemented: revision `i`, no alpha plane (`video_flags = 0`), one
audio track with flags `0x7000` (16-bit, stereo, DCT), 640×320 (multiples of 16). Anything else
is refused when the file is opened. About 1,700 lines with tests (bit reader, tables, video, audio,
container in `mod.rs`).

- **Tables** (`tables.rs`): the 16 Huffman code sets (lengths + LSB-first codes), the coefficient
  scan order, the 16 run-block scan patterns and the 16 intra / 16 inter dequantisation matrices are
  read at run time from the game's own `binkw32.dll` and checked (complete prefix codes,
  permutations, matrix DC terms); nothing is copied into the repository. GOG DLL file offsets:
  lengths `0x39e48`, codes `0x39f50`, scan `0x3a060`, patterns `0x3a0a8`, intra `0x3a4c0`, inter
  `0x3c500`; the loader finds them by structure, not by offset **[bin]**.
- **Container** (`mod.rs`, `BinkFile`): header; per track a u32 (largest decoded packet, 138,240),
  `u16 rate, u16 flags`, a u32 id; then `frame_count + 1` u32 offsets (bit 0 = keyframe: only frame 0
  is one; the last offset is the file size). A frame is, per audio track, `u32 size` + packet, then
  the video data. The file is memory-mapped **[data]**.
- **Video** (`video.rs`): a 32-bit field, then the planes in the order Y, V, U, each starting on a
  32-bit boundary. Per plane, nine bundles (block types, sub-block types, colours, patterns, motion
  x, motion y, intra DC, inter DC, runs) send a Huffman tree each (colours also 16 trees for the high
  nibble, chosen by the previous high nibble); then, per row of 8×8 blocks, each bundle may add values
  and the row's blocks consume them. Block types: skip, 16×16 scaled (run / intra / fill / pattern /
  raw at 8×8, doubled), motion copy, run, residue (motion + bit-plane coded integers), intra DCT,
  fill, inter (motion + DCT), pattern, raw. DCT coefficients are coded by bit planes over a work list
  of coefficient groups (20 / 16 / 4 / 1), dequantised `(c·q) >> 11`, and inverted with the AAN
  integer IDCT (columns, then rows rounded `(x + 127) >> 8`). Pixel writes wrap modulo 256 as in
  the reference decoder. Two frame buffers (current, previous) **[data]**.
- **Audio** (`audio.rs`): a 32-bit decoded-size field, then blocks, each padded to 32 bits: two
  unused bits, then per channel two 29-bit floats (5-bit exponent, 23-bit mantissa, sign), 25 band
  quantisers (8 bits, step `10^(0.0664·q)`), and coefficients 2..2048 in runs (8, or 8× a 4-bit-coded
  length) sharing a 4-bit width, sign after each non-zero value. Inverse DCT-III of 2048 points
  (complex FFT of 4096 over a pre-twiddled input), scaled `2/2048` to ±1.0 floats; consecutive
  blocks crossfade over 128 samples, so a block yields 1,920 samples per channel. The two unused
  bits and the band table (`0, 100, …, 15500` Hz) were confirmed in `binkw32.dll` (block decoder
  `0x3001ace0`, coefficients `0x3001a9f0`, set-up `0x3001afb0`) **[bin]**.

Verification **[data]**: every frame of both files (4,292 + 2,739) is bit-identical to ffmpeg's
`yuv420p` output (per-frame MD5); audio is within 5.2·10⁻⁷ of ffmpeg's float output over the whole
of `Intro.vid`, with the same sample count (7,572,480 per channel; `Outro.vid` 4,832,640). The
tests (`video::bink::tests`) keep a CRC of the first 50 frames of each file and a few audio
samples; ffmpeg was used only as a test oracle.

Speed (release, one thread, `rhvideo MOVIE --bench`, a laptop CPU): video alone ~630–760 fps,
video + RGBA conversion ~225–240 fps (9× real time), audio 110–180× real time.

## 4. Player & A/V sync [eng]

- **Video**: `Cinematic::open` maps the file, loads the tables and starts a thread
  (`rh-video-decode`) that decodes frames in order, converts them to RGBA (BT.601 limited range,
  bilinear chroma) and sends them into a bounded `sync_channel(16)` of `Arc<VideoFrame>`.
- **Audio & mixer**: `Cinematic::attach_audio` (or `open_with_audio`) starts a second thread
  (`rh-audio-decode`) that decodes the audio packets into a `PcmStreamHandle` (44.1 kHz stereo,
  capped ~2 s ahead), registered as `VoiceSource::PcmStream` in `engine/src/audio/mixer.rs`.
- **A/V clock sync**: `Cinematic::update(dt)` advances `elapsed += dt`, and whenever the mixer's `PcmStreamHandle::played_frames()` advances (`played > last_audio_frames`), nudges `elapsed` toward `played_seconds()` (15% proportional correction for drift ≤ 60 ms, hard snap for drift > 60 ms). Checking `played > last_audio_frames` avoids stalling at EOF if the audio stream ends slightly before the last video frame.
- **Errors**: if the movie or `binkw32.dll` cannot be opened, `Cinematic::open` returns an error;
  the game prints a warning and carries on as if the movie had been skipped.
- **Rendering & input**: `draw` / `draw_cached` (`VideoTexture` persistent streaming `RGBA32` texture) clear to black and blit centered with aspect-ratio-preserving letterboxing (`fit_rect`). `handle_event` skips on `Esc`, `Space`, `Return`, or any mouse button press.

## 5. Playback (`rhvideo`)

  - `rhvideo Intro` — interactive SDL3 window with audio and Esc/Space/Return/click skip
  - `rhvideo Intro --frames ../extracted/round6 --at 5,10,20` — headless PNG frame dump (`video_intro_5s.png`, etc.)
  - `rhvideo Intro --bench` — decode the whole movie as fast as possible and report the speed
  - `--hd DIR` with any of these — show, dump or time the HD copy (`DIR/Cinematics/Intro.rhm`, from `tools/colab/video.py`).
    The whole intro (4,292 frames at 1280×640, 551 MB) decodes at 126 fps on one laptop thread, 5× real time

## 6. Credits screen

- In-game `Credits` screen (referenced by `Level.res` `0xf443b[3]`, not part of the `.vid` files; implemented in `MenuScreen::Credits`).
