// SPDX-License-Identifier: BSD-3-Clause
//! Delta codec: reconstruct an integer array from an origin and consecutive
//! differences.
//!
//! The accumulation **wraps** (`wrapping_add`) in the width of the input column.
//! Delta accepts signed integer types only.

use crate::error::CodecError;
use crate::types::Column;
use alloc::vec::Vec;

/// Decode a signed-integer Delta column. `origin` carries the original first
/// value; the input's first difference is `0` by encoder convention, so
/// `out[0] = origin + diffs[0]`.
///
/// The input variant selects the width: `I8`/`I16`/`I32`. `origin` is truncated
/// to that width (two's complement) to match the reference's typed-array store.
///
/// # Errors
/// [`CodecError::WrongInputType`] if the input is an unsigned or non-integer
/// column (Delta is signed-int only).
pub fn decode(input: &Column, origin: i32) -> Result<Column, CodecError> {
    Ok(match input {
        Column::I8(diffs) => Column::I8(accumulate_i8(diffs, origin)),
        Column::I16(diffs) => Column::I16(accumulate_i16(diffs, origin)),
        Column::I32(diffs) => Column::I32(accumulate_i32(diffs, origin)),
        _ => return Err(CodecError::WrongInputType),
    })
}

fn accumulate_i32(diffs: &[i32], origin: i32) -> Vec<i32> {
    let mut out = Vec::with_capacity(diffs.len());
    let mut acc = origin;
    for &d in diffs {
        acc = acc.wrapping_add(d);
        out.push(acc);
    }
    out
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "origin is truncated to the column width (two's complement), matching \
              the reference's narrow typed-array store"
)]
fn accumulate_i8(diffs: &[i8], origin: i32) -> Vec<i8> {
    let mut out = Vec::with_capacity(diffs.len());
    let mut acc = origin as i8;
    for &d in diffs {
        acc = acc.wrapping_add(d);
        out.push(acc);
    }
    out
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "origin is truncated to the column width (two's complement), matching \
              the reference's narrow typed-array store"
)]
fn accumulate_i16(diffs: &[i16], origin: i32) -> Vec<i16> {
    let mut out = Vec::with_capacity(diffs.len());
    let mut acc = origin as i16;
    for &d in diffs {
        acc = acc.wrapping_add(d);
        out.push(acc);
    }
    out
}

/// Encode an `i32` array to `(origin, differences)`. The first difference is
/// always `0` (the origin carries the first value); the inverse of [`decode`]
/// for `srcType == I32`.
#[must_use]
pub fn encode_i32(values: &[i32]) -> (i32, Vec<i32>) {
    let Some(&first) = values.first() else {
        return (0, Vec::new());
    };
    let mut diffs = Vec::with_capacity(values.len());
    diffs.push(0);
    let mut prev = first;
    for &v in values.iter().skip(1) {
        diffs.push(v.wrapping_sub(prev));
        prev = v;
    }
    (first, diffs)
}
