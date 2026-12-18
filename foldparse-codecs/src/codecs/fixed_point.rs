// SPDX-License-Identifier: BSD-3-Clause
//! FixedPoint codec: decode `i32` integers to floats by dividing by a scale
//! factor. **Lossy** — round-trip is not bit-identical (coordinates at
//! `factor = 1000` have error <= 5e-4 A).
//!
//! Only the integer sub-operation is provable (Lean); the float division step is
//! tested, never proved.

use crate::codecs::narrow_f64_to_f32;
use crate::error::CodecError;
use crate::types::{Column, FloatType};

/// Decode `i32` values into floats: `out[i] = v / factor`, the correctly rounded
/// quotient. `12345` at factor `1000` is the `f64` that the text `12.345` parses
/// to. A `Float32` column holds that `f64` narrowed.
///
/// # Errors
/// [`CodecError::WrongInputType`] (input not `i32`) or
/// [`CodecError::NonFiniteFactor`] (`factor` not finite, not strictly positive,
/// or so small that `i32::MIN / factor` is not finite in the output type).
pub fn decode(input: &Column, factor: f64, src_type: FloatType) -> Result<Column, CodecError> {
    let ints = input.as_i32().ok_or(CodecError::WrongInputType)?;
    if !factor.is_finite() || factor <= 0.0 {
        return Err(CodecError::NonFiniteFactor);
    }
    // `i32::MIN` is the input of largest magnitude and rounding keeps order, so if
    // its quotient is finite in the output type every output is: the decode yields
    // only finite values or this error.
    let extreme = f64::from(i32::MIN) / factor;
    let finite = match src_type {
        FloatType::F64 => extreme.is_finite(),
        FloatType::F32 => narrow_f64_to_f32(extreme).is_finite(),
    };
    if !finite {
        return Err(CodecError::NonFiniteFactor);
    }
    Ok(match src_type {
        // i32 -> f64 is exact, so the division rounds once.
        FloatType::F64 => Column::F64(ints.iter().map(|&v| f64::from(v) / factor).collect()),
        FloatType::F32 => Column::F32(
            ints.iter()
                .map(|&v| narrow_f64_to_f32(f64::from(v) / factor))
                .collect(),
        ),
    })
}

/// The integer core of the FixedPoint **encode** overflow guard — the i32-range
/// check the format does not make for the encoder (a silent overflow there is an exploit primitive, not a
/// value to trust). Given an integer scale `factor` and an integer value `v`,
/// return the scaled product `factor * v` narrowed to `i32`, or `None` when the
/// product does not fit `i32` (including when `factor * v` itself overflows
/// `i64`).
///
/// Pure integer — a checked `i64` multiply plus an explicit range check, with no
/// float anywhere. The float rounding that produces the integer inputs belongs to
/// FixedPoint *encode*, which is not written; this
/// sub-operation is **proved** full-domain in Lean
/// (`lean/Foldparse/FixedPointSpec.lean`, `#print axioms` clean), for
/// FixedPoint (`factor·v ∈ [i32::MIN, i32::MAX]`). The full-domain Lean proof subsumes a
/// bounded Kani no-panic harness, so none is added for this leaf.
///
/// Crate-private: nothing calls it until FixedPoint encode is written; it is kept
/// for the Lean proof and the tests.
#[must_use]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "kept for the Lean proof until FixedPoint encode calls it"
    )
)]
pub(crate) fn checked_scale_i32(factor: i64, v: i64) -> Option<i32> {
    let scaled = factor.checked_mul(v)?;
    if scaled < i64::from(i32::MIN) || scaled > i64::from(i32::MAX) {
        return None;
    }
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "range-checked directly above: scaled ∈ [i32::MIN, i32::MAX], the \
                  narrowing cast is exact"
    )]
    Some(scaled as i32)
}

// NOTE: FixedPoint *encode* (`round(f * factor) -> i32`, ties toward +inf, with an
// i32 overflow check, since the format does not bound `f * factor`) is a writer-side
// operation, not written. It needs round-half-up, which is `std`-only on `f64`
// (`floor`). The decode path above is float-free of `std` (uses only the
// core `is_finite` guard), keeping the crate `no_std`. The integer overflow
// guard that encode will call is already here as `checked_scale_i32` (Lean-proved).
