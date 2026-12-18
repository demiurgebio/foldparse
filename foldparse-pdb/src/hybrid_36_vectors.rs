// SPDX-License-Identifier: BSD-3-Clause
//! hybrid-36 golden vectors, worked out from the format's definition (Grosse-Kunstleve
//! 2007, `cci.lbl.gov/hybrid_36`). For a field of width `w`:
//!
//! - `[1 - 10^(w-1), 10^w)` is decimal, right-justified and space-padded;
//! - the next `26·36^(w-1)` values are base-36 with digits `0-9A-Z`, offset so the
//!   first is `A0…0`;
//! - the next `26·36^(w-1)` are the same with digits `0-9a-z`, from `a0…0`.
//!
//! The literal cases below are worked by hand; `model` states the same three ranges
//! as directly as it can, and the sweeps hold the codec to it across each range.

use crate::{Hybrid36Error, decode_hybrid36 as decode, encode_hybrid36 as encode};

/// Assert `encode(value)` is `encoded` and `decode(encoded)` is `value`.
fn both_ways(value: i32, encoded: &[u8]) {
    let mut buf = [0u8; 8];
    let field = &mut buf[..encoded.len()];
    encode(value, field).unwrap();
    assert_eq!(field, encoded, "encode {value} at width {}", encoded.len());
    assert_eq!(decode(encoded).unwrap(), value, "decode {encoded:?}");
}

/// The definition, written out: the field for `value` at width `w`, or `None` when
/// `value` is outside the width's range.
fn model(value: i64, w: u32) -> Option<Vec<u8>> {
    let decimal_end = 10_i64.pow(w);
    let decimal_start = 1 - 10_i64.pow(w - 1);
    let block = 26 * 36_i64.pow(w - 1);
    let (offset, letters) = if value < decimal_start {
        return None;
    } else if value < decimal_end {
        let width = usize::try_from(w).unwrap();
        return Some(format!("{value:>width$}").into_bytes());
    } else if value < decimal_end + block {
        (value - decimal_end, b"ABCDEFGHIJKLMNOPQRSTUVWXYZ")
    } else if value < decimal_end + 2 * block {
        (value - decimal_end - block, b"abcdefghijklmnopqrstuvwxyz")
    } else {
        return None;
    };
    // The leading column is a letter, picked by offset / 36^(w-1); the rest are base-36.
    let lead = usize::try_from(offset / 36_i64.pow(w - 1)).unwrap();
    let mut rest = offset % 36_i64.pow(w - 1);
    let mut out = vec![letters[lead]];
    for place in (0..w - 1).rev() {
        let d = u8::try_from(rest / 36_i64.pow(place)).unwrap();
        rest %= 36_i64.pow(place);
        out.push(if d < 10 {
            b'0' + d
        } else {
            letters[usize::from(d - 10)]
        });
    }
    Some(out)
}

/// Hold the codec to `model` at `value`: the same field, or the same refusal.
fn agrees(value: i64, w: u32) {
    let mut buf = [0u8; 8];
    let field = &mut buf[..usize::try_from(w).unwrap()];
    let got = i32::try_from(value)
        .ok()
        .and_then(|v| encode(v, field).ok());
    match model(value, w) {
        Some(want) => {
            assert!(got.is_some(), "encode {value} at width {w} refused");
            assert_eq!(field, &want[..], "encode {value} at width {w}");
            assert_eq!(i64::from(decode(&want).unwrap()), value, "decode {want:?}");
        }
        None => assert!(got.is_none(), "encode {value} at width {w} accepted"),
    }
}

#[test]
fn width4_by_hand() {
    both_ways(-999, b"-999");
    both_ways(-40, b" -40");
    both_ways(-1, b"  -1");
    both_ways(0, b"   0");
    both_ways(7, b"   7");
    both_ways(2024, b"2024");
    both_ways(9999, b"9999");
    // Upper: 10000 is A000; each column is base-36.
    both_ways(10_000, b"A000");
    both_ways(10_009, b"A009");
    both_ways(10_010, b"A00A");
    both_ways(10_035, b"A00Z");
    both_ways(10_036, b"A010");
    both_ways(10_000 + 1_296, b"A100");
    both_ways(10_000 + 46_656, b"B000");
    // F O L D = 15, 24, 21, 13: (15 - 10)·36³ + 24·36² + 21·36 + 13 = 265,153.
    both_ways(10_000 + 265_153, b"FOLD");
    both_ways(10_000 + 26 * 46_656 - 1, b"ZZZZ");
    // Lower: the next 26·36³ values, from a000.
    both_ways(10_000 + 26 * 46_656, b"a000");
    both_ways(10_000 + 26 * 46_656 + 265_153, b"fold");
    both_ways(2_436_111, b"zzzz");
}

#[test]
fn width5_by_hand() {
    both_ways(-9999, b"-9999");
    both_ways(-512, b" -512");
    both_ways(0, b"    0");
    both_ways(31, b"   31");
    both_ways(99_999, b"99999");
    both_ways(100_000, b"A0000");
    both_ways(100_035, b"A000Z");
    both_ways(100_036, b"A0010");
    both_ways(100_000 + 1_679_616, b"B0000");
    // P A R S E = 25, 10, 27, 28, 14: (25 - 10)·36⁴ + 10·36³ + 27·36² + 28·36 + 14.
    both_ways(100_000 + 25_696_814, b"PARSE");
    both_ways(100_000 + 26 * 1_679_616 - 1, b"ZZZZZ");
    both_ways(100_000 + 26 * 1_679_616, b"a0000");
    both_ways(100_000 + 26 * 1_679_616 + 25_696_814, b"parse");
    both_ways(87_440_031, b"zzzzz");
}

#[test]
fn every_range_edge_agrees_with_the_definition() {
    for w in [4_u32, 5] {
        let decimal_end = 10_i64.pow(w);
        let decimal_start = 1 - 10_i64.pow(w - 1);
        let block = 26 * 36_i64.pow(w - 1);
        for edge in [
            decimal_start,
            0,
            decimal_end,
            decimal_end + block,
            decimal_end + 2 * block,
        ] {
            for value in edge - 2..=edge + 2 {
                agrees(value, w);
            }
        }
        // Each column's carry inside both letter ranges.
        for place in 0..w - 1 {
            for base in [decimal_end, decimal_end + block] {
                let carry = base + 36_i64.pow(place + 1);
                agrees(carry - 1, w);
                agrees(carry, w);
            }
        }
    }
}

#[test]
fn a_stride_through_each_width_agrees_with_the_definition() {
    for (w, step) in [(4_u32, 997_i64), (5, 99_991)] {
        let start = 1 - 10_i64.pow(w - 1);
        let end = 10_i64.pow(w) + 52 * 36_i64.pow(w - 1);
        let mut value = start;
        while value < end {
            agrees(value, w);
            value += step;
        }
    }
}

#[test]
fn all_spaces_and_minus_zero_decode_to_zero() {
    assert_eq!(decode(b"    ").unwrap(), 0);
    assert_eq!(decode(b"     ").unwrap(), 0);
    assert_eq!(decode(b"  -0").unwrap(), 0);
    assert_eq!(decode(b"   -0").unwrap(), 0);
}

#[test]
fn encode_refuses_values_past_either_end() {
    let mut buf = [0u8; 5];
    assert_eq!(encode(-1000, &mut buf[..4]), Err(Hybrid36Error::OutOfRange));
    assert_eq!(
        encode(2_436_112, &mut buf[..4]),
        Err(Hybrid36Error::OutOfRange)
    );
    assert_eq!(encode(-10_000, &mut buf), Err(Hybrid36Error::OutOfRange));
    assert_eq!(encode(87_440_032, &mut buf), Err(Hybrid36Error::OutOfRange));
}

#[test]
fn decode_refuses_what_is_not_a_literal() {
    for bad in [
        &b"12 3"[..], // a space inside the digits
        b"1-23",      // a sign after a digit
        b"-  1",      // a space after the sign
        b"  - ",      // a sign and no digit
        b"+123",      // only `-` is a sign
        b"12a4",      // a letter after decimal digits
        b"Ab00",      // an upper-case field with a lower-case digit
        b"aB00",      // a lower-case field with an upper-case digit
        b"A.00",      // punctuation
        b"#123",
        b" PARS",
        b"pAr5e",
        b"9876x",
        b"Abcde",
        b"aBCDE",
        b"A_000",
    ] {
        assert_eq!(decode(bad), Err(Hybrid36Error::InvalidLiteral), "{bad:?}");
    }
    assert_eq!(decode(b""), Err(Hybrid36Error::BadWidth));
}
