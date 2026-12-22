//! Pure-Rust stereo `f32` audio mixer (44.1 kHz, 2 channels).
//!
//! Supports:
//! - One-shot and looping [`AudioBuffer`] voices with fractional linear-interpolation resampling
//! - Incremental Ogg Vorbis streaming (`StreamingOgg`) for music tracks
//! - Smooth volume/pan ramping and music crossfading
//! - Soft limiting on the master bus so dense mixes never harsh-clip

use super::decode::AudioBuffer;
use lewton::inside_ogg::OggStreamReader;
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const OUTPUT_SAMPLE_RATE: u32 = 44_100;
pub const OUTPUT_CHANNELS: u16 = 2;

pub type VoiceId = u64;

enum VoiceSource {
    Buffer(Arc<AudioBuffer>),
    OggStream(Box<StreamingOgg>),
    PcmStream(StreamingPcm),
}

struct PcmStreamInner {
    sample_rate: u32,
    channels: u16,
    queue: Mutex<VecDeque<f32>>,
    eof: AtomicBool,
    stopped: AtomicBool,
    played_frames: AtomicU64,
}

/// Producer handle for pushing interleaved `f32` PCM frames into a live mixer voice.
#[derive(Clone)]
pub struct PcmStreamHandle(Arc<PcmStreamInner>);

impl PcmStreamHandle {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        Self(Arc::new(PcmStreamInner {
            sample_rate: sample_rate.max(1),
            channels: channels.max(1),
            queue: Mutex::new(VecDeque::with_capacity(sample_rate as usize * channels as usize)),
            eof: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            played_frames: AtomicU64::new(0),
        }))
    }

    pub fn push_samples(&self, samples: &[f32]) {
        if self.0.stopped.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut q) = self.0.queue.lock() {
            q.extend(samples);
        }
    }

    pub fn finish(&self) {
        self.0.eof.store(true, Ordering::Release);
    }

    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Acquire)
    }

    pub fn buffered_frames(&self) -> usize {
        let ch = self.0.channels as usize;
        self.0.queue.lock().map_or(0, |q| q.len() / ch)
    }

    pub fn played_frames(&self) -> u64 {
        self.0.played_frames.load(Ordering::Acquire)
    }

    pub fn played_seconds(&self) -> f64 {
        self.played_frames() as f64 / self.0.sample_rate as f64
    }
}

struct StreamingPcm {
    handle: PcmStreamHandle,
    frac: f64,
}

impl StreamingPcm {
    fn mix_into(&mut self, out: &mut [f32], state: &mut VoiceMixState, bus_gain: f32) -> bool {
        if self.handle.0.stopped.load(Ordering::Acquire) {
            return false;
        }
        let ch = self.handle.0.channels as usize;
        let step = self.handle.0.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let Ok(mut q) = self.handle.0.queue.lock() else {
            return false;
        };
        let mut consumed = 0u64;
        let mut keep = true;
        for frame in out.as_chunks_mut::<2>().0 {
            if !state.step_envelope() {
                keep = false;
                break;
            }
            if q.len() < ch {
                if self.handle.0.eof.load(Ordering::Acquire) {
                    keep = false;
                }
                break;
            }
            let (l, r) = sample_queue(&q, ch, self.frac);
            let gain = state.cur_volume * state.fade_gain * bus_gain;
            let (gl, gr) = pan_gains(ch, state.cur_pan);
            frame[0] += l * gain * gl;
            frame[1] += r * gain * gr;

            self.frac += step;
            let advance = self.frac.floor() as usize;
            if advance > 0 {
                self.frac -= advance as f64;
                let drop_samples = (advance * ch).min(q.len());
                q.drain(..drop_samples);
                consumed += (drop_samples / ch) as u64;
            }
        }
        if consumed > 0 {
            self.handle.0.played_frames.fetch_add(consumed, Ordering::Release);
        }
        keep
    }
}

#[derive(Clone)]
struct SharedBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

struct StreamingOgg {
    data: SharedBytes,
    reader: OggStreamReader<Cursor<SharedBytes>>,
    sample_rate: u32,
    channels: u16,
    /// Interleaved normalized f32 samples decoded ahead of the playhead.
    queue: VecDeque<f32>,
    /// Fractional frame offset relative to frame 0 of `queue`.
    frac: f64,
    /// Source frames consumed from the current pass of the stream.
    played_frames: u64,
    /// Total source frames in one pass (known once EOF is reached).
    total_frames: Option<u64>,
    /// Source frames decoded from the current pass so far.
    decoded_frames: u64,
    eof: bool,
    looping: bool,
}

impl StreamingOgg {
    fn new_at(data: Arc<Vec<u8>>, start_secs: f64, looping: bool) -> anyhow::Result<Self> {
        let data = SharedBytes(data);
        let mut reader = OggStreamReader::new(Cursor::new(data.clone()))
            .map_err(|e| anyhow::anyhow!("Ogg stream open error: {e}"))?;
        let sample_rate = reader.ident_hdr.audio_sample_rate;
        let channels = reader.ident_hdr.audio_channels as u16;
        if sample_rate == 0 || channels == 0 {
            anyhow::bail!("invalid Ogg stream parameters");
        }
        let ch = channels as usize;
        let mut target_frames = (start_secs.max(0.0) * sample_rate as f64).round() as u64;
        let mut queue = VecDeque::with_capacity(8192);
        let mut decoded_frames = 0u64;
        let mut total_frames = None;
        let mut eof = false;

        if target_frames > 0 {
            let mut skipped = 0u64;
            loop {
                match reader.read_dec_packet_itl() {
                    Ok(Some(pkt)) => {
                        let pkt_frames = (pkt.len() / ch) as u64;
                        if skipped + pkt_frames > target_frames {
                            let offset = (target_frames - skipped) as usize * ch;
                            queue.extend(pkt[offset..].iter().map(|&s| s as f32 / 32768.0));
                            decoded_frames = skipped + pkt_frames;
                            break;
                        }
                        skipped += pkt_frames;
                    }
                    Ok(None) => {
                        total_frames = Some(skipped.max(1));
                        if looping && skipped > 0 {
                            target_frames %= skipped;
                            skipped = 0;
                            match OggStreamReader::new(Cursor::new(data.clone())) {
                                Ok(new_reader) => reader = new_reader,
                                Err(_) => {
                                    eof = true;
                                    break;
                                }
                            }
                            if target_frames == 0 {
                                break;
                            }
                        } else {
                            eof = true;
                            break;
                        }
                    }
                    Err(_) => {
                        eof = true;
                        break;
                    }
                }
            }
        }

        let mut s = StreamingOgg {
            data,
            reader,
            sample_rate,
            channels,
            queue,
            frac: 0.0,
            played_frames: if eof { 0 } else { target_frames },
            total_frames,
            decoded_frames,
            eof,
            looping,
        };
        if !s.eof {
            s.ensure_frames(1024);
        }
        Ok(s)
    }

    fn position_secs(&self) -> f64 {
        let frames = match self.total_frames {
            Some(total) if total > 0 => self.played_frames % total,
            _ => self.played_frames,
        };
        frames as f64 / self.sample_rate as f64
    }

    fn ensure_frames(&mut self, needed_frames: usize) {
        let ch = self.channels as usize;
        let needed_samples = needed_frames * ch;
        while self.queue.len() < needed_samples && !self.eof {
            match self.reader.read_dec_packet_itl() {
                Ok(Some(pkt)) => {
                    self.decoded_frames += (pkt.len() / ch) as u64;
                    self.queue.extend(pkt.into_iter().map(|s| s as f32 / 32768.0));
                }
                Ok(None) => {
                    if self.total_frames.is_none() && self.decoded_frames > 0 {
                        self.total_frames = Some(self.decoded_frames);
                    }
                    if self.looping {
                        match OggStreamReader::new(Cursor::new(self.data.clone())) {
                            Ok(new_reader) => {
                                self.reader = new_reader;
                                self.decoded_frames = 0;
                            }
                            Err(_) => {
                                self.eof = true;
                            }
                        }
                    } else {
                        self.eof = true;
                    }
                }
                Err(_) => {
                    self.eof = true;
                }
            }
        }
    }

    fn mix_into(&mut self, out: &mut [f32], state: &mut VoiceMixState, bus_gain: f32) -> bool {
        let ch = self.channels as usize;
        let step = self.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let out_frames = out.len() / 2;
        self.ensure_frames((out_frames as f64 * step) as usize + 4);

        for frame in out.as_chunks_mut::<2>().0 {
            if !state.step_envelope() {
                return false;
            }
            if self.queue.len() < ch {
                return false;
            }
            let (l, r) = sample_queue(&self.queue, ch, self.frac);
            let gain = state.cur_volume * state.fade_gain * bus_gain;
            let (gl, gr) = pan_gains(ch, state.cur_pan);
            frame[0] += l * gain * gl;
            frame[1] += r * gain * gr;

            self.frac += step;
            let advance = self.frac.floor() as usize;
            if advance > 0 {
                self.frac -= advance as f64;
                let drop_samples = (advance * ch).min(self.queue.len());
                self.queue.drain(..drop_samples);
                self.played_frames += (drop_samples / ch) as u64;
                if let Some(total) = self.total_frames
                    && total > 0
                    && self.looping
                {
                    self.played_frames %= total;
                }
                if self.queue.len() < ch * 2 && !self.eof {
                    self.ensure_frames(2048);
                }
            }
        }
        true
    }
}

struct VoiceMixState {
    pos: f64,
    step: f64,
    cur_volume: f32,
    target_volume: f32,
    cur_pan: f32,
    target_pan: f32,
    looping: bool,
    fade_gain: f32,
    fade_rate: f32,
}

impl VoiceMixState {
    fn music(pos: f64, step: f64, looping: bool, had_music: bool, crossfade_secs: f32) -> Self {
        let (fade_gain, fade_rate) = if had_music && crossfade_secs > 0.0 {
            (0.0, 1.0 / (crossfade_secs * OUTPUT_SAMPLE_RATE as f32))
        } else {
            (1.0, 0.0)
        };
        Self {
            pos, step, looping, fade_gain, fade_rate,
            cur_volume: 1.0,
            target_volume: 1.0,
            cur_pan: 0.0,
            target_pan: 0.0,
        }
    }

    #[inline]
    fn step_envelope(&mut self) -> bool {
        self.cur_volume += (self.target_volume - self.cur_volume) * 0.005;
        self.cur_pan += (self.target_pan - self.cur_pan) * 0.005;
        self.fade_gain = (self.fade_gain + self.fade_rate).clamp(0.0, 1.0);
        !(self.fade_rate < 0.0 && self.fade_gain <= 0.0001)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoiceBus {
    Sfx,
    Music,
    Dialogue,
    Comments,
    /// The menu's track, at the music volume.
    Menu,
}

struct Voice {
    id: VoiceId,
    source: VoiceSource,
    mix: VoiceMixState,
    bus: VoiceBus,
    /// Paused where it is ([`Mixer::hold_all`]).
    held: bool,
}

pub struct Mixer {
    next_id: VoiceId,
    voices: Vec<Voice>,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub music_volume: f32,
    pub dialogue_volume: f32,
    pub comments_volume: f32,
    /// Dialogue ducking (`RHSoundManager` `+0x279`, `FUN_005a99b0` / `FUN_005a99c0`): while set, the
    /// FX, Music and Comments buses are scaled by [`DIALOGUE_DUCK_GAIN`]; the Dialogue bus is not.
    pub dialogue_duck: bool,
}

/// Gain applied to the FX, Music and Comments buses while a dialogue menu is open
/// (`RHSoundManager::ApplyVolumes` `0x5a7660`, `0x5a76f7..0x5a7714`) **[obs]**. Applied as an
/// immediate step like the retail `FSOUND` volume write (no ramp).
pub const DIALOGUE_DUCK_GAIN: f32 = 0.3;

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    pub fn new() -> Self {
        Mixer {
            next_id: 1,
            voices: Vec::new(),
            master_volume: 1.0,
            sfx_volume: 1.0,
            music_volume: 0.7,
            dialogue_volume: 1.0,
            comments_volume: 1.0,
            dialogue_duck: false,
        }
    }

    pub fn play_buffer(
        &mut self,
        buffer: Arc<AudioBuffer>,
        volume: f32,
        pan: f32,
        looping: bool,
    ) -> VoiceId {
        self.play_buffer_on_bus(buffer, volume, pan, looping, VoiceBus::Sfx)
    }

    pub fn play_dialogue_buffer(
        &mut self,
        buffer: Arc<AudioBuffer>,
        volume: f32,
        pan: f32,
        looping: bool,
    ) -> VoiceId {
        self.play_buffer_on_bus(buffer, volume, pan, looping, VoiceBus::Dialogue)
    }

    pub fn play_comment_buffer(
        &mut self,
        buffer: Arc<AudioBuffer>,
        volume: f32,
        pan: f32,
        looping: bool,
    ) -> VoiceId {
        self.play_buffer_on_bus(buffer, volume, pan, looping, VoiceBus::Comments)
    }

    fn play_buffer_on_bus(
        &mut self,
        buffer: Arc<AudioBuffer>,
        volume: f32,
        pan: f32,
        looping: bool,
        bus: VoiceBus,
    ) -> VoiceId {
        let id = self.next_id;
        self.next_id += 1;
        let step = buffer.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let vol = volume.clamp(0.0, 2.0);
        let pan = pan.clamp(-1.0, 1.0);
        self.voices.push(Voice {
            id,
            source: VoiceSource::Buffer(buffer),
            mix: VoiceMixState {
                pos: 0.0,
                step,
                cur_volume: vol,
                target_volume: vol,
                cur_pan: pan,
                target_pan: pan,
                looping,
                fade_gain: 1.0,
                fade_rate: 0.0,
            },
            bus,
            held: false,
        });
        id
    }

    pub fn play_music_ogg_at(
        &mut self,
        ogg_bytes: Arc<Vec<u8>>,
        start_secs: f64,
        crossfade_secs: f32,
        looping: bool,
    ) -> anyhow::Result<VoiceId> {
        let stream = StreamingOgg::new_at(ogg_bytes, start_secs, looping)?;
        let step = stream.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let had_music = self.fade_out_music(crossfade_secs);
        let id = self.next_id;
        self.next_id += 1;
        let mix = VoiceMixState::music(0.0, step, looping, had_music, crossfade_secs);
        self.voices.push(Voice { id, source: VoiceSource::OggStream(Box::new(stream)), mix, bus: VoiceBus::Music, held: false });
        Ok(id)
    }

    pub fn play_music_buffer_at(
        &mut self,
        buffer: Arc<AudioBuffer>,
        start_secs: f64,
        crossfade_secs: f32,
        looping: bool,
    ) -> VoiceId {
        let had_music = self.fade_out_music(crossfade_secs);
        let id = self.next_id;
        self.next_id += 1;
        let step = buffer.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let total = buffer.frame_count();
        let pos = if total > 0 && start_secs > 0.0 {
            let frames = start_secs * buffer.sample_rate as f64;
            if looping { frames % total as f64 } else { frames.min((total - 1) as f64) }
        } else {
            0.0
        };
        let mix = VoiceMixState::music(pos, step, looping, had_music, crossfade_secs);
        self.voices.push(Voice { id, source: VoiceSource::Buffer(buffer), mix, bus: VoiceBus::Music, held: false });
        id
    }

    /// Start the looping track of the menu beside the mission's music.
    pub fn play_menu_track(&mut self, buffer: Arc<Vec<u8>>) -> anyhow::Result<()> {
        let stream = StreamingOgg::new_at(buffer, 0.0, true)?;
        let step = stream.sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64;
        let id = self.next_id;
        self.next_id += 1;
        let mix = VoiceMixState::music(0.0, step, true, false, 0.0);
        self.voices.push(Voice { id, source: VoiceSource::OggStream(Box::new(stream)), mix, bus: VoiceBus::Menu, held: false });
        Ok(())
    }

    /// Whether the menu track is there; `held` pauses it or lets it go on.
    pub fn hold_menu_track(&mut self, held: bool) -> bool {
        let track = self.voices.iter_mut().find(|v| v.bus == VoiceBus::Menu);
        track.map(|v| v.held = held).is_some()
    }

    pub fn stop_menu_track(&mut self) {
        self.voices.retain(|v| v.bus != VoiceBus::Menu);
    }

    /// Pause every voice playing now (`FSOUND_SetPaused`), or let them all go on.
    pub fn hold_all(&mut self, held: bool) {
        for v in &mut self.voices {
            v.held = held;
        }
    }

    /// Forget the paused voices of a mission that was left.
    pub fn drop_held(&mut self) {
        self.voices.retain(|v| !v.held || v.bus == VoiceBus::Menu);
    }

    pub fn is_music_playing(&self) -> bool {
        self.voices.iter().any(|v| v.bus == VoiceBus::Music && v.mix.fade_rate >= 0.0)
    }

    pub fn music_position_secs(&self) -> Option<f64> {
        self.voices
            .iter()
            .rev()
            .find(|v| v.bus == VoiceBus::Music && v.mix.fade_rate >= 0.0)
            .and_then(|v| match &v.source {
                VoiceSource::Buffer(buf) => Some(v.mix.pos / buf.sample_rate.max(1) as f64),
                VoiceSource::OggStream(stream) => Some(stream.position_secs()),
                VoiceSource::PcmStream(_) => None,
            })
    }

    /// Play a streaming raw-PCM voice fed incrementally via the returned [`PcmStreamHandle`].
    pub fn play_pcm_stream(
        &mut self,
        sample_rate: u32,
        channels: u16,
        volume: f32,
    ) -> anyhow::Result<(VoiceId, PcmStreamHandle)> {
        if sample_rate == 0 || channels == 0 {
            anyhow::bail!("invalid PCM stream parameters ({sample_rate} Hz, {channels} ch)");
        }
        let id = self.next_id;
        self.next_id += 1;
        let vol = volume.clamp(0.0, 2.0);
        let handle = PcmStreamHandle::new(sample_rate, channels);
        let stream = StreamingPcm { handle: handle.clone(), frac: 0.0 };
        self.voices.push(Voice {
            id,
            source: VoiceSource::PcmStream(stream),
            mix: VoiceMixState {
                pos: 0.0,
                step: sample_rate as f64 / OUTPUT_SAMPLE_RATE as f64,
                cur_volume: vol,
                target_volume: vol,
                cur_pan: 0.0,
                target_pan: 0.0,
                looping: false,
                fade_gain: 1.0,
                fade_rate: 0.0,
            },
            bus: VoiceBus::Sfx,
            held: false,
        });
        Ok((id, handle))
    }

    pub fn fade_out_music(&mut self, fade_secs: f32) -> bool {
        let mut any = false;
        self.voices.retain(|v| v.bus != VoiceBus::Music || !v.held);
        if fade_secs <= 0.0 {
            let before = self.voices.len();
            self.voices.retain(|v| v.bus != VoiceBus::Music);
            return self.voices.len() < before;
        }
        let rate = -1.0 / (fade_secs * OUTPUT_SAMPLE_RATE as f32);
        for v in &mut self.voices {
            if v.bus == VoiceBus::Music {
                v.mix.fade_rate = rate;
                any = true;
            }
        }
        any
    }

    pub fn set_voice_params(&mut self, id: VoiceId, volume: f32, pan: f32) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.mix.target_volume = volume.clamp(0.0, 2.0);
            v.mix.target_pan = pan.clamp(-1.0, 1.0);
        }
    }

    pub fn stop_voice(&mut self, id: VoiceId) {
        self.voices.retain(|v| v.id != id);
    }

    pub fn is_voice_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id)
    }

    /// Full length of voice `id` when it plays a decoded buffer (`None` for streams or a voice that
    /// already ended).
    pub fn voice_duration_secs(&self, id: VoiceId) -> Option<f64> {
        self.voices.iter().find(|v| v.id == id).and_then(|v| match &v.source {
            VoiceSource::Buffer(b) => Some(b.duration_secs()),
            _ => None,
        })
    }

    /// Loudness `0..=1` of voice `id` where it plays now, without its volume, matching `Fmod.dll` + `Game.exe`
    /// `0x5a9b30` **[bin]**: peak over one FMOD software mix block (`((44100 * 25) / 1000) & ~0xff = 1024` output
    /// samples ≈ 23.22 ms, `Fmod.dll` `0x1000f9bd..0x1000f9e9`, `0x100106cb`), with FMOD's center equal-power pan
    /// gains (`180/255` L, `181/255` R from `0x10033390`; `>> 8` and `* 2 / 65536` at `0x10010882`/`0x10010ae4`)
    /// summed as `min(l + r, 1.0)` with dialogue volume divided back out (`0x5a9b30`), giving
    /// `(peak_l * 180 + peak_r * 181) / 256` (mono: `peak * 361 / 256` ≈ `1.410 * peak`), clamped to `1.0`.
    /// `None` for a stream or a voice that already ended.
    pub fn voice_level(&self, id: VoiceId) -> Option<f32> {
        const FMOD_MIX_BLOCK_SAMPLES: usize = 1024;
        const FMOD_CENTER_PAN_L: f32 = 180.0 / 256.0;
        const FMOD_CENTER_PAN_R: f32 = 181.0 / 256.0;
        let v = self.voices.iter().find(|v| v.id == id)?;
        let VoiceSource::Buffer(b) = &v.source else { return None };
        let ch = usize::from(b.channels.max(1));
        let end = (v.mix.pos as usize).min(b.frame_count());
        let window_frames = ((FMOD_MIX_BLOCK_SAMPLES * b.sample_rate as usize) / OUTPUT_SAMPLE_RATE as usize).max(1);
        let window = &b.samples[end.saturating_sub(window_frames) * ch..end * ch];
        let peak = |c: usize| window.iter().skip(c).step_by(ch).fold(0.0f32, |m, s| m.max(s.abs()));
        let (pl, pr) = if ch == 1 {
            let p = peak(0);
            (p, p)
        } else {
            (peak(0), peak(1))
        };
        Some((pl * FMOD_CENTER_PAN_L + pr * FMOD_CENTER_PAN_R).min(1.0))
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Mix `out.len() / 2` stereo frames into `out`, overwriting previous contents.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let master = self.master_volume;
        let duck = if self.dialogue_duck { DIALOGUE_DUCK_GAIN } else { 1.0 };
        let sfx_bus = self.sfx_volume * master * duck;
        let music_bus = self.music_volume * master * duck;
        let dialogue_bus = self.dialogue_volume * master;
        let comments_bus = self.comments_volume * master * duck;

        self.voices.retain_mut(|v| {
            if v.held {
                return true;
            }
            let bus = match v.bus {
                VoiceBus::Sfx => sfx_bus,
                VoiceBus::Music | VoiceBus::Menu => music_bus,
                VoiceBus::Dialogue => dialogue_bus,
                VoiceBus::Comments => comments_bus,
            };
            match &mut v.source {
                VoiceSource::Buffer(buf) => mix_buffer(buf, out, &mut v.mix, bus),
                VoiceSource::OggStream(stream) => stream.mix_into(out, &mut v.mix, bus),
                VoiceSource::PcmStream(stream) => stream.mix_into(out, &mut v.mix, bus),
            }
        });

        for s in out.iter_mut() {
            *s = soft_clip(*s);
        }
    }
}

fn mix_buffer(buf: &AudioBuffer, out: &mut [f32], state: &mut VoiceMixState, bus_gain: f32) -> bool {
    let ch = buf.channels as usize;
    let total_frames = buf.frame_count();
    if total_frames == 0 || ch == 0 {
        return false;
    }

    for frame in out.as_chunks_mut::<2>().0 {
        if !state.step_envelope() {
            return false;
        }

        let i0 = state.pos as usize;
        if i0 >= total_frames {
            if state.looping {
                state.pos %= total_frames as f64;
            } else {
                return false;
            }
        }
        let i0 = (state.pos as usize).min(total_frames - 1);
        let i1 = if i0 + 1 < total_frames {
            i0 + 1
        } else if state.looping {
            0
        } else {
            i0
        };
        let frac = (state.pos - i0 as f64) as f32;

        let (l0, r0) = frame_lr(&buf.samples, ch, i0);
        let (l1, r1) = frame_lr(&buf.samples, ch, i1);
        let l = l0 + (l1 - l0) * frac;
        let r = r0 + (r1 - r0) * frac;

        let gain = state.cur_volume * state.fade_gain * bus_gain;
        let (gl, gr) = pan_gains(ch, state.cur_pan);
        frame[0] += l * gain * gl;
        frame[1] += r * gain * gr;

        state.pos += state.step;
        if state.pos >= total_frames as f64 {
            if state.looping {
                state.pos %= total_frames as f64;
            } else {
                return false;
            }
        }
    }
    true
}

#[inline]
fn frame_lr(samples: &[f32], ch: usize, idx: usize) -> (f32, f32) {
    let off = idx * ch;
    if ch == 1 {
        let s = samples[off];
        (s, s)
    } else {
        (samples[off], samples[off + 1])
    }
}

#[inline]
fn sample_queue(q: &VecDeque<f32>, ch: usize, frac: f64) -> (f32, f32) {
    let f = frac as f32;
    let has_next = q.len() >= ch * 2;
    if ch == 1 {
        let s0 = q[0];
        let s1 = if has_next { q[1] } else { s0 };
        let s = s0 + (s1 - s0) * f;
        (s, s)
    } else {
        let l0 = q[0];
        let r0 = q[1];
        let (l1, r1) = if has_next { (q[ch], q[ch + 1]) } else { (l0, r0) };
        (l0 + (l1 - l0) * f, r0 + (r1 - r0) * f)
    }
}

#[inline]
fn pan_gains(channels: usize, pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if channels == 1 {
        // Equal-power pan normalized so center (pan = 0) equals 1.0 on both channels.
        let angle = (p + 1.0) * std::f32::consts::FRAC_PI_4;
        (angle.cos() * std::f32::consts::SQRT_2, angle.sin() * std::f32::consts::SQRT_2)
    } else {
        ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
    }
}

/// Soft knee limiter above 0.90 to keep dense mixes strictly within `[-1.0, 1.0]`.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.90 {
        x
    } else {
        let excess = a - 0.90;
        let compressed = 0.90 + 0.10 * (excess / (excess + 0.10));
        compressed.copysign(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_plays_one_shot_and_stops() {
        let buf = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 1,
            samples: vec![0.5; 100],
        });
        let mut m = Mixer::new();
        let id = m.play_buffer(buf, 1.0, 0.0, false);
        assert!(m.is_voice_playing(id));
        let mut out = vec![0.0f32; 400];
        m.render(&mut out);
        assert!(out[0].abs() > 0.4);
        assert!(!m.is_voice_playing(id));
    }

    #[test]
    fn voice_level_is_the_peak_at_the_playing_place_without_volume() {
        let quarter = OUTPUT_SAMPLE_RATE as usize / 4;
        let samples = [vec![0.0; quarter], vec![-0.5; quarter]].concat();
        let mut m = Mixer::new();
        let id = m.play_buffer(Arc::new(AudioBuffer { sample_rate: OUTPUT_SAMPLE_RATE, channels: 1, samples }), 0.1, 0.0, false);
        let mut out = vec![0.0f32; quarter * 2];
        m.render(&mut out);
        assert_eq!(m.voice_level(id), Some(0.0));
        m.render(&mut out[..quarter]);
        let want = 0.5 * (361.0 / 256.0);
        assert!((m.voice_level(id).unwrap() - want).abs() < 1e-6);
        m.render(&mut out);
        assert_eq!(m.voice_level(id), None);
    }

    #[test]
    fn voice_level_uses_fmod_1024_sample_window_and_lr_sum() {
        // Spike at frame 50, rendered up to frame 1050: 1000 frames back is inside FMOD's 1024-sample
        // mix block (`Fmod.dll` `0x1000f9bd..0x1000f9e9`), then drops out once past frame 1074.
        let mut samples = vec![0.0f32; 2048];
        samples[50] = 0.25;
        let mut m = Mixer::new();
        let id = m.play_buffer(Arc::new(AudioBuffer { sample_rate: OUTPUT_SAMPLE_RATE, channels: 1, samples }), 1.0, 0.0, false);
        let mut out = vec![0.0f32; 1050 * 2];
        m.render(&mut out);
        let want = 0.25 * (361.0 / 256.0);
        assert!((m.voice_level(id).unwrap() - want).abs() < 1e-6);
        let mut step = vec![0.0f32; 30 * 2];
        m.render(&mut step);
        assert_eq!(m.voice_level(id), Some(0.0));
    }

    #[test]
    fn mixer_crossfades_music_buffers() {
        let a = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 2,
            samples: vec![0.4; OUTPUT_SAMPLE_RATE as usize * 2],
        });
        let b = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 2,
            samples: vec![-0.4; OUTPUT_SAMPLE_RATE as usize * 2],
        });
        let mut m = Mixer::new();
        m.music_volume = 1.0;
        let id_a = m.play_music_buffer_at(a, 0.0, 0.5, true);
        let id_b = m.play_music_buffer_at(b, 0.0, 0.1, true);
        assert!(m.is_voice_playing(id_a));
        assert!(m.is_voice_playing(id_b));
        let mut out = vec![0.0f32; OUTPUT_SAMPLE_RATE as usize / 2 * 2];
        m.render(&mut out);
        assert!(!m.is_voice_playing(id_a));
        assert!(m.is_voice_playing(id_b));
    }

    #[test]
    fn mixer_dialogue_bus_scales_independently() {
        let sfx = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 1,
            samples: vec![0.5; 200],
        });
        let dlg = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 1,
            samples: vec![0.5; 200],
        });

        let mut m = Mixer::new();
        m.sfx_volume = 0.0;
        m.dialogue_volume = 0.0;
        m.comments_volume = 0.0;
        m.play_buffer(Arc::clone(&sfx), 1.0, 0.0, false);
        m.play_dialogue_buffer(Arc::clone(&dlg), 1.0, 0.0, false);
        m.play_comment_buffer(Arc::clone(&dlg), 1.0, 0.0, false);
        let mut out = vec![0.0f32; 64];
        m.render(&mut out);
        assert!(out.iter().all(|&s| s.abs() < 1e-6), "muted buses must stay silent");

        m.dialogue_volume = 0.5;
        m.render(&mut out);
        assert!((out[0] - 0.25).abs() < 1e-4, "expected 0.25, got {}", out[0]);

        m.dialogue_volume = 0.0;
        m.comments_volume = 0.4;
        m.render(&mut out);
        assert!((out[0] - 0.20).abs() < 1e-4, "expected 0.20, got {}", out[0]);

        m.sfx_volume = 1.0;
        m.comments_volume = 0.0;
        m.render(&mut out);
        assert!((out[0] - 0.5).abs() < 1e-4, "expected 0.5, got {}", out[0]);
    }

    #[test]
    fn dialogue_duck_scales_fx_music_comments_but_not_dialogue() {
        let buf = Arc::new(AudioBuffer {
            sample_rate: OUTPUT_SAMPLE_RATE,
            channels: 1,
            samples: vec![0.5; 400],
        });
        let level = |sfx: f32, music: f32, dlg: f32, com: f32, duck: bool| {
            let mut m = Mixer::new();
            m.sfx_volume = sfx;
            m.music_volume = music;
            m.dialogue_volume = dlg;
            m.comments_volume = com;
            m.dialogue_duck = duck;
            m.play_buffer(Arc::clone(&buf), 1.0, 0.0, false);
            m.play_music_buffer_at(Arc::clone(&buf), 0.0, 0.0, false);
            m.play_dialogue_buffer(Arc::clone(&buf), 1.0, 0.0, false);
            m.play_comment_buffer(Arc::clone(&buf), 1.0, 0.0, false);
            let mut out = vec![0.0f32; 64];
            m.render(&mut out);
            out[0]
        };
        for (sfx, music, dlg, com) in [(1.0, 0.0, 0.0, 0.0), (0.0, 1.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0)] {
            let full = level(sfx, music, dlg, com, false);
            let ducked = level(sfx, music, dlg, com, true);
            assert!(full > 0.1);
            assert!((ducked - full * DIALOGUE_DUCK_GAIN).abs() < 1e-4, "{ducked} vs {full}");
        }
        let full = level(0.0, 0.0, 1.0, 0.0, false);
        let ducked = level(0.0, 0.0, 1.0, 0.0, true);
        assert!(full > 0.1);
        assert!((ducked - full).abs() < 1e-6, "dialogue bus must not duck");
    }
}
