// SPDX-License-Identifier: BSD-3-Clause
//! IntegerPacking codec: reconstruct `i32` values from a packed narrow stream
//! using sentinel-value chaining.
//!
//! This is the prime no-panic target. The sentinel-accumulation loop bound-checks
//! `i < n` on every advance (the format does not guarantee a sentinel run ends in
//! a residual, and one that does not would read out of bounds), sums the running
//! value with checked arithmetic (`ValueOverflow`), bound-checks the output
//! against `srcSize`, and returns
//! `Result`, never panics. Verifier property: decode either errors or yields
//! exactly `srcSize` `i32` values and consumes exactly `n` cells of `stream`.
//!
//! Decode's control flow (the `?`/sentinel loop) is not Aeneas-extractable, so
//! decode stays Kani-tier with a *trusted* Lean spec; the Lean full-domain proof
//! covers the *encode* roundtrip (`encode_stream_roundtrip_spec`), not decode.

use crate::error::CodecError;
use crate::types::Column;
use alloc::vec::Vec;

/// Decode a packed narrow [`Column`] (`I8`/`U8`/`I16`/`U16`) into [`Column::I32`].
///
/// The input variant must match `byteCount`/`isUnsigned`: 1-byte signed → `I8`,
/// 1-byte unsigned → `U8`, 2-byte signed → `I16`, 2-byte unsigned → `U16`.
///
/// # Errors
/// [`CodecError::InvalidByteCount`], [`CodecError::WrongInputType`],
/// [`CodecError::SentinelWithoutResidual`], [`CodecError::OutputOverrun`],
/// [`CodecError::SrcSizeMismatch`], or [`CodecError::ValueOverflow`].
pub fn decode(
    input: &Column,
    byte_count: u8,
    is_unsigned: bool,
    src_size: usize,
) -> Result<Column, CodecError> {
    let (upper, lower) = sentinel_limits(byte_count, is_unsigned)?;
    // Widen the packed narrow elements to i32 (lossless), checking the variant
    // matches the declared packing.
    let widened: Vec<i32> = match (input, byte_count, is_unsigned) {
        (Column::I8(v), 1, false) => v.iter().map(|&x| i32::from(x)).collect(),
        (Column::U8(v), 1, true) => v.iter().map(|&x| i32::from(x)).collect(),
        (Column::I16(v), 2, false) => v.iter().map(|&x| i32::from(x)).collect(),
        (Column::U16(v), 2, true) => v.iter().map(|&x| i32::from(x)).collect(),
        _ => return Err(CodecError::WrongInputType),
    };
    Ok(Column::I32(decode_stream(
        &widened, upper, lower, src_size,
    )?))
}

/// The sentinel-accumulation core over a widened `i32` stream, for [`decode`],
/// the proof harnesses and the KATs.
pub(crate) fn decode_stream(
    stream: &[i32],
    upper: i32,
    lower: Option<i32>,
    src_size: usize,
) -> Result<Vec<i32>, CodecError> {
    let n = stream.len();
    // Fast path: no packing occurred — every element is a bare residual, so the
    // stream is already its own decoding. Guard
    // on the ABSENCE of sentinels, not on `n == src_size` alone: length equality is
    // necessary but not sufficient for "unpacked" — a malformed sentinel-bearing
    // stream can coincidentally have `n == src_size`, and returning it verbatim
    // would bypass the `SrcSizeMismatch` check the accumulation loop enforces,
    // emitting plausible-but-wrong values instead of rejecting the input.
    if n == src_size && !stream.iter().any(|&t| t == upper || Some(t) == lower) {
        return Ok(stream.to_vec());
    }
    let mut out = Vec::with_capacity(core::cmp::min(src_size, n));
    let mut i = 0usize;
    while i < n {
        let mut value: i32 = 0;
        // i < n holds by the loop condition, so this read is in bounds.
        let mut t = stream
            .get(i)
            .copied()
            .ok_or(CodecError::SentinelWithoutResidual)?;
        while t == upper || Some(t) == lower {
            value = value.checked_add(t).ok_or(CodecError::ValueOverflow)?;
            // `i < n`, so `i + 1 <= n` never saturates.
            i = i.saturating_add(1);
            // The format does not bound a sentinel run: one that hits the end with no
            // residual is malformed input, not an out-of-bounds read.
            t = stream
                .get(i)
                .copied()
                .ok_or(CodecError::SentinelWithoutResidual)?;
        }
        value = value.checked_add(t).ok_or(CodecError::ValueOverflow)?;
        if out.len() >= src_size {
            return Err(CodecError::OutputOverrun);
        }
        out.push(value);
        i = i.saturating_add(1);
    }
    if out.len() != src_size {
        return Err(CodecError::SrcSizeMismatch {
            expected: src_size,
            actual: out.len(),
        });
    }
    Ok(out)
}

/// Encode `i32` values as a packed column of `byte_count` bytes per cell: the
/// inverse of [`decode`], whose input variant (`I8`/`U8`/`I16`/`U16`) it returns.
/// A value takes `|value| / sentinel + 1` cells.
///
/// # Errors
/// [`CodecError::InvalidByteCount`] if `byte_count` is not 1 or 2, or
/// [`CodecError::ValueOutOfRange`] for a negative value under unsigned packing.
pub fn encode(values: &[i32], byte_count: u8, is_unsigned: bool) -> Result<Column, CodecError> {
    let (upper, lower) = sentinel_limits(byte_count, is_unsigned)?;
    if is_unsigned && values.iter().any(|&v| v < 0) {
        return Err(CodecError::ValueOutOfRange);
    }
    let stream = encode_stream(values, upper, lower);
    // Every cell lies in `[lower, upper]`, so each conversion succeeds.
    Ok(match (byte_count, is_unsigned) {
        (1, false) => Column::I8(narrow(&stream)?),
        (1, true) => Column::U8(narrow(&stream)?),
        (2, false) => Column::I16(narrow(&stream)?),
        _ => Column::U16(narrow(&stream)?),
    })
}

/// Convert each stream cell to the packed type `T`.
fn narrow<T: TryFrom<i32>>(stream: &[i32]) -> Result<Vec<T>, CodecError> {
    stream
        .iter()
        .map(|&x| T::try_from(x).map_err(|_too_wide| CodecError::ValueOutOfRange))
        .collect()
}

/// Encode `i32` values to the sentinel `i32` stream, the core of [`encode`] and
/// the body the Lean round-trip proof is extracted from.
///
/// `upper` and `lower` must be sentinels from [`sentinel_limits`]: with
/// `upper <= 0`, or `lower = Some(l)` for `l >= 0`, the loop may never end.
#[must_use]
pub(crate) fn encode_stream(values: &[i32], upper: i32, lower: Option<i32>) -> Vec<i32> {
    let mut out = Vec::new();
    for &orig in values {
        let mut v = orig;
        if v >= 0 {
            // v >= upper ⇒ v - upper >= 0, so wrapping_sub never actually wraps.
            while v >= upper {
                out.push(upper);
                v = v.wrapping_sub(upper);
            }
        } else if let Some(low) = lower {
            // v <= low (< 0) ⇒ v - low <= 0, so wrapping_sub never actually wraps.
            while v <= low {
                out.push(low);
                v = v.wrapping_sub(low);
            }
        }
        out.push(v);
    }
    out
}

/// Sentinel limits `(upper, lower)` for a `(byteCount, isUnsigned)` packing — the
/// values that trigger the accumulation loop. `lower` is `None` for unsigned
/// packing (no negative sentinel).
///
/// # Errors
/// [`CodecError::InvalidByteCount`] if `byte_count` is not 1 or 2.
pub(crate) fn sentinel_limits(
    byte_count: u8,
    is_unsigned: bool,
) -> Result<(i32, Option<i32>), CodecError> {
    match (byte_count, is_unsigned) {
        (1, false) => Ok((127, Some(-128))),
        (1, true) => Ok((255, None)),
        (2, false) => Ok((32767, Some(-32768))),
        (2, true) => Ok((65535, None)),
        (b, _) => Err(CodecError::InvalidByteCount(b)),
    }
}
