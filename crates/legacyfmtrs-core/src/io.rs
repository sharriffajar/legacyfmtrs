use crate::error::{Error, Result};

/// Bounds-checked, overflow-safe cursor over a byte slice.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    #[inline]
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    #[inline]
    pub fn pos(&self) -> usize {
        self.pos
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[inline]
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    #[inline]
    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    #[inline]
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(Error::Truncated {
                context: "seek",
                needed: pos,
                available: self.data.len(),
            });
        }
        self.pos = pos;
        Ok(())
    }

    #[inline]
    pub fn skip(&mut self, n: usize, context: &'static str) -> Result<()> {
        let next = self.pos.checked_add(n).ok_or(Error::Overflow(context))?;
        if next > self.data.len() {
            return Err(Error::Truncated {
                context,
                needed: n,
                available: self.remaining(),
            });
        }
        self.pos = next;
        Ok(())
    }

    #[inline]
    pub fn read_bytes(&mut self, n: usize, context: &'static str) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(Error::Overflow(context))?;
        if end > self.data.len() {
            return Err(Error::Truncated {
                context,
                needed: n,
                available: self.remaining(),
            });
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    #[inline]
    pub fn read_u8(&mut self, context: &'static str) -> Result<u8> {
        let b = self.read_bytes(1, context)?;
        Ok(b[0])
    }

    #[inline]
    pub fn read_u16_be(&mut self, context: &'static str) -> Result<u16> {
        let b = self.read_bytes(2, context)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    #[inline]
    pub fn read_u16_le(&mut self, context: &'static str) -> Result<u16> {
        let b = self.read_bytes(2, context)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    #[inline]
    pub fn read_u24_be(&mut self, context: &'static str) -> Result<u32> {
        let b = self.read_bytes(3, context)?;
        Ok((u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]))
    }

    #[inline]
    pub fn read_i24_be(&mut self, context: &'static str) -> Result<i32> {
        let v = self.read_u24_be(context)?;
        if (v & 0x0080_0000) != 0 {
            Ok((v | 0xFF00_0000) as i32)
        } else {
            Ok(v as i32)
        }
    }

    #[inline]
    pub fn read_u32_be(&mut self, context: &'static str) -> Result<u32> {
        let b = self.read_bytes(4, context)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_u32_le(&mut self, context: &'static str) -> Result<u32> {
        let b = self.read_bytes(4, context)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_i32_le(&mut self, context: &'static str) -> Result<i32> {
        let b = self.read_bytes(4, context)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    #[inline]
    pub fn read_u64_be(&mut self, context: &'static str) -> Result<u64> {
        let b = self.read_bytes(8, context)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    #[inline]
    pub fn read_u64_le(&mut self, context: &'static str) -> Result<u64> {
        let b = self.read_bytes(8, context)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    #[inline]
    pub fn read_f64_be(&mut self, context: &'static str) -> Result<f64> {
        let bits = self.read_u64_be(context)?;
        Ok(f64::from_bits(bits))
    }

    #[inline]
    pub fn read_fourcc(&mut self, context: &'static str) -> Result<[u8; 4]> {
        let b = self.read_bytes(4, context)?;
        Ok([b[0], b[1], b[2], b[3]])
    }

    #[inline]
    pub fn read_guid(&mut self, context: &'static str) -> Result<[u8; 16]> {
        let b = self.read_bytes(16, context)?;
        let mut out = [0u8; 16];
        out.copy_from_slice(b);
        Ok(out)
    }

    #[inline]
    pub fn sub_reader(&mut self, len: usize, context: &'static str) -> Result<Reader<'a>> {
        let slice = self.read_bytes(len, context)?;
        Ok(Reader::new(slice))
    }
}

/// Simple growable byte writer with explicit endian helpers.
#[derive(Debug, Default, Clone)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    #[inline]
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    #[inline]
    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    #[inline]
    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    #[inline]
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    #[inline]
    pub fn write_fourcc(&mut self, fcc: &[u8; 4]) {
        self.buf.extend_from_slice(fcc);
    }

    #[inline]
    pub fn write_u16_be(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    #[inline]
    pub fn write_u16_le(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_u24_be(&mut self, v: u32) {
        self.buf.push(((v >> 16) & 0xFF) as u8);
        self.buf.push(((v >> 8) & 0xFF) as u8);
        self.buf.push((v & 0xFF) as u8);
    }

    #[inline]
    pub fn write_i24_be(&mut self, v: i32) {
        self.write_u24_be((v as u32) & 0x00FF_FFFF);
    }

    #[inline]
    pub fn write_u32_be(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    #[inline]
    pub fn write_u32_le(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_i32_le(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub fn write_u64_be(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    #[inline]
    pub fn write_f64_be(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_bits().to_be_bytes());
    }

    #[inline]
    pub fn patch_u32_le(&mut self, offset: usize, v: u32) -> Result<()> {
        let end = offset
            .checked_add(4)
            .ok_or(Error::Overflow("patch_u32_le"))?;
        if end > self.buf.len() {
            return Err(Error::InvalidInput("patch_u32_le out of bounds"));
        }
        self.buf[offset..end].copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    #[inline]
    pub fn patch_u32_be(&mut self, offset: usize, v: u32) -> Result<()> {
        let end = offset
            .checked_add(4)
            .ok_or(Error::Overflow("patch_u32_be"))?;
        if end > self.buf.len() {
            return Err(Error::InvalidInput("patch_u32_be out of bounds"));
        }
        self.buf[offset..end].copy_from_slice(&v.to_be_bytes());
        Ok(())
    }
}

/// Formats a 4-byte FourCC as printable ASCII (non-ASCII bytes become `.`).
pub fn fourcc_to_string(fcc: [u8; 4]) -> String {
    let mut s = String::with_capacity(4);
    for b in fcc {
        if (0x20..=0x7E).contains(&b) {
            s.push(b as char);
        } else {
            s.push('.');
        }
    }
    s
}

/// Escapes a string for minimal dependency-free JSON emission.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}
