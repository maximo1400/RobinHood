//! Little-endian bit reader: Bink reads its bitstreams least-significant bit first, out of
//! little-endian 32-bit words (so byte by byte, low bit first).

pub struct BitReader<'a> {
    data: &'a [u8],
    /// Position in bits from the start of `data`.
    pos: usize,
    /// Length of `data` in bits.
    end: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0, end: data.len() * 8 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn left(&self) -> isize {
        self.end as isize - self.pos as isize
    }

    /// The next 32 bits (fewer past the end, zero-filled), without consuming them.
    #[inline]
    fn peek32(&self) -> u32 {
        let byte = self.pos >> 3;
        let mut w = [0u8; 8];
        if byte + 8 <= self.data.len() {
            w.copy_from_slice(&self.data[byte..byte + 8]);
        } else if byte < self.data.len() {
            let n = self.data.len() - byte;
            w[..n].copy_from_slice(&self.data[byte..]);
        }
        (u64::from_le_bytes(w) >> (self.pos & 7)) as u32
    }

    /// Read `n` bits (`0..=25`) as an unsigned value.
    #[inline]
    pub fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek32() & ((1u32 << n) - 1);
        self.pos += n as usize;
        v
    }

    #[inline]
    pub fn bit(&mut self) -> bool {
        self.bits(1) != 0
    }

    /// Up to 25 bits without consuming them (for table-driven Huffman decoding).
    #[inline]
    pub fn peek(&self, n: u32) -> u32 {
        self.peek32() & ((1u32 << n) - 1)
    }

    #[inline]
    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// Skip to the next multiple of 32 bits.
    pub fn align32(&mut self) {
        self.pos = (self.pos + 31) & !31;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsb_first() {
        let mut r = BitReader::new(&[0b1010_0110, 0xff, 0x01]);
        assert_eq!(r.bits(1), 0);
        assert_eq!(r.bits(2), 0b11);
        assert_eq!(r.bits(5), 0b10100);
        assert_eq!(r.bits(9), 0x1ff);
        assert_eq!(r.bits(7), 0);
        assert_eq!(r.left(), 0);
        assert_eq!(r.bits(4), 0, "past the end reads zeros");
    }
}
