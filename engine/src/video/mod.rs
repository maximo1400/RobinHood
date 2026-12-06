//! Bink 1 (`.vid`) cinematic video & audio player backed by `ffmpeg` subprocesses
//! and the engine's [`Audio`] mixer.
//!
//! Primary entry point: [`Cinematic::open`].

pub mod bink;

use crate::audio::Audio;
use crate::audio::mixer::{OUTPUT_CHANNELS, OUTPUT_SAMPLE_RATE, PcmStreamHandle, VoiceId};
use crate::gamedata::GameData;
use anyhow::{Context, Result};
use bink::{BinkHeader, resolve_cinematic_path};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Single decoded RGBA8888 video frame.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub index: u64,
    pub rgba: Vec<u8>,
}

/// Metadata for an opened cinematic.
#[derive(Debug, Clone)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frame_count: u64,
    pub duration_secs: f64,
    pub has_audio: bool,
}

/// Persistent SDL3 streaming texture cache for zero-allocation window playback.
pub struct VideoTexture<'tc, C> {
    creator: &'tc TextureCreator<C>,
    tex: Option<(u32, u32, Texture<'tc>)>,
    last_frame_idx: Option<u64>,
}

impl<'tc, C> VideoTexture<'tc, C> {
    pub fn new(creator: &'tc TextureCreator<C>) -> Self {
        Self {
            creator,
            tex: None,
            last_frame_idx: None,
        }
    }

    fn upload(&mut self, frame: &VideoFrame) -> Result<&Texture<'tc>> {
        let needs_new = self
            .tex
            .as_ref()
            .is_none_or(|(w, h, _)| *w != frame.width || *h != frame.height);
        if needs_new {
            let mut tex = self
                .creator
                .create_texture_streaming(PixelFormat::RGBA32, frame.width, frame.height)?;
            tex.set_blend_mode(BlendMode::None);
            tex.set_scale_mode(ScaleMode::Linear);
            self.tex = Some((frame.width, frame.height, tex));
            self.last_frame_idx = None;
        }
        let (_, _, tex) = self.tex.as_mut().unwrap();
        if self.last_frame_idx != Some(frame.index) {
            tex.update(None, &frame.rgba, (frame.width * 4) as usize)?;
            self.last_frame_idx = Some(frame.index);
        }
        Ok(tex)
    }
}

/// Streaming Bink 1 cinematic player.
///
/// Decodes video frames to raw RGBA on an `ffmpeg` stdout pipe and (optionally) audio to
/// interleaved `f32` PCM on a second `ffmpeg` stdout pipe fed into [`Audio`].
///
/// When `ffmpeg` is not available on `PATH`, [`Cinematic::open`] logs a warning and returns a
/// gracefully skipped player (`finished() == true`) so the game does not fail.
pub struct Cinematic {
    info: VideoInfo,
    ffmpeg_bin: String,
    ffmpeg_missing: bool,
    elapsed: f64,
    finished: bool,
    skipped: bool,
    eof_reached: bool,
    current_frame: Option<Arc<VideoFrame>>,
    last_reported_idx: Option<u64>,
    rx: Option<Receiver<Arc<VideoFrame>>>,
    stop_flag: Arc<AtomicBool>,
    video_child: Arc<Mutex<Option<Child>>>,
    video_thread: Option<JoinHandle<()>>,
    audio_child: Arc<Mutex<Option<Child>>>,
    audio_thread: Option<JoinHandle<()>>,
    audio_handle: Option<PcmStreamHandle>,
    audio_voice: Option<VoiceId>,
    last_audio_frames: u64,
}

impl Cinematic {
    /// Open a cinematic by name (`"Intro"`, `"Outro"`) using `ffmpeg` on `PATH` (video only;
    /// call [`Cinematic::attach_audio`] or [`Cinematic::open_with_audio`] for audio playback).
    pub fn open(gd: &GameData, name: &str) -> Result<Self> {
        Self::open_with_bin(gd, name, "ffmpeg", None)
    }

    /// Open a cinematic and immediately attach audio playback to `audio`.
    pub fn open_with_audio(gd: &GameData, name: &str, audio: Option<&Audio>) -> Result<Self> {
        Self::open_with_bin(gd, name, "ffmpeg", audio)
    }

    /// Open a cinematic using an explicit `ffmpeg` executable name/path (useful for tests).
    pub fn open_with_bin(
        gd: &GameData,
        name: &str,
        ffmpeg_bin: &str,
        audio: Option<&Audio>,
    ) -> Result<Self> {
        let path = resolve_cinematic_path(gd, name)?;
        let mut head = [0u8; 64];
        {
            let mut f = std::fs::File::open(&path)
                .with_context(|| format!("opening {}", path.display()))?;
            let n = f.read(&mut head)?;
            if n < 44 {
                anyhow::bail!("cinematic {} too small ({n} bytes)", path.display());
            }
        }
        let hdr = BinkHeader::parse(&head)
            .with_context(|| format!("parsing Bink header of {}", path.display()))?;

        let info = VideoInfo {
            path: path.clone(),
            width: hdr.width,
            height: hdr.height,
            fps: hdr.fps(),
            frame_count: hdr.frame_count as u64,
            duration_secs: hdr.duration_secs(),
            has_audio: hdr.audio_track_count > 0,
        };

        let mut this = Self {
            info,
            ffmpeg_bin: ffmpeg_bin.to_string(),
            ffmpeg_missing: false,
            elapsed: 0.0,
            finished: false,
            skipped: false,
            eof_reached: false,
            current_frame: None,
            last_reported_idx: None,
            rx: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            video_child: Arc::new(Mutex::new(None)),
            video_thread: None,
            audio_child: Arc::new(Mutex::new(None)),
            audio_thread: None,
            audio_handle: None,
            audio_voice: None,
            last_audio_frames: 0,
        };

        if !this.start_video_stream()? {
            return Ok(this);
        }
        if let Some(aud) = audio {
            this.attach_audio(aud)?;
        }
        Ok(this)
    }

    fn start_video_stream(&mut self) -> Result<bool> {
        let mut cmd = Command::new(&self.ffmpeg_bin);
        cmd.args(["-v", "error", "-nostdin", "-i"])
            .arg(&self.info.path)
            .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                eprintln!(
                    "warning: {:?} not found; skipping cinematic {}",
                    self.ffmpeg_bin,
                    self.info.path.display()
                );
                self.ffmpeg_missing = true;
                self.finished = true;
                self.skipped = true;
                return Ok(false);
            }
            Err(e) => return Err(e).context("spawning ffmpeg video decoder"),
        };

        let stdout = child.stdout.take().context("missing ffmpeg video stdout")?;
        let stderr = child.stderr.take();
        *self.video_child.lock().unwrap() = Some(child);

        let (tx, rx) = mpsc::sync_channel::<Arc<VideoFrame>>(16);
        self.rx = Some(rx);

        let w = self.info.width;
        let h = self.info.height;
        let frame_bytes = (w as usize) * (h as usize) * 4;
        let stop = Arc::clone(&self.stop_flag);
        let child_arc = Arc::clone(&self.video_child);

        let handle = thread::Builder::new()
            .name("rh-video-decode".into())
            .spawn(move || {
                let mut reader = std::io::BufReader::with_capacity(frame_bytes.max(65536), stdout);
                let mut index = 0u64;
                while !stop.load(Ordering::Acquire) {
                    let mut buf = vec![0u8; frame_bytes];
                    if let Err(e) = reader.read_exact(&mut buf) {
                        if e.kind() != ErrorKind::UnexpectedEof && !stop.load(Ordering::Acquire) {
                            eprintln!("warning: video decode read error: {e}");
                        }
                        break;
                    }
                    let frame = Arc::new(VideoFrame { width: w, height: h, index, rgba: buf });
                    if tx.send(frame).is_err() {
                        break;
                    }
                    index += 1;
                }
                if let Some(mut c) = child_arc.lock().ok().and_then(|mut g| g.take()) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                if let Some(mut err_pipe) = stderr {
                    let mut msg = String::new();
                    let _ = err_pipe.read_to_string(&mut msg);
                    let trimmed = msg.trim();
                    if !trimmed.is_empty() && !stop.load(Ordering::Acquire) {
                        eprintln!("warning: ffmpeg video stderr: {trimmed}");
                    }
                }
            })
            .context("spawning video reader thread")?;

        self.video_thread = Some(handle);
        Ok(true)
    }

    /// Attach audio playback through `audio`'s mixer (if the video has an audio track and
    /// `ffmpeg` is running).
    pub fn attach_audio(&mut self, audio: &Audio) -> Result<()> {
        if self.finished || self.ffmpeg_missing || !self.info.has_audio || self.audio_handle.is_some()
        {
            return Ok(());
        }
        let mut cmd = Command::new(&self.ffmpeg_bin);
        cmd.args(["-v", "error", "-nostdin", "-i"])
            .arg(&self.info.path)
            .args([
                "-vn",
                "-f",
                "f32le",
                "-ac",
                &OUTPUT_CHANNELS.to_string(),
                "-ar",
                &OUTPUT_SAMPLE_RATE.to_string(),
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                eprintln!(
                    "warning: {:?} not found; audio disabled for {}",
                    self.ffmpeg_bin,
                    self.info.path.display()
                );
                return Ok(());
            }
            Err(e) => return Err(e).context("spawning ffmpeg audio decoder"),
        };

        let stdout = child.stdout.take().context("missing ffmpeg audio stdout")?;
        *self.audio_child.lock().unwrap() = Some(child);

        let (voice_id, pcm_handle) = audio.play_pcm_stream(OUTPUT_SAMPLE_RATE, OUTPUT_CHANNELS, 1.0)?;
        self.audio_voice = Some(voice_id);
        self.audio_handle = Some(pcm_handle.clone());

        let stop = Arc::clone(&self.stop_flag);
        let child_arc = Arc::clone(&self.audio_child);
        let max_buffered = OUTPUT_SAMPLE_RATE as usize * 2; // cap queue at 2 seconds ahead

        let handle = thread::Builder::new()
            .name("rh-audio-decode".into())
            .spawn(move || {
                let mut reader = std::io::BufReader::with_capacity(32768, stdout);
                let mut byte_buf = vec![0u8; 16384];
                let mut samples = Vec::with_capacity(4096);
                while !stop.load(Ordering::Acquire) && !pcm_handle.is_stopped() {
                    while !stop.load(Ordering::Acquire)
                        && !pcm_handle.is_stopped()
                        && pcm_handle.buffered_frames() > max_buffered
                    {
                        thread::sleep(Duration::from_millis(15));
                    }
                    if stop.load(Ordering::Acquire) || pcm_handle.is_stopped() {
                        break;
                    }
                    // Read a multiple of 4 bytes so f32 conversion stays aligned.
                    let mut filled = 0usize;
                    while filled < byte_buf.len() {
                        match reader.read(&mut byte_buf[filled..]) {
                            Ok(0) => break,
                            Ok(n) => {
                                filled += n;
                                if filled >= 4096 && filled.is_multiple_of(4) {
                                    break;
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(_) => {
                                filled = 0;
                                break;
                            }
                        }
                    }
                    if filled < 4 {
                        break;
                    }
                    let usable = filled - (filled % 4);
                    samples.clear();
                    for chunk in byte_buf[..usable].as_chunks::<4>().0 {
                        samples.push(f32::from_le_bytes(*chunk));
                    }
                    pcm_handle.push_samples(&samples);
                    if filled < 4096 {
                        break;
                    }
                }
                pcm_handle.finish();
                if let Some(mut c) = child_arc.lock().ok().and_then(|mut g| g.take()) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            })
            .context("spawning audio reader thread")?;

        self.audio_thread = Some(handle);
        Ok(())
    }

    pub fn info(&self) -> &VideoInfo {
        &self.info
    }

    pub fn ffmpeg_missing(&self) -> bool {
        self.ffmpeg_missing
    }

    pub fn was_skipped(&self) -> bool {
        self.skipped
    }

    pub fn elapsed_secs(&self) -> f64 {
        self.elapsed
    }

    pub fn current_frame(&self) -> Option<&Arc<VideoFrame>> {
        self.current_frame.as_ref()
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Skip playback immediately and terminate decoding + audio.
    pub fn skip(&mut self) {
        self.skipped = true;
        self.finished = true;
        self.stop_streams();
    }

    /// Handle an SDL3 input event; skips on `Esc`, `Space`, `Return`, or mouse button click.
    /// Returns `true` if the event skipped the cinematic.
    pub fn handle_event(&mut self, event: &Event) -> bool {
        let should_skip = match event {
            Event::KeyDown { keycode: Some(kc), repeat: false, .. } => {
                matches!(kc, Keycode::Escape | Keycode::Space | Keycode::Return)
            }
            Event::MouseButtonDown { .. } => true,
            _ => false,
        };
        if should_skip {
            self.skip();
        }
        should_skip
    }

    /// Advance the cinematic clock by `dt` seconds, keeping A/V in sync when audio is attached.
    /// Returns `Some(frame)` whenever a new video frame becomes active.
    pub fn update(&mut self, dt: f64) -> Option<Arc<VideoFrame>> {
        if self.finished {
            return None;
        }

        self.elapsed += dt.max(0.0);

        if let Some(ah) = &self.audio_handle {
            let played = ah.played_frames();
            if played > self.last_audio_frames {
                self.last_audio_frames = played;
                let audio_time = ah.played_seconds();
                let drift = audio_time - self.elapsed;
                if drift.abs() > 0.06 {
                    self.elapsed = audio_time;
                } else {
                    self.elapsed += drift * 0.15;
                }
            }
        }

        let target_idx = (self.elapsed * self.info.fps).floor() as u64;
        if self.info.frame_count > 0 && target_idx >= self.info.frame_count {
            self.finished = true;
            self.stop_streams();
            return None;
        }

        // Advance decoded frames up to `target_idx`.
        let need_frame = self
            .current_frame
            .as_ref()
            .is_none_or(|f| f.index < target_idx);

        if need_frame && !self.eof_reached {
            // Drain buffered frames first, then wait briefly if the decoder hasn't caught up yet.
            while self
                .current_frame
                .as_ref()
                .is_none_or(|f| f.index < target_idx)
            {
                let Some(rx) = self.rx.as_ref() else {
                    self.eof_reached = true;
                    break;
                };
                match rx.try_recv() {
                    Ok(frame) => self.current_frame = Some(frame),
                    Err(mpsc::TryRecvError::Empty) => {
                        match rx.recv_timeout(Duration::from_millis(250)) {
                            Ok(frame) => self.current_frame = Some(frame),
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => {
                                self.eof_reached = true;
                                break;
                            }
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.eof_reached = true;
                        break;
                    }
                }
            }
        }

        if self.eof_reached
            && self
                .current_frame
                .as_ref()
                .is_none_or(|f| target_idx > f.index)
        {
            self.finished = true;
            self.stop_streams();
            return None;
        }

        let frame = self.current_frame.as_ref()?;
        if self.last_reported_idx != Some(frame.index) {
            self.last_reported_idx = Some(frame.index);
            Some(Arc::clone(frame))
        } else {
            None
        }
    }

    /// Compute aspect-ratio-preserving destination rectangle centered in `(out_w, out_h)`.
    pub fn fit_rect(&self, out_w: u32, out_h: u32) -> FRect {
        let vw = self.info.width as f32;
        let vh = self.info.height as f32;
        let ow = out_w.max(1) as f32;
        let oh = out_h.max(1) as f32;
        let scale = (ow / vw).min(oh / vh);
        let dw = (vw * scale).round();
        let dh = (vh * scale).round();
        let dx = ((ow - dw) * 0.5).floor();
        let dy = ((oh - dh) * 0.5).floor();
        FRect::new(dx, dy, dw, dh)
    }

    /// Draw the current frame onto `canvas` (`Canvas<Window>` or `Canvas<Surface>`), centered and
    /// letterboxed on black. For zero-allocation window playback, prefer [`Cinematic::draw_cached`].
    pub fn draw<T: VideoTarget>(&self, canvas: &mut Canvas<T>) -> Result<()> {
        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();
        let Some(frame) = &self.current_frame else {
            return Ok(());
        };
        let (out_w, out_h) = canvas.output_size().map_err(|e| anyhow::anyhow!("{e}"))?;
        let dst = self.fit_rect(out_w, out_h);
        T::draw_rgba_letterboxed(canvas, frame, dst)
    }

    /// Draw using a persistent [`VideoTexture`] cache (recommended for window loops).
    pub fn draw_cached<T: RenderTarget<Context = C>, C>(
        &self,
        canvas: &mut Canvas<T>,
        cache: &mut VideoTexture<'_, C>,
    ) -> Result<()> {
        canvas.set_draw_color(Color::RGB(0, 0, 0));
        canvas.clear();
        let Some(frame) = &self.current_frame else {
            return Ok(());
        };
        let (out_w, out_h) = canvas.output_size().map_err(|e| anyhow::anyhow!("{e}"))?;
        let dst = self.fit_rect(out_w, out_h);
        let tex = cache.upload(frame)?;
        canvas
            .copy(tex, None, Some(dst))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    fn stop_streams(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(ah) = &self.audio_handle {
            ah.stop();
        }
        self.rx.take();
        if let Some(mut c) = self.video_child.lock().ok().and_then(|mut g| g.take()) {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(mut c) = self.audio_child.lock().ok().and_then(|mut g| g.take()) {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(h) = self.video_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.audio_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Cinematic {
    fn drop(&mut self) {
        self.stop_streams();
    }
}

/// Canvas target supported by [`Cinematic::draw`] (`Window` and `Surface`).
pub trait VideoTarget: RenderTarget {
    fn draw_rgba_letterboxed(canvas: &mut Canvas<Self>, frame: &VideoFrame, dst: FRect) -> Result<()>
    where
        Self: Sized;
}

fn copy_rgba_with_creator<T: RenderTarget<Context = C>, C>(
    canvas: &mut Canvas<T>,
    tc: &TextureCreator<C>,
    frame: &VideoFrame,
    dst: FRect,
) -> Result<()> {
    let mut tex = tc.create_texture_static(PixelFormat::RGBA32, frame.width, frame.height)?;
    tex.set_blend_mode(BlendMode::None);
    tex.set_scale_mode(ScaleMode::Linear);
    tex.update(None, &frame.rgba, (frame.width * 4) as usize)?;
    canvas
        .copy(&tex, None, Some(dst))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

impl VideoTarget for sdl3::video::Window {
    fn draw_rgba_letterboxed(canvas: &mut Canvas<Self>, frame: &VideoFrame, dst: FRect) -> Result<()> {
        let tc = canvas.texture_creator();
        copy_rgba_with_creator(canvas, &tc, frame, dst)
    }
}

impl VideoTarget for sdl3::surface::Surface<'_> {
    fn draw_rgba_letterboxed(canvas: &mut Canvas<Self>, frame: &VideoFrame, dst: FRect) -> Result<()> {
        let tc = canvas.texture_creator();
        copy_rgba_with_creator(canvas, &tc, frame, dst)
    }
}

/// Write an RGBA8888 [`VideoFrame`] directly to a PNG file.
pub fn write_frame_png(path: &Path, frame: &VideoFrame) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)
        .with_context(|| format!("creating {}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), frame.width, frame.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(&frame.rgba)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;
    use std::time::Instant;

    /// Poll `cin.update(0.0)` until ffmpeg delivers a frame at or past `min_index` (or a generous
    /// deadline expires). Under heavy parallel test load, spawning ffmpeg can exceed the 250 ms
    /// per-call recv timeout in [`Cinematic::update`].
    fn wait_for_frame(cin: &mut Cinematic, min_index: u64, timeout: Duration) -> Option<Arc<VideoFrame>> {
        let deadline = Instant::now() + timeout;
        let mut latest = cin.current_frame().cloned();
        while latest.as_ref().is_none_or(|f| f.index < min_index) {
            if let Some(f) = cin.update(0.0) {
                latest = Some(f);
            }
            if cin.finished() || Instant::now() >= deadline {
                break;
            }
            if latest.as_ref().is_none_or(|f| f.index < min_index) {
                thread::sleep(Duration::from_millis(10));
            }
        }
        latest
    }

    #[test]
    fn missing_ffmpeg_fails_gracefully_and_skips() {
        let Some(gd) = test_game_data() else { return };
        let mut cin =
            Cinematic::open_with_bin(&gd, "Intro", "nonexistent-ffmpeg-binary-xyz", None).unwrap();
        assert!(cin.ffmpeg_missing());
        assert!(cin.was_skipped());
        assert!(cin.finished());
        assert!(cin.update(0.04).is_none());
    }

    #[test]
    fn decodes_intro_frames_and_audio_in_sync_and_skips() {
        let Some(gd) = test_game_data() else { return };
        let audio = Audio::new_offline(&gd).unwrap();
        let mut cin = Cinematic::open_with_audio(&gd, "Intro", Some(&audio)).unwrap();
        if cin.ffmpeg_missing() {
            return;
        }
        assert!(!cin.finished());
        assert_eq!(cin.info().width, 640);
        assert_eq!(cin.info().height, 320);

        let f0 = wait_for_frame(&mut cin, 0, Duration::from_secs(5)).expect("frame 0");
        assert_eq!(f0.index, 0);
        assert_eq!(f0.rgba.len(), 640 * 320 * 4);

        // Advance to t = 5.0s (frame 125) and render offline audio frames to confirm A/V mix.
        let mut latest = None;
        for _ in 0..125 {
            if let Some(f) = cin.update(0.04) {
                latest = Some(f);
            }
        }
        if latest.as_ref().is_none_or(|f| f.index < 120) {
            latest = wait_for_frame(&mut cin, 120, Duration::from_secs(5)).or(latest);
        }
        let f = latest.expect("frame around 5s");
        assert!(f.index >= 120 && f.index <= 126, "unexpected index {}", f.index);

        // Wait briefly for the audio ffmpeg subprocess to push samples under parallel load.
        let audio_deadline = Instant::now() + Duration::from_secs(5);
        let mut peak = 0.0f32;
        loop {
            let mixed = audio.render_frames(4410);
            peak = peak.max(mixed.iter().fold(0.0f32, |m, &s| m.max(s.abs())));
            if peak > 0.001 || Instant::now() >= audio_deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(peak > 0.001, "expected non-silent movie audio, peak={peak}");

        cin.skip();
        assert!(cin.finished());
        assert!(cin.was_skipped());
        assert!(cin.update(0.04).is_none());
    }

    #[test]
    fn draws_frame_onto_offscreen_sdl_surface() {
        let Some(gd) = test_game_data() else { return };
        let mut cin = Cinematic::open(&gd, "Outro").unwrap();
        if cin.ffmpeg_missing() {
            return;
        }
        assert!(wait_for_frame(&mut cin, 0, Duration::from_secs(5)).is_some());
        let surf = sdl3::surface::Surface::new(640, 480, PixelFormat::RGBA32).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        cin.draw(&mut canvas).unwrap();
        let rect = cin.fit_rect(640, 480);
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (0.0, 80.0, 640.0, 320.0));
    }
}
