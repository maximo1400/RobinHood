//! Bink 1 (`.vid`) cinematic player: the built-in [`bink`] decoder on two background threads
//! (video frames, audio samples), sound through the engine's [`Audio`] mixer.
//!
//! Primary entry point: [`Cinematic::open`].

pub mod bink;
pub mod hd;

use crate::audio::Audio;
use crate::audio::mixer::{PcmStreamHandle, VoiceId};
use crate::gamedata::GameData;
use anyhow::{Context, Result};
use bink::audio::AudioDecoder;
use bink::video::VideoDecoder;
use hd::HdMovie;
use bink::{BinkFile, load_tables, resolve_cinematic_path};
use sdl3::event::Event;
use sdl3::keyboard::Keycode;
use sdl3::pixels::{Color, PixelFormat};
use sdl3::render::{BlendMode, Canvas, FRect, RenderTarget, ScaleMode, Texture, TextureCreator};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub index: u64,
    pub rgba: Vec<u8>,
}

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

pub struct Cinematic {
    info: VideoInfo,
    elapsed: f64,
    finished: bool,
    skipped: bool,
    eof_reached: bool,
    current_frame: Option<Arc<VideoFrame>>,
    last_reported_idx: Option<u64>,
    file: Arc<BinkFile>,
    rx: Option<Receiver<Arc<VideoFrame>>>,
    stop_flag: Arc<AtomicBool>,
    video_thread: Option<JoinHandle<()>>,
    audio_thread: Option<JoinHandle<()>>,
    audio_handle: Option<PcmStreamHandle>,
    audio_voice: Option<VoiceId>,
    last_audio_frames: u64,
}

impl Cinematic {
    pub fn open(gd: &GameData, name: &str) -> Result<Self> {
        Self::open_with_audio(gd, name, None, None)
    }

    /// Open a cinematic and start decoding it; with `audio`, its sound plays through the mixer.
    /// The Bink tables come from the installation's `binkw32.dll`. The pictures come from the HD pack root `hd`
    /// when it has this movie **[eng]**.
    pub fn open_with_audio(gd: &GameData, name: &str, audio: Option<&Audio>, hd: Option<&Path>) -> Result<Self> {
        let path = resolve_cinematic_path(gd, name)?;
        let file = Arc::new(BinkFile::open(&path)?);
        let tables = Arc::new(load_tables(gd)?);
        let hdr = file.header;
        let info = VideoInfo {
            path,
            width: hdr.width,
            height: hdr.height,
            fps: hdr.fps(),
            frame_count: hdr.frame_count as u64,
            duration_secs: hdr.duration_secs(),
            has_audio: file.audio.is_some(),
        };
        let hd = hd.and_then(|root| HdMovie::open(root, &info.path, file.frame_count()).ok());
        let decoder = VideoDecoder::new(tables, hdr.width as usize, hdr.height as usize)?;

        let mut this = Self {
            info,
            elapsed: 0.0,
            finished: false,
            skipped: false,
            eof_reached: false,
            current_frame: None,
            last_reported_idx: None,
            file,
            rx: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            video_thread: None,
            audio_thread: None,
            audio_handle: None,
            audio_voice: None,
            last_audio_frames: 0,
        };
        this.start_video_stream(decoder, hd)?;
        if let Some(aud) = audio {
            this.attach_audio(aud)?;
        }
        Ok(this)
    }

    /// Decode frames on a background thread into a bounded queue of RGBA frames.
    fn start_video_stream(&mut self, mut decoder: VideoDecoder, hd: Option<HdMovie>) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel::<Arc<VideoFrame>>(16);
        self.rx = Some(rx);
        let (w, h) = (self.info.width, self.info.height);
        let file = Arc::clone(&self.file);
        let stop = Arc::clone(&self.stop_flag);
        let handle = thread::Builder::new()
            .name("rh-video-decode".into())
            .spawn(move || {
                for index in 0..file.frame_count() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(hd) = &hd {
                        let rgba = match hd.frame(index) {
                            Ok(rgba) => rgba,
                            Err(e) => {
                                eprintln!("warning: {e:#}");
                                break;
                            }
                        };
                        let frame = VideoFrame { width: hd.width, height: hd.height, index: index as u64, rgba };
                        if tx.send(Arc::new(frame)).is_err() {
                            break;
                        }
                        continue;
                    }
                    let decoded = file.frame(index).and_then(|p| decoder.decode(p.video));
                    if let Err(e) = decoded {
                        eprintln!("warning: cinematic frame {index}: {e:#}");
                        break;
                    }
                    let mut rgba = vec![0u8; w as usize * h as usize * 4];
                    decoder.planes().to_rgba(&mut rgba);
                    let frame = Arc::new(VideoFrame { width: w, height: h, index: index as u64, rgba });
                    if tx.send(frame).is_err() {
                        break;
                    }
                }
            })
            .context("spawning video decoder thread")?;
        self.video_thread = Some(handle);
        Ok(())
    }

    /// Start the movie's sound through `audio`'s mixer, decoded on a background thread that
    /// keeps about two seconds queued ahead of playback.
    pub fn attach_audio(&mut self, audio: &Audio) -> Result<()> {
        let Some(track) = self.file.audio else { return Ok(()) };
        if self.finished || self.audio_handle.is_some() {
            return Ok(());
        }
        let mut decoder = AudioDecoder::new(track.sample_rate, track.channels)?;
        let (voice_id, pcm_handle) = audio.play_pcm_stream(track.sample_rate, track.channels as u16, 1.0)?;
        self.audio_voice = Some(voice_id);
        self.audio_handle = Some(pcm_handle.clone());

        let file = Arc::clone(&self.file);
        let stop = Arc::clone(&self.stop_flag);
        let max_buffered = track.sample_rate as usize * 2;
        let handle = thread::Builder::new()
            .name("rh-audio-decode".into())
            .spawn(move || {
                let mut samples = Vec::with_capacity(1 << 16);
                for index in 0..file.frame_count() {
                    while !stop.load(Ordering::Acquire)
                        && !pcm_handle.is_stopped()
                        && pcm_handle.buffered_frames() > max_buffered
                    {
                        thread::sleep(Duration::from_millis(15));
                    }
                    if stop.load(Ordering::Acquire) || pcm_handle.is_stopped() {
                        break;
                    }
                    let Ok(packets) = file.frame(index) else { break };
                    samples.clear();
                    decoder.decode_packet(packets.audio, &mut samples);
                    if !samples.is_empty() {
                        pcm_handle.push_samples(&samples);
                    }
                }
                pcm_handle.finish();
            })
            .context("spawning audio decoder thread")?;
        self.audio_thread = Some(handle);
        Ok(())
    }

    pub fn info(&self) -> &VideoInfo {
        &self.info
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

    pub fn skip(&mut self) {
        self.skipped = true;
        self.finished = true;
        self.stop_streams();
    }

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
        // Dropping the receiver unblocks a decoder waiting on a full queue.
        self.rx.take();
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

    /// Poll `cin.update(0.0)` until the decoder thread delivers a frame at or past `min_index`
    /// (or a generous deadline expires): under heavy parallel test load the 250 ms per-call
    /// wait in [`Cinematic::update`] may not be enough.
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
    fn decodes_intro_frames_and_audio_in_sync_and_skips() {
        let Some(gd) = test_game_data() else { return };
        let audio = Audio::new_offline(&gd).unwrap();
        let mut cin = Cinematic::open_with_audio(&gd, "Intro", Some(&audio), None).unwrap();
        assert!(!cin.finished());
        assert_eq!(cin.info().width, 640);
        assert_eq!(cin.info().height, 320);

        let f0 = wait_for_frame(&mut cin, 0, Duration::from_secs(5)).expect("frame 0");
        assert_eq!(f0.index, 0);
        assert_eq!(f0.rgba.len(), 640 * 320 * 4);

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

        // Wait briefly for the audio thread to push samples under parallel load.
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
        assert!(wait_for_frame(&mut cin, 0, Duration::from_secs(5)).is_some());
        let surf = sdl3::surface::Surface::new(640, 480, PixelFormat::RGBA32).unwrap();
        let mut canvas = Canvas::from_surface(surf).unwrap();
        cin.draw(&mut canvas).unwrap();
        let rect = cin.fit_rect(640, 480);
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (0.0, 80.0, 640.0, 320.0));
    }
}
