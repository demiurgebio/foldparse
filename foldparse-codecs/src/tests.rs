// SPDX-License-Identifier: BSD-3-Clause
//! Known-answer tests for the seven codecs — the worked vectors, plus
//! the malformed-input error paths. Test code runs with `std`; asserts/unwrap are free.

use crate::codecs::{
    byte_array, delta, fixed_point, integer_packing, interval_quantization, run_length,
    string_array,
};
use crate::{CodecError, Column, DataType, FloatType};

/// Assert a float column matches `expected` within `eps` (codecs are lossy).
fn assert_f32_close(col: &Column, expected: &[f32], eps: f32) {
    match col {
        Column::F32(v) => {
            assert_eq!(v.len(), expected.len(), "length mismatch");
            for (got, want) in v.iter().zip(expected) {
                assert!((got - want).abs() <= eps, "got {got}, want {want}");
            }
        }
        other => panic!("expected F32, got {other:?}"),
    }
}

/// Assert an `f64` column holds exactly `expected`, bit for bit.
fn assert_f64_bits(col: &Column, expected: &[f64]) {
    match col {
        Column::F64(v) => {
            assert_eq!(v.len(), expected.len(), "length mismatch");
            for (got, want) in v.iter().zip(expected) {
                assert_eq!(got.to_bits(), want.to_bits(), "got {got:?}, want {want:?}");
            }
        }
        other => panic!("expected F64, got {other:?}"),
    }
}

// ───────────────────────── ByteArray (§7.1) ─────────────────────────

#[test]
fn byte_array_int16_le() {
    let bytes = [0x01, 0x00, 0xFF, 0x7F, 0x00, 0x80];
    let got = byte_array::decode(&bytes, DataType::I16).unwrap();
    assert_eq!(got, Column::I16(vec![1, 32767, -32768]));
}

#[test]
fn byte_array_int32_le() {
    let got = byte_array::decode(&[0x01, 0x00, 0x00, 0x00], DataType::I32).unwrap();
    assert_eq!(got, Column::I32(vec![1]));
}

#[test]
fn byte_array_uint8_passthrough() {
    let got = byte_array::decode(&[1, 2, 255], DataType::U8).unwrap();
    assert_eq!(got, Column::U8(vec![1, 2, 255]));
}

#[test]
fn byte_array_misaligned_is_error() {
    // 3 bytes is not a whole number of i16; a decoder must reject, not round down.
    assert_eq!(
        byte_array::decode(&[0, 0, 0], DataType::I16),
        Err(CodecError::MisalignedLength)
    );
}

#[test]
fn byte_array_roundtrip_i32() {
    let col = Column::I32(vec![1, -2, 32767, -32768, 65536]);
    let bytes = byte_array::encode(&col).unwrap();
    assert_eq!(byte_array::decode(&bytes, DataType::I32).unwrap(), col);
}

// ───────────────────────── FixedPoint (§7.2) ────────────────────────

#[test]
fn fixed_point_decode() {
    let input = Column::I32(vec![100, 250, -75]);
    let got = fixed_point::decode(&input, 100.0, FloatType::F32).unwrap();
    assert_f32_close(&got, &[1.00, 2.50, -0.75], 1e-6);
}

#[test]
fn fixed_point_decode_f32_is_the_f64_quotient_narrowed() {
    // Past 2^24 an `i32` is not exact in `f32`, so a decode that divides in `f32`
    // rounds twice: it gives 16777.22, 16777.225 and 16777.229 here. The expected
    // values are the decimal literals.
    let input = Column::I32(vec![16_777_219, 16_777_223, 16_777_227]);
    let got = fixed_point::decode(&input, 1000.0, FloatType::F32).unwrap();
    let want = [16_777.219_f32, 16_777.223, 16_777.227];
    match got {
        Column::F32(v) => assert_eq!(
            v.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            want.map(f32::to_bits)
        ),
        other => panic!("expected F32, got {other:?}"),
    }
}

#[test]
fn fixed_point_rejects_bad_factor() {
    let input = Column::I32(vec![1]);
    assert_eq!(
        fixed_point::decode(&input, 0.0, FloatType::F32),
        Err(CodecError::NonFiniteFactor)
    );
    assert_eq!(
        fixed_point::decode(&input, f64::NAN, FloatType::F32),
        Err(CodecError::NonFiniteFactor)
    );
    // A finite negative factor is rejected too (Kani proves this for every
    // factor; this keeps the case visible to the test-only mutation run).
    assert_eq!(
        fixed_point::decode(&input, -1.0, FloatType::F32),
        Err(CodecError::NonFiniteFactor)
    );
    // A finite positive factor so small that some `i32` over it overflows is
    // rejected whatever the data holds, so no decode emits inf: `i32::MIN / 1e-300`
    // is past `f64::MAX`, though `1 / 1e-300` is not.
    assert_eq!(
        fixed_point::decode(&input, 1e-320, FloatType::F64),
        Err(CodecError::NonFiniteFactor)
    );
    assert_eq!(
        fixed_point::decode(&input, 1e-300, FloatType::F64),
        Err(CodecError::NonFiniteFactor)
    );
}

#[test]
fn fixed_point_factor_bound_is_the_output_types() {
    let extremes = Column::I32(vec![i32::MIN, i32::MAX]);
    // 2^31 / 2^-992 = 2^1023 is the largest power of two an f64 holds: accepted,
    // and both extremes decode to finite values. Half that factor is refused.
    let got = fixed_point::decode(&extremes, 2.0_f64.powi(-992), FloatType::F64).unwrap();
    assert_f64_bits(
        &got,
        &[
            -(2.0_f64.powi(1023)),
            f64::from(i32::MAX) * 2.0_f64.powi(992),
        ],
    );
    assert_eq!(
        fixed_point::decode(&extremes, 2.0_f64.powi(-993), FloatType::F64),
        Err(CodecError::NonFiniteFactor)
    );
    // A Float32 column has f32's bound: 2^31 / 2^-96 = 2^127 fits, 2^128 does not.
    let got = fixed_point::decode(&extremes, 2.0_f64.powi(-96), FloatType::F32).unwrap();
    match got {
        Column::F32(v) => assert_eq!(
            v.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            [
                (-(2.0_f32.powi(127))).to_bits(),
                2.0_f32.powi(127).to_bits()
            ]
        ),
        other => panic!("expected F32, got {other:?}"),
    }
    assert_eq!(
        fixed_point::decode(&extremes, 2.0_f64.powi(-97), FloatType::F32),
        Err(CodecError::NonFiniteFactor)
    );
    assert!(fixed_point::decode(&extremes, 2.0_f64.powi(-97), FloatType::F64).is_ok());
}

/// LAW (a FixedPoint value is its text's float): at factor 1000, every integer of
/// the range a PDB `%8.3f` column holds decodes to the `f64` that its three-decimal
/// text parses to, so a coordinate read from BinaryCIF is the one read from mmCIF
/// or PDB text. The oracle is `str::parse`, which the text readers call.
#[test]
fn fixed_point_decode_is_the_decimal_text_parsed() {
    use core::fmt::Write as _;
    let mut text = String::new();
    let mut first = -999_999_i32;
    while first <= 9_999_999 {
        let last = (first + 99_999).min(9_999_999);
        let ints: Vec<i32> = (first..=last).collect();
        let got = fixed_point::decode(&Column::I32(ints.clone()), 1000.0, FloatType::F64).unwrap();
        let Column::F64(got) = got else {
            panic!("expected F64, got {got:?}");
        };
        for (&k, &x) in ints.iter().zip(&got) {
            let (sign, m) = (if k < 0 { "-" } else { "" }, k.unsigned_abs());
            text.clear();
            write!(text, "{sign}{}.{:03}", m / 1000, m % 1000).unwrap();
            let want: f64 = text.parse().unwrap();
            assert_eq!(x.to_bits(), want.to_bits(), "k = {k}, text {text}");
        }
        first = last + 1;
    }
}

#[test]
fn fixed_point_checked_scale_i32_boundaries() {
    use fixed_point::checked_scale_i32;
    // In-range, including both i32 endpoints exactly (pins the < / > bounds).
    assert_eq!(checked_scale_i32(1000, 42), Some(42_000));
    assert_eq!(checked_scale_i32(1, i64::from(i32::MAX)), Some(i32::MAX));
    assert_eq!(checked_scale_i32(1, i64::from(i32::MIN)), Some(i32::MIN));
    assert_eq!(checked_scale_i32(0, i64::MAX), Some(0));
    // One past each endpoint must reject (pins strict vs non-strict).
    assert_eq!(checked_scale_i32(1, i64::from(i32::MAX) + 1), None);
    assert_eq!(checked_scale_i32(1, i64::from(i32::MIN) - 1), None);
    // i64-overflowing product rejects on the checked_mul, not via a wrap.
    assert_eq!(checked_scale_i32(i64::MAX, i64::MAX), None);
    assert_eq!(checked_scale_i32(i64::MIN, -1), None); // i64::MIN.checked_mul(-1) overflows
}

// ─────────────────── IntervalQuantization (§7.3) ────────────────────

#[test]
fn interval_decode() {
    let input = Column::I32(vec![0, 1, 2, 3, 4]);
    let got = interval_quantization::decode(&input, 0.0, 1.0, 5, FloatType::F32).unwrap();
    assert_f32_close(&got, &[0.0, 0.25, 0.50, 0.75, 1.00], 1e-6);
}

#[test]
fn interval_rejects_num_steps_below_two() {
    let input = Column::I32(vec![0]);
    assert_eq!(
        interval_quantization::decode(&input, 0.0, 1.0, 1, FloatType::F32),
        Err(CodecError::InvalidNumSteps)
    );
}

#[test]
fn interval_rejects_overflowing_span() {
    // min and max are each finite, but (max - min) overflows to +inf, making
    // step non-finite — the decode must reject rather than emit inf/NaN.
    let input = Column::I32(vec![0]);
    assert_eq!(
        interval_quantization::decode(&input, -f64::MAX, f64::MAX, 2, FloatType::F64),
        Err(CodecError::NonFiniteInterval)
    );
}

#[test]
fn interval_rejects_out_of_range_index() {
    let input = Column::I32(vec![5]); // valid range is [0, 4]
    assert_eq!(
        interval_quantization::decode(&input, 0.0, 1.0, 5, FloatType::F32),
        Err(CodecError::IndexOutOfRange)
    );
}

// ───────────────────────── RunLength (§7.4) ─────────────────────────

#[test]
fn run_length_decode() {
    // (1,3),(5,2),(7,1),(9,1) -> srcSize 7
    let input = Column::I32(vec![1, 3, 5, 2, 7, 1, 9, 1]);
    let got = run_length::decode(&input, DataType::I32, 7).unwrap();
    assert_eq!(got, Column::I32(vec![1, 1, 1, 5, 5, 7, 9]));
}

#[test]
fn run_length_sum_mismatch_is_error() {
    // Σcount = 7 but srcSize = 6: the format does not tie the two, so a decoder must.
    let input = Column::I32(vec![1, 3, 5, 2, 7, 1, 9, 1]);
    assert_eq!(
        run_length::decode(&input, DataType::I32, 6),
        Err(CodecError::SrcSizeMismatch {
            expected: 6,
            actual: 7
        })
    );
}

#[test]
fn run_length_rejects_zero_count() {
    let input = Column::I32(vec![1, 0]); // count 0
    assert_eq!(
        run_length::decode(&input, DataType::I32, 0),
        Err(CodecError::NonPositiveCount)
    );
}

#[test]
fn run_length_rejects_odd_pairs() {
    let input = Column::I32(vec![1, 3, 5]);
    assert_eq!(
        run_length::decode(&input, DataType::I32, 4),
        Err(CodecError::MisalignedLength)
    );
}

#[test]
fn run_length_roundtrip_i32() {
    let values = [1, 1, 1, 5, 5, 7, 9];
    let pairs = run_length::encode_i32(&values).unwrap();
    assert_eq!(pairs, vec![1, 3, 5, 2, 7, 1, 9, 1]);
    let back = run_length::decode(&Column::I32(pairs), DataType::I32, values.len()).unwrap();
    assert_eq!(back, Column::I32(values.to_vec()));
}

#[test]
fn run_length_narrows_to_src_type() {
    // value 300 narrows to i8 as 44 (300 - 256), matching the reference store.
    let input = Column::I32(vec![300, 2]);
    let got = run_length::decode(&input, DataType::I8, 2).unwrap();
    assert_eq!(got, Column::I8(vec![44, 44]));
}

// ─────────────────────────── Delta (§7.5) ───────────────────────────

#[test]
fn delta_decode() {
    let input = Column::I32(vec![0, 2, -1, 3, 0, -4]); // first diff is 0 by convention
    let got = delta::decode(&input, 5).unwrap();
    assert_eq!(got, Column::I32(vec![5, 7, 6, 9, 9, 5]));
}

#[test]
fn delta_wraps_in_narrow_type() {
    // origin 120, diffs [0, 10]: 120 + 10 = 130 wraps to -126 in i8.
    let input = Column::I8(vec![0, 10]);
    let got = delta::decode(&input, 120).unwrap();
    assert_eq!(got, Column::I8(vec![120, -126]));
}

#[test]
fn delta_rejects_unsigned() {
    let input = Column::U8(vec![0, 1]);
    assert_eq!(delta::decode(&input, 0), Err(CodecError::WrongInputType));
}

#[test]
fn delta_roundtrip_i32() {
    let values = [5, 7, 6, 9, 9, 5];
    let (origin, diffs) = delta::encode_i32(&values);
    assert_eq!(origin, 5);
    assert_eq!(diffs, vec![0, 2, -1, 3, 0, -4]);
    let back = delta::decode(&Column::I32(diffs), origin).unwrap();
    assert_eq!(back, Column::I32(values.to_vec()));
}

// ─────────────────── IntegerPacking (§7.6) ──────────────────────────
// The ACCEPTANCE GATE.

#[test]
fn integer_packing_golden_vector_decode() {
    let packed = Column::I8(vec![1, 0, -3, 42, 127, 1, 27, 127, 4]);
    let got = integer_packing::decode(&packed, 1, false, 7).unwrap();
    assert_eq!(got, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
}

#[test]
fn integer_packing_golden_vector_encode() {
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    let stream = integer_packing::encode_stream(&[1, 0, -3, 42, 128, 27, 131], upper, lower);
    assert_eq!(stream, vec![1, 0, -3, 42, 127, 1, 27, 127, 4]);
}

#[test]
fn integer_packing_public_encode() {
    assert_eq!(
        integer_packing::encode(&[1, 0, -3, 42, 128, 27, 131], 1, false),
        Ok(Column::I8(vec![1, 0, -3, 42, 127, 1, 27, 127, 4]))
    );
    assert_eq!(
        integer_packing::encode(&[0, 300, 255, 1], 1, true),
        Ok(Column::U8(vec![0, 255, 45, 255, 0, 1]))
    );
    assert_eq!(
        integer_packing::encode(&[-40_000], 2, false),
        Ok(Column::I16(vec![-32768, -7232]))
    );
    assert_eq!(
        integer_packing::encode(&[70_000], 2, true),
        Ok(Column::U16(vec![65535, 4465]))
    );
    // The arguments that made the stream core loop are refused.
    assert_eq!(
        integer_packing::encode(&[1], 0, false),
        Err(CodecError::InvalidByteCount(0))
    );
    assert_eq!(
        integer_packing::encode(&[1], 3, true),
        Err(CodecError::InvalidByteCount(3))
    );
    assert_eq!(
        integer_packing::encode(&[0, -1], 1, true),
        Err(CodecError::ValueOutOfRange)
    );
}

#[test]
fn integer_packing_golden_vector_roundtrip() {
    let values = [1, 0, -3, 42, 128, 27, 131];
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    let stream = integer_packing::encode_stream(&values, upper, lower);
    let back = integer_packing::decode_stream(&stream, upper, lower, values.len()).unwrap();
    assert_eq!(back, values.to_vec());
}

#[test]
fn integer_packing_unsigned_vector() {
    // §7.6 unsigned: value 255 needs [255, 0] (sentinel + zero residual).
    let packed = Column::U8(vec![0, 255, 45, 255, 0, 1]);
    let got = integer_packing::decode(&packed, 1, true, 4).unwrap();
    assert_eq!(got, Column::I32(vec![0, 300, 255, 1]));
}

#[test]
fn integer_packing_sentinel_without_residual_is_error() {
    // [42, 127] with srcSize 1: the trailing 127 is a sentinel with no residual.
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    assert_eq!(
        integer_packing::decode_stream(&[42, 127], upper, lower, 1),
        Err(CodecError::SentinelWithoutResidual)
    );
    // A stream as long as srcSize is not thereby unpacked: one Int8 holding only
    // the upper sentinel (127), or only the lower (-128), still has no residual.
    for sentinel in [127, -128] {
        assert_eq!(
            integer_packing::decode(&Column::I8(vec![sentinel]), 1, false, 1),
            Err(CodecError::SentinelWithoutResidual),
            "{sentinel}"
        );
    }
}

#[test]
fn integer_packing_output_overrun_is_error() {
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    assert_eq!(
        integer_packing::decode_stream(&[1, 2, 3], upper, lower, 2),
        Err(CodecError::OutputOverrun)
    );
}

#[test]
fn integer_packing_src_size_too_large_is_error() {
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    assert_eq!(
        integer_packing::decode_stream(&[1, 2], upper, lower, 5),
        Err(CodecError::SrcSizeMismatch {
            expected: 5,
            actual: 2
        })
    );
}

#[test]
fn integer_packing_fast_path_requires_no_sentinels() {
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    // A clean unpacked stream (no sentinels), len == srcSize: still fast-pathed
    // verbatim.
    assert_eq!(
        integer_packing::decode_stream(&[1, 2, 3], upper, lower, 3),
        Ok(vec![1, 2, 3])
    );
    // The same length but sentinel-bearing must NOT be returned
    // verbatim. `n == src_size` is necessary but not sufficient for "unpacked" — it
    // falls through to accumulation ([127, 1, 5] -> [128, 5], len 2) and is rejected
    // as a SrcSizeMismatch instead of emitting the plausible-but-wrong raw stream.
    assert_eq!(
        integer_packing::decode_stream(&[127, 1, 5], upper, lower, 3),
        Err(CodecError::SrcSizeMismatch {
            expected: 3,
            actual: 2
        })
    );
}

#[test]
fn integer_packing_rejects_bad_byte_count() {
    let packed = Column::I8(vec![1]);
    assert_eq!(
        integer_packing::decode(&packed, 3, false, 1),
        Err(CodecError::InvalidByteCount(3))
    );
}

#[test]
fn integer_packing_signed_negative_sentinel() {
    // value -200 packs as [-128, -72] (lower sentinel + residual).
    let (upper, lower) = integer_packing::sentinel_limits(1, false).unwrap();
    let stream = integer_packing::encode_stream(&[-200], upper, lower);
    assert_eq!(stream, vec![-128, -72]);
    let back = integer_packing::decode_stream(&stream, upper, lower, 1).unwrap();
    assert_eq!(back, vec![-200]);
}

// ───────────────────────── StringArray (§7.7) ───────────────────────

#[test]
fn string_array_assemble() {
    let strings = string_array::decode("abcdef", &[0, 2, 5, 6], &[1, 0, 2, 1, -1]).unwrap();
    assert_eq!(
        strings.iter().collect::<Vec<&str>>(),
        vec!["cde", "ab", "f", "cde", ""]
    );
}

#[test]
fn string_array_rejects_bad_first_offset() {
    assert_eq!(
        string_array::decode("ab", &[1, 2], &[0]),
        Err(CodecError::InvalidOffsets)
    );
}

#[test]
fn string_array_rejects_last_offset_not_len() {
    assert_eq!(
        string_array::decode("abcdef", &[0, 2, 5], &[0]), // last 5 != 6
        Err(CodecError::InvalidOffsets)
    );
}

#[test]
fn string_array_rejects_index_out_of_range() {
    assert_eq!(
        string_array::decode("ab", &[0, 2], &[5]), // only index 0 (and -1) valid
        Err(CodecError::IndexOutOfRange)
    );
}

#[test]
fn string_array_rejects_utf8_split() {
    // "aé" is 3 bytes: 'a'=[0,1), 'é'=[1,3). Offset 2 falls mid-character; the
    // final offset 3 == len, so this is a UTF-8 boundary error, not an offset one.
    assert_eq!(
        string_array::decode("aé", &[0, 2, 3], &[0]),
        Err(CodecError::InvalidUtf8)
    );
}

// ───────── coverage closure: mutation-surfaced boundary/branch gaps ─────────
// These KATs exist to kill specific surviving mutants (cargo-mutants). Each
// names the boundary or arm it pins; do not "simplify" away an exact value or an
// exact error variant — that is the assertion.

#[test]
fn types_predicates_are_exact() {
    // is_signed_int: true only for the three signed-int tags (pins true/false).
    assert!(DataType::I16.is_signed_int());
    assert!(!DataType::U8.is_signed_int());
    assert!(!DataType::F32.is_signed_int());
    // len reflects the real element count (pins ->0 / ->1 constants).
    assert_eq!(Column::I32(vec![10, 20, 30]).len(), 3);
    // is_empty on both sides (pins ->true / ->false and the `== 0` comparison).
    assert!(Column::I32(vec![]).is_empty());
    assert!(!Column::I32(vec![10, 20, 30]).is_empty());
}

#[test]
fn error_display_is_specific() {
    // Pins the Display fmt bodies (mutant replaces the whole fn with Ok(())).
    assert_eq!(
        CodecError::MisalignedLength.to_string(),
        "byte length not a multiple of element width, or a RunLength (value, count) array of odd length"
    );
    assert_eq!(
        CodecError::RecursionDepthExceeded.to_string(),
        "StringArray sub-chains nested deeper than MAX_CHAIN_DEPTH (8)"
    );
    assert_eq!(
        CodecError::TooLong { len: 7, max_len: 6 }.to_string(),
        "column length 7 exceeds max_len (6), the rowCount a BinaryCIF read passes"
    );
    let over = run_length::MAX_DECODED_LEN + 1;
    let refused = run_length::decode(&Column::I32(vec![7, 1]), DataType::I32, over).unwrap_err();
    assert_eq!(
        refused,
        CodecError::SrcSizeTooLarge {
            src_size: over,
            max: run_length::MAX_DECODED_LEN
        }
    );
    assert_eq!(
        refused.to_string(),
        "RunLength srcSize 67108865 is over MAX_DECODED_LEN (67108864)"
    );
    assert_eq!(
        CodecError::OutputOverrun.to_string(),
        "decoded more values than srcSize"
    );
    assert_eq!(
        CodecError::ValueOutOfRange.to_string(),
        "value out of range for target type"
    );
}

#[test]
fn delta_decodes_i16_column() {
    // Pins the Column::I16 decode arm (deleting it falls through to an error).
    let input = Column::I16(vec![0, 100, -50]); // first diff 0 by convention
    let got = delta::decode(&input, 1000).unwrap();
    assert_eq!(got, Column::I16(vec![1000, 1100, 1050]));
}

#[test]
fn fixed_point_decode_f64_exact() {
    // The quotient, bit for bit. The expected floats are decimal literals, parsed
    // as a text reader parses them. For each of them but the last of a row, the
    // product with `1.0 / factor` is the next float away from zero, so a decode
    // that multiplies by the reciprocal fails here.
    let input = Column::I32(vec![35, 41, -47, 70, 250]);
    let got = fixed_point::decode(&input, 100.0, FloatType::F64).unwrap();
    assert_f64_bits(&got, &[0.35, 0.41, -0.47, 0.7, 2.5]);
    let input = Column::I32(vec![9, 13, -18, 86, 17_047]);
    let got = fixed_point::decode(&input, 1000.0, FloatType::F64).unwrap();
    assert_f64_bits(&got, &[0.009, 0.013, -0.018, 0.086, 17.047]);
}

#[test]
fn interval_step_uses_subtraction_and_needs_both_finite() {
    // min != 0 so (max - min) != (max + min): pins the `-` against `+`.
    let input = Column::I32(vec![0, 1, 2]);
    let got = interval_quantization::decode(&input, 1.0, 3.0, 3, FloatType::F32).unwrap();
    assert_f32_close(&got, &[1.0, 2.0, 3.0], 1e-6);
    // Exactly one endpoint non-finite must still error: pins `||` against `&&`.
    assert_eq!(
        interval_quantization::decode(&Column::I32(vec![0]), 0.0, f64::INFINITY, 3, FloatType::F32),
        Err(CodecError::NonFiniteInterval)
    );
}

#[test]
fn run_length_cap_boundary_is_strict() {
    // src_size == MAX_DECODED_LEN must pass the `> cap` check and fail later on
    // the Σcount invariant — pins `>` against `==` and `>=` (both would wrongly
    // report OutputOverrun here). Σcount = 1 ≠ src_size, so pass two (the bounded
    // allocation) is never reached. References the constant so the test tracks
    // the cap automatically if it moves.
    let at_cap: usize = run_length::MAX_DECODED_LEN;
    assert_eq!(
        run_length::decode(&Column::I32(vec![7, 1]), DataType::I32, at_cap),
        Err(CodecError::SrcSizeMismatch {
            expected: at_cap,
            actual: 1,
        })
    );
}

#[test]
fn string_array_empty_unique_string_is_valid() {
    // Consecutive equal offsets (1,1) = an empty unique string. `end == start` is
    // valid, so this must decode — pins `<` against `==` and `<=`.
    let got = string_array::decode("ab", &[0, 1, 1, 2], &[0, 1, 2]).unwrap();
    assert_eq!(got.iter().collect::<Vec<&str>>(), vec!["a", "", "b"]);
}

#[test]
fn string_array_non_monotonic_in_bounds_is_offset_error() {
    // end < start but end <= len: a non-monotonic, in-bounds window. The reject
    // must fire on the `end < start` arm (InvalidOffsets), not slip through to
    // the UTF-8 slice — pins `||` against `&&`.
    assert_eq!(
        string_array::decode("ab", &[0, 2, 1, 2], &[0]),
        Err(CodecError::InvalidOffsets)
    );
}

#[test]
fn integer_packing_16bit_signed() {
    // byteCount 2 signed: exercises the I16 widen arm AND both sentinels, pinning
    // the (32767, -32768) limits — incl. the `-` on -32768.
    // 32768 = 32767 (upper sentinel) + 1.
    let got = integer_packing::decode(&Column::I16(vec![32767, 1]), 2, false, 1).unwrap();
    assert_eq!(got, Column::I32(vec![32768]));
    // -32769 = -32768 (lower sentinel) + -1.
    let got = integer_packing::decode(&Column::I16(vec![-32768, -1]), 2, false, 1).unwrap();
    assert_eq!(got, Column::I32(vec![-32769]));
}

#[test]
fn integer_packing_16bit_unsigned() {
    // byteCount 2 unsigned: exercises the U16 widen arm and the 65535 limit.
    // 65536 = 65535 (sentinel) + 1.
    let got = integer_packing::decode(&Column::U16(vec![65535, 1]), 2, true, 1).unwrap();
    assert_eq!(got, Column::I32(vec![65536]));
}

// ─────────── property tests (randomized, deterministic — tested-tier breadth) ───────────
// The tested-tier *breadth* net, between the KATs above (known vectors) and the
// Kani proofs (full safety, bounded). These sweep wide random inputs for the
// roundtrip / invariant *laws* — the same role proptest plays, but hand-rolled
// with a deterministic Knuth-MMIX LCG (a hand-rolled idiom) so we add NO external
// dependency and keep the zero-dep / cargo-deny `multiple-versions=deny` floor
// intact. Each test fixes its seed, so any failure reproduces byte-for-byte
// (print the offending input — there is no shrinker, the input itself is the
// witness). Run before fuzzing: cheaper, and a failed law here is a found bug
// without the fuzzer's startup cost.

/// Deterministic LCG (Knuth MMIX constants) — full-range pseudo-random test
/// inputs without an external rng dependency. Hand-rolled to avoid an external rng dependency.
fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

/// Next LCG output as a full-range `i32` — deliberate truncation of the 64-bit
/// state; the point is a pseudo-random `i32` with every bit pattern reachable.
fn lcg_i32(state: &mut u64) -> i32 {
    let [a, b, c, d, ..] = lcg(state).to_le_bytes();
    i32::from_le_bytes([a, b, c, d])
}

/// Next LCG output as a full-range `i64` — deliberate reinterpret of the 64-bit
/// state as a signed value (every bit pattern reachable).
fn lcg_i64(state: &mut u64) -> i64 {
    i64::from_le_bytes(lcg(state).to_le_bytes())
}

/// Next LCG output as a `usize` index/length (lossless on the 64-bit test host).
fn lcg_usize(state: &mut u64) -> usize {
    usize::try_from(lcg(state)).expect("a 64-bit test host")
}

/// Next LCG output as a `u8` byte — deliberate truncation to one byte.
fn lcg_u8(state: &mut u64) -> u8 {
    let [low, ..] = lcg(state).to_le_bytes();
    low
}

/// A random `Vec<i32>` of length `0..=max_len`, full-range elements.
fn rand_i32s(state: &mut u64, max_len: usize) -> Vec<i32> {
    let n = lcg_usize(state) % (max_len + 1);
    (0..n).map(|_| lcg_i32(state)).collect()
}

/// LAW (Delta): `decode ∘ encode = id` over arbitrary `i32` arrays, including
/// the empty array and full-range (wrapping) differences.
#[test]
fn prop_delta_roundtrip_i32() {
    let mut state = 0x1234_5678_9ABC_DEF0;
    for _ in 0..50_000 {
        let values = rand_i32s(&mut state, 64);
        let (origin, diffs) = delta::encode_i32(&values);
        let back = delta::decode(&Column::I32(diffs), origin).unwrap();
        assert_eq!(back, Column::I32(values), "delta roundtrip failed");
    }
}

/// LAW (Delta, independent oracle): `decode(diffs, origin)[i]` is the wrapping
/// running sum `origin +ʷ diffs[0] +ʷ … +ʷ diffs[i]` — checked against a
/// hand-rolled prefix sum that shares no code with `accumulate_i32`. Uses
/// arbitrary diffs/origin (NOT necessarily from `encode_i32`), so it pins the
/// decode semantics directly, not just the roundtrip.
#[test]
fn prop_delta_decode_is_wrapping_prefix_sums() {
    let mut state = 0x0BAD_C0DE_F00D_FACE;
    for _ in 0..50_000 {
        let diffs = rand_i32s(&mut state, 64);
        let origin = lcg_i32(&mut state);
        let Column::I32(got) = delta::decode(&Column::I32(diffs.clone()), origin).unwrap() else {
            panic!("delta i32 decode must yield an i32 column");
        };
        let mut acc = origin;
        for (i, &d) in diffs.iter().enumerate() {
            acc = acc.wrapping_add(d);
            assert_eq!(got[i], acc, "delta prefix-sum mismatch at {i}");
        }
        assert_eq!(got.len(), diffs.len());
    }
}

/// LAW (RunLength): `decode ∘ encode = id`. Values are drawn from a small
/// alphabet so consecutive runs actually form (the interesting case); `src_size`
/// is the original length, exercising the `Σcount == srcSize` invariant on the
/// success path.
#[test]
fn prop_run_length_roundtrip_i32() {
    let mut state = 0xFEED_FACE_DEAD_BEEF;
    for _ in 0..50_000 {
        let n = lcg_usize(&mut state) % 49; // 0..=48
        // Small alphabet (0..=4) ⇒ real runs; occasional full-range singletons.
        let values: Vec<i32> = (0..n)
            .map(|_| {
                let r = lcg(&mut state);
                if r.trailing_zeros() >= 4 {
                    lcg_i32(&mut state) // ~1/16: full-range singleton
                } else {
                    i32::try_from(r % 5).unwrap() // common case: short alphabet ⇒ runs
                }
            })
            .collect();
        let pairs = run_length::encode_i32(&values).unwrap();
        let back = run_length::decode(&Column::I32(pairs), DataType::I32, values.len()).unwrap();
        assert_eq!(back, Column::I32(values), "run_length roundtrip failed");
    }
}

/// LAW (IntegerPacking): `decode_stream ∘ encode_stream = id` across the full
/// `(byteCount, isUnsigned)` matrix. Values are bounded to a few multiples of
/// the sentinel so the encoded stream stays small (the law is about
/// correctness, not stream-length stress — that is the fuzzer's job).
#[test]
fn prop_integer_packing_roundtrip() {
    let mut state = 0xA5A5_5A5A_C3C3_3C3C;
    for &(byte_count, is_unsigned) in &[(1u8, false), (1, true), (2, false), (2, true)] {
        let (upper, lower) = integer_packing::sentinel_limits(byte_count, is_unsigned).unwrap();
        // i32 span (upper ≤ 65535 ⇒ 3·upper+1 ≤ 196606, no overflow); residual
        // stays within ≤3 sentinel hops so the encoded stream stays small.
        let span = 3 * upper + 1;
        for _ in 0..20_000 {
            let n = lcg_usize(&mut state) % 9; // 0..=8 values
            let values: Vec<i32> = (0..n)
                .map(|_| {
                    let v = lcg_i32(&mut state);
                    if is_unsigned {
                        v.rem_euclid(span) // [0, 3·upper]
                    } else {
                        v % span // (-3·upper, 3·upper)
                    }
                })
                .collect();
            let stream = integer_packing::encode_stream(&values, upper, lower);
            let back = integer_packing::decode_stream(&stream, upper, lower, values.len()).unwrap();
            assert_eq!(
                back, values,
                "integer_packing roundtrip failed (bc={byte_count}, u={is_unsigned})"
            );
        }
    }
}

/// LAW (ByteArray): for every fixed-width type, `encode(decode(bytes)) = bytes`
/// over an arbitrary aligned buffer — a *bit-exact* roundtrip that also covers
/// `F32`/`F64` (including NaN bit patterns, which `to/from_le_bytes` preserve;
/// value-`Eq` on the column would not, so we compare bytes).
#[test]
fn prop_byte_array_byte_roundtrip() {
    let mut state = 0xDEAD_BEEF_1357_9BDF;
    let widths = [
        (DataType::I8, 1usize),
        (DataType::U8, 1),
        (DataType::I16, 2),
        (DataType::U16, 2),
        (DataType::I32, 4),
        (DataType::U32, 4),
        (DataType::F32, 4),
        (DataType::F64, 8),
    ];
    for (dt, w) in widths {
        for _ in 0..8_000 {
            let elems = lcg_usize(&mut state) % 33; // 0..=32 elements
            let mut bytes = Vec::with_capacity(elems * w);
            for _ in 0..elems * w {
                bytes.push(lcg_u8(&mut state));
            }
            let col = byte_array::decode(&bytes, dt).unwrap();
            let reencoded = byte_array::encode(&col).unwrap();
            assert_eq!(
                reencoded, bytes,
                "byte_array bit-roundtrip failed for {dt:?}"
            );
        }
    }
}

/// LAW (StringArray): `decode ∘ encode = id` over arbitrary row lists, including
/// empty rows (the `-1` sentinel), repeats (dictionary reuse), and multi-byte
/// UTF-8. Rows are drawn from a small concrete alphabet of strings so duplicates
/// and the empty-string sentinel both occur frequently.
#[test]
fn prop_string_array_roundtrip() {
    const ALPHABET: [&str; 6] = ["", "ab", "c", "δé", "ab", "hello"];
    let mut state = 0x7777_1111_2222_8888;
    for _ in 0..50_000 {
        let n = lcg_usize(&mut state) % 17; // 0..=16 rows
        let rows: Vec<String> = (0..n)
            .map(|_| ALPHABET[lcg_usize(&mut state) % ALPHABET.len()].to_owned())
            .collect();
        let enc = string_array::encode(&rows).unwrap();
        let back = string_array::decode(&enc.string_data, &enc.offsets, &enc.indices).unwrap();
        assert_eq!(back.to_vec(), rows, "string_array roundtrip failed");
    }
}

/// LAW (FixedPoint integer guard): `checked_scale_i32(factor, v) = Some(r)` iff
/// the exact integer product `factor·v` lies in `[i32::MIN, i32::MAX]`, and then
/// `r = factor·v`; otherwise `None`. Oracle is the product computed in `i128`
/// (wide enough that it never overflows), sharing no code with the i64 path.
/// Mixes full-range draws with deliberately near-`i32`-boundary values so both
/// the in-range and the just-past-the-edge cases are hit often.
#[test]
fn prop_fixed_point_checked_scale_i32_matches_i128_oracle() {
    use fixed_point::checked_scale_i32;
    let mut state = 0x5CA1_AB1E_0FF1_CE00;
    for _ in 0..200_000 {
        // Half the draws use a small factor and a near-boundary value so the
        // product straddles the i32 edges; half are full-range (mostly None).
        let (factor, v) = if lcg(&mut state) & 1 == 0 {
            let factor = i64::from(lcg_i32(&mut state) % 2048); // small scale
            let near = i64::from(i32::MAX) + (lcg_i64(&mut state) % 2048) - 1024;
            (factor, near)
        } else {
            (lcg_i64(&mut state), lcg_i64(&mut state))
        };
        let got = checked_scale_i32(factor, v);
        let product = i128::from(factor) * i128::from(v); // never overflows i128
        let fits = product >= i128::from(i32::MIN) && product <= i128::from(i32::MAX);
        if fits {
            // In range ⇒ Some, and the value is exactly the product.
            assert_eq!(got.map(i128::from), Some(product), "factor={factor}, v={v}");
        } else {
            assert_eq!(got, None, "expected None for factor={factor}, v={v}");
        }
    }
}

/// SAFETY NET (the breadth pass before fuzz): adversarial-ish random input must
/// never panic — only `Ok`/`Err`. This is the proptest-tier analogue of the
/// fuzz no-panic property, run deterministically in `cargo test`. Sizes are
/// bounded so the decompression-bomb caps are exercised without large allocs.
#[test]
fn prop_decode_never_panics_on_random_input() {
    let mut state = 0x9E37_79B9_7F4A_7C15;
    let dtypes = [
        DataType::I8,
        DataType::U8,
        DataType::I16,
        DataType::U16,
        DataType::I32,
        DataType::U32,
        DataType::F32,
        DataType::F64,
    ];
    for _ in 0..100_000 {
        // ByteArray over raw bytes (any length, any type tag).
        let blen = lcg_usize(&mut state) % 64;
        let bytes: Vec<u8> = (0..blen).map(|_| lcg_u8(&mut state)).collect();
        let dt = dtypes[lcg_usize(&mut state) % dtypes.len()];
        drop(byte_array::decode(&bytes, dt));

        // Integer-core decoders over a random i32 column + random params.
        let col = Column::I32(rand_i32s(&mut state, 32));
        let origin = lcg_i32(&mut state);
        drop(delta::decode(&col, origin));

        let src_size = lcg_usize(&mut state) % 1025; // 0..=1024, well under the cap
        drop(run_length::decode(&col, DataType::I32, src_size));

        let byte_count = lcg_u8(&mut state) % 4; // 0..=3 (incl. invalid 0/3)
        let is_unsigned = lcg(&mut state) & 1 == 0;
        let ip_size = lcg_usize(&mut state) % 65;
        drop(integer_packing::decode(
            &col,
            byte_count,
            is_unsigned,
            ip_size,
        ));
    }
}

#[test]
fn integer_packing_sentinel_run_overflowing_i32_is_error() {
    // 65,539 sentinels of 32767 sum past i32::MAX before the terminating residual.
    let mut stream = vec![i16::MAX; 65_539];
    stream.push(0);
    assert_eq!(
        integer_packing::decode(&Column::I16(stream), 2, false, 1),
        Err(CodecError::ValueOverflow)
    );
    // 65,538 sentinels still fit (65,538 * 32767 < 2^31).
    let mut stream = vec![i16::MAX; 65_538];
    stream.push(0);
    assert_eq!(
        integer_packing::decode(&Column::I16(stream), 2, false, 1),
        Ok(Column::I32(vec![65_538 * 32_767]))
    );
}
