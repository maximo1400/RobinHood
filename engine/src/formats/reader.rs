//! Little-endian byte cursor with bounds checking.

use anyhow::{Result, bail};

#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0, end: data.len() }
    }

    /// Cursor over `data[start..end]` (positions stay absolute for error messages).
    pub fn range(data: &'a [u8], start: usize, end: usize) -> Self {
        Reader { data, pos: start, end }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn end(&self) -> usize {
        self.end
    }
    pub fn remaining(&self) -> usize {
        self.end - self.pos
    }
    pub fn data(&self) -> &'a [u8] {
        self.data
    }
    pub fn seek(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.end - self.pos {
            bail!("read of {n} bytes past end at {:#x} (end {:#x})", self.pos, self.end);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.bytes(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn s16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }
    pub fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// `u16 len` + latin-1 chars, no terminator (Toolbox FUN_005e0c90).
    pub fn str16(&mut self) -> Result<String> {
        let n = self.u16()? as usize;
        Ok(latin1(self.bytes(n)?))
    }

    /// `u16 count` followed by `count` items.
    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.u16()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(f(self)?);
        }
        Ok(v)
    }

    pub fn expect_end(&self, what: &str) -> Result<()> {
        if self.pos != self.end {
            bail!("{what}: {} bytes left unparsed", self.end - self.pos);
        }
        Ok(())
    }
}

pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_and_strings() {
        let d = [0x34, 0x12, 0xff, 0xff, 3, 0, b'a', b'b', 0xe9];
        let mut r = Reader::new(&d);
        assert_eq!(r.u16().unwrap(), 0x1234);
        assert_eq!(r.s16().unwrap(), -1);
        assert_eq!(r.str16().unwrap(), "ab\u{e9}");
        assert!(r.u8().is_err());
        r.expect_end("t").unwrap();
    }
}
