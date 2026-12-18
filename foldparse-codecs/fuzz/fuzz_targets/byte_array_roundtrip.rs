// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz: ByteArray `encode(decode(bytes)) = bytes` (bit-exact) over
//! arbitrary buffers and every fixed-width type, including `F32`/`F64` (NaN bit
//! patterns survive `to/from_le_bytes`). Coverage-guided sibling of
//! `prop_byte_array_byte_roundtrip`. `decode` only succeeds when the length is a
//! whole number of elements, so the `if let Ok` handles alignment; the oracle is
//! the byte-level roundtrip identity.
#![no_main]

use foldparse_codecs::{DataType, codecs::byte_array};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (Vec<u8>, u8)| {
    let (bytes, sel) = input;
    let dt = match sel % 8 {
        0 => DataType::I8,
        1 => DataType::U8,
        2 => DataType::I16,
        3 => DataType::U16,
        4 => DataType::I32,
        5 => DataType::U32,
        6 => DataType::F32,
        _ => DataType::F64,
    };
    if let Ok(col) = byte_array::decode(&bytes, dt) {
        assert_eq!(
            byte_array::encode(&col),
            Ok(bytes),
            "byte_array byte-roundtrip"
        );
    }
});
