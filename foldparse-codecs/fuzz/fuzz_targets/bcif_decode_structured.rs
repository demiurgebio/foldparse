// SPDX-License-Identifier: BSD-3-Clause
//! Structure-aware fuzz of the BinaryCIF decode chain: build a VALID `EncodedData`
//! descriptor from a typed `Arbitrary` AST, serialize it with foldParse's OWN
//! MessagePack writer, and decode it.
//!
//! Why this complements `bcif_decode`: that target mutates raw bytes, so the
//! mutator must keep both the msgpack framing AND the descriptor grammar intact
//! to reach deep codec logic — erosion-prone for the branchy float-codec
//! parameter space (FixedPoint factor, IntervalQuantization min/max/numSteps)
//! that no real `.bcif` contains. Here the descriptor is valid by construction,
//! so the fuzzer spends its budget on codec PARAMETERS and payload instead of on
//! re-deriving a well-formed envelope. Keep `bcif_decode` for the msgpack-reader
//! and descriptor-parse error surface — the two are complementary, not redundant.
//!
//! Zero new dependencies: the descriptor is emitted through
//! `foldparse_msgpack::encode`, never an external serializer.
#![no_main]

use arbitrary::Arbitrary;
use foldparse_codecs::{CodecError, Column, decode_encoded_data};
use foldparse_msgpack::{OwnedValue, encode};
use libfuzzer_sys::fuzz_target;

/// One encode step, mirroring the BinaryCIF descriptor grammar. Tag fields stay
/// `u8`/`u32` rather than typed enums so invalid tags (and the guards that reject
/// them) are in the fuzzable domain.
#[derive(Arbitrary, Debug)]
enum Step {
    ByteArray {
        ty: u8,
    },
    Delta {
        origin: i32,
        src_type: u8,
    },
    RunLength {
        src_type: u8,
        src_size: u32,
    },
    IntegerPacking {
        byte_count: u8,
        src_size: u32,
        is_unsigned: bool,
    },
    FixedPoint {
        factor: f64,
        src_type: u8,
    },
    IntervalQuantization {
        min: f64,
        max: f64,
        num_steps: u32,
        src_type: u8,
    },
}

impl Step {
    fn to_value(&self) -> OwnedValue {
        match *self {
            Step::ByteArray { ty } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("ByteArray"))),
                OwnedValue::entry("type", OwnedValue::UInt(u64::from(ty))),
            ]),
            Step::Delta { origin, src_type } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("Delta"))),
                OwnedValue::entry("origin", OwnedValue::Int(i64::from(origin))),
                OwnedValue::entry("srcType", OwnedValue::UInt(u64::from(src_type))),
            ]),
            Step::RunLength { src_type, src_size } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("RunLength"))),
                OwnedValue::entry("srcType", OwnedValue::UInt(u64::from(src_type))),
                OwnedValue::entry("srcSize", OwnedValue::UInt(u64::from(src_size))),
            ]),
            Step::IntegerPacking {
                byte_count,
                src_size,
                is_unsigned,
            } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("IntegerPacking"))),
                OwnedValue::entry("byteCount", OwnedValue::UInt(u64::from(byte_count))),
                OwnedValue::entry("srcSize", OwnedValue::UInt(u64::from(src_size))),
                OwnedValue::entry("isUnsigned", OwnedValue::Bool(is_unsigned)),
            ]),
            Step::FixedPoint { factor, src_type } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("FixedPoint"))),
                OwnedValue::entry("factor", OwnedValue::F64(factor)),
                OwnedValue::entry("srcType", OwnedValue::UInt(u64::from(src_type))),
            ]),
            Step::IntervalQuantization {
                min,
                max,
                num_steps,
                src_type,
            } => OwnedValue::Map(vec![
                OwnedValue::entry(
                    "kind",
                    OwnedValue::Str(String::from("IntervalQuantization")),
                ),
                OwnedValue::entry("min", OwnedValue::F64(min)),
                OwnedValue::entry("max", OwnedValue::F64(max)),
                OwnedValue::entry("numSteps", OwnedValue::UInt(u64::from(num_steps))),
                OwnedValue::entry("srcType", OwnedValue::UInt(u64::from(src_type))),
            ]),
        }
    }
}

#[derive(Arbitrary, Debug)]
struct Input {
    chain: Vec<Step>,
    data: Vec<u8>,
}

fuzz_target!(|input: Input| {
    let encoding = OwnedValue::Array(input.chain.iter().map(Step::to_value).collect());
    let descriptor = OwnedValue::Map(vec![
        OwnedValue::entry("encoding", encoding),
        OwnedValue::entry("data", OwnedValue::Bin(input.data)),
    ]);
    // Serialize with foldParse's own writer, then drive the real decode path.
    if let Ok(bytes) = encode(&descriptor)
        && let Ok(value) = foldparse_msgpack::decode(&bytes)
    {
        // A limit inputs can reach, so the length checks are fuzzed too.
        let _decoded: Result<Column, CodecError> = decode_encoded_data(&value, 1 << 16);
    }
});
