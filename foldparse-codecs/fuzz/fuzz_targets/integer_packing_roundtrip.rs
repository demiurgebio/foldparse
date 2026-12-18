// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz: IntegerPacking `decode ∘ encode = id` across the full
//! `(byteCount, isUnsigned)` matrix, through the public `encode` and `decode`.
//! Coverage-guided sibling of `prop_integer_packing_roundtrip`. Values are
//! clamped to a few sentinel hops so the encoded stream stays small
//! (correctness, not stream-length stress).
#![no_main]

use foldparse_codecs::{Column, codecs::integer_packing};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (Vec<i32>, u8)| {
    let (mut values, sel) = input;
    // The positive sentinel of each packing.
    let (byte_count, is_unsigned, upper) = match sel % 4 {
        0 => (1u8, false, 127),
        1 => (1, true, 255),
        2 => (2, false, 32767),
        _ => (2, true, 65535),
    };
    // Clamp to ≤ ~3 sentinel hops per value (and non-negative when unsigned).
    let span = 3 * upper + 1;
    for v in &mut values {
        *v = if is_unsigned {
            v.rem_euclid(span)
        } else {
            *v % span
        };
    }
    let back = integer_packing::encode(&values, byte_count, is_unsigned)
        .and_then(|col| integer_packing::decode(&col, byte_count, is_unsigned, values.len()));
    assert_eq!(
        back,
        Ok(Column::I32(values)),
        "integer_packing decode∘encode ≠ id"
    );
});
