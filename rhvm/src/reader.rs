//! Little-endian byte cursor with bounds checking.

use crate::error::LoadError;

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn bytes<const N: usize>(&mut self) -> Result<[u8; N], LoadError> {
        Ok(self.slice(N)?.try_into().expect("slice of N bytes"))
    }

    pub fn u8(&mut self) -> Result<u8, LoadError> {
        Ok(self.bytes::<1>()?[0])
    }

    pub fn u32(&mut self) -> Result<u32, LoadError> {
        self.bytes().map(u32::from_le_bytes)
    }

    /// `n` latin-1 characters.
    pub fn text(&mut self, n: usize) -> Result<String, LoadError> {
        Ok(self.slice(n)?.iter().map(|&b| b as char).collect())
    }

    /// `u32` length and that many characters.
    pub fn str32(&mut self) -> Result<String, LoadError> {
        let n = self.u32()? as usize;
        self.text(n)
    }

    pub fn expect_end(&self) -> Result<(), LoadError> {
        match self.data.len() - self.pos {
            0 => Ok(()),
            remaining => Err(LoadError::TrailingBytes { remaining, pos: self.pos }),
        }
    }

    fn slice(&mut self, n: usize) -> Result<&'a [u8], LoadError> {
        let rest = &self.data[self.pos..];
        let part = rest.get(..n).ok_or(LoadError::UnexpectedEof { pos: self.pos, need: n, end: self.data.len() })?;
        self.pos += n;
        Ok(part)
    }
}
