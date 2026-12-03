# Cinematic Video Player (workstream V, round 6)

Clean-room Bink 1 (`.vid`) playback implemented in Rust + SDL3 (`engine/src/video/bink.rs`,
`engine/src/video/mod.rs`, `engine/src/bin/rhvideo.rs`), backed by `/usr/bin/ffmpeg` and the
engine's pure-Rust [`Audio`](../engine/src/audio/mod.rs) mixer.

Confidence tags: **[obs]** observed in `Game.exe` or `ffmpeg` probe output, **[data]** verified
across all shipped files, **[inf]** inferred or chosen clean-room design.

## 1. Shipped cinematics inventory [data]

`Game.exe` references `Data\Cinematics\Intro.vid` and `Data\Cinematics\Outro.vid` (`binkw32.dll`,
`0x6a70a0`–`0x6a70f0`) **[obs]**. In the GOG English distribution, both live under the `2047`
patch overlay (`game/2047/data/Cinematics/`):

| File | Size | Header | Resolution | FPS | Frames | Duration | Audio stream |
|---|---|---|---|---|---|---|---|
| `Intro.vid` | 68,707,752 B | `BIKi` | `640×320` | `25.000` (`25/1`) | `4,292` | `171.68 s` (`02:51.68`) | `binkaudio_dct`, 44,100 Hz, stereo, `fltp` |
| `Outro.vid` | 45,827,336 B | `BIKi` | `640×320` | `25.000` (`25/1`) | `2,739` | `109.56 s` (`01:49.56`) | `binkaudio_dct`, 44,100 Hz, stereo, `fltp` |

- Video codec: `binkvideo (BIKi / 0x694B4942)`, `yuv420p(tv)` **[obs]**.
- Bink 1 header layout parsed by `BinkHeader::parse` (`engine/src/video/bink.rs`, 44 bytes):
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
- **Fallback slideshow text**: `DEFAULT.RES` `TEXT 0xa3` contains a single unlocalized French
  backstory crawl (`"L'histoire se situe en Angleterre, à la fin du 12e siècle..."`) corresponding
  to `Slideshow_in.pak` / `SlideShow_out.pak` (`Game.exe` `0x6a7084`–`0x6a70ec`), unused when
  Bink `.vid` playback succeeds **[obs] [inf]**.

## 3. Architecture & A/V sync [inf]

- **Video decoding**: `Cinematic::open` spawns `ffmpeg -v error -nostdin -i <path> -an -f rawvideo -pix_fmt rgba pipe:1`. A background thread (`rh-video-decode`) reads `width * height * 4` bytes per frame into a bounded `sync_channel(16)` of `Arc<VideoFrame>`.
- **Audio decoding & mixer integration**: `Cinematic::attach_audio` (or `open_with_audio`) spawns a second `ffmpeg` process decoding to `-vn -f f32le -ac 2 -ar 44100 pipe:1`, feeding a bounded queue (`PcmStreamHandle`, capped ~2 s ahead) registered as `VoiceSource::PcmStream` in `engine/src/audio/mixer.rs`.
- **A/V clock sync**: `Cinematic::update(dt)` advances `elapsed += dt`, and whenever the mixer's `PcmStreamHandle::played_frames()` advances (`played > last_audio_frames`), nudges `elapsed` toward `played_seconds()` (15% proportional correction for drift ≤ 60 ms, hard snap for drift > 60 ms). Checking `played > last_audio_frames` avoids stalling at EOF if the audio stream ends slightly before the last video frame.
- **Missing `ffmpeg` fallback**: If spawning `ffmpeg` returns `ErrorKind::NotFound`, `Cinematic::open` prints a warning to `stderr` and returns a valid player with `ffmpeg_missing() == true`, `was_skipped() == true`, and `finished() == true` so callers continue cleanly.
- **Rendering & input**: `draw` / `draw_cached` (`VideoTexture` persistent streaming `RGBA32` texture) clear to black and blit centered with aspect-ratio-preserving letterboxing (`fit_rect`). `handle_event` skips on `Esc`, `Space`, `Return`, or any mouse button press.

## 4. Public API (`rhviewer::video`) & `rhvideo` CLI

- `video::Cinematic::open(&GameData, name)` / `open_with_audio(&GameData, name, Option<&Audio>)`
- `Cinematic::update(&mut self, dt: f64) -> Option<Arc<VideoFrame>>`
- `Cinematic::draw(&self, canvas)` / `draw_cached(&self, canvas, &mut VideoTexture)`
- `Cinematic::skip(&mut self)`, `finished(&self) -> bool`, `handle_event(&mut self, &Event) -> bool`
- `Audio::play_pcm_stream(sample_rate, channels, volume) -> Result<(VoiceId, PcmStreamHandle)>`
- `rhvideo` (`engine/src/bin/rhvideo.rs`):
  - `rhvideo Intro` — interactive SDL3 window with audio and Esc/Space/Return/click skip
  - `rhvideo Intro --frames ../extracted/round6 --at 5,10,20` — headless PNG frame dump (`video_intro_5s.png`, etc.)

## 5. Open questions

- Exact layout/timing of `Slideshow_in.pak` / `SlideShow_out.pak` + `DEFAULT.RES` `TEXT 0xa3` when `.vid` files are absent (not needed while `.vid` files are present).
- In-game `Credits` screen (referenced by `Level.res` `0xf443b[3]`, not part of the `.vid` files).
