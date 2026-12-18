// SPDX-License-Identifier: BSD-3-Clause
//! The streaming MessagePack reader.

use crate::error::MsgpackError;
use crate::value::Value;
use alloc::vec::Vec;

/// The most arrays and maps that may nest one inside another. 64 nested
/// containers decode; a 65th is [`MsgpackError::DepthExceeded`], empty or not.
/// The top-level value is at depth 0 and the elements of a container at depth
/// `d` are at `d + 1`, so a scalar may sit at depth 64 and a container at 63.
///
/// BinaryCIF's structural nesting is shallow (File → blocks → categories →
/// columns → `encoding[]` → StringArray sub-chains); 64 is far above any real
/// file and bounds stack use on hostile input.
pub(crate) const MAX_DEPTH: usize = 64;

/// The most elements reserved up front for an array or map, whatever its declared
/// length.
const MAX_RESERVE: usize = 16;

/// The depth of the elements of a container opened at `depth`.
///
/// # Errors
/// [`MsgpackError::DepthExceeded`] if that container would be the
/// `MAX_DEPTH + 1`-th nested one. Checked when the container opens, not when an
/// element is read, so an empty container counts as much as a full one.
fn element_depth(depth: usize) -> Result<usize, MsgpackError> {
    match depth.checked_add(1) {
        Some(next) if next <= MAX_DEPTH => Ok(next),
        _ => Err(MsgpackError::DepthExceeded),
    }
}

/// A cursor over a MessagePack byte stream.
///
/// Holds the unconsumed tail of the input and shrinks it as values are read, so
/// every read is a checked [`slice::split_at_checked`] — no indexing, no pointer
/// math, no panics on any input.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Create a reader over `buf`.
    #[must_use]
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf }
    }

    /// The bytes not yet consumed.
    #[must_use]
    pub fn remaining(&self) -> &'a [u8] {
        self.buf
    }

    /// Consume and return the next `n` bytes.
    fn take(&mut self, n: usize) -> Result<&'a [u8], MsgpackError> {
        let (head, tail) = self
            .buf
            .split_at_checked(n)
            .ok_or(MsgpackError::Truncated)?;
        self.buf = tail;
        Ok(head)
    }

    /// Consume the next single byte.
    fn byte(&mut self) -> Result<u8, MsgpackError> {
        self.take(1)?
            .first()
            .copied()
            .ok_or(MsgpackError::Truncated)
    }

    /// Consume `N` bytes as a fixed array (for fixed-width big-endian fields).
    fn arr<const N: usize>(&mut self) -> Result<[u8; N], MsgpackError> {
        <[u8; N]>::try_from(self.take(N)?).map_err(|_short| MsgpackError::Truncated)
    }

    /// Read the next complete value from the stream.
    ///
    /// # Errors
    /// Returns [`MsgpackError`] on a truncated stream, an unsupported format byte
    /// (`ext`/`fixext`/`0xc1`), a length field exceeding `usize`, invalid UTF-8 in
    /// a `str`, or more than 64 arrays and maps nested one inside another.
    pub fn read_value(&mut self) -> Result<Value<'a>, MsgpackError> {
        self.read_depth(0)
    }

    /// Read one value at `depth`. The cap is checked where a container opens
    /// ([`element_depth`]), so `depth` here is never above `MAX_DEPTH`.
    fn read_depth(&mut self, depth: usize) -> Result<Value<'a>, MsgpackError> {
        let tag = self.byte()?;
        match tag {
            0x00..=0x7f => Ok(Value::UInt(u64::from(tag))), // positive fixint
            0x80..=0x8f => self.read_map(usize::from(tag & 0x0f), depth), // fixmap
            0x90..=0x9f => self.read_array(usize::from(tag & 0x0f), depth), // fixarray
            0xa0..=0xbf => self.read_str(usize::from(tag & 0x1f)), // fixstr
            0xc0 => Ok(Value::Nil),
            // never used (0xc1), ext 8/16/32 (0xc7..=0xc9), fixext 1/2/4/8/16
            // (0xd4..=0xd8). BinaryCIF uses none — hard error, never skipped.
            0xc1 | 0xc7..=0xc9 | 0xd4..=0xd8 => Err(MsgpackError::Unsupported(tag)),
            0xc2 => Ok(Value::Bool(false)),
            0xc3 => Ok(Value::Bool(true)),
            0xc4 => {
                let n = usize::from(self.byte()?);
                self.read_bin(n)
            }
            0xc5 => {
                let n = usize::from(u16::from_be_bytes(self.arr()?));
                self.read_bin(n)
            }
            0xc6 => {
                let n = usize_from_u32(u32::from_be_bytes(self.arr()?))?;
                self.read_bin(n)
            }
            0xca => Ok(Value::F32(f32::from_be_bytes(self.arr()?))),
            0xcb => Ok(Value::F64(f64::from_be_bytes(self.arr()?))),
            0xcc => Ok(Value::UInt(u64::from(self.byte()?))),
            0xcd => Ok(Value::UInt(u64::from(u16::from_be_bytes(self.arr()?)))),
            0xce => Ok(Value::UInt(u64::from(u32::from_be_bytes(self.arr()?)))),
            0xcf => Ok(Value::UInt(u64::from_be_bytes(self.arr()?))),
            0xd0 => Ok(Value::Int(i64::from(i8::from_be_bytes(self.arr()?)))),
            0xd1 => Ok(Value::Int(i64::from(i16::from_be_bytes(self.arr()?)))),
            0xd2 => Ok(Value::Int(i64::from(i32::from_be_bytes(self.arr()?)))),
            0xd3 => Ok(Value::Int(i64::from_be_bytes(self.arr()?))),
            0xd9 => {
                let n = usize::from(self.byte()?);
                self.read_str(n)
            }
            0xda => {
                let n = usize::from(u16::from_be_bytes(self.arr()?));
                self.read_str(n)
            }
            0xdb => {
                let n = usize_from_u32(u32::from_be_bytes(self.arr()?))?;
                self.read_str(n)
            }
            0xdc => {
                let n = usize::from(u16::from_be_bytes(self.arr()?));
                self.read_array(n, depth)
            }
            0xdd => {
                let n = usize_from_u32(u32::from_be_bytes(self.arr()?))?;
                self.read_array(n, depth)
            }
            0xde => {
                let n = usize::from(u16::from_be_bytes(self.arr()?));
                self.read_map(n, depth)
            }
            0xdf => {
                let n = usize_from_u32(u32::from_be_bytes(self.arr()?))?;
                self.read_map(n, depth)
            }
            0xe0..=0xff => Ok(Value::Int(i64::from(i8::from_be_bytes([tag])))), // negative fixint
        }
    }

    fn read_str(&mut self, len: usize) -> Result<Value<'a>, MsgpackError> {
        let s =
            core::str::from_utf8(self.take(len)?).map_err(|_not_utf8| MsgpackError::InvalidUtf8)?;
        Ok(Value::Str(s))
    }

    fn read_bin(&mut self, len: usize) -> Result<Value<'a>, MsgpackError> {
        Ok(Value::Bin(self.take(len)?))
    }

    fn read_array(&mut self, len: usize, depth: usize) -> Result<Value<'a>, MsgpackError> {
        let next = element_depth(depth)?;
        // Never trust `len` for capacity: the vector grows as elements arrive.
        let mut v = Vec::with_capacity(core::cmp::min(len, MAX_RESERVE));
        for _ in 0..len {
            v.push(self.read_depth(next)?);
        }
        Ok(Value::Array(v))
    }

    fn read_map(&mut self, len: usize, depth: usize) -> Result<Value<'a>, MsgpackError> {
        let next = element_depth(depth)?;
        let mut m = Vec::with_capacity(core::cmp::min(len, MAX_RESERVE));
        for _ in 0..len {
            let key = self.read_depth(next)?;
            let val = self.read_depth(next)?;
            m.push((key, val));
        }
        Ok(Value::Map(m))
    }
}

/// Convert a 32-bit length field to `usize`, erroring on platforms where it
/// would not fit (16-bit targets).
fn usize_from_u32(n: u32) -> Result<usize, MsgpackError> {
    usize::try_from(n).map_err(|_too_wide| MsgpackError::LengthOverflow)
}
