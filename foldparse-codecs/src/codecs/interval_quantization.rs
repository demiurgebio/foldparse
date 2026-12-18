// SPDX-License-Identifier: BSD-3-Clause
//! IntervalQuantization codec: decode `i32` step indices to floats sampled from
//! a closed interval `[min, max]` with `numSteps` evenly-spaced steps.
//!
//! **Lossy** (intentionally, for density-map compression) and float-output, so it
//! tops out at bounded-Kani no-panic + differential — never proved. The prime
//! Kani target is the `numSteps >= 2` guard (decode divides by `numSteps - 1`,
//! and the format does not forbid a smaller value).

use crate::codecs::narrow_f64_to_f32;
use crate::error::CodecError;
use crate::types::{Column, FloatType};
use alloc::vec::Vec;

/// Decode `i32` step indices: `out[i] = min + ((max - min) / (numSteps - 1)) * v`.
///
/// # Errors
/// [`CodecError::WrongInputType`] (input not `i32`), [`CodecError::InvalidNumSteps`]
/// (`numSteps < 2` — the div-by-zero guard), [`CodecError::NonFiniteInterval`]
/// (`min`/`max` not finite, or their span `max - min` overflows to non-finite),
/// or [`CodecError::IndexOutOfRange`] (a step index outside `[0, numSteps - 1]`).
pub fn decode(
    input: &Column,
    min: f64,
    max: f64,
    num_steps: u32,
    src_type: FloatType,
) -> Result<Column, CodecError> {
    let ints = input.as_i32().ok_or(CodecError::WrongInputType)?;
    let steps_minus_one = num_steps
        .checked_sub(1)
        .filter(|&s| s >= 1)
        .ok_or(CodecError::InvalidNumSteps)?;
    if !min.is_finite() || !max.is_finite() {
        return Err(CodecError::NonFiniteInterval);
    }
    let step = (max - min) / f64::from(steps_minus_one);
    // min and max are each finite, but a huge span (e.g. min = -f64::MAX,
    // max = f64::MAX) overflows `max - min` to +inf, making `step` non-finite and
    // every output inf/NaN. Reject it with the same interval error.
    if !step.is_finite() {
        return Err(CodecError::NonFiniteInterval);
    }

    let mut out: Vec<f64> = Vec::with_capacity(ints.len());
    for &v in ints {
        let idx = u32::try_from(v).map_err(|_negative| CodecError::IndexOutOfRange)?;
        if idx >= num_steps {
            return Err(CodecError::IndexOutOfRange);
        }
        out.push(min + step * f64::from(idx));
    }

    Ok(match src_type {
        FloatType::F64 => Column::F64(out),
        FloatType::F32 => Column::F32(out.into_iter().map(narrow_f64_to_f32).collect()),
    })
}
