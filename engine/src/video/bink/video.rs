//! Bink 1 video (revision `i`) frame decoder: YUV 4:2:0 planes coded as 8×8 blocks.
//!
//! Each plane (Y, then the two chroma planes) is coded on its own. Its side data travels in
//! nine *bundles* (block types, sub-block types, colours, patterns, motion x/y, intra DC,
//! inter DC, run lengths); each bundle announces, once per block row, how many values it
//! adds, and the blocks of the row then pull values from the bundles in order. The block
//! types are:
//!
//! | type | block |
//! |---|---|
//! | 0 skip | copy the 8×8 block at the same place in the previous frame |
//! | 1 scaled | a 16×16 block coded at 8×8 and doubled (sub-type: run, intra, fill, pattern, raw) |
//! | 2 motion | copy an 8×8 block from the previous frame, offset by (x, y) |
//! | 3 run | pixels in one of 16 scan orders, as runs of one colour or of literal colours |
//! | 4 residue | motion copy plus a coded integer residue |
//! | 5 intra | DCT block |
//! | 6 fill | one colour |
//! | 7 inter | motion copy plus a DCT residue |
//! | 8 pattern | two colours and a 1-bit-per-pixel mask |
//! | 9 raw | 64 literal colours |
//!
//! Each plane's data starts on a 32-bit boundary.

use super::bits::BitReader;
use super::tables::{BinkTables, HUFF_MAX_BITS};
use anyhow::{Result, bail};
use std::sync::Arc;

const SKIP: u8 = 0;
const SCALED: u8 = 1;
const MOTION: u8 = 2;
const RUN: u8 = 3;
const RESIDUE: u8 = 4;
const INTRA: u8 = 5;
const FILL: u8 = 6;
const INTER: u8 = 7;
const PATTERN: u8 = 8;
const RAW: u8 = 9;

// Bundle slots, in the order their headers are read.
const B_TYPES: usize = 0;
const B_SUBTYPES: usize = 1;
const B_COLORS: usize = 2;
const B_PATTERN: usize = 3;
const B_XOFF: usize = 4;
const B_YOFF: usize = 5;
const B_INTRA_DC: usize = 6;
const B_INTER_DC: usize = 7;
const B_RUN: usize = 8;

/// Run lengths of the block-type codes 12..16 (repeat the previous type).
const TYPE_RUNS: [usize; 4] = [4, 8, 12, 32];

/// A transmitted Huffman tree: one of the 16 fixed code sets plus a symbol permutation.
#[derive(Clone, Copy)]
struct Tree {
    table: usize,
    syms: [u8; 16],
}

impl Default for Tree {
    fn default() -> Self {
        Tree { table: 0, syms: std::array::from_fn(|i| i as u8) }
    }
}

/// Merge step of the permutation coding: interleave two sorted halves by one bit per pick.
fn merge(r: &mut BitReader, dst: &mut [u8], a: &[u8], b: &[u8]) {
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if r.bit() {
            dst[k] = b[j];
            j += 1;
        } else {
            dst[k] = a[i];
            i += 1;
        }
        k += 1;
    }
    for &v in a[i..].iter().chain(&b[j..]) {
        dst[k] = v;
        k += 1;
    }
}

fn read_tree(r: &mut BitReader) -> Tree {
    let table = r.bits(4) as usize;
    let mut t = Tree { table, ..Tree::default() };
    if table == 0 {
        return t;
    }
    if r.bit() {
        // An explicit list of the first symbols; the rest follow in increasing order.
        let n = r.bits(3) as usize + 1;
        let mut used = [false; 16];
        for i in 0..n {
            let s = r.bits(4) as u8;
            t.syms[i] = s;
            used[s as usize] = true;
        }
        let mut k = n;
        for s in 0..16u8 {
            if k < 16 && !used[s as usize] {
                t.syms[k] = s;
                k += 1;
            }
        }
    } else {
        // A merge sort of 0..16 run for 1..=4 passes, one bit per merge decision.
        let passes = r.bits(2) + 1;
        let mut cur: [u8; 16] = std::array::from_fn(|i| i as u8);
        for p in 0..passes {
            let size = 1usize << p;
            let mut out = [0u8; 16];
            for start in (0..16).step_by(2 * size) {
                merge(r, &mut out[start..start + 2 * size], &cur[start..start + size], &cur[start + size..start + 2 * size]);
            }
            cur = out;
        }
        t.syms = cur;
    }
    t
}

/// One stream of side data for the current plane.
#[derive(Default)]
struct Bundle {
    vals: Vec<i16>,
    next: usize,
    /// Bits of the per-row value count.
    count_bits: u32,
    /// A zero count ends the bundle for the rest of the plane.
    done: bool,
    tree: Tree,
}

impl Bundle {
    fn reset(&mut self, count_bits: u32) {
        self.vals.clear();
        self.next = 0;
        self.count_bits = count_bits;
        self.done = false;
    }

    /// How many values to decode for this row: only when the previous ones are used up.
    fn row_count(&mut self, r: &mut BitReader) -> Option<usize> {
        if self.done || self.vals.len() > self.next {
            return None;
        }
        let n = r.bits(self.count_bits) as usize;
        if n == 0 {
            self.done = true;
            return None;
        }
        Some(n)
    }

    #[inline]
    fn get(&mut self) -> i16 {
        let v = self.vals.get(self.next).copied().unwrap_or(0);
        self.next += 1;
        v
    }
}

/// `floor(log2(x)) + 1`.
fn bit_len(x: usize) -> u32 {
    usize::BITS - x.leading_zeros()
}

/// A sign bit after a non-zero magnitude.
#[inline]
fn signed(r: &mut BitReader, v: i32) -> i32 {
    if v != 0 && r.bit() { -v } else { v }
}

/// Decoding state shared by the planes: tables, bundles and the colour high-nibble trees.
struct PlaneCoder {
    tables: Arc<BinkTables>,
    bundles: [Bundle; 9],
    col_high: [Tree; 16],
    col_last: usize,
}

impl PlaneCoder {
    #[inline]
    fn huff(&self, r: &mut BitReader, tree: &Tree) -> u8 {
        let (sym, len) = self.tables.huff[tree.table].lookup[r.peek(HUFF_MAX_BITS) as usize];
        r.skip(len as usize);
        tree.syms[sym as usize]
    }

    fn start_plane(&mut self, r: &mut BitReader, width: usize, bw: usize) {
        let w = width.max(8).div_ceil(8) * 8;
        let per_block = bit_len((w >> 3) + 511);
        let lens = [
            per_block,
            bit_len((w >> 4) + 511),
            bit_len(bw * 64 + 511),
            bit_len((bw << 3) + 511),
            per_block,
            per_block,
            per_block,
            per_block,
            bit_len(bw * 48 + 511),
        ];
        for (i, &len) in lens.iter().enumerate() {
            if i == B_COLORS {
                for t in &mut self.col_high {
                    *t = read_tree(r);
                }
                self.col_last = 0;
            }
            if i != B_INTRA_DC && i != B_INTER_DC {
                self.bundles[i].tree = read_tree(r);
            }
            self.bundles[i].reset(len);
        }
    }

    /// Block types: either one repeated 4-bit value, or Huffman codes where 12..16 repeat the
    /// previous type.
    fn read_types(&mut self, r: &mut BitReader, b: usize) {
        let Some(n) = self.bundles[b].row_count(r) else { return };
        let end = self.bundles[b].vals.len() + n;
        if r.bit() {
            let v = r.bits(4) as i16;
            self.bundles[b].vals.resize(end, v);
            return;
        }
        let tree = self.bundles[b].tree;
        let mut last = 0;
        while self.bundles[b].vals.len() < end {
            let v = self.huff(r, &tree);
            let vals = &mut self.bundles[b].vals;
            if v < 12 {
                last = v as i16;
                vals.push(last);
            } else {
                let run = TYPE_RUNS[v as usize - 12].min(end - vals.len());
                vals.resize(vals.len() + run, last);
            }
        }
    }

    /// Colours: a high nibble coded with a tree chosen by the previous high nibble, and a low
    /// nibble with the bundle's own tree; optionally one colour repeated.
    fn read_colors(&mut self, r: &mut BitReader) {
        let Some(n) = self.bundles[B_COLORS].row_count(r) else { return };
        let tree = self.bundles[B_COLORS].tree;
        let repeat = r.bit();
        let count = if repeat { 1 } else { n };
        for _ in 0..count {
            let high = self.col_high[self.col_last];
            self.col_last = self.huff(r, &high) as usize;
            let v = ((self.col_last << 4) | self.huff(r, &tree) as usize) as i16;
            let vals = &mut self.bundles[B_COLORS].vals;
            if repeat {
                vals.resize(vals.len() + n, v);
            } else {
                vals.push(v);
            }
        }
    }

    /// Pattern rows: one byte from two Huffman nibbles, low first.
    fn read_patterns(&mut self, r: &mut BitReader) {
        let Some(n) = self.bundles[B_PATTERN].row_count(r) else { return };
        let tree = self.bundles[B_PATTERN].tree;
        for _ in 0..n {
            let lo = self.huff(r, &tree) as i16;
            let hi = self.huff(r, &tree) as i16;
            self.bundles[B_PATTERN].vals.push(lo | (hi << 4));
        }
    }

    /// Motion offsets: signed magnitudes 0..16, optionally one value repeated.
    fn read_motion(&mut self, r: &mut BitReader, b: usize) {
        let Some(n) = self.bundles[b].row_count(r) else { return };
        if r.bit() {
            let m = r.bits(4) as i32;
            let v = signed(r, m) as i16;
            let len = self.bundles[b].vals.len();
            self.bundles[b].vals.resize(len + n, v);
            return;
        }
        let tree = self.bundles[b].tree;
        for _ in 0..n {
            let m = self.huff(r, &tree) as i32;
            let v = signed(r, m) as i16;
            self.bundles[b].vals.push(v);
        }
    }

    /// DC values: a first value in 11 bits (10 + sign for inter), then deltas in groups of up
    /// to 8 sharing one 4-bit width.
    fn read_dcs(&mut self, r: &mut BitReader, b: usize, has_sign: bool) {
        let Some(n) = self.bundles[b].row_count(r) else { return };
        let mut v = r.bits(11 - has_sign as u32) as i32;
        if has_sign {
            v = signed(r, v);
        }
        let vals = &mut self.bundles[b].vals;
        vals.push(v as i16);
        let mut left = n - 1;
        while left > 0 {
            let group = left.min(8);
            let width = r.bits(4);
            for _ in 0..group {
                if width != 0 {
                    let d = r.bits(width) as i32;
                    v += signed(r, d);
                }
                vals.push(v as i16);
            }
            left -= group;
        }
    }

    /// Run lengths: Huffman symbols 0..16, optionally one value repeated.
    fn read_runs(&mut self, r: &mut BitReader) {
        let Some(n) = self.bundles[B_RUN].row_count(r) else { return };
        if r.bit() {
            let v = r.bits(4) as i16;
            let len = self.bundles[B_RUN].vals.len();
            self.bundles[B_RUN].vals.resize(len + n, v);
            return;
        }
        let tree = self.bundles[B_RUN].tree;
        for _ in 0..n {
            let v = self.huff(r, &tree) as i16;
            self.bundles[B_RUN].vals.push(v);
        }
    }

    fn read_row_bundles(&mut self, r: &mut BitReader) {
        self.read_types(r, B_TYPES);
        self.read_types(r, B_SUBTYPES);
        self.read_colors(r);
        self.read_patterns(r);
        self.read_motion(r, B_XOFF);
        self.read_motion(r, B_YOFF);
        self.read_dcs(r, B_INTRA_DC, false);
        self.read_dcs(r, B_INTER_DC, true);
        self.read_runs(r);
    }

    #[inline]
    fn get(&mut self, b: usize) -> i16 {
        self.bundles[b].get()
    }

    #[inline]
    fn color(&mut self) -> u8 {
        self.bundles[B_COLORS].get() as u8
    }

    /// A run block's 64 pixels, in one of the 16 scan patterns, into `out[pattern order]`
    /// addressed as `y * stride + x`.
    fn run_block(&mut self, r: &mut BitReader, out: &mut [u8], stride: usize) {
        let pattern = self.tables.patterns[r.bits(4) as usize];
        let mut i = 0usize;
        let mut put = |i: usize, v: u8| {
            let p = pattern[i.min(63)] as usize;
            out[(p >> 3) * stride + (p & 7)] = v;
        };
        while i < 63 {
            let run = (self.get(B_RUN) as usize + 1).min(64 - i);
            if r.bit() {
                let v = self.color();
                for k in i..i + run {
                    put(k, v);
                }
            } else {
                for k in i..i + run {
                    let v = self.color();
                    put(k, v);
                }
            }
            i += run;
        }
        if i == 63 {
            let v = self.color();
            put(63, v);
        }
    }

    fn pattern_block(&mut self, out: &mut [u8], stride: usize) {
        let col = [self.color(), self.color()];
        for y in 0..8 {
            let mut m = self.get(B_PATTERN) as u8;
            for x in 0..8 {
                out[y * stride + x] = col[(m & 1) as usize];
                m >>= 1;
            }
        }
    }

    fn raw_block(&mut self, out: &mut [u8], stride: usize) {
        for y in 0..8 {
            for x in 0..8 {
                out[y * stride + x] = self.color();
            }
        }
    }

    /// DCT coefficients (all but DC) into `block` (natural order) and the quantiser index.
    ///
    /// The coefficients are sent by bit planes, most significant first. A work list holds
    /// groups still to be examined (in scan order): single coefficients and groups of 4, 16 or
    /// 20 coefficients; coefficients 4..64 start as three groups of 20. Per plane, each listed entry gets one bit saying whether it holds
    /// a coefficient that becomes significant at this plane; a significant group is split, and
    /// a coefficient found significant gets its remaining magnitude bits and sign.
    fn dct_coeffs(&self, r: &mut BitReader, block: &mut [i32; 64]) -> usize {
        let scan = &self.tables.scan;
        let mut list = CoefList::new(&[(4, Group::Twenty), (24, Group::Twenty), (44, Group::Twenty), (1, Group::One), (2, Group::One), (3, Group::One)]);
        let planes = r.bits(4) as i32;
        for bits in (0..planes).rev() {
            let level = |r: &mut BitReader| -> i32 {
                let v = if bits == 0 { 1 } else { (r.bits(bits as u32) | (1 << bits)) as i32 };
                if r.bit() { -v } else { v }
            };
            list.pass(r, |r, c| {
                block[scan[c] as usize] = level(r);
                true
            });
        }
        r.bits(4) as usize
    }

    /// Residue coefficients (all 64, sign-magnitude, added to a motion-compensated block),
    /// sent by bit planes like [`Self::dct_coeffs`]; already-significant coefficients get one
    /// refinement bit per plane. `budget` caps the number of magnitude decisions.
    fn residue(&self, r: &mut BitReader, block: &mut [i16; 64], mut budget: i32) {
        let scan = &self.tables.scan;
        let mut list = CoefList::new(&[(4, Group::Twenty), (24, Group::Twenty), (44, Group::Twenty), (0, Group::Four)]);
        let mut nz = [0u8; 64];
        let mut nz_count = 0usize;
        let mut mask = 1i16 << r.bits(3);
        while mask != 0 {
            for &p in &nz[..nz_count] {
                if !r.bit() {
                    continue;
                }
                let c = &mut block[p as usize];
                if *c < 0 { *c -= mask } else { *c += mask }
                budget -= 1;
                if budget < 0 {
                    return;
                }
            }
            let out_of_budget = list.pass(r, |r, c| {
                let p = scan[c];
                nz[nz_count] = p;
                nz_count += 1;
                block[p as usize] = if r.bit() { -mask } else { mask };
                budget -= 1;
                budget >= 0
            });
            if !out_of_budget {
                return;
            }
            mask >>= 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    /// Entry already resolved.
    Empty,
    /// Coefficients `c..c+20` (five groups of four).
    Twenty,
    /// Coefficients `c..c+16`, the rest of a split twenty.
    Sixteen,
    Four,
    One,
}

/// Work list of the bit-plane coefficient coder. Newly found single coefficients go to the
/// front, split groups to the back, and a pass walks it front to back.
struct CoefList {
    coef: [u8; 128],
    kind: [Group; 128],
    start: usize,
    end: usize,
}

impl CoefList {
    fn new(init: &[(u8, Group)]) -> Self {
        let mut l = CoefList { coef: [0; 128], kind: [Group::Empty; 128], start: 64, end: 64 };
        for &(c, g) in init {
            l.coef[l.end] = c;
            l.kind[l.end] = g;
            l.end += 1;
        }
        l
    }

    /// One bit plane. `found(r, coef)` reads a newly significant coefficient's value and
    /// returns false to abort; `pass` then returns false too.
    fn pass(&mut self, r: &mut BitReader, mut found: impl FnMut(&mut BitReader, usize) -> bool) -> bool {
        let mut pos = self.start;
        while pos < self.end {
            let (c, kind) = (self.coef[pos], self.kind[pos]);
            if kind == Group::Empty || !r.bit() {
                pos += 1;
                continue;
            }
            match kind {
                Group::Twenty => {
                    // Split off the first four; the other sixteen stay as one entry.
                    self.coef[pos] = c + 4;
                    self.kind[pos] = Group::Sixteen;
                    if !self.four(r, c, &mut found) {
                        return false;
                    }
                }
                Group::Sixteen => {
                    // Four groups of four: this entry and three more at the back of the list.
                    self.kind[pos] = Group::Four;
                    for k in 1..4 {
                        self.coef[self.end] = c + 4 * k;
                        self.kind[self.end] = Group::Four;
                        self.end += 1;
                    }
                }
                Group::Four => {
                    self.kind[pos] = Group::Empty;
                    pos += 1;
                    if !self.four(r, c, &mut found) {
                        return false;
                    }
                }
                Group::One => {
                    self.kind[pos] = Group::Empty;
                    pos += 1;
                    if !found(r, c as usize) {
                        return false;
                    }
                }
                Group::Empty => unreachable!(),
            }
        }
        true
    }

    /// A significant group of four: per coefficient, 1 = still insignificant (queued at the
    /// front as a single), 0 = significant now.
    fn four(&mut self, r: &mut BitReader, c: u8, found: &mut impl FnMut(&mut BitReader, usize) -> bool) -> bool {
        for k in c..c + 4 {
            if r.bit() {
                self.start -= 1;
                self.coef[self.start] = k;
                self.kind[self.start] = Group::One;
            } else if !found(r, k as usize) {
                return false;
            }
        }
        true
    }
}

/// The fast integer 8×8 inverse DCT (the Arai–Agui–Nakajima factorisation, as in IJG's
/// `jidctfst`), with Bink's fixed-point constants (×2048) and rounding: columns first at full
/// precision, then rows, rounded with `(x + 127) >> 8`.
fn idct(block: &[i32; 64]) -> [i32; 64] {
    #[inline]
    fn mul(a: i32, k: i32) -> i32 {
        a.wrapping_mul(k) >> 11
    }
    const SQRT2: i32 = 2896; // √2
    const C2: i32 = 2217; // 2·cos(3π/8)·√2  ≈ 1.0824
    const C3: i32 = 3784; // 2·cos(π/8)      ≈ 1.8478
    const C4: i32 = -5352; // −2·cos(π/8)·√2 ≈ −2.6131
    #[inline]
    fn butterfly(s: [i32; 8]) -> [i32; 8] {
        // Even part.
        let a0 = s[0].wrapping_add(s[4]);
        let a1 = s[0].wrapping_sub(s[4]);
        let a2 = s[2].wrapping_add(s[6]);
        let a3 = mul(SQRT2, s[2].wrapping_sub(s[6]));
        // Odd part.
        let z13 = s[5].wrapping_add(s[3]);
        let z10 = s[5].wrapping_sub(s[3]);
        let z11 = s[1].wrapping_add(s[7]);
        let z12 = s[1].wrapping_sub(s[7]);
        let t7 = z13.wrapping_add(z11);
        let z5 = mul(C3, z10.wrapping_add(z12));
        let t6 = mul(C4, z10).wrapping_sub(t7).wrapping_add(z5);
        let t5 = mul(SQRT2, z11.wrapping_sub(z13)).wrapping_sub(t6);
        let t4 = mul(C2, z12).wrapping_add(t5).wrapping_sub(z5);
        let e0 = a0.wrapping_add(a2);
        let e1 = a1.wrapping_add(a3).wrapping_sub(a2);
        let e2 = a1.wrapping_sub(a3).wrapping_add(a2);
        let e3 = a0.wrapping_sub(a2);
        [
            e0.wrapping_add(t7),
            e1.wrapping_add(t6),
            e2.wrapping_add(t5),
            e3.wrapping_sub(t4),
            e3.wrapping_add(t4),
            e2.wrapping_sub(t5),
            e1.wrapping_sub(t6),
            e0.wrapping_sub(t7),
        ]
    }
    let mut tmp = [0i32; 64];
    for x in 0..8 {
        let col = std::array::from_fn(|y| block[y * 8 + x]);
        let out = if col[1..].iter().all(|&v| v == 0) { [col[0]; 8] } else { butterfly(col) };
        for y in 0..8 {
            tmp[y * 8 + x] = out[y];
        }
    }
    let mut res = [0i32; 64];
    for y in 0..8 {
        let out = butterfly(tmp[y * 8..y * 8 + 8].try_into().unwrap());
        for x in 0..8 {
            res[y * 8 + x] = out[x].wrapping_add(0x7f) >> 8;
        }
    }
    res
}

fn dequant(block: &mut [i32; 64], q: &[i32; 64]) {
    for (c, &m) in block.iter_mut().zip(q) {
        *c = c.wrapping_mul(m) >> 11;
    }
}

/// Decoded picture: three planes (Y full size, U and V half size).
#[derive(Clone)]
pub struct Planes {
    pub width: usize,
    pub height: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

impl Planes {
    fn new(width: usize, height: usize) -> Self {
        let c = (width / 2) * (height / 2);
        Planes { width, height, y: vec![0; width * height], u: vec![128; c], v: vec![128; c] }
    }

    fn plane(&self, i: usize) -> &[u8] {
        [&self.y, &self.u, &self.v][i]
    }

    fn plane_mut(&mut self, i: usize) -> &mut Vec<u8> {
        match i {
            0 => &mut self.y,
            1 => &mut self.u,
            _ => &mut self.v,
        }
    }

    /// Convert to RGBA (BT.601, limited range), upsampling chroma bilinearly from the
    /// centre-sited 4:2:0 samples (weights 3/4 and 1/4 towards the nearer neighbour in each
    /// direction).
    pub fn to_rgba(&self, out: &mut [u8]) {
        let (w, h) = (self.width, self.height);
        let (cw, ch) = (w / 2, h / 2);
        // Per output row: chroma rows blended vertically (×4), then horizontally (×4 again).
        let mut vu = vec![0i32; cw];
        let mut vv = vec![0i32; cw];
        for y in 0..h {
            let cy = y / 2;
            let ny = if y & 1 == 1 { (cy + 1).min(ch - 1) } else { cy.saturating_sub(1) };
            let (near, far) = (cy * cw, ny * cw);
            for x in 0..cw {
                vu[x] = 3 * self.u[near + x] as i32 + self.u[far + x] as i32;
                vv[x] = 3 * self.v[near + x] as i32 + self.v[far + x] as i32;
            }
            let luma = &self.y[y * w..(y + 1) * w];
            let row = &mut out[y * w * 4..(y + 1) * w * 4];
            for (x, (o, &l)) in row.chunks_exact_mut(4).zip(luma).enumerate() {
                let cx = x / 2;
                let nx = if x & 1 == 1 { (cx + 1).min(cw - 1) } else { cx.saturating_sub(1) };
                let u = ((3 * vu[cx] + vu[nx] + 8) >> 4) - 128;
                let v = ((3 * vv[cx] + vv[nx] + 8) >> 4) - 128;
                let l = (l as i32 - 16) * 76309; // 255/219 · 2^16
                let r = (l + 104597 * v + 32768) >> 16; // 1.402 · 255/224 · 2^16
                let g = (l - 25675 * u - 53279 * v + 32768) >> 16;
                let b = (l + 132201 * u + 32768) >> 16; // 1.772 · 255/224 · 2^16
                o[0] = r.clamp(0, 255) as u8;
                o[1] = g.clamp(0, 255) as u8;
                o[2] = b.clamp(0, 255) as u8;
                o[3] = 255;
            }
        }
    }
}

pub struct VideoDecoder {
    coder: PlaneCoder,
    cur: Planes,
    prev: Planes,
}

impl VideoDecoder {
    pub fn new(tables: Arc<BinkTables>, width: usize, height: usize) -> Result<Self> {
        if width % 16 != 0 || height % 16 != 0 || width == 0 || height == 0 {
            bail!("unsupported Bink frame size {width}x{height} (need multiples of 16)");
        }
        Ok(VideoDecoder {
            coder: PlaneCoder {
                tables,
                bundles: Default::default(),
                col_high: [Tree::default(); 16],
                col_last: 0,
            },
            cur: Planes::new(width, height),
            prev: Planes::new(width, height),
        })
    }

    /// The most recently decoded picture.
    pub fn planes(&self) -> &Planes {
        &self.cur
    }

    /// Decode one video packet (the part of a frame after its audio).
    pub fn decode(&mut self, packet: &[u8]) -> Result<()> {
        std::mem::swap(&mut self.cur, &mut self.prev);
        let mut r = BitReader::new(packet);
        r.skip(32); // revision `i`: a 32-bit field before the planes (unused here)
        let total = packet.len() * 8;
        // Coded plane order: Y, V, U.
        for (n, plane) in [0usize, 2, 1].into_iter().enumerate() {
            if r.pos() >= total {
                // Missing planes keep the previous picture.
                let (src, dst) = (self.prev.plane(plane).to_vec(), self.cur.plane_mut(plane));
                dst.copy_from_slice(&src);
                continue;
            }
            let chroma = n > 0;
            let (w, h) = if chroma { (self.cur.width / 2, self.cur.height / 2) } else { (self.cur.width, self.cur.height) };
            let prev = self.prev.plane(plane);
            let cur = match plane {
                0 => &mut self.cur.y,
                1 => &mut self.cur.u,
                _ => &mut self.cur.v,
            };
            decode_plane(&mut self.coder, &mut r, cur, prev, w, h)?;
            r.align32();
        }
        Ok(())
    }
}

/// Copy an 8×8 block of `src` at `(sx, sy)` to `dst` at offset `d`, clamping the source
/// position into the plane.
#[inline]
fn copy8(dst: &mut [u8], d: usize, src: &[u8], sx: isize, sy: isize, w: usize, h: usize) {
    let sx = sx.clamp(0, w as isize - 8) as usize;
    let sy = sy.clamp(0, h as isize - 8) as usize;
    for row in 0..8 {
        let s = (sy + row) * w + sx;
        dst[d + row * w..][..8].copy_from_slice(&src[s..s + 8]);
    }
}

fn decode_plane(c: &mut PlaneCoder, r: &mut BitReader, cur: &mut [u8], prev: &[u8], w: usize, h: usize) -> Result<()> {
    let (bw, bh) = (w / 8, h / 8);
    c.start_plane(r, w, bw);
    let stride = w;
    let mut small = [0u8; 64];
    for by in 0..bh {
        c.read_row_bundles(r);
        let mut bx = 0;
        while bx < bw {
            let (x, y) = (bx * 8, by * 8);
            let d = y * stride + x;
            let kind = c.get(B_TYPES) as u8;
            if kind == SCALED && by & 1 == 1 {
                // The lower half of a 16×16 block decoded on the row above.
                bx += 2;
                continue;
            }
            match kind {
                SKIP => copy8(cur, d, prev, x as isize, y as isize, w, h),
                SCALED => {
                    if bx + 1 >= bw || by + 1 >= bh {
                        bail!("16x16 block at the plane edge");
                    }
                    let sub = c.get(B_SUBTYPES) as u8;
                    match sub {
                        RUN => c.run_block(r, &mut small, 8),
                        INTRA => {
                            let mut block = [0i32; 64];
                            block[0] = c.get(B_INTRA_DC) as i32;
                            let q = c.dct_coeffs(r, &mut block);
                            dequant(&mut block, &c.tables.intra_quant[q]);
                            for (p, v) in small.iter_mut().zip(idct(&block)) {
                                *p = v as u8;
                            }
                        }
                        FILL => small = [c.color(); 64],
                        PATTERN => c.pattern_block(&mut small, 8),
                        RAW => c.raw_block(&mut small, 8),
                        _ => bail!("invalid 16x16 sub-block type {sub}"),
                    }
                    for yy in 0..16 {
                        let row = &mut cur[d + yy * stride..][..16];
                        for xx in 0..16 {
                            row[xx] = small[(yy / 2) * 8 + xx / 2];
                        }
                    }
                    bx += 2;
                    continue;
                }
                MOTION => {
                    let dx = c.get(B_XOFF) as isize;
                    let dy = c.get(B_YOFF) as isize;
                    copy8(cur, d, prev, x as isize + dx, y as isize + dy, w, h);
                }
                RUN => c.run_block(r, &mut cur[d..], stride),
                RESIDUE => {
                    let dx = c.get(B_XOFF) as isize;
                    let dy = c.get(B_YOFF) as isize;
                    copy8(cur, d, prev, x as isize + dx, y as isize + dy, w, h);
                    let mut block = [0i16; 64];
                    let budget = r.bits(7) as i32;
                    c.residue(r, &mut block, budget);
                    add8(cur, d, stride, |i| block[i] as i32);
                }
                INTRA => {
                    let mut block = [0i32; 64];
                    block[0] = c.get(B_INTRA_DC) as i32;
                    let q = c.dct_coeffs(r, &mut block);
                    dequant(&mut block, &c.tables.intra_quant[q]);
                    let px = idct(&block);
                    for yy in 0..8 {
                        for xx in 0..8 {
                            cur[d + yy * stride + xx] = px[yy * 8 + xx] as u8;
                        }
                    }
                }
                FILL => {
                    let v = c.color();
                    for yy in 0..8 {
                        cur[d + yy * stride..][..8].fill(v);
                    }
                }
                INTER => {
                    let dx = c.get(B_XOFF) as isize;
                    let dy = c.get(B_YOFF) as isize;
                    copy8(cur, d, prev, x as isize + dx, y as isize + dy, w, h);
                    let mut block = [0i32; 64];
                    block[0] = c.get(B_INTER_DC) as i32;
                    let q = c.dct_coeffs(r, &mut block);
                    dequant(&mut block, &c.tables.inter_quant[q]);
                    let px = idct(&block);
                    add8(cur, d, stride, |i| px[i]);
                }
                PATTERN => c.pattern_block(&mut cur[d..], stride),
                RAW => c.raw_block(&mut cur[d..], stride),
                _ => bail!("invalid block type {kind}"),
            }
            bx += 1;
        }
    }
    Ok(())
}

/// Add a residue to an 8×8 block (modulo 256, as the reference decoder does).
#[inline]
fn add8(cur: &mut [u8], d: usize, stride: usize, res: impl Fn(usize) -> i32) {
    for yy in 0..8 {
        let row = &mut cur[d + yy * stride..][..8];
        for (xx, p) in row.iter_mut().enumerate() {
            *p = (*p as i32 + res(yy * 8 + xx)) as u8;
        }
    }
}
