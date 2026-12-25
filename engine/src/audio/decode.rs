//! Format-sniffing audio decoder (RIFF WAV PCM/ADPCM + Ogg Vorbis via `lewton`) and WAV writer.
//!
//! Original game files frequently carry `.wav` extensions while actually containing Ogg Vorbis
//! (`OggS` magic), so headers are always sniffed rather than trusting extensions.

use anyhow::{Context, Result, bail};
use lewton::inside_ogg::OggStreamReader;
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved normalized samples in `[-1.0, 1.0]`.
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn frame_count(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    pub fn duration_secs(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frame_count() as f64 / self.sample_rate as f64
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    RiffWave,
    OggVorbis,
}

pub fn sniff_codec(bytes: &[u8]) -> Option<AudioCodec> {
    if bytes.starts_with(b"OggS") {
        Some(AudioCodec::OggVorbis)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        Some(AudioCodec::RiffWave)
    } else {
        None
    }
}

pub fn decode_file(path: &Path) -> Result<AudioBuffer> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    decode_bytes(&bytes).with_context(|| format!("decoding {}", path.display()))
}

pub fn decode_bytes(bytes: &[u8]) -> Result<AudioBuffer> {
    match sniff_codec(bytes) {
        Some(AudioCodec::OggVorbis) => decode_ogg(bytes),
        Some(AudioCodec::RiffWave) => decode_riff_wav(bytes),
        None => {
            let head: Vec<u8> = bytes.iter().take(12).copied().collect();
            bail!("unrecognized audio format (header bytes: {head:02x?})");
        }
    }
}

fn decode_ogg(bytes: &[u8]) -> Result<AudioBuffer> {
    let mut reader = OggStreamReader::new(Cursor::new(bytes))
        .map_err(|e| anyhow::anyhow!("Ogg Vorbis header error: {e}"))?;
    let sample_rate = reader.ident_hdr.audio_sample_rate;
    let channels = reader.ident_hdr.audio_channels as u16;
    if sample_rate == 0 || channels == 0 {
        bail!("invalid Ogg Vorbis stream params: rate={sample_rate} ch={channels}");
    }
    let mut samples = Vec::new();
    while let Some(pkt) = reader
        .read_dec_packet_itl()
        .map_err(|e| anyhow::anyhow!("Ogg Vorbis decode error: {e}"))?
    {
        samples.extend(pkt.into_iter().map(|s| s as f32 / 32768.0));
    }
    Ok(AudioBuffer { sample_rate, channels, samples })
}

struct WavFmt {
    format_tag: u16,
    channels: u16,
    sample_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
    extra: Vec<u8>,
}

fn decode_riff_wav(bytes: &[u8]) -> Result<AudioBuffer> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("not a RIFF/WAVE file");
    }
    let mut pos = 12usize;
    let mut fmt: Option<WavFmt> = None;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        let body = &bytes[body_start..body_end];

        if id == b"fmt " {
            if body.len() < 16 {
                bail!("WAV fmt chunk too short ({} bytes)", body.len());
            }
            let mut format_tag = u16::from_le_bytes([body[0], body[1]]);
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            let block_align = u16::from_le_bytes([body[12], body[13]]);
            let mut bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
            let mut extra = if body.len() >= 18 {
                let cb_size = u16::from_le_bytes([body[16], body[17]]) as usize;
                let end = (18 + cb_size).min(body.len());
                body[18..end].to_vec()
            } else {
                Vec::new()
            };
            // WAVE_FORMAT_EXTENSIBLE (0xFFFE): real format tag is first u16 of SubFormat GUID.
            if format_tag == 0xFFFE && extra.len() >= 22 {
                let valid_bits = u16::from_le_bytes([extra[0], extra[1]]);
                if valid_bits != 0 {
                    bits_per_sample = valid_bits;
                }
                format_tag = u16::from_le_bytes([extra[6], extra[7]]);
                extra.clear();
            }
            fmt = Some(WavFmt { format_tag, channels, sample_rate, block_align, bits_per_sample, extra });
        } else if id == b"data" {
            data_slice = Some(body);
        }

        let padded = size + (size & 1);
        pos = match body_start.checked_add(padded) {
            Some(next) if next > pos => next,
            _ => break,
        };
    }

    let fmt = fmt.context("WAV missing fmt chunk")?;
    let data = data_slice.context("WAV missing data chunk")?;
    if fmt.channels == 0 || fmt.sample_rate == 0 {
        bail!("invalid WAV fmt: channels={} rate={}", fmt.channels, fmt.sample_rate);
    }

    let samples = match fmt.format_tag {
        1 => decode_pcm(data, fmt.bits_per_sample)?,
        3 => decode_ieee_float(data, fmt.bits_per_sample)?,
        0x0011 => decode_ima_adpcm(data, fmt.channels, fmt.block_align)?,
        0x0002 => decode_ms_adpcm(data, fmt.channels, fmt.block_align, &fmt.extra)?,
        other => bail!("unsupported WAV format tag {other:#06x}"),
    };

    Ok(AudioBuffer { sample_rate: fmt.sample_rate, channels: fmt.channels, samples })
}

fn decode_pcm(data: &[u8], bits: u16) -> Result<Vec<f32>> {
    match bits {
        8 => Ok(data.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect()),
        16 => Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
            .collect()),
        24 => Ok(data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                let raw = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i8 as i32) << 16);
                raw as f32 / 8_388_608.0
            })
            .collect()),
        32 => Ok(data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c) as f32 / 2_147_483_648.0)
            .collect()),
        _ => bail!("unsupported PCM bit depth {bits}"),
    }
}

fn decode_ieee_float(data: &[u8], bits: u16) -> Result<Vec<f32>> {
    match bits {
        32 => Ok(data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()),
        64 => Ok(data
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| f64::from_le_bytes(*c) as f32)
            .collect()),
        _ => bail!("unsupported IEEE float bit depth {bits}"),
    }
}

const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

#[inline]
fn ima_step(nibble: u8, predictor: &mut i32, step_index: &mut i32) -> f32 {
    let step = IMA_STEP_TABLE[*step_index as usize];
    let mut diff = step >> 3;
    if nibble & 1 != 0 {
        diff += step >> 2;
    }
    if nibble & 2 != 0 {
        diff += step >> 1;
    }
    if nibble & 4 != 0 {
        diff += step;
    }
    if nibble & 8 != 0 {
        *predictor -= diff;
    } else {
        *predictor += diff;
    }
    *predictor = (*predictor).clamp(-32768, 32767);
    *step_index = (*step_index + IMA_INDEX_TABLE[(nibble & 0x0f) as usize]).clamp(0, 88);
    *predictor as f32 / 32768.0
}

fn decode_ima_adpcm(data: &[u8], channels: u16, block_align: u16) -> Result<Vec<f32>> {
    if channels != 1 && channels != 2 {
        bail!("IMA ADPCM only supports 1 or 2 channels, got {channels}");
    }
    let block_size = block_align as usize;
    let ch = channels as usize;
    if block_size < ch * 4 {
        bail!("invalid IMA ADPCM block_align {block_align}");
    }
    let mut out = Vec::new();
    for block in data.chunks(block_size) {
        if block.len() < ch * 4 {
            break;
        }
        let mut pred = [0i32; 2];
        let mut idx = [0i32; 2];
        for c in 0..ch {
            let off = c * 4;
            pred[c] = i16::from_le_bytes([block[off], block[off + 1]]) as i32;
            idx[c] = (block[off + 2] as i32).clamp(0, 88);
        }
        for &p in pred.iter().take(ch) {
            out.push(p as f32 / 32768.0);
        }
        let payload = &block[ch * 4..];
        if ch == 1 {
            for &b in payload {
                out.push(ima_step(b & 0x0f, &mut pred[0], &mut idx[0]));
                out.push(ima_step((b >> 4) & 0x0f, &mut pred[0], &mut idx[0]));
            }
        } else {
            for word_chunk in payload.as_chunks::<8>().0 {
                let mut ch_samples = [[0.0f32; 8]; 2];
                for c in 0..2 {
                    let bytes4 = &word_chunk[c * 4..c * 4 + 4];
                    for (j, &b) in bytes4.iter().enumerate() {
                        ch_samples[c][j * 2] = ima_step(b & 0x0f, &mut pred[c], &mut idx[c]);
                        ch_samples[c][j * 2 + 1] =
                            ima_step((b >> 4) & 0x0f, &mut pred[c], &mut idx[c]);
                    }
                }
                for (&l, &r) in ch_samples[0].iter().zip(ch_samples[1].iter()) {
                    out.push(l);
                    out.push(r);
                }
            }
        }
    }
    Ok(out)
}

const MS_ADAPTATION_TABLE: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
];
const MS_DEFAULT_COEFF1: [i32; 7] = [256, 512, 0, 192, 240, 460, 392];
const MS_DEFAULT_COEFF2: [i32; 7] = [0, -256, 0, 64, 0, -208, -232];

fn decode_ms_adpcm(data: &[u8], channels: u16, block_align: u16, extra: &[u8]) -> Result<Vec<f32>> {
    if channels != 1 && channels != 2 {
        bail!("MS ADPCM only supports 1 or 2 channels, got {channels}");
    }
    let ch = channels as usize;
    let block_size = block_align as usize;
    if block_size < ch * 7 {
        bail!("invalid MS ADPCM block_align {block_align}");
    }
    let mut coeffs: Vec<(i32, i32)> = MS_DEFAULT_COEFF1
        .iter()
        .zip(MS_DEFAULT_COEFF2.iter())
        .map(|(&a, &b)| (a, b))
        .collect();
    if extra.len() >= 4 {
        let num_coef = u16::from_le_bytes([extra[2], extra[3]]) as usize;
        if extra.len() >= 4 + num_coef * 4 {
            coeffs.clear();
            for i in 0..num_coef {
                let off = 4 + i * 4;
                let c1 = i16::from_le_bytes([extra[off], extra[off + 1]]) as i32;
                let c2 = i16::from_le_bytes([extra[off + 2], extra[off + 3]]) as i32;
                coeffs.push((c1, c2));
            }
        }
    }
    let mut out = Vec::new();
    for block in data.chunks(block_size) {
        if block.len() < ch * 7 {
            break;
        }
        let mut pred_idx = [0usize; 2];
        let mut delta = [0i32; 2];
        let mut s1 = [0i32; 2];
        let mut s2 = [0i32; 2];
        let mut off = 0;
        for p in pred_idx.iter_mut().take(ch) {
            *p = (block[off] as usize).min(coeffs.len().saturating_sub(1));
            off += 1;
        }
        for d in delta.iter_mut().take(ch) {
            *d = i16::from_le_bytes([block[off], block[off + 1]]) as i32;
            off += 2;
        }
        for v in s1.iter_mut().take(ch) {
            *v = i16::from_le_bytes([block[off], block[off + 1]]) as i32;
            off += 2;
        }
        for v in s2.iter_mut().take(ch) {
            *v = i16::from_le_bytes([block[off], block[off + 1]]) as i32;
            off += 2;
        }
        for &v in s2.iter().take(ch) {
            out.push(v as f32 / 32768.0);
        }
        for &v in s1.iter().take(ch) {
            out.push(v as f32 / 32768.0);
        }
        let mut ch_turn = 0usize;
        for &byte in &block[off..] {
            for nibble in [(byte >> 4) & 0x0f, byte & 0x0f] {
                let c = ch_turn;
                ch_turn = (ch_turn + 1) % ch;
                let signed = if nibble & 8 != 0 { nibble as i32 - 16 } else { nibble as i32 };
                let (c1, c2) = coeffs[pred_idx[c]];
                let pred = ((s1[c] * c1 + s2[c] * c2) >> 8) + signed * delta[c];
                let clamped = pred.clamp(-32768, 32767);
                s2[c] = s1[c];
                s1[c] = clamped;
                delta[c] = ((delta[c] * MS_ADAPTATION_TABLE[nibble as usize]) >> 8).max(16);
                out.push(clamped as f32 / 32768.0);
            }
        }
    }
    Ok(out)
}

pub fn write_wav_i16(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let block_align = channels * 2;
    let byte_rate = sample_rate * block_align as u32;

    let file = std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut w = BufWriter::new(file);
    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?; // PCM
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        w.write_all(&q.to_le_bytes())?;
    }
    w.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    fn make_wav_bytes(format_tag: u16, channels: u16, rate: u32, block_align: u16, bps: u16, data: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        let riff_sz = 36 + data.len() as u32;
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&riff_sz.to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&format_tag.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * block_align as u32).to_le_bytes());
        v.extend_from_slice(&block_align.to_le_bytes());
        v.extend_from_slice(&bps.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn decodes_pcm_and_adpcm() {
        let w8 = make_wav_bytes(1, 1, 11025, 1, 8, &[128, 255, 0]);
        let b8 = decode_bytes(&w8).unwrap();
        assert_eq!(b8.sample_rate, 11025);
        assert_eq!(b8.channels, 1);
        assert!((b8.samples[0]).abs() < 1e-6);
        assert!(b8.samples[1] > 0.9);
        assert!(b8.samples[2] < -0.9);

        let mut pcm16 = Vec::new();
        for s in [0i16, 16384, -16384] {
            pcm16.extend_from_slice(&s.to_le_bytes());
        }
        let w16 = make_wav_bytes(1, 1, 22050, 2, 16, &pcm16);
        let b16 = decode_bytes(&w16).unwrap();
        assert_eq!(b16.samples.len(), 3);
        assert!((b16.samples[1] - 0.5).abs() < 1e-4);

        // IMA ADPCM mono block: 4-byte header + 4-byte payload = 9 samples
        let ima_block = [0u8, 0, 10, 0, 0x12, 0x34, 0x56, 0x78];
        let w_ima = make_wav_bytes(0x0011, 1, 22050, 8, 4, &ima_block);
        let b_ima = decode_bytes(&w_ima).unwrap();
        assert_eq!(b_ima.samples.len(), 9);
        assert!(b_ima.samples.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn decodes_every_audio_file_in_game() {
        let Some(gd) = test_game_data() else { return };
        let mut files = Vec::new();
        fn walk_wavs(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk_wavs(&p, out);
                } else if p
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| x.eq_ignore_ascii_case("wav") || x.eq_ignore_ascii_case("ogg"))
                {
                    out.push(p);
                }
            }
        }
        for parts in [
            &["DATA", "Sounds"][..],
            &["DATA", "Musics"][..],
            &[gd.lang(), "data", "Sounds"][..],
            &[gd.lang(), "data", "Text", "Dialogues"][..],
        ] {
            if let Some(dir) = gd.find(parts) {
                walk_wavs(&dir, &mut files);
            }
        }
        // Schedule largest files first (Ogg music tracks) to minimize worker tail latency.
        files.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map_or(0, |m| m.len())));
        assert!(files.len() >= 2088, "expected >= 2088 audio files, got {}", files.len());

        use std::sync::atomic::{AtomicUsize, Ordering};
        let ogg_count = AtomicUsize::new(0);
        let wav_count = AtomicUsize::new(0);
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, usize::from).min(8);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let bytes = std::fs::read(path).unwrap();
                        match sniff_codec(&bytes) {
                            Some(AudioCodec::OggVorbis) => {
                                ogg_count.fetch_add(1, Ordering::Relaxed);
                            }
                            Some(AudioCodec::RiffWave) => {
                                wav_count.fetch_add(1, Ordering::Relaxed);
                            }
                            None => panic!("unknown codec for {}", path.display()),
                        }
                        let buf = decode_bytes(&bytes)
                            .unwrap_or_else(|e| panic!("failed decoding {}: {e:#}", path.display()));
                        assert!(buf.sample_rate > 0, "zero sample_rate in {}", path.display());
                        assert!(buf.channels >= 1, "zero channels in {}", path.display());
                        assert!(!buf.samples.is_empty(), "empty samples in {}", path.display());
                        assert!(
                            buf.samples.iter().all(|s| s.is_finite()),
                            "non-finite sample in {}",
                            path.display()
                        );
                    }
                });
            }
        });
        assert!(ogg_count.into_inner() >= 190 && wav_count.into_inner() >= 1890);
    }
}
