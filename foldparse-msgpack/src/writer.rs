// SPDX-License-Identifier: BSD-3-Clause
//! The MessagePack **write** subset — the mirror of [`crate::Reader`].
//!
//! Where the reader borrows `str`/`bin` payloads out of an input buffer, the
//! writer needs values it *owns* (the bytes it serializes are freshly built by an
//! encoder, not slices of an existing file), so it is driven by an owned
//! [`OwnedValue`] tree rather than the borrowed [`crate::Value`]. The two are
//! deliberately separate: decode stays zero-copy, encode owns its output.
//!
//! Encoding is **canonical-minimal**: every integer, string, binary, array, and
//! map takes the shortest format that fits (positive/negative fixint, fixstr,
//! `bin 8/16/32`, `fixarray`/`array 16/32`, …).
//!
//! Multi-byte integers and floats are written **big-endian** (the MessagePack
//! framing order, matching the reader's `from_be_bytes`). The little-endian
//! `ByteArray` codec payloads live *inside* `bin` fields and are produced by
//! `foldparse-codecs`, not here.

use crate::error::MsgpackError;
use alloc::string::String;
use alloc::vec::Vec;

/// An **owned** MessagePack value — the input to [`encode`].
///
/// Mirrors [`crate::Value`] variant-for-variant, but owns its `str`/`bin`/`array`/
/// `map` payloads so it can describe bytes that do not yet exist on any buffer.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OwnedValue {
    /// `nil`.
    Nil,
    /// `true` / `false`.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer.
    UInt(u64),
    /// `float 32`.
    F32(f32),
    /// `float 64`.
    F64(f64),
    /// A UTF-8 string.
    Str(String),
    /// A binary payload.
    Bin(Vec<u8>),
    /// An array of values.
    Array(Vec<OwnedValue>),
    /// A sequence of key/value pairs, in order.
    Map(Vec<(OwnedValue, OwnedValue)>),
}

impl OwnedValue {
    /// A string-keyed map entry — a small constructor that keeps serializer call
    /// sites readable (`OwnedValue::entry("kind", …)`).
    #[must_use]
    pub fn entry(key: &str, value: OwnedValue) -> (OwnedValue, OwnedValue) {
        (OwnedValue::Str(String::from(key)), value)
    }
}

/// Serialize an [`OwnedValue`] to a MessagePack byte stream.
///
/// The output is the canonical-minimal encoding.
///
/// # Errors
/// [`MsgpackError::LengthOverflow`] if a `str`/`bin`/`array`/`map` is longer than
/// `u32::MAX` (the largest length MessagePack can frame) — unreachable for any
/// real BinaryCIF file, but checked so the writer never panics or truncates.
pub fn encode(value: &OwnedValue) -> Result<Vec<u8>, MsgpackError> {
    let mut out = Vec::new();
    write_value(&mut out, value)?;
    Ok(out)
}

fn write_value(out: &mut Vec<u8>, value: &OwnedValue) -> Result<(), MsgpackError> {
    match value {
        OwnedValue::Nil => out.push(0xc0),
        OwnedValue::Bool(false) => out.push(0xc2),
        OwnedValue::Bool(true) => out.push(0xc3),
        OwnedValue::UInt(u) => write_uint(out, *u),
        OwnedValue::Int(i) => write_int(out, *i),
        OwnedValue::F32(x) => {
            out.push(0xca);
            out.extend_from_slice(&x.to_be_bytes());
        }
        OwnedValue::F64(x) => {
            out.push(0xcb);
            out.extend_from_slice(&x.to_be_bytes());
        }
        OwnedValue::Str(s) => write_str(out, s)?,
        OwnedValue::Bin(b) => write_bin(out, b)?,
        OwnedValue::Array(items) => {
            write_seq_header(out, items.len(), 0x90, 0xdc, 0xdd)?;
            for item in items {
                write_value(out, item)?;
            }
        }
        OwnedValue::Map(pairs) => {
            write_seq_header(out, pairs.len(), 0x80, 0xde, 0xdf)?;
            for (k, v) in pairs {
                write_value(out, k)?;
                write_value(out, v)?;
            }
        }
    }
    Ok(())
}

/// Write an unsigned integer in the shortest of: positive fixint, `uint 8/16/32/64`.
/// Each branch's `try_from` is guarded by the matching range test, so none fails;
/// using `try_from` (not `as`) keeps every narrowing explicit and panic-free.
fn write_uint(out: &mut Vec<u8>, u: u64) {
    if let Ok(small) = u8::try_from(u) {
        if small <= 0x7f {
            // Positive fixint: the value *is* the tag byte (0x00..=0x7f).
            out.push(small);
        } else {
            out.push(0xcc);
            out.push(small);
        }
    } else if let Ok(n) = u16::try_from(u) {
        out.push(0xcd);
        out.extend_from_slice(&n.to_be_bytes());
    } else if let Ok(n) = u32::try_from(u) {
        out.push(0xce);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(0xcf);
        out.extend_from_slice(&u.to_be_bytes());
    }
}

/// Write a signed integer in the shortest signed format. Non-negative values route
/// to [`write_uint`] (also exactly what the reader would produce reading them back
/// — the `Int`/`UInt` split is a decode-time accessor concern, not a wire one).
fn write_int(out: &mut Vec<u8>, i: i64) {
    if i >= 0 {
        // i >= 0 ⇒ fits u64.
        write_uint(out, i.unsigned_abs());
    } else if let Ok(n) = i8::try_from(i) {
        if n >= -32 {
            // Negative fixint 0xe0..=0xff is the i8 two's-complement bit pattern.
            out.extend_from_slice(&n.to_be_bytes());
        } else {
            out.push(0xd0);
            out.extend_from_slice(&n.to_be_bytes());
        }
    } else if let Ok(n) = i16::try_from(i) {
        out.push(0xd1);
        out.extend_from_slice(&n.to_be_bytes());
    } else if let Ok(n) = i32::try_from(i) {
        out.push(0xd2);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        out.push(0xd3);
        out.extend_from_slice(&i.to_be_bytes());
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) -> Result<(), MsgpackError> {
    let len = s.len();
    if len <= 0x1f {
        // fixstr: 0xa0 | len, with len <= 31.
        let tag = u8::try_from(len).map_err(|_too_wide| MsgpackError::LengthOverflow)?;
        out.push(0xa0 | tag);
    } else {
        write_len_prefixed(out, len, 0xd9, 0xda, 0xdb)?;
    }
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn write_bin(out: &mut Vec<u8>, b: &[u8]) -> Result<(), MsgpackError> {
    write_len_prefixed(out, b.len(), 0xc4, 0xc5, 0xc6)?;
    out.extend_from_slice(b);
    Ok(())
}

/// Write a `str`/`bin` length prefix: an 8-, 16-, or 32-bit big-endian length
/// behind the matching tag (`tag8`/`tag16`/`tag32`). Lengths past `u32::MAX` error.
fn write_len_prefixed(
    out: &mut Vec<u8>,
    len: usize,
    tag8: u8,
    tag16: u8,
    tag32: u8,
) -> Result<(), MsgpackError> {
    if let Ok(n) = u8::try_from(len) {
        out.push(tag8);
        out.push(n);
    } else if let Ok(n) = u16::try_from(len) {
        out.push(tag16);
        out.extend_from_slice(&n.to_be_bytes());
    } else if let Ok(n) = u32::try_from(len) {
        out.push(tag32);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        return Err(MsgpackError::LengthOverflow);
    }
    Ok(())
}

/// Write an `array`/`map` element-count header: `fixN | count` (count <= 15), else
/// a 16- or 32-bit big-endian count behind `tag16`/`tag32`. Counts past `u32::MAX`
/// error.
fn write_seq_header(
    out: &mut Vec<u8>,
    count: usize,
    fix_base: u8,
    tag16: u8,
    tag32: u8,
) -> Result<(), MsgpackError> {
    if count <= 0x0f {
        // fixarray/fixmap: fix_base | count, with count <= 15.
        let n = u8::try_from(count).map_err(|_too_wide| MsgpackError::LengthOverflow)?;
        out.push(fix_base | n);
    } else if let Ok(n) = u16::try_from(count) {
        out.push(tag16);
        out.extend_from_slice(&n.to_be_bytes());
    } else if let Ok(n) = u32::try_from(count) {
        out.push(tag32);
        out.extend_from_slice(&n.to_be_bytes());
    } else {
        return Err(MsgpackError::LengthOverflow);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{OwnedValue, encode};
    use crate::{Value, decode};
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    fn enc(v: &OwnedValue) -> Vec<u8> {
        encode(v).expect("encode should succeed")
    }

    #[test]
    fn canonical_uint_widths() {
        assert_eq!(enc(&OwnedValue::UInt(0)), [0x00]);
        assert_eq!(enc(&OwnedValue::UInt(127)), [0x7f]);
        assert_eq!(enc(&OwnedValue::UInt(128)), [0xcc, 0x80]);
        assert_eq!(enc(&OwnedValue::UInt(256)), [0xcd, 0x01, 0x00]);
        assert_eq!(
            enc(&OwnedValue::UInt(65536)),
            [0xce, 0x00, 0x01, 0x00, 0x00]
        );
        assert_eq!(
            enc(&OwnedValue::UInt(u64::from(u32::MAX) + 1)),
            [0xcf, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn canonical_int_widths() {
        assert_eq!(enc(&OwnedValue::Int(-1)), [0xff]);
        assert_eq!(enc(&OwnedValue::Int(-32)), [0xe0]);
        assert_eq!(enc(&OwnedValue::Int(-33)), [0xd0, 0xdf]);
        assert_eq!(enc(&OwnedValue::Int(-129)), [0xd1, 0xff, 0x7f]);
        // Non-negative Int routes through the uint path (canonical-minimal).
        assert_eq!(enc(&OwnedValue::Int(7)), [0x07]);
    }

    #[test]
    fn fixstr_and_str8() {
        assert_eq!(enc(&OwnedValue::Str(String::from("v"))), [0xa1, b'v']);
        let long = String::from_utf8(vec![b'x'; 40]).expect("ascii");
        let bytes = enc(&OwnedValue::Str(long));
        assert_eq!(bytes.first().copied(), Some(0xd9));
        assert_eq!(bytes.get(1).copied(), Some(40));
    }

    #[test]
    fn bin_widths() {
        let bytes = enc(&OwnedValue::Bin(vec![1, 2, 3]));
        assert_eq!(bytes, [0xc4, 0x03, 1, 2, 3]);
    }

    #[test]
    fn array_and_map_headers_take_the_shortest_form() {
        // The format's headers: fixarray `0x90 | n` and fixmap `0x80 | n` for up to
        // 15 items, then array 16 (`0xdc`) and map 16 (`0xde`) with a big-endian
        // count, and past 65535 items array 32 (`0xdd`) and map 32 (`0xdf`).
        let array = |n: usize| enc(&OwnedValue::Array(vec![OwnedValue::Nil; n]));
        assert_eq!(array(0), [0x90]);
        assert_eq!(array(2), [0x92, 0xc0, 0xc0]);
        assert_eq!(array(15).first().copied(), Some(0x9f));
        assert_eq!(array(15).len(), 16);
        assert_eq!(array(16).get(..3), Some(&[0xdc, 0x00, 0x10][..]));
        assert_eq!(array(16).len(), 19);
        assert_eq!(array(65535).get(..3), Some(&[0xdc, 0xff, 0xff][..]));
        assert_eq!(
            array(65536).get(..5),
            Some(&[0xdd, 0x00, 0x01, 0x00, 0x00][..])
        );
        assert_eq!(array(65536).len(), 5 + 65536);
        let map = |n: usize| {
            enc(&OwnedValue::Map(vec![
                OwnedValue::entry(
                    "k",
                    OwnedValue::Nil
                );
                n
            ]))
        };
        assert_eq!(map(1), [0x81, 0xa1, b'k', 0xc0]);
        assert_eq!(map(15).first().copied(), Some(0x8f));
        assert_eq!(map(16).get(..3), Some(&[0xde, 0x00, 0x10][..]));
        assert_eq!(
            map(65536).get(..5),
            Some(&[0xdf, 0x00, 0x01, 0x00, 0x00][..])
        );
    }

    #[test]
    fn nested_map_array_roundtrips_through_decode() {
        // { "encoding": [ {"kind": "ByteArray", "type": 3} ], "data": <bin> }
        let tree = OwnedValue::Map(vec![
            OwnedValue::entry(
                "encoding",
                OwnedValue::Array(vec![OwnedValue::Map(vec![
                    OwnedValue::entry("kind", OwnedValue::Str(String::from("ByteArray"))),
                    OwnedValue::entry("type", OwnedValue::UInt(3)),
                ])]),
            ),
            OwnedValue::entry("data", OwnedValue::Bin(vec![9, 8, 7, 6])),
        ]);
        let bytes = enc(&tree);
        let decoded = decode(&bytes).expect("decode");
        assert_eq!(
            decoded
                .get("encoding")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|m| m.get("kind"))
                .and_then(Value::as_str),
            Some("ByteArray")
        );
        assert_eq!(
            decoded
                .get("encoding")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|m| m.get("type"))
                .and_then(Value::as_u64),
            Some(3)
        );
        assert_eq!(
            decoded.get("data").and_then(Value::as_bytes),
            Some(&[9u8, 8, 7, 6][..])
        );
    }

    #[test]
    fn floats_and_scalars_roundtrip() {
        assert_eq!(decode(&enc(&OwnedValue::Nil)).unwrap(), Value::Nil);
        assert_eq!(
            decode(&enc(&OwnedValue::Bool(true))).unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            decode(&enc(&OwnedValue::F32(1.5))).unwrap(),
            Value::F32(1.5)
        );
        assert_eq!(
            decode(&enc(&OwnedValue::F64(-2.25))).unwrap(),
            Value::F64(-2.25)
        );
    }
}
