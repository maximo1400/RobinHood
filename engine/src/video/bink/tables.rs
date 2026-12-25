//! Bink 1 constant tables, read at run time from the game's own `binkw32.dll`.
//!
//! The bitstream needs a handful of fixed tables (16 Huffman code sets, the coefficient scan
//! order, 16 run-block scan patterns and the intra/inter dequantisation matrices). Rather than
//! ship them, the decoder finds them in RAD's DLL that every install of the game carries, by
//! their structure, and checks each before use. In the GOG `binkw32.dll` (377,856 bytes) they
//! sit in `.data` at file offsets `0x39e48` (code lengths), `0x39f50` (codes), `0x3a060` (scan),
//! `0x3a0a8` (patterns), `0x3a4c0` (intra matrices) and `0x3c500` (inter matrices).

use anyhow::{Context, Result, bail};
use std::path::Path;

/// Longest Huffman code in any of the 16 code sets.
pub const HUFF_MAX_BITS: u32 = 7;

/// One of Bink's 16 fixed Huffman code sets over 16 symbols, as a lookup table indexed by the
/// next [`HUFF_MAX_BITS`] stream bits (LSB first): `(symbol, code length)`.
#[derive(Clone)]
pub struct HuffTable {
    pub lookup: [(u8, u8); 1 << HUFF_MAX_BITS],
}

pub struct BinkTables {
    pub huff: Vec<HuffTable>,
    /// Coefficient order of DCT blocks and residues: scan position -> natural (row-major) index.
    pub scan: [u8; 64],
    /// Pixel orders of 8×8 run blocks, chosen per block by a 4-bit index.
    pub patterns: [[u8; 64]; 16],
    /// Dequantisation matrices per quantiser (0..16), natural order, 16.16-ish fixed point
    /// (the product with a coefficient is shifted right by 11).
    pub intra_quant: [[i32; 64]; 16],
    pub inter_quant: [[i32; 64]; 16],
}

fn is_perm64(b: &[u8]) -> bool {
    let mut seen = 0u64;
    for &v in b {
        if v >= 64 {
            return false;
        }
        seen |= 1 << v;
    }
    seen == u64::MAX
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

/// Code lengths: 16 rows of 16 lengths, each row a complete prefix code (Kraft sum 1), the
/// first row the flat 4-bit code.
fn find_code_lengths(d: &[u8]) -> Option<usize> {
    (0..d.len().saturating_sub(256)).find(|&o| {
        d[o..o + 16].iter().all(|&l| l == 4)
            && d[o..o + 256].chunks(16).all(|row| {
                row.iter().all(|&l| (1..=HUFF_MAX_BITS as u8).contains(&l))
                    && row.iter().map(|&l| 1u32 << (HUFF_MAX_BITS - l as u32)).sum::<u32>()
                        == 1 << HUFF_MAX_BITS
            })
    })
}

fn build_huff(lens: &[u8], codes: &[u8]) -> Result<HuffTable> {
    let mut lookup = [(0u8, 0u8); 1 << HUFF_MAX_BITS];
    for (sym, (&len, &code)) in lens.iter().zip(codes).enumerate() {
        if code as u32 >= 1 << len {
            bail!("code {code:#x} longer than its length {len}");
        }
        // Every index whose low `len` bits equal the code decodes to this symbol.
        for hi in 0..1u32 << (HUFF_MAX_BITS - len as u32) {
            let idx = (code as usize) | ((hi as usize) << len);
            if lookup[idx].1 != 0 {
                bail!("Huffman codes overlap");
            }
            lookup[idx] = (sym as u8, len);
        }
    }
    Ok(HuffTable { lookup })
}

impl BinkTables {
    /// Load the tables from the game directory's `binkw32.dll`.
    pub fn load(dll: &Path) -> Result<Self> {
        let d = std::fs::read(dll).with_context(|| format!("reading {}", dll.display()))?;
        Self::from_dll(&d).with_context(|| format!("finding the Bink tables in {}", dll.display()))
    }

    pub fn from_dll(d: &[u8]) -> Result<Self> {
        // Huffman code lengths, then (after alignment padding) the codes, whose first row is the
        // identity 0..16.
        let lens_at = find_code_lengths(d).context("no Huffman length table")?;
        let codes_at = (lens_at + 256..lens_at + 256 + 32)
            .find(|&o| d.get(o..o + 16).is_some_and(|r| r.iter().enumerate().all(|(i, &c)| c == i as u8)))
            .context("no Huffman code table")?;
        let huff = (0..16)
            .map(|t| build_huff(&d[lens_at + 16 * t..][..16], &d[codes_at + 16 * t..][..16]))
            .collect::<Result<Vec<_>>>()?;

        // 16 run patterns: 16 consecutive permutations of 0..64; the scan order is the
        // permutation (starting with the DC term) shortly before them.
        let pat_at = (codes_at..d.len() - 1024)
            .find(|&o| (0..16).all(|p| is_perm64(&d[o + 64 * p..][..64])))
            .context("no run-pattern table")?;
        let scan_at = (pat_at.saturating_sub(128)..pat_at - 63)
            .find(|&o| d[o] == 0 && is_perm64(&d[o..o + 64]))
            .context("no scan table")?;
        let mut scan = [0u8; 64];
        scan.copy_from_slice(&d[scan_at..scan_at + 64]);
        let mut patterns = [[0u8; 64]; 16];
        for (p, pat) in patterns.iter_mut().enumerate() {
            pat.copy_from_slice(&d[pat_at + 64 * p..][..64]);
        }

        // Dequantisation matrices: 16 quantisers × 64 u32, the DC term being 1.0 (0x10000)
        // scaled by 1, 4/3, 5/3, 2, ... — the first such table is intra, the next inter.
        let is_quant = |o: usize| {
            o + 4096 <= d.len()
                && u32_at(d, o) == 0x10000
                && u32_at(d, o + 256) == 0x15555
                && u32_at(d, o + 512) == 0x1aaab
                && u32_at(d, o + 15 * 256) == 0x2c0000
        };
        let intra_at = (pat_at + 1024..d.len()).step_by(4).find(|&o| is_quant(o)).context("no intra matrices")?;
        let inter_at = (intra_at + 4096..d.len()).step_by(4).find(|&o| is_quant(o)).context("no inter matrices")?;
        let quant = |at: usize| {
            let mut q = [[0i32; 64]; 16];
            for (r, row) in q.iter_mut().enumerate() {
                for (i, v) in row.iter_mut().enumerate() {
                    *v = u32_at(d, at + 256 * r + 4 * i) as i32;
                }
            }
            q
        };
        Ok(BinkTables {
            huff,
            scan,
            patterns,
            intra_quant: quant(intra_at),
            inter_quant: quant(inter_at),
        })
    }
}
