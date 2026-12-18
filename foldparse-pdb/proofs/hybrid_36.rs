// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the hybrid-36 codec — bounded no-panic and round-trip on the
//! real compiled Rust. Pure integer/slice math over the two PDB field widths, so
//! (unlike the text parsers) it is tractable for CBMC.
//!
//! The round-trip is the load-bearing theorem: for ANY `i32`, if `encode` succeeds
//! then `decode` recovers it EXACTLY — encode and decode are inverses on the whole
//! encodable range. The `if is_ok` guard is not a weakening: values outside the
//! range have no field to decode, so there is nothing to recover.

use crate::{Hybrid36Error, decode_hybrid36 as decode, encode_hybrid36 as encode};

/// Width-4 (residue sequence number) round-trip + no-panic.
#[kani::proof]
#[kani::unwind(37)]
fn hy36_roundtrip_w4() {
    let value: i32 = kani::any();
    let mut buf = [0u8; 4];
    if encode(value, &mut buf).is_ok() {
        kani::assert(decode(&buf) == Ok(value), "hybrid-36 width-4 round-trip");
    }
}

/// Width-5 (atom serial) round-trip + no-panic.
#[kani::proof]
#[kani::unwind(37)]
fn hy36_roundtrip_w5() {
    let value: i32 = kani::any();
    let mut buf = [0u8; 5];
    if encode(value, &mut buf).is_ok() {
        kani::assert(decode(&buf) == Ok(value), "hybrid-36 width-5 round-trip");
    }
}

/// Width-5 decode never panics on ARBITRARY bytes (no OOB, no overflow — total).
#[kani::proof]
#[kani::unwind(37)]
fn hy36_decode_no_panic_w5() {
    let bytes: [u8; 5] = kani::any();
    let _decoded: Result<i32, Hybrid36Error> = decode(&bytes);
}

/// Width-4 decode never panics on ARBITRARY bytes (no OOB, no overflow — total).
/// The width-5 counterpart above covers atom serials; this covers the residue
/// sequence field, which is equally attacker-reachable from a PDB record.
#[kani::proof]
#[kani::unwind(37)]
fn hy36_decode_no_panic_w4() {
    let bytes: [u8; 4] = kani::any();
    let _decoded: Result<i32, Hybrid36Error> = decode(&bytes);
}
