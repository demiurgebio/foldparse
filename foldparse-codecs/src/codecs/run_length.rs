// SPDX-License-Identifier: BSD-3-Clause
//! RunLength codec: expand `(value, count)` `i32` pairs back to the repeated
//! array.
//!
//! Decode is two-pass: pass one validates each `count > 0`, sums them with
//! `checked_add`, and requires `Σcount == srcSize` (the format does not tie the
//! two, and an over-count would write out of bounds) plus a decompression-
//! bomb cap; pass two expands. This guarantees the expansion is bounded before a
//! single byte is written.

use crate::error::CodecError;
use crate::types::{Column, DataType};
use alloc::vec::Vec;

/// Backstop against a decompression bomb: a `(value, huge_count)` pair with a
/// matching `srcSize` is structurally valid but would expand to gigabytes.
/// RunLength expands repetitive runs (residue/operator/secondary-structure
/// columns — never the big coordinate arrays, which take Delta+IntegerPacking),
/// so real columns sit far below `2^26` entries (256 MiB as `i32`). Capping a
/// single decode there keeps it well above any real column while bounding the
/// allocation, so a corpus sweep across many parallel test threads cannot sum
/// individual decodes into a machine-wide OOM (the old
/// `2^30`/4 GiB ceiling × the default 32 test threads did this). `pub(crate)` so the
/// boundary test pins itself to the cap instead of hard-coding the value.
pub(crate) const MAX_DECODED_LEN: usize = 1 << 26;

/// Decode RunLength `i32` pairs into a typed [`Column`] of `src_type`.
///
/// # Errors
/// [`CodecError::WrongInputType`] (input not `i32`), [`CodecError::MisalignedLength`]
/// (an odd number of cells), [`CodecError::NonPositiveCount`], [`CodecError::SrcSizeMismatch`]
/// (`Σcount != srcSize`), [`CodecError::SrcSizeTooLarge`] (`srcSize` over the bomb cap),
/// or [`CodecError::ValueOverflow`] (count sum overflow).
pub fn decode(input: &Column, src_type: DataType, src_size: usize) -> Result<Column, CodecError> {
    let pairs = input.as_i32().ok_or(CodecError::WrongInputType)?;
    if pairs.len().checked_rem(2) != Some(0) {
        return Err(CodecError::MisalignedLength);
    }
    if src_size > MAX_DECODED_LEN {
        return Err(CodecError::SrcSizeTooLarge {
            src_size,
            max: MAX_DECODED_LEN,
        });
    }

    // Pass one: validate each count (> 0, fits usize), sum with overflow check
    // and the structural Σcount == srcSize invariant, collecting the validated
    // (value, count) runs so each count is converted to usize exactly once.
    let mut runs: Vec<(i32, usize)> = Vec::new();
    let mut sum: usize = 0;
    for pair in pairs.chunks_exact(2) {
        let (value, count) = match pair {
            [v, c] => (*v, *c),
            _ => return Err(CodecError::MisalignedLength),
        };
        let count = usize::try_from(count).map_err(|_negative| CodecError::NonPositiveCount)?;
        if count == 0 {
            return Err(CodecError::NonPositiveCount);
        }
        sum = sum.checked_add(count).ok_or(CodecError::ValueOverflow)?;
        runs.push((value, count));
    }
    if sum != src_size {
        return Err(CodecError::SrcSizeMismatch {
            expected: src_size,
            actual: sum,
        });
    }

    // Pass two: expand the validated runs, then narrow to src_type. `sum` now
    // equals `srcSize` and is under the bomb cap, so the allocation is bounded.
    let expanded = expand_runs(&runs, sum);
    narrow_to(expanded, src_type)
}

/// Expand validated `(value, count)` runs into the repeated `i32` array — the
/// pure-integer core of RunLength decode's pass two. `total` is the (already
/// validated) `Σcount`, used only to pre-size the output.
///
/// Total — no fallible operation, no early return — so this is Aeneas-extractable
/// and **proved** full-domain in Lean (`lean/Foldparse/RunLengthSpec.lean`,
/// `#print axioms` clean): the output length equals `Σcount`. Combined with
/// [`decode`]'s pass-one check that `Σcount == srcSize`, that is the
/// "decode produces exactly `srcSize` values" guarantee: an over-count cannot
/// write past the output here.
/// **Not public API.** `total` is used unvalidated as the `Vec::with_capacity`
/// argument, so an external caller passing a large value would abort the process on
/// capacity overflow. No file can reach that — the only caller passes the `Σcount`
/// already validated against `srcSize` and bounded by [`MAX_DECODED_LEN`] — but a
/// `pub` function whose safety depends on the caller knowing an unstated invariant
/// is a footgun, and this one is cheap to close before 0.1.0 freezes the surface.
///
/// The body is deliberately unchanged: it is Aeneas-extracted into
/// `lean/Foldparse/Funs.lean`, so editing it would invalidate the extraction.
/// Visibility is not part of the extracted term.
#[must_use]
pub(crate) fn expand_runs(runs: &[(i32, usize)], total: usize) -> Vec<i32> {
    let mut out = Vec::with_capacity(total);
    for &(value, count) in runs {
        for _ in 0..count {
            out.push(value);
        }
    }
    out
}

/// Narrow an expanded `i32` array to the column's `src_type`. Narrowing
/// truncates in two's complement, matching the reference's typed-array
/// assignment — deterministic, not UB.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "RunLength srcType narrowing is defined as two's-complement \
              truncation, matching the reference typed-array assignment; \
              the proved-tier path uses srcType=I32 (no narrowing)"
)]
fn narrow_to(expanded: Vec<i32>, src_type: DataType) -> Result<Column, CodecError> {
    Ok(match src_type {
        DataType::I32 => Column::I32(expanded),
        DataType::I8 => Column::I8(expanded.iter().map(|&x| x as i8).collect()),
        DataType::I16 => Column::I16(expanded.iter().map(|&x| x as i16).collect()),
        DataType::U8 => Column::U8(expanded.iter().map(|&x| x as u8).collect()),
        DataType::U16 => Column::U16(expanded.iter().map(|&x| x as u16).collect()),
        DataType::U32 => Column::U32(expanded.iter().map(|&x| x as u32).collect()),
        // RunLength produces integers only; report the real rejected tag (32/33).
        DataType::F32 => return Err(CodecError::InvalidSrcType(32)),
        DataType::F64 => return Err(CodecError::InvalidSrcType(33)),
    })
}

/// Encode an `i32` array to RunLength `(value, count)` pairs (the inverse of
/// [`decode`] for `srcType == I32`).
///
/// # Errors
/// [`CodecError::ValueOutOfRange`] if a single run is longer than `i32::MAX`.
pub fn encode_i32(values: &[i32]) -> Result<Vec<i32>, CodecError> {
    let mut out = Vec::new();
    let mut iter = values.iter().copied();
    let Some(mut current) = iter.next() else {
        return Ok(out);
    };
    let mut count: i32 = 1;
    for v in iter {
        if v == current {
            count = count.checked_add(1).ok_or(CodecError::ValueOutOfRange)?;
        } else {
            out.push(current);
            out.push(count);
            current = v;
            count = 1;
        }
    }
    out.push(current);
    out.push(count);
    Ok(out)
}
