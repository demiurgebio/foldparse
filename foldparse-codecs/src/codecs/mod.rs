// SPDX-License-Identifier: BSD-3-Clause
//! The seven BinaryCIF codecs.
//!
//! Each module exposes a `decode` over the typed [`Column`](crate::Column)
//! intermediate (ByteArray takes raw bytes, the entry point of every chain). Built
//! clean-room from the spec, with behaviour pinned by the differential against the
//! reference decoder — never a copy of another implementation's source.

pub mod byte_array;
pub mod delta;
pub mod fixed_point;
pub mod integer_packing;
pub mod interval_quantization;
pub mod run_length;
pub mod string_array;

/// Narrow an `f64` computation to a codec's declared `f32` output.
///
/// **Lossy by design** and shared by FixedPoint and IntervalQuantization, which
/// compute in `f64` and narrow to `f32` when the descriptor's `srcType` is 32.
/// This is the tested-tier float edge — never proved.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the codec's declared output type is f32; narrowing the f64 \
              computation to that f32 output is intended and lossy by design"
)]
pub(crate) fn narrow_f64_to_f32(x: f64) -> f32 {
    x as f32
}
