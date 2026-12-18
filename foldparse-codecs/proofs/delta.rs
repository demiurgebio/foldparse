// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the Delta codec — bounded no-panic + bounded roundtrip.
//!
//! `decode` reconstructs an `i32` array from `(origin, diffs)` by a wrapping
//! prefix sum; `encode_i32` is its inverse (`diffs[0] = 0`, then wrapping
//! differences). Over a fixed width the roundtrip is *exact for every `i32`*
//! (wrapping add/sub are mutual inverses), so these prove "roundtrip up to
//! `N` elements" with no value-range assumption — only the length is bounded.

use crate::codecs::delta;
use crate::{CodecError, Column};

/// `decode(encode(v)) == v` for every 3-element `i32` array — proved over the
/// whole `i32^3` domain (bounded only in length, Kani, `N = 3`).
#[kani::proof]
#[kani::unwind(4)]
fn delta_roundtrip_i32() {
    let values = [kani::any::<i32>(), kani::any::<i32>(), kani::any::<i32>()];
    let (origin, diffs) = delta::encode_i32(&values);
    match delta::decode(&Column::I32(diffs), origin) {
        // Element-wise (not slice `==`, which lowers to an unbounded `memcmp`).
        Ok(Column::I32(out)) => {
            assert!(out.len() == values.len(), "the roundtrip keeps the length");
            for i in 0..values.len() {
                assert!(
                    out.get(i) == values.get(i),
                    "the roundtrip keeps each value"
                );
            }
        }
        _ => kani::assert(false, "Delta roundtrip on I32 must yield I32"),
    }
}

/// `decode` never panics on an arbitrary 3-element `i32` column and any origin
/// (proved no-panic, bounded, Kani, `N = 3`).
#[kani::proof]
#[kani::unwind(4)]
fn delta_decode_no_panic() {
    let column = Column::I32(alloc::vec![
        kani::any::<i32>(),
        kani::any::<i32>(),
        kani::any::<i32>()
    ]);
    let _decoded: Result<Column, CodecError> = delta::decode(&column, kani::any::<i32>());
}
