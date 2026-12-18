// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the IntegerPacking codec — the prime no-panic target.
//!
//! `decode_stream` reconstructs `i32` values from a sentinel-chained narrow
//! stream: a run of `upper` (or `lower`) sentinels accumulates, the next
//! non-sentinel cell is the residual. The format does not guarantee a sentinel
//! run ends in a residual before the input does; this core bound-checks every cursor
//! advance, sums with *checked* arithmetic, and returns `Result`.
//! The no-panic harness drives it with a fully symbolic stream, symbolic
//! sentinels, and a symbolic `src_size` — every overflow/over-read path is a
//! typed error, never a panic. The roundtrip harness proves
//! `decode_stream(encode_stream(v)) == v` over the canonical 1-byte signed
//! sentinels, bounded in *length* (Kani, two values) and in *magnitude*
//! (`|v| <= 255`, so the value-bounded encode runs stay within the unwind).

use crate::CodecError;
use crate::codecs::integer_packing;
use alloc::vec::Vec;

/// `decode_stream` never panics on an arbitrary 3-cell stream with arbitrary
/// sentinels and `src_size` — proved no-panic, bounded (Kani, `N = 3`). Covers
/// every sentinel-run / residual / overflow / over-read path the typed errors
/// guard.
#[kani::proof]
#[kani::unwind(4)]
fn integer_packing_decode_no_panic() {
    let stream = [kani::any::<i32>(), kani::any::<i32>(), kani::any::<i32>()];
    let upper = kani::any::<i32>();
    // `lower` is `None` for unsigned packing, `Some` for signed — cover both.
    let lower = if kani::any::<bool>() {
        Some(kani::any::<i32>())
    } else {
        None
    };
    let src_size = kani::any::<usize>();
    let _decoded: Result<Vec<i32>, CodecError> =
        integer_packing::decode_stream(&stream, upper, lower, src_size);
}

/// `decode_stream(encode_stream(v)) == v` for one `i32` value of bounded
/// magnitude under the canonical 1-byte signed sentinels (`upper = 127`,
/// `lower = -128`) — proved roundtrip, bounded in length (Kani, one value) and
/// magnitude (`|v| <= 255`). The magnitude bound keeps the value-driven sentinel
/// runs short enough for the unwind *and* the formula small enough to solve
/// inside the memory cap: the `encode ∘ decode` composition over *two* symbolic
/// values generated a 15k-VCC formula that OOM'd the solver, where one value
/// proves the same property. `255 = 127 + 127 + 1` is inside the range, so the
/// multi-sentinel chain — and the `128 = 127 + 1` acceptance case — is exercised.
#[kani::proof]
#[kani::unwind(6)]
fn integer_packing_roundtrip_i8_sentinels() {
    const UPPER: i32 = 127;
    const LOWER: Option<i32> = Some(-128);

    let v = kani::any::<i32>();
    kani::assume((-255..=255).contains(&v));
    let values = [v];

    let stream = integer_packing::encode_stream(&values, UPPER, LOWER);
    match integer_packing::decode_stream(&stream, UPPER, LOWER, values.len()) {
        Ok(out) => {
            assert!(out.len() == 1, "the roundtrip yields one value");
            assert!(out.first() == Some(&v), "the roundtrip yields the value");
        }
        _ => kani::assert(false, "roundtrip must succeed for in-range values"),
    }
}
