// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the full attacker path: raw bytes -> MessagePack `Value` ->
//! BinaryCIF `EncodedData` descriptor parse -> reverse-chain decode. The product
//! contract is "never panic on adversarial input"; libfuzzer plus the
//! overflow-checked profile turn any panic / OOB / arithmetic overflow into a
//! reproducible crash.
#![no_main]

use foldparse_codecs::{CodecError, Column, decode_encoded_data};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(value) = foldparse_msgpack::decode(data) {
        // A limit inputs can reach, so the length checks are fuzzed too.
        let _decoded: Result<Column, CodecError> = decode_encoded_data(&value, 1 << 16);
    }
});
