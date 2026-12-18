// SPDX-License-Identifier: BSD-3-Clause
//! Known-answer tests for the MessagePack read subset. Test code runs with
//! `std`, so asserts/unwrap are used freely.

use crate::{MsgpackError, Reader, Value, decode};

fn val(bytes: &[u8]) -> Value<'_> {
    decode(bytes).expect("decode should succeed")
}

#[test]
fn positive_fixint() {
    assert_eq!(val(&[0x00]), Value::UInt(0));
    assert_eq!(val(&[0x07]), Value::UInt(7));
    assert_eq!(val(&[0x7f]), Value::UInt(127));
}

#[test]
fn negative_fixint() {
    assert_eq!(val(&[0xff]), Value::Int(-1));
    assert_eq!(val(&[0xe0]), Value::Int(-32));
}

#[test]
fn uints() {
    assert_eq!(val(&[0xcc, 0x80]), Value::UInt(128));
    assert_eq!(val(&[0xcd, 0x01, 0x00]), Value::UInt(256));
    assert_eq!(val(&[0xce, 0x00, 0x01, 0x00, 0x00]), Value::UInt(65536));
    assert_eq!(
        val(&[0xcf, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01]),
        Value::UInt(1)
    );
    // u64 max round-trips through UInt without loss.
    assert_eq!(
        val(&[0xcf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]).as_u64(),
        Some(u64::MAX)
    );
}

#[test]
fn ints() {
    assert_eq!(val(&[0xd0, 0x80]), Value::Int(-128));
    assert_eq!(val(&[0xd1, 0xff, 0xff]), Value::Int(-1));
    assert_eq!(val(&[0xd2, 0xff, 0xff, 0xff, 0xff]), Value::Int(-1));
    assert_eq!(
        val(&[0xd3, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe]),
        Value::Int(-2)
    );
}

#[test]
fn floats() {
    let mut f32_bytes = vec![0xca];
    f32_bytes.extend_from_slice(&1.5f32.to_be_bytes());
    assert_eq!(val(&f32_bytes), Value::F32(1.5));
    assert_eq!(val(&f32_bytes).as_f64(), Some(1.5));

    let mut f64_bytes = vec![0xcb];
    f64_bytes.extend_from_slice(&(-2.25f64).to_be_bytes());
    assert_eq!(val(&f64_bytes), Value::F64(-2.25));
}

#[test]
fn strings() {
    assert_eq!(val(&[0xa2, b'a', b'b']).as_str(), Some("ab"));
    assert_eq!(val(&[0xd9, 0x02, b'a', b'b']).as_str(), Some("ab"));
    assert_eq!(val(&[0xa0]).as_str(), Some("")); // empty fixstr
}

#[test]
fn binary() {
    assert_eq!(
        val(&[0xc4, 0x03, 1, 2, 3]).as_bytes(),
        Some(&[1u8, 2, 3][..])
    );
    assert_eq!(val(&[0xc4, 0x00]).as_bytes(), Some(&[][..]));
}

#[test]
fn nil_and_bool() {
    assert!(val(&[0xc0]).is_nil());
    assert_eq!(val(&[0xc2]), Value::Bool(false));
    assert_eq!(val(&[0xc3]), Value::Bool(true));
}

#[test]
fn arrays() {
    let v = val(&[0x93, 0x01, 0x02, 0x03]);
    let arr = v.as_array().expect("array");
    assert_eq!(arr, &[Value::UInt(1), Value::UInt(2), Value::UInt(3)]);
}

#[test]
fn maps_and_get() {
    // fixmap{2}: "a"=>1, "b"=>2
    let bytes = [0x82, 0xa1, b'a', 0x01, 0xa1, b'b', 0x02];
    let v = val(&bytes);
    assert_eq!(v.get("a").and_then(Value::as_u64), Some(1));
    assert_eq!(v.get("b").and_then(Value::as_u64), Some(2));
    assert_eq!(v.get("c"), None);
}

#[test]
fn nested_encodeddata_shape() {
    // {"encoding": ["ByteArray"], "data": <bin[1,0]>}
    let bytes = [
        0x82, // fixmap 2
        0xa8, b'e', b'n', b'c', b'o', b'd', b'i', b'n', b'g', // "encoding"
        0x91, // fixarray 1
        0xa9, b'B', b'y', b't', b'e', b'A', b'r', b'r', b'a', b'y', // "ByteArray"
        0xa4, b'd', b'a', b't', b'a', // "data"
        0xc4, 0x02, 0x01, 0x00, // bin8 [1, 0]
    ];
    let v = decode(&bytes).expect("decode");
    let enc = v
        .get("encoding")
        .and_then(Value::as_array)
        .expect("encoding array");
    assert_eq!(enc.len(), 1);
    assert_eq!(enc.first().and_then(Value::as_str), Some("ByteArray"));
    assert_eq!(v.get("data").and_then(Value::as_bytes), Some(&[1u8, 0][..]));
}

#[test]
fn accessor_range_checks() {
    // UInt that doesn't fit i64 -> as_i64 None, as_u64 Some.
    let big = val(&[0xcf, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(big.as_i64(), None);
    assert_eq!(big.as_u64(), Some(u64::MAX));
    // Negative Int -> as_u64 None.
    assert_eq!(Value::Int(-5).as_u64(), None);
    assert_eq!(Value::Int(-5).as_i32(), Some(-5));
    // i32 overflow -> as_i32 None.
    assert_eq!(Value::Int(i64::from(i32::MAX) + 1).as_i32(), None);
    assert_eq!(Value::UInt(42).as_usize(), Some(42));
}

#[test]
fn err_truncated() {
    assert_eq!(decode(&[0xcc]), Err(MsgpackError::Truncated)); // uint8 no payload
    assert_eq!(decode(&[0xd9, 0x05, b'a']), Err(MsgpackError::Truncated)); // str8 short
    assert_eq!(decode(&[]), Err(MsgpackError::Truncated)); // empty
}

#[test]
fn err_unsupported() {
    assert_eq!(decode(&[0xc1]), Err(MsgpackError::Unsupported(0xc1)));
    assert_eq!(decode(&[0xc7, 0, 0]), Err(MsgpackError::Unsupported(0xc7)));
    assert_eq!(decode(&[0xd4, 0, 0]), Err(MsgpackError::Unsupported(0xd4))); // fixext1
}

#[test]
fn err_invalid_utf8() {
    assert_eq!(decode(&[0xa1, 0xff]), Err(MsgpackError::InvalidUtf8));
}

#[test]
fn err_depth_exceeded() {
    // 70 nested fixarrays of length 1, then a leaf — exceeds the depth cap.
    let mut bytes = vec![0x91u8; 70];
    bytes.push(0x01);
    assert_eq!(decode(&bytes), Err(MsgpackError::DepthExceeded));
}

#[test]
fn trailing_bytes_ignored() {
    // decode() reads exactly one value; trailing bytes are not consumed.
    assert_eq!(decode(&[0x01, 0x02, 0x03]), Ok(Value::UInt(1)));
}

#[test]
fn reader_leaves_trailing_bytes() {
    // Reader::remaining() exposes the unconsumed tail after a value is read.
    let mut r = Reader::new(&[0x01, 0x02, 0x03]);
    assert_eq!(r.read_value(), Ok(Value::UInt(1)));
    assert_eq!(r.remaining(), &[0x02, 0x03]);
}

#[test]
fn depth_boundary_is_exact() {
    // Pins MAX_DEPTH = 64 nested containers: the deepest in-bounds nesting
    // decodes, one container more is rejected. The in-bounds case is what kills
    // the `<=`->`<` boundary mutant in `element_depth` (it would reject it).
    let mut at_limit = vec![0x91u8; 64]; // 64 nested fixarrays(len 1)
    at_limit.push(0x01); // leaf, read at depth 64
    assert!(decode(&at_limit).is_ok(), "64 nested arrays must decode");

    let mut over_limit = vec![0x91u8; 65];
    over_limit.push(0x01); // never read: the 65th array is refused as it opens
    assert_eq!(decode(&over_limit), Err(MsgpackError::DepthExceeded));
}

#[test]
fn depth_cap_counts_an_empty_innermost_container() {
    // The cap is on containers, so the 65th nested one is refused even when it is
    // empty and nothing is read inside it.
    let mut arrays_64 = vec![0x91u8; 63];
    arrays_64.push(0x90); // the 64th array, empty
    assert!(decode(&arrays_64).is_ok(), "64 nested arrays must decode");

    let mut arrays_65 = vec![0x91u8; 64];
    arrays_65.push(0x90); // the 65th array, empty
    assert_eq!(decode(&arrays_65), Err(MsgpackError::DepthExceeded));

    // The same through maps: fixmap{1} with key 0x01 and the next map as value.
    let mut maps_64 = [0x81u8, 0x01].repeat(63);
    maps_64.push(0x80); // the 64th map, empty
    assert!(decode(&maps_64).is_ok(), "64 nested maps must decode");

    let mut maps_65 = [0x81u8, 0x01].repeat(64);
    maps_65.push(0x80); // the 65th map, empty
    assert_eq!(decode(&maps_65), Err(MsgpackError::DepthExceeded));
}

/// `k` fixmaps nested through their KEYS: each map's key is the next map, the
/// innermost is empty, and every value is the fixint 1.
fn maps_nested_by_key(k: usize) -> Vec<u8> {
    let mut bytes = vec![0x81u8; k - 1];
    bytes.push(0x80);
    bytes.extend(core::iter::repeat_n(0x01u8, k - 1));
    bytes
}

#[test]
fn depth_cap_counts_containers_in_key_position_and_mixed() {
    // A container as a map key is one level deeper, the same as one as a value.
    assert!(
        decode(&maps_nested_by_key(64)).is_ok(),
        "64 maps nested by key must decode"
    );
    assert_eq!(
        decode(&maps_nested_by_key(65)),
        Err(MsgpackError::DepthExceeded)
    );

    // Arrays and maps share one count: alternate fixarray{1} and fixmap{1} (key 1,
    // value the next container), innermost an empty array.
    let mixed = |k: usize| {
        let mut bytes: Vec<u8> = (0..k - 1)
            .flat_map(|i| {
                if i % 2 == 0 {
                    vec![0x91u8]
                } else {
                    vec![0x81, 0x01]
                }
            })
            .collect();
        bytes.push(0x90);
        bytes
    };
    assert!(
        decode(&mixed(64)).is_ok(),
        "64 mixed containers must decode"
    );
    assert_eq!(decode(&mixed(65)), Err(MsgpackError::DepthExceeded));
}

#[test]
fn is_nil_is_false_for_non_nil() {
    assert!(Value::Nil.is_nil());
    assert!(!Value::Bool(false).is_nil());
    assert!(!Value::UInt(0).is_nil());
}

#[test]
fn integer_accessors_cross_convert() {
    // as_i64 accepts an in-range UInt (the UInt match arm).
    assert_eq!(Value::UInt(5).as_i64(), Some(5));
    // as_f64 accepts both integer variants (the Int and UInt match arms) —
    // a FixedPoint `factor` may arrive as a msgpack integer.
    assert_eq!(Value::Int(-3).as_f64(), Some(-3.0));
    assert_eq!(Value::UInt(7).as_f64(), Some(7.0));
}

#[test]
fn error_display_is_specific() {
    assert_eq!(
        MsgpackError::Truncated.to_string(),
        "truncated MessagePack stream"
    );
    assert_eq!(
        MsgpackError::Unsupported(0xc1).to_string(),
        "unsupported MessagePack format byte 0xc1"
    );
    assert_eq!(
        MsgpackError::DepthExceeded.to_string(),
        "MessagePack nesting reached 65 levels, over MAX_DEPTH (64)"
    );
}

#[test]
fn array_reservation_does_not_follow_declared_length() {
    // 100 nils under an array16 header: the vector starts at the small fixed
    // reservation and grows, so its capacity is not the declared length.
    let mut bytes = vec![0xdc, 0x00, 100];
    bytes.extend(core::iter::repeat_n(0xc0, 100));
    let Value::Array(v) = val(&bytes) else {
        panic!("not an array");
    };
    assert_eq!(v.len(), 100);
    assert_ne!(v.capacity(), 100);
}

#[test]
fn map_reservation_does_not_follow_declared_length() {
    // The same for 100 nil-to-nil pairs under a map16 header.
    let mut bytes = vec![0xde, 0x00, 100];
    bytes.extend(core::iter::repeat_n(0xc0, 200));
    let Value::Map(m) = val(&bytes) else {
        panic!("not a map");
    };
    assert_eq!(m.len(), 100);
    assert_ne!(m.capacity(), 100);
}
