// SPDX-License-Identifier: BSD-3-Clause
//! Fuzz of the FixedPoint float decode path over adversarial factor + type, driving
//! `fixed_point::decode` directly so its float branches — NonFiniteFactor (factor
//! <= 0, non-finite, or too small for the output type) — are hit independently of
//! the msgpack layer, not only via the deep bcif path from two bootstrap seeds. No
//! panic, and a decode that succeeds holds only finite values.
#![no_main]

use foldparse_codecs::{CodecError, Column, FloatType, codecs::fixed_point};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (Vec<i32>, f64, bool)| {
    let (ints, factor, is_f32) = input;
    let src_type = if is_f32 {
        FloatType::F32
    } else {
        FloatType::F64
    };
    let decoded: Result<Column, CodecError> =
        fixed_point::decode(&Column::I32(ints), factor, src_type);
    if let Ok(column) = decoded {
        let finite = match column {
            Column::F64(v) => v.iter().all(|x| x.is_finite()),
            Column::F32(v) => v.iter().all(|x| x.is_finite()),
            _ => false,
        };
        assert!(
            finite,
            "factor {factor:e} gave a value that is not a finite float"
        );
    }
});
