// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the IntervalQuantization float codec: adversarial step
//! indices plus arbitrary interval params must always return `Ok`/`Err`, never
//! panic, OOB, or overflow. It is a tested-tier (float, lossy) codec with no
//! roundtrip law and no dedicated real corpus, so this coverage-guided no-panic
//! target — together with the `scripts/fuzz-seeds.py` float bootstraps — is its
//! primary attacker-path evidence. The overflow-checked profile turns any
//! arithmetic overflow into a reproducible crash.
#![no_main]

use foldparse_codecs::{CodecError, Column, FloatType, codecs::interval_quantization};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (Vec<i32>, f64, f64, u32, bool)| {
    let (ints, min, max, num_steps, is_f32) = input;
    let src_type = if is_f32 {
        FloatType::F32
    } else {
        FloatType::F64
    };
    let column = Column::I32(ints);
    let _decoded: Result<Column, CodecError> =
        interval_quantization::decode(&column, min, max, num_steps, src_type);
});
