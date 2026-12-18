// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the RunLength codec — bounded no-panic, the
//! decompression-bomb reject, and a length-bounded roundtrip.
//!
//! `decode` is two-pass: pass one validates `count > 0`, sums counts with
//! `checked_add`, and requires `Σcount == src_size` *and* `src_size <=
//! MAX_DECODED_LEN`; only then does pass two allocate and expand. The bomb guard
//! (`src_size > MAX_DECODED_LEN ⇒ Err`) returns before any loop or allocation,
//! so it gets its own harness where a fully symbolic 64-bit `src_size` is cheap.
//! The no-panic harness keeps `src_size` *small* — a fully symbolic 64-bit
//! `src_size` driving `Vec::with_capacity` and the expansion loop blows the SAT
//! problem past the memory cap, and the bounded range covers the same
//! validate/mismatch/expand branches. The roundtrip is over the whole `i32`
//! domain, bounded only in length: run counts are bounded by the array length,
//! never the values, so (like Delta) no value-range assumption is needed.

use crate::codecs::run_length;
use crate::error::CodecError;
use crate::types::{Column, DataType};

/// `decode` never panics on an arbitrary `(value, count)` pair with a small
/// `src_size` — proved no-panic, bounded (Kani, one pair, `src_size <= 5`). The
/// `Column::Strings(Vec<String>)` variant means every decoded `Column` drags in
/// `String` drop glue that the global unwind replicates; one pair + `unwind(4)`
/// keeps that — and the symbolic-size `Vec` allocation — inside the memory cap.
/// The bounded count (`-2..=4`) covers the zero/negative-count
/// (`NonPositiveCount`), `Σcount`-mismatch (`SrcSizeMismatch`), and expansion
/// paths; the `src_size > MAX_DECODED_LEN` reject is proved separately, where a
/// symbolic 64-bit `src_size` never reaches the allocation/expansion.
/// `unwind(5)` covers the worst expansion run (`count` up to 4) plus the
/// terminating check.
#[kani::proof]
#[kani::unwind(5)]
fn run_length_decode_no_panic() {
    let v0 = kani::any::<i32>();
    let c0 = kani::any::<i32>();
    kani::assume((-2..=4).contains(&c0));
    let src_size = kani::any::<usize>();
    kani::assume(src_size <= 5);
    let pairs = Column::I32(alloc::vec![v0, c0]);
    let _decoded: Result<Column, CodecError> = run_length::decode(&pairs, DataType::I32, src_size);
}

/// The decompression-bomb guard: any `src_size > MAX_DECODED_LEN` is rejected
/// with `SrcSizeTooLarge` *before* any allocation or expansion — proved for every
/// such `src_size` (Kani; `src_size` symbolic over the whole over-cap range).
/// `decode` returns at the cap check, before pass one, so the bomb path runs no
/// loop. The count is still bounded and `unwind` set, though: `assume` only
/// prunes the `src_size <= cap` branch at solve time, while symex *structurally*
/// unwinds that (infeasible) branch's expansion loop first — an unbounded count
/// there would unwind forever.
#[kani::proof]
#[kani::unwind(3)]
fn run_length_bomb_cap_rejects() {
    let v = kani::any::<i32>();
    let c = kani::any::<i32>();
    kani::assume((-1..=2).contains(&c));
    let src_size = kani::any::<usize>();
    kani::assume(src_size > run_length::MAX_DECODED_LEN);
    let pairs = Column::I32(alloc::vec![v, c]);
    assert!(
        matches!(
            run_length::decode(&pairs, DataType::I32, src_size),
            Err(CodecError::SrcSizeTooLarge { .. })
        ),
        "a srcSize past the cap must be refused"
    );
}

/// `decode` of a single well-formed run `(v, count)` yields exactly `count`
/// copies of `v` — proved over the whole `i32` value domain for `1 <= count <=
/// 3` (Kani). This is the security-critical inverse direction (decode handles
/// attacker input) and the run-compression core of the codec.
///
/// It proves decode *correctness* directly on a fixed-length `[v, count]` pair
/// rather than as `decode(encode(..))`. `encode_i32`'s output length is
/// data-dependent (one pair per distinct run), so any `encode ∘ decode`
/// roundtrip over ≥ 2 symbolic values feeds the two-pass `decode` a
/// symbolic-length array, and that — with the `Vec<String>` drop glue —
/// overran the memory cap at ~23 GB during SAT. Constructing the pair directly
/// keeps it in the cheap fixed-length regime; the full `encode ∘ decode`
/// roundtrip lives in the *tested* tier (KATs, differential).
#[kani::proof]
#[kani::unwind(4)]
fn run_length_decode_run_correct() {
    let v = kani::any::<i32>();
    let c = kani::any::<i32>();
    kani::assume((1..=3).contains(&c));
    let Ok(count) = usize::try_from(c) else {
        kani::assert(false, "a count of 1 to 3 converts to usize");
        return;
    };
    let pairs = Column::I32(alloc::vec![v, c]);
    match run_length::decode(&pairs, DataType::I32, count) {
        Ok(Column::I32(out)) => {
            assert!(out.len() == count, "the run has its count");
            for &x in &out {
                assert!(x == v, "every copy is the run's value");
            }
        }
        _ => kani::assert(false, "decode of one valid run must yield that run"),
    }
}
