// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz: RunLength `decode ∘ encode = id` over arbitrary `i32` arrays.
//! Coverage-guided sibling of `prop_run_length_roundtrip_i32`. `encode_i32` may
//! reject a run longer than `i32::MAX` (`ValueOutOfRange`); on success, decoding
//! the pairs back at `src_size == values.len()` must reproduce the input — which
//! also exercises the `Σcount == srcSize` structural guard on its accepting path.
#![no_main]

use foldparse_codecs::{Column, DataType, codecs::run_length};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|values: Vec<i32>| {
    if let Ok(pairs) = run_length::encode_i32(&values) {
        assert_eq!(
            run_length::decode(&Column::I32(pairs), DataType::I32, values.len()),
            Ok(Column::I32(values)),
            "run_length decode∘encode ≠ id"
        );
    }
});
