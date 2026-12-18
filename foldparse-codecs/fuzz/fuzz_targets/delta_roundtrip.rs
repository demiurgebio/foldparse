// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz: Delta `decode ∘ encode = id` over arbitrary `i32` arrays —
//! the coverage-guided, unbounded sibling of the `prop_delta_roundtrip_i32`
//! proptest. The oracle is the roundtrip identity itself (Delta is the proved
//! core); any divergence is a codec bug. Minimize with `cargo fuzz tmin`.
#![no_main]

use foldparse_codecs::{Column, codecs::delta};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|values: Vec<i32>| {
    let (origin, diffs) = delta::encode_i32(&values);
    assert_eq!(
        delta::decode(&Column::I32(diffs), origin),
        Ok(Column::I32(values)),
        "delta decode∘encode ≠ id"
    );
});
