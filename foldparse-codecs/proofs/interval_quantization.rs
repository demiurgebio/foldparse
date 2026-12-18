// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the IntervalQuantization codec — bounded no-panic + the
//! `numSteps >= 2` div-by-zero guard.
//!
//! Lossy and float-output → *tested* tier. The no-panic harness runs with
//! `--no-overflow-checks` (the float NaN/inf CBMC checks are IEEE value
//! questions, not Rust panics — value semantics are covered by differential);
//! it proves Rust-panic-/memory-safety. The reject harness proves the prime
//! guard: the format does not forbid `numSteps < 2`, which would divide by zero.

use crate::codecs::interval_quantization;
use crate::error::CodecError;
use crate::types::{Column, FloatType};

/// `decode` never panics on two arbitrary `i32` step indices with arbitrary
/// `min`/`max`/`numSteps` (F64) — proved no-panic, bounded (Kani, 2 elements,
/// `numSteps <= 4` to span the `< 2` / valid boundary). Run with
/// `--no-overflow-checks` (see module docs).
#[kani::proof]
#[kani::unwind(3)]
fn interval_quantization_decode_no_panic() {
    let input = Column::I32(alloc::vec![kani::any::<i32>(), kani::any::<i32>()]);
    let num_steps = kani::any::<u32>();
    kani::assume(num_steps <= 4);
    let _decoded: Result<Column, CodecError> = interval_quantization::decode(
        &input,
        kani::any::<f64>(),
        kani::any::<f64>(),
        num_steps,
        FloatType::F64,
    );
}

/// `numSteps < 2` is rejected with `InvalidNumSteps` before any division — proved
/// for every such `numSteps` and any `min`/`max` (Kani). The div-by-(numSteps-1)
/// guard.
#[kani::proof]
#[kani::unwind(2)]
fn interval_quantization_rejects_low_numsteps() {
    let input = Column::I32(alloc::vec![kani::any::<i32>()]);
    let num_steps = kani::any::<u32>();
    kani::assume(num_steps < 2);
    assert!(
        matches!(
            interval_quantization::decode(
                &input,
                kani::any::<f64>(),
                kani::any::<f64>(),
                num_steps,
                FloatType::F64
            ),
            Err(CodecError::InvalidNumSteps)
        ),
        "numSteps below 2 must be refused"
    );
}
