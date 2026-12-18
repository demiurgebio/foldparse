// SPDX-License-Identifier: BSD-3-Clause
//! Integration tests for the encoding-chain dispatch and descriptor parsing
//! (`decode_chain`, `decode_encoded_data`, `Encoding::parse`) — the
//! layer that ties MessagePack `EncodedData` to the codec decoders.
//!
//! These live in `tests/` (a separate std crate) and drive only the public API,
//! so they never touch the in-crate unit tests.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::large_stack_frames,
    clippy::unwrap_used,
    reason = "the fixture builders outside #[test] functions size and unwrap freely; a \
              bad fixture fails the test. The test harness's main holds an entry for \
              each test, on the host stack"
)]

use foldparse_codecs::{
    CodecError, Column, DataType, Encoding, FloatType, decode_chain, decode_encoded_data,
};
use foldparse_msgpack::decode;

fn le_i32(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn le_i8(values: &[i8]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

// ───────────────────────── decode_chain (Encoding structs) ─────────────────

#[test]
fn chain_integer_packing_golden() {
    // [IntegerPacking, ByteArray] over the canonical packed i8 stream.
    let encodings = [
        Encoding::IntegerPacking {
            byte_count: 1,
            is_unsigned: false,
            src_size: 7,
        },
        Encoding::ByteArray {
            data_type: DataType::I8,
        },
    ];
    let data = le_i8(&[1, 0, -3, 42, 127, 1, 27, 127, 4]);
    let got = decode_chain(&encodings, &data, 7).unwrap();
    assert_eq!(got, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
    // The packed stream (9 cells) is longer than the limit; the decoded length counts.
    let r = decode_chain(&encodings, &data, 6);
    assert!(
        matches!(
            r,
            Err(CodecError::TooLong {
                len: 7,
                max_len: 6,
                ..
            })
        ),
        "{r:?}"
    );
}

#[test]
fn chain_run_length_pairs_may_outnumber_rows() {
    // Four runs of one: eight packed pairs decode to four rows.
    let encodings = [
        Encoding::RunLength {
            src_type: DataType::I32,
            src_size: 4,
        },
        Encoding::IntegerPacking {
            byte_count: 1,
            is_unsigned: false,
            src_size: 8,
        },
        Encoding::ByteArray {
            data_type: DataType::I8,
        },
    ];
    let data = le_i8(&[1, 1, 2, 1, 3, 1, 4, 1]);
    assert_eq!(
        decode_chain(&encodings, &data, 4),
        Ok(Column::I32(vec![1, 2, 3, 4]))
    );
    // The limit is a ceiling: four rows also fit a limit of five.
    assert_eq!(
        decode_chain(&encodings, &data, 5),
        Ok(Column::I32(vec![1, 2, 3, 4]))
    );
}

#[test]
fn chain_run_length_src_size_over_limit_is_refused() {
    // One pair (9, 2^26): 8 bytes declaring 2^26 values, refused at the limit.
    let encodings = [
        Encoding::RunLength {
            src_type: DataType::I32,
            src_size: 1 << 26,
        },
        Encoding::ByteArray {
            data_type: DataType::I32,
        },
    ];
    let data = le_i32(&[9, 1 << 26]);
    let r = decode_chain(&encodings, &data, 3);
    assert!(
        matches!(
            r,
            Err(CodecError::TooLong {
                len: 0x0400_0000,
                max_len: 3,
                ..
            })
        ),
        "{r:?}"
    );
    let short = [
        Encoding::RunLength {
            src_type: DataType::I32,
            src_size: 3,
        },
        Encoding::ByteArray {
            data_type: DataType::I32,
        },
    ];
    assert_eq!(
        decode_chain(&short, &le_i32(&[9, 3]), 3),
        Ok(Column::I32(vec![9, 9, 9]))
    );
}

#[test]
fn chain_byte_array_over_limit_is_refused() {
    let encodings = [Encoding::ByteArray {
        data_type: DataType::I32,
    }];
    let r = decode_chain(&encodings, &le_i32(&[1, 2, 3]), 2);
    assert!(
        matches!(
            r,
            Err(CodecError::TooLong {
                len: 3,
                max_len: 2,
                ..
            })
        ),
        "{r:?}"
    );
}

#[test]
fn chain_delta_pack_bytearray() {
    // [Delta, IntegerPacking, ByteArray]: the diffs all fit i8 (IntegerPacking
    // fast path), then Delta reconstructs from origin 5.
    let encodings = [
        Encoding::Delta {
            origin: 5,
            src_type: DataType::I32,
        },
        Encoding::IntegerPacking {
            byte_count: 1,
            is_unsigned: false,
            src_size: 6,
        },
        Encoding::ByteArray {
            data_type: DataType::I8,
        },
    ];
    let data = le_i8(&[0, 2, -1, 3, 0, -4]);
    let got = decode_chain(&encodings, &data, 6).unwrap();
    assert_eq!(got, Column::I32(vec![5, 7, 6, 9, 9, 5]));
}

#[test]
fn chain_fixed_point_bytearray() {
    // [FixedPoint, ByteArray]: i32 [100,250,-75] / 100 -> f32 [1.0,2.5,-0.75].
    let encodings = [
        Encoding::FixedPoint {
            factor: 100.0,
            src_type: FloatType::F32,
        },
        Encoding::ByteArray {
            data_type: DataType::I32,
        },
    ];
    let data = le_i32(&[100, 250, -75]);
    match decode_chain(&encodings, &data, 3).unwrap() {
        Column::F32(v) => {
            let expected = [1.0_f32, 2.5, -0.75];
            assert_eq!(v.len(), expected.len());
            for (g, w) in v.iter().zip(expected) {
                assert!((g - w).abs() <= 1e-6, "got {g}, want {w}");
            }
        }
        other => panic!("expected F32, got {other:?}"),
    }
}

#[test]
fn chain_string_array_full_recursive() {
    // A lone [StringArray] with its offsets and index sub-chains both [ByteArray].
    let offsets_bytes = le_i32(&[0, 2, 5, 6]);
    let index_data = le_i32(&[1, 0, 2, 1, -1]);
    let encoding = Encoding::StringArray {
        string_data: "abcdef",
        offsets: &offsets_bytes,
        offset_encoding: vec![Encoding::ByteArray {
            data_type: DataType::I32,
        }],
        data_encoding: vec![Encoding::ByteArray {
            data_type: DataType::I32,
        }],
    };
    // Five rows: four offsets fit the limit plus one, five indices fit it.
    let r = decode_chain(core::slice::from_ref(&encoding), &index_data, 4);
    assert!(
        matches!(
            r,
            Err(CodecError::TooLong {
                len: 5,
                max_len: 4,
                ..
            })
        ),
        "{r:?}"
    );
    let Column::Strings(sc) = decode_chain(&[encoding], &index_data, 5).unwrap() else {
        panic!("expected a Strings column");
    };
    let got: Vec<&str> = sc.iter().collect();
    assert_eq!(got, vec!["cde", "ab", "f", "cde", ""]);
}

#[test]
fn chain_string_array_offsets_are_bounded() {
    let string_array = |string_data, offsets| Encoding::StringArray {
        string_data,
        offsets,
        offset_encoding: vec![Encoding::ByteArray {
            data_type: DataType::I32,
        }],
        data_encoding: vec![Encoding::ByteArray {
            data_type: DataType::I32,
        }],
    };
    // Three entries for two rows: six bytes hold up to seven distinct strings.
    let offsets = le_i32(&[0, 2, 5, 6]);
    let Column::Strings(sc) =
        decode_chain(&[string_array("abcdef", &offsets)], &le_i32(&[0, 2]), 2).unwrap()
    else {
        panic!("expected a Strings column");
    };
    assert_eq!(sc.iter().collect::<Vec<_>>(), vec!["ab", "f"]);
    // Three empty entries for one row: more than the rows or the bytes allow.
    let empty = le_i32(&[0, 0, 0, 0]);
    let r = decode_chain(&[string_array("", &empty)], &le_i32(&[0]), 1);
    assert!(
        matches!(
            r,
            Err(CodecError::TooLong {
                len: 4,
                max_len: 2,
                ..
            })
        ),
        "{r:?}"
    );
}

/// Small numbers written little-endian, `width` bytes each.
fn le_small(values: &[u8], width: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for &v in values {
        out.push(v);
        out.resize(out.len() + (width - 1), 0);
    }
    out
}

/// The rows of "abcdef" cut at 0, 2, 5, 6 ("ab", "cde", "f") and indexed 1, 0, 2, 1,
/// with the offsets and the indices both stored as `data_type`, `width` bytes each;
/// what the decode returned instead, if not a string column.
fn string_array_rows(data_type: DataType, width: usize) -> Result<Vec<String>, String> {
    let offsets = le_small(&[0, 2, 5, 6], width);
    let encoding = Encoding::StringArray {
        string_data: "abcdef",
        offsets: &offsets,
        offset_encoding: vec![Encoding::ByteArray { data_type }],
        data_encoding: vec![Encoding::ByteArray { data_type }],
    };
    match decode_chain(&[encoding], &le_small(&[1, 0, 2, 1], width), 4) {
        Ok(Column::Strings(sc)) => Ok(sc.iter().map(String::from).collect()),
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn chain_string_array_reads_offsets_and_indices_of_any_integer_width() {
    let widths = [
        (DataType::I8, 1),
        (DataType::I16, 2),
        (DataType::I32, 4),
        (DataType::U8, 1),
        (DataType::U16, 2),
        (DataType::U32, 4),
    ];
    for (data_type, width) in widths {
        assert_eq!(
            string_array_rows(data_type, width).as_deref(),
            Ok(&["cde", "ab", "f", "cde"].map(String::from)[..]),
            "{data_type:?}"
        );
    }
}

#[test]
fn chain_empty_is_error() {
    assert_eq!(
        decode_chain(&[], &[], usize::MAX),
        Err(CodecError::EmptyChain)
    );
}

#[test]
fn chain_not_ending_in_bytearray_is_error() {
    let encodings = [Encoding::Delta {
        origin: 0,
        src_type: DataType::I32,
    }];
    assert_eq!(
        decode_chain(&encodings, &[], usize::MAX),
        Err(CodecError::MalformedChain)
    );
}

#[test]
fn chain_bytearray_non_final_is_error() {
    let encodings = [
        Encoding::ByteArray {
            data_type: DataType::I32,
        },
        Encoding::ByteArray {
            data_type: DataType::I32,
        },
    ];
    assert_eq!(
        decode_chain(&encodings, &le_i32(&[1]), usize::MAX),
        Err(CodecError::MalformedChain)
    );
}

// ─────────────── decode_encoded_data + Encoding::parse (from bytes) ──────────
// Minimal MessagePack writers — test-only, so loose casts are fine.

fn mp_str(s: &str) -> Vec<u8> {
    let len = u8::try_from(s.len()).expect("fixstr len < 32");
    assert!(len < 32, "a fixstr holds at most 31 bytes");
    let mut v = vec![0xa0 | len];
    v.extend_from_slice(s.as_bytes());
    v
}

fn mp_bin(b: &[u8]) -> Vec<u8> {
    let len = u8::try_from(b.len()).expect("bin8 len < 256");
    let mut v = vec![0xc4, len];
    v.extend_from_slice(b);
    v
}

fn mp_fixmap(n: u8) -> Vec<u8> {
    vec![0x80 | n]
}

fn mp_fixarray(n: u8) -> Vec<u8> {
    vec![0x90 | n]
}

#[test]
fn encoded_data_bytearray_end_to_end() {
    // { "encoding": [ { "kind": "ByteArray", "type": 3 } ], "data": bin([1,0,0,0]) }
    let descriptor = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        vec![3u8],
    ]
    .concat();
    let encoding = [mp_fixarray(1), descriptor].concat();
    let bytes = [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&le_i32(&[1])),
    ]
    .concat();

    let value = decode(&bytes).unwrap();
    let got = decode_encoded_data(&value, usize::MAX).unwrap();
    assert_eq!(got, Column::I32(vec![1]));
}

#[test]
fn encoded_data_delta_chain_end_to_end() {
    // { "encoding": [ {kind:Delta, origin:5, srcType:3}, {kind:ByteArray, type:3} ],
    //   "data": bin(le_i32([0,2,-1,3,0,-4])) }  ->  [5,7,6,9,9,5]
    let delta = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("Delta"),
        mp_str("origin"),
        vec![5u8],
        mp_str("srcType"),
        vec![3u8],
    ]
    .concat();
    let bytearray = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        vec![3u8],
    ]
    .concat();
    let encoding = [mp_fixarray(2), delta, bytearray].concat();
    let bytes = [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&le_i32(&[0, 2, -1, 3, 0, -4])),
    ]
    .concat();

    let value = decode(&bytes).unwrap();
    let got = decode_encoded_data(&value, usize::MAX).unwrap();
    assert_eq!(got, Column::I32(vec![5, 7, 6, 9, 9, 5]));
}

#[test]
fn encoded_data_unknown_kind_is_error() {
    let descriptor = [mp_fixmap(1), mp_str("kind"), mp_str("Bogus")].concat();
    let encoding = [mp_fixarray(1), descriptor].concat();
    let bytes = [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&[]),
    ]
    .concat();

    let value = decode(&bytes).unwrap();
    assert_eq!(
        decode_encoded_data(&value, usize::MAX),
        Err(CodecError::UnknownCodecKind)
    );
}

#[test]
fn parse_delta_rejects_unsigned_src_type() {
    // {kind:Delta, origin:0, srcType:4 (U8)} — Delta is signed-only.
    let bytes = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("Delta"),
        mp_str("origin"),
        vec![0u8],
        mp_str("srcType"),
        vec![4u8],
    ]
    .concat();
    let value = decode(&bytes).unwrap();
    assert_eq!(Encoding::parse(&value), Err(CodecError::InvalidSrcType(4)));
}

#[test]
fn encoded_data_overlong_chain_is_error() {
    // 40 Delta steps then ByteArray: no real writer emits more than a handful.
    let delta = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("Delta"),
        mp_str("origin"),
        vec![0u8],
        mp_str("srcType"),
        vec![3u8],
    ]
    .concat();
    let bytearray = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        vec![3u8],
    ]
    .concat();
    let mut encoding = vec![0xdc, 0, 41]; // array16
    for _ in 0..40 {
        encoding.extend_from_slice(&delta);
    }
    encoding.extend_from_slice(&bytearray);
    let bytes = [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&le_i32(&[1])),
    ]
    .concat();

    let value = decode(&bytes).unwrap();
    let r = decode_encoded_data(&value, usize::MAX);
    assert!(
        matches!(
            r,
            Err(CodecError::ChainTooLong {
                steps: 41,
                max: 16,
                ..
            })
        ),
        "{r:?}"
    );
}

/// `{encoding: [Delta x deltas, ByteArray(i32)], data: [1]}` as MessagePack.
fn encoded_data_with_deltas(deltas: usize) -> Vec<u8> {
    let delta = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("Delta"),
        mp_str("origin"),
        vec![0u8],
        mp_str("srcType"),
        vec![3u8],
    ]
    .concat();
    let bytearray = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        vec![3u8],
    ]
    .concat();
    let mut encoding = vec![0xdc, 0, u8::try_from(deltas + 1).unwrap()];
    for _ in 0..deltas {
        encoding.extend_from_slice(&delta);
    }
    encoding.extend_from_slice(&bytearray);
    [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&le_i32(&[1])),
    ]
    .concat()
}

#[test]
fn encoded_data_chain_of_sixteen_steps_decodes() {
    let bytes = encoded_data_with_deltas(15);
    let value = decode(&bytes).unwrap();
    assert!(decode_encoded_data(&value, usize::MAX).is_ok());
}

#[test]
fn encoded_data_chain_of_seventeen_steps_is_error() {
    let bytes = encoded_data_with_deltas(16);
    let value = decode(&bytes).unwrap();
    let error = decode_encoded_data(&value, usize::MAX).unwrap_err();
    assert!(
        matches!(
            error,
            CodecError::ChainTooLong {
                steps: 17,
                max: 16,
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "encoding chain has 17 steps, over MAX_CHAIN_LEN (16)"
    );
}

/// A lone StringArray whose offsets chain is `inner` (a StringArray chain), nested
/// `levels` deep; the innermost has plain ByteArray sub-chains.
fn nested_string_array(levels: usize) -> Vec<Encoding<'static>> {
    let i32_bytes = || {
        vec![Encoding::ByteArray {
            data_type: DataType::I32,
        }]
    };
    let mut chain = vec![Encoding::StringArray {
        string_data: "",
        offsets: &[0, 0, 0, 0],
        offset_encoding: i32_bytes(),
        data_encoding: i32_bytes(),
    }];
    for _ in 1..levels {
        chain = vec![Encoding::StringArray {
            string_data: "",
            offsets: &[],
            offset_encoding: chain,
            data_encoding: i32_bytes(),
        }];
    }
    chain
}

#[test]
fn string_array_nesting_at_depth_cap_is_not_a_depth_error() {
    // Eight StringArray levels put the innermost sub-chains at depth 8, the cap.
    // The innermost decodes; the level above rejects its Strings column as offsets.
    let got = decode_chain(&nested_string_array(8), &[], usize::MAX);
    assert_eq!(got, Err(CodecError::WrongInputType));
    // One level: the whole chain decodes.
    assert!(matches!(
        decode_chain(&nested_string_array(1), &[], usize::MAX),
        Ok(Column::Strings(_))
    ));
}

#[test]
fn string_array_nesting_over_depth_cap_is_error() {
    let got = decode_chain(&nested_string_array(9), &[], usize::MAX);
    assert_eq!(got, Err(CodecError::RecursionDepthExceeded));
}

#[test]
fn parse_rejects_unknown_byte_array_type_tag() {
    for tag in [0u8, 7, 31, 34] {
        let bytes = [
            mp_fixmap(2),
            mp_str("kind"),
            mp_str("ByteArray"),
            mp_str("type"),
            vec![tag],
        ]
        .concat();
        let value = decode(&bytes).unwrap();
        assert_eq!(
            Encoding::parse(&value),
            Err(CodecError::UnknownTypeTag(tag))
        );
    }
}

#[test]
fn parse_rejects_missing_or_ill_typed_fields() {
    // No `kind`.
    let no_kind = [mp_fixmap(1), mp_str("type"), vec![3u8]].concat();
    // ByteArray without `type`.
    let no_type = [mp_fixmap(1), mp_str("kind"), mp_str("ByteArray")].concat();
    // `type` is a string, not an integer.
    let bad_type = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_str("x"),
    ]
    .concat();
    for bytes in [no_kind, no_type, bad_type] {
        let value = decode(&bytes).unwrap();
        assert_eq!(
            Encoding::parse(&value),
            Err(CodecError::MalformedDescriptor)
        );
    }
    // EncodedData without `encoding` or `data`.
    let no_encoding = [mp_fixmap(1), mp_str("data"), mp_bin(&[])].concat();
    let value = decode(&no_encoding).unwrap();
    assert_eq!(
        decode_encoded_data(&value, usize::MAX),
        Err(CodecError::MalformedDescriptor)
    );
    let no_data = [mp_fixmap(1), mp_str("encoding"), mp_fixarray(0)].concat();
    let value = decode(&no_data).unwrap();
    assert_eq!(
        decode_encoded_data(&value, usize::MAX),
        Err(CodecError::MalformedDescriptor)
    );
}

/// A MessagePack float 64.
fn mp_f64(x: f64) -> Vec<u8> {
    let mut v = vec![0xcb];
    v.extend_from_slice(&x.to_be_bytes());
    v
}

// The specification's descriptor maps, written out with no two values alike; type
// tags 3 = Int32, 32 = Float32, 33 = Float64.

#[test]
fn parse_reads_every_field_of_a_fixed_point_descriptor() {
    // { kind: "FixedPoint", factor: 100.0, srcType: 32 }
    let fixed_point = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("FixedPoint"),
        mp_str("factor"),
        mp_f64(100.0),
        mp_str("srcType"),
        vec![32u8],
    ]
    .concat();
    assert_eq!(
        Encoding::parse(&decode(&fixed_point).unwrap()),
        Ok(Encoding::FixedPoint {
            factor: 100.0,
            src_type: FloatType::F32,
        })
    );
}

#[test]
fn parse_reads_every_field_of_an_interval_quantization_descriptor() {
    // { kind: "IntervalQuantization", min: 2.5, max: 7.5, numSteps: 5, srcType: 33 }
    let interval = [
        mp_fixmap(5),
        mp_str("kind"),
        mp_str("IntervalQuantization"),
        mp_str("min"),
        mp_f64(2.5),
        mp_str("max"),
        mp_f64(7.5),
        mp_str("numSteps"),
        vec![5u8],
        mp_str("srcType"),
        vec![33u8],
    ]
    .concat();
    assert_eq!(
        Encoding::parse(&decode(&interval).unwrap()),
        Ok(Encoding::IntervalQuantization {
            min: 2.5,
            max: 7.5,
            num_steps: 5,
            src_type: FloatType::F64,
        })
    );
}

#[test]
fn parse_reads_every_field_of_a_run_length_descriptor() {
    // { kind: "RunLength", srcType: 3, srcSize: 4 }
    let run_length = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("RunLength"),
        mp_str("srcType"),
        vec![3u8],
        mp_str("srcSize"),
        vec![4u8],
    ]
    .concat();
    assert_eq!(
        Encoding::parse(&decode(&run_length).unwrap()),
        Ok(Encoding::RunLength {
            src_type: DataType::I32,
            src_size: 4,
        })
    );
}
