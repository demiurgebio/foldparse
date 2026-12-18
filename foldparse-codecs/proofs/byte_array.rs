// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the ByteArray codec — bounded no-panic, the
//! misalignment reject, and a byte-level roundtrip.
//!
//! `decode` reinterprets a little-endian byte slice as a typed array, after
//! checking `data.len()` is a whole multiple of the element width (the format
//! does not guarantee it, and rounding a misaligned length down would hide the
//! error). Each element is
//! assembled with `from_le_bytes` over a fixed `[u8; W]` chunk, so no index can
//! be out of bounds and no `try_into` can fail. These harnesses use `I32`
//! (width 4): the `map_le::<W, T>` core is generic, so the integer path is
//! representative; the float types (`F32`/`F64`) stay in the *tested* tier.

use crate::codecs::byte_array;
use crate::error::CodecError;
use crate::types::{Column, DataType};

/// `decode` never panics on 8 arbitrary `I32`-aligned bytes — proved no-panic,
/// bounded (Kani, 8 bytes / two `i32` chunks). Exercises the `chunks_exact` +
/// `from_le_bytes` core over the whole byte domain.
#[kani::proof]
#[kani::unwind(4)]
fn byte_array_decode_no_panic() {
    let bytes: [u8; 8] = [
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
    ];
    let _decoded: Result<Column, CodecError> = byte_array::decode(&bytes, DataType::I32);
}

/// A byte length that is not a whole multiple of the element width is rejected
/// with `MisalignedLength` — proved for every such input (Kani; 6 arbitrary
/// bytes, `I32` width 4, `6 % 4 = 2`): a misaligned length is refused, never
/// silently truncated.
#[kani::proof]
#[kani::unwind(2)]
fn byte_array_rejects_misaligned() {
    let bytes: [u8; 6] = [
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
    ];
    assert!(
        matches!(
            byte_array::decode(&bytes, DataType::I32),
            Err(CodecError::MisalignedLength)
        ),
        "a misaligned length must be refused"
    );
}

/// `encode(decode(bytes)) == bytes` for every 8-byte `I32` input — proved over
/// the whole byte domain (Kani, 8 bytes / two `i32` chunks). Two chunks exercise
/// the chunk loop's ordering, not just the single-element `from_le_bytes` ↔
/// `to_le_bytes` inverse.
#[kani::proof]
#[kani::unwind(9)]
fn byte_array_roundtrip_i32() {
    let bytes: [u8; 8] = [
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
    ];
    let Ok(col) = byte_array::decode(&bytes, DataType::I32) else {
        kani::assert(false, "aligned I32 bytes must decode");
        return;
    };
    let Ok(re) = byte_array::encode(&col) else {
        kani::assert(false, "an I32 column must re-encode");
        return;
    };
    assert!(
        re.len() == bytes.len(),
        "the re-encode has the input's length"
    );
    for i in 0..bytes.len() {
        assert!(
            re.get(i) == bytes.get(i),
            "the re-encode has the input's bytes"
        );
    }
}
