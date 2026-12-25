//! Bink audio, DCT variant (`binkaudio_dct`), as used by revision `i` files.
//!
//! Each channel is coded in blocks of `frame_len` (2048 at 44.1 kHz) frequency coefficients:
//! two leading coefficients as floats, a quantiser per critical band, then the rest as
//! fixed-width integers in runs of eight or more, each run with its own bit width. The block is
//! turned into samples by an inverse DCT (DCT-III); consecutive blocks overlap by 1/16 of a
//! block, crossfaded linearly, so each block yields `frame_len - frame_len / 16` new samples.
//! A packet holds a 32-bit decoded-size field and then whole blocks, each block (two unused
//! bits, then all channels) padded to 32 bits.
//!
//! Layout checked against RAD's `binkw32.dll` (block decoder at VA `0x3001ace0`, coefficient
//! decoder at `0x3001a9f0`, set-up at `0x3001afb0`).

use super::bits::BitReader;
use anyhow::{Result, bail};
use std::f64::consts::PI;

/// Upper edges (Hz) of the critical bands (the Bark scale band edges).
const CRITICAL_FREQS: [u32; 25] = [
    100, 200, 300, 400, 510, 630, 770, 920, 1080, 1270, 1480, 1720, 2000, 2320, 2700, 3150, 3700,
    4400, 5300, 6400, 7700, 9500, 12000, 15500, 24500,
];

/// Run lengths (in units of 8 coefficients) selectable by a 4-bit code.
const RUN_LENGTHS: [usize; 16] = [2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 32, 64];

pub struct AudioDecoder {
    channels: usize,
    frame_len: usize,
    overlap: usize,
    /// Band start indices; `bands[num_bands]` is `frame_len`.
    bands: Vec<usize>,
    /// Band index of every coefficient.
    band_of: Vec<u8>,
    /// Quantiser value per 8-bit band code (clamped to 95).
    quant: [f32; 96],
    /// Scale of the two leading float coefficients.
    root: f32,
    dct: Dct3,
    /// Tail of the previous block per channel, for the crossfade.
    previous: Vec<Vec<f32>>,
    first: bool,
    coeffs: Vec<f32>,
    block: Vec<Vec<f32>>,
}

impl AudioDecoder {
    pub fn new(sample_rate: u32, channels: usize) -> Result<Self> {
        if !(1..=2).contains(&channels) || sample_rate == 0 {
            bail!("unsupported Bink audio: {sample_rate} Hz, {channels} channels");
        }
        let frame_len = if sample_rate < 22050 {
            512
        } else if sample_rate < 44100 {
            1024
        } else {
            2048
        };
        let half = sample_rate.div_ceil(2);
        let num_bands = (1..25).find(|&n| half <= CRITICAL_FREQS[n - 1]).unwrap_or(25);
        let mut bands = vec![2usize];
        for &f in &CRITICAL_FREQS[..num_bands - 1] {
            bands.push((f as usize * frame_len / half as usize) & !1);
        }
        bands.push(frame_len);
        let mut band_of = vec![0u8; frame_len];
        for b in 0..num_bands {
            for i in bands[b]..bands[b + 1].max(bands[b]) {
                band_of[i] = b as u8;
            }
        }
        let root = frame_len as f32 / ((frame_len as f32).sqrt() * 32768.0);
        // Quantiser step 10^(0.0664·code) = e^(0.152891…·code).
        let quant = std::array::from_fn(|i| (i as f32 * 0.152_891_65).exp() * root);
        Ok(AudioDecoder {
            channels,
            frame_len,
            overlap: frame_len / 16,
            bands,
            band_of,
            quant,
            root,
            dct: Dct3::new(frame_len),
            previous: vec![vec![0.0; frame_len / 16]; channels],
            first: true,
            coeffs: vec![0.0; frame_len],
            block: vec![vec![0.0; frame_len]; channels],
        })
    }

    /// Samples per channel produced by each block.
    pub fn block_samples(&self) -> usize {
        self.frame_len - self.overlap
    }

    /// Decode one audio packet, appending interleaved samples to `out`.
    pub fn decode_packet(&mut self, packet: &[u8], out: &mut Vec<f32>) {
        if packet.len() <= 4 {
            return;
        }
        let mut r = BitReader::new(packet);
        r.skip(32); // decoded size in bytes
        while r.left() > 0 {
            self.decode_block(&mut r);
            r.align32();
            let n = self.block_samples();
            out.reserve(n * self.channels);
            for i in 0..n {
                for ch in 0..self.channels {
                    out.push(self.block[ch][i]);
                }
            }
        }
    }

    fn read_float(r: &mut BitReader) -> f32 {
        let power = r.bits(5) as i32;
        let mantissa = r.bits(23) as f32;
        let f = mantissa * (2.0f32).powi(power - 23);
        if r.bit() { -f } else { f }
    }

    fn decode_block(&mut self, r: &mut BitReader) {
        let num_bands = self.bands.len() - 1;
        r.skip(2); // two unused bits open every DCT block
        for ch in 0..self.channels {
            let c = &mut self.coeffs;
            c[0] = Self::read_float(r) * self.root;
            c[1] = Self::read_float(r) * self.root;
            let mut q = [0f32; 25];
            for qv in q.iter_mut().take(num_bands) {
                *qv = self.quant[(r.bits(8) as usize).min(95)];
            }
            let mut i = 2;
            while i < self.frame_len {
                let run = if r.bit() { RUN_LENGTHS[r.bits(4) as usize] * 8 } else { 8 };
                let end = (i + run).min(self.frame_len);
                let width = r.bits(4);
                if width == 0 {
                    c[i..end].fill(0.0);
                } else {
                    for k in i..end {
                        let v = r.bits(width);
                        c[k] = if v == 0 {
                            0.0
                        } else {
                            let m = q[self.band_of[k] as usize] * v as f32;
                            if r.bit() { -m } else { m }
                        };
                    }
                }
                i = end;
            }
            self.dct.run(&self.coeffs, &mut self.block[ch]);
        }
        // Crossfade the block's head with the previous block's tail, then keep the new tail.
        let n = self.overlap;
        let count = (n * self.channels) as f32;
        for ch in 0..self.channels {
            let (out, prev) = (&mut self.block[ch], &mut self.previous[ch]);
            if !self.first {
                for i in 0..n {
                    let j = (ch + i * self.channels) as f32;
                    out[i] = (prev[i] * (count - j) + out[i] * j) / count;
                }
            }
            prev.copy_from_slice(&out[self.frame_len - n..]);
        }
        self.first = false;
    }
}

/// Inverse DCT (DCT-III) of fixed size `n`:
/// `out[k] = (2/n)·Σ_{m<n} c[m]·cos(π·m·(2k+1) / 2n)` (this scale makes the output full-scale
/// ±1.0 floats), computed as the real part of a complex FFT of size `2n` over `c[m]·e^{iπm/2n}`.
struct Dct3 {
    n: usize,
    /// `e^{iπm/2n}` for `m < n`.
    pre: Vec<(f64, f64)>,
    fft: Fft,
    buf: Vec<(f64, f64)>,
}

impl Dct3 {
    fn new(n: usize) -> Self {
        let pre = (0..n)
            .map(|m| {
                let a = PI * m as f64 / (2 * n) as f64;
                (a.cos(), a.sin())
            })
            .collect();
        Dct3 { n, pre, fft: Fft::new(2 * n), buf: vec![(0.0, 0.0); 2 * n] }
    }

    fn run(&mut self, c: &[f32], out: &mut [f32]) {
        let n = self.n;
        for m in 0..n {
            let w = c[m] as f64;
            self.buf[m] = (w * self.pre[m].0, w * self.pre[m].1);
        }
        // Zero padding to 2n turns the FFT's e^{iπ·2mk/2n} into the DCT's half-sample shift.
        self.buf[n..].fill((0.0, 0.0));
        self.fft.inverse(&mut self.buf);
        let scale = 2.0 / n as f64;
        for k in 0..n {
            out[k] = (self.buf[k].0 * scale) as f32;
        }
    }
}

/// Iterative radix-2 complex FFT of a fixed power-of-two size (unnormalised, `e^{+i}` kernel).
struct Fft {
    n: usize,
    twiddle: Vec<(f64, f64)>,
    rev: Vec<usize>,
}

impl Fft {
    fn new(n: usize) -> Self {
        assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let twiddle = (0..n / 2)
            .map(|k| {
                let a = 2.0 * PI * k as f64 / n as f64;
                (a.cos(), a.sin())
            })
            .collect();
        let rev = (0..n).map(|i| i.reverse_bits() >> (usize::BITS - bits)).collect();
        Fft { n, twiddle, rev }
    }

    fn inverse(&self, x: &mut [(f64, f64)]) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if i < j {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = self.twiddle[k * step];
                    let (ar, ai) = x[start + k];
                    let (br, bi) = x[start + k + len / 2];
                    let (tr, ti) = (br * wr - bi * wi, br * wi + bi * wr);
                    x[start + k] = (ar + tr, ai + ti);
                    x[start + k + len / 2] = (ar - tr, ai - ti);
                }
            }
            len *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dct3_matches_the_direct_sum() {
        let n = 64;
        let c: Vec<f32> = (0..n).map(|i| ((i * 37 % 11) as f32 - 5.0) * 0.1).collect();
        let mut out = vec![0.0; n];
        Dct3::new(n).run(&c, &mut out);
        for k in 0..n {
            let mut s = 0.0;
            for m in 0..n {
                s += c[m] as f64 * (PI * m as f64 * (2 * k + 1) as f64 / (2 * n) as f64).cos();
            }
            s *= 2.0 / n as f64;
            assert!((s - out[k] as f64).abs() < 1e-5, "k={k}: {s} vs {}", out[k]);
        }
    }
}
