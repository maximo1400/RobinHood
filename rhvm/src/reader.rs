//! Little-endian byte cursor with bounds checking.

use crate::error::LoadError;

#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], LoadError> {
        if n > self.remaining() {
            return Err(LoadError::UnexpectedEof {
                pos: self.pos,
                need: n,
                end: self.data.len(),
            });
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8, LoadError> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, LoadError> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32, LoadError> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn f32(&mut self) -> Result<f32, LoadError> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// `u8` length followed by latin-1 bytes (no NUL terminator).
    pub fn str8(&mut self) -> Result<String, LoadError> {
        let n = self.u8()? as usize;
        Ok(latin1(self.bytes(n)?))
    }

    /// `u32` length followed by latin-1 bytes (no NUL terminator).
    pub fn str32(&mut self) -> Result<String, LoadError> {
        let n = self.u32()? as usize;
        Ok(latin1(self.bytes(n)?))
    }

    pub fn expect_end(&self) -> Result<(), LoadError> {
        let rem = self.remaining();
        if rem != 0 {
            return Err(LoadError::TrailingBytes { remaining: rem, pos: self.pos });
        }
        Ok(())
    }
}

pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}
