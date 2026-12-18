// SPDX-License-Identifier: BSD-3-Clause
//! Property + no-panic fuzz of the hybrid-36 codec (`foldparse-pdb`): for the
//! two PDB field widths (4 = residue seq number, 5 = atom serial), every value
//! the width admits round-trips (`decode ∘ encode = id`), and `decode` never
//! panics on adversarial field bytes. This is the coverage-guided, unbounded
//! sibling of the bounded-Kani round-trip proof (all `i32`, N = 4,5): the proof
//! is the strong evidence, this exercises the real column widths over wild input.
#![no_main]

use foldparse_pdb::{
    Hybrid36Error, decode_hybrid36 as hy36_decode, encode_hybrid36 as hy36_encode,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (i32, bool, Vec<u8>)| {
    let (value, wide, raw) = input;

    // Roundtrip arm: encode into a real PDB field width, decode, require identity.
    let mut wide_field = [b' '; 5];
    let mut narrow_field = [b' '; 4];
    let field: &mut [u8] = if wide {
        &mut wide_field
    } else {
        &mut narrow_field
    };
    if hy36_encode(value, field).is_ok() {
        assert_eq!(
            hy36_decode(field),
            Ok(value),
            "hybrid-36 decode∘encode ≠ id (width {})",
            field.len()
        );
    }

    // No-panic arm: decode must never panic on arbitrary field bytes.
    let _decoded: Result<i32, Hybrid36Error> = hy36_decode(&raw);
});
