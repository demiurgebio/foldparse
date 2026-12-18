// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the FixedPoint codec — bounded no-panic + the
//! non-finite-factor reject.
//!
//! FixedPoint is **lossy and float-output**, so it tops out at the *tested* tier:
//! these prove `decode` never panics and that the `factor` guard the format
//! leaves to the decoder (`factor` not finite or `<= 0`) is enforced. No full-domain/value claim — the
//! float division is tested, never proved (`DESIGN.md` §tested-vs-proved).

use crate::codecs::fixed_point;
use crate::error::CodecError;
use crate::types::{Column, FloatType};

/// `decode` never panics on two arbitrary `i32`s and an arbitrary `f64` factor
/// (F64 output) — proved no-panic, bounded (Kani, 2 elements). The factor guard
/// covers NaN/±inf/≤0; the division and widening can't panic.
#[kani::proof]
#[kani::unwind(3)]
fn fixed_point_decode_no_panic_f64() {
    let input = Column::I32(alloc::vec![kani::any::<i32>(), kani::any::<i32>()]);
    let _decoded: Result<Column, CodecError> =
        fixed_point::decode(&input, kani::any::<f64>(), FloatType::F64);
}

/// Same for F32 output (exercises the `f64 -> f32` narrowing on the value path).
#[kani::proof]
#[kani::unwind(3)]
fn fixed_point_decode_no_panic_f32() {
    let input = Column::I32(alloc::vec![kani::any::<i32>(), kani::any::<i32>()]);
    let _decoded: Result<Column, CodecError> =
        fixed_point::decode(&input, kani::any::<f64>(), FloatType::F32);
}

/// A `factor` that is not finite or not strictly positive is rejected with
/// `NonFiniteFactor` — proved for every such factor (Kani; `factor` symbolic).
/// Without the guard, a non-positive factor would silently yield ±inf/NaN.
#[kani::proof]
#[kani::unwind(2)]
fn fixed_point_rejects_bad_factor() {
    let input = Column::I32(alloc::vec![kani::any::<i32>()]);
    let factor = kani::any::<f64>();
    kani::assume(!factor.is_finite() || factor <= 0.0);
    assert!(
        matches!(
            fixed_point::decode(&input, factor, FloatType::F64),
            Err(CodecError::NonFiniteFactor)
        ),
        "a factor that is not finite and positive must be refused"
    );
}
