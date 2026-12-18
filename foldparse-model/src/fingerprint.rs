// SPDX-License-Identifier: BSD-3-Clause
//! A **platform-independent content fingerprint** of an [`AtomArray`] — the concrete
//! proof of foldParse's f64 reproducibility thesis. The same structure, read
//! by the same code on any architecture, produces the same fingerprint, because the
//! canonical serialization ([`canonical_bytes`]) is architecture-neutral **by
//! construction**:
//!
//! - every `f64` is emitted as `to_bits().to_le_bytes()` — the exact IEEE-754 bit pattern,
//!   little-endian, so no coordinate precision is lost (unlike a `%.3f` text form) and no
//!   native-endian read leaks the host byte order. Every NaN is emitted as the one quiet
//!   NaN [`f64::NAN`] stores, `0x7ff8_0000_0000_0000`, whatever its sign or payload, so
//!   an unresolved atom hashes alike however its file spelled it;
//! - every `i32` as `to_le_bytes()`, every `bool` as one `0`/`1` byte;
//! - every string as its length (`u64` LE) then its UTF-8 bytes (length-prefixed so
//!   `["a","bc"]` and `["ab","c"]` never collide);
//! - columns are walked in one fixed order, so there is no hash-map / iteration-order
//!   nondeterminism.
//!
//! [`fingerprint`] folds that stream with 64-bit FNV-1a — fast, dependency-free (the core
//! stays zero-dep `no_std`), deterministic. It is a **change-detection / dedup / cache
//! key**, not a cryptographic digest: for a collision-resistant hash, feed
//! [`canonical_bytes`] into a SHA-256 *outside* the zero-dep core. The hard, reusable part
//! — the canonical, bit-exact, endian-neutral byte order — lives here either way.

use crate::AtomArray;
use crate::StringColumn;

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// The bits every NaN is hashed as: the positive quiet NaN with no payload, which is
/// [`f64::NAN`] and what the readers store. Written out so the stream does not move if
/// the constant's bits ever do.
const NAN_BITS: u64 = 0x7ff8_0000_0000_0000;

/// Feed the array's canonical, platform-independent byte serialization to `sink` (called
/// with successive byte slices) in a fixed column order. Deterministic and
/// architecture-neutral — see the module docs. Use this to plug the canonical stream into
/// any external hasher (e.g. SHA-256) while keeping the zero-dep core clean.
pub fn canonical_bytes(arr: &AtomArray, sink: &mut impl FnMut(&[u8])) {
    // A version + atom-count header domain-separates the stream and pins the schema.
    // v2 added the `alt_id` (label_alt_id) column.
    sink(b"foldparse.AtomArray.v2");
    sink(&len_u64(arr.len()).to_le_bytes());

    // Per-row float columns — the reproducibility-critical ones — as raw IEEE-754 bits.
    for column in [
        arr.coord_x(),
        arr.coord_y(),
        arr.coord_z(),
        arr.occupancy(),
        arr.b_factor(),
        arr.charge(),
    ] {
        for &value in column {
            let bits = if value.is_nan() {
                NAN_BITS
            } else {
                value.to_bits()
            };
            sink(&bits.to_le_bytes());
        }
    }

    // Integer + boolean columns.
    for &value in arr.res_id() {
        sink(&value.to_le_bytes());
    }
    for column in [arr.res_id_present(), arr.hetero()] {
        for &flag in column {
            sink(&[u8::from(flag)]);
        }
    }

    // String columns (length-prefixed), in a fixed order covering the full column surface.
    for column in [
        arr.chain_id(),
        arr.res_name(),
        arr.atom_name(),
        arr.element(),
        arr.label_entity_id(),
        arr.auth_seq_id(),
        arr.atom_id(),
        arr.ins_code(),
        arr.alt_id(),
        arr.auth_asym_id(),
    ] {
        hash_strings(column, sink);
    }
}

/// A 64-bit FNV-1a content fingerprint of [`canonical_bytes`] — a fast, dependency-free
/// cache / dedup / cross-platform reproducibility key. **Not cryptographic** (see the
/// module docs); identical on every architecture for identical data.
#[must_use]
pub fn fingerprint(arr: &AtomArray) -> u64 {
    let mut hash = FNV_OFFSET;
    canonical_bytes(arr, &mut |bytes| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    });
    hash
}

/// Emit a string column as, per row, its length (`u64` LE) then its UTF-8 bytes.
fn hash_strings(column: &StringColumn, sink: &mut impl FnMut(&[u8])) {
    for value in column.iter() {
        sink(&len_u64(value.len()).to_le_bytes());
        sink(value.as_bytes());
    }
}

/// A length as the stream's fixed-width `u64`.
#[expect(
    clippy::as_conversions,
    reason = "usize is at most 64 bits on every target Rust supports, so the cast is exact"
)]
const fn len_u64(len: usize) -> u64 {
    len as u64
}

#[cfg(test)]
mod tests {
    use super::{canonical_bytes, fingerprint};
    use crate::{AtomArray, AtomArrayBuilder, Hierarchy, StringColumn};
    use alloc::vec;
    use alloc::vec::Vec;

    /// A tiny two-atom array whose `coord_x[0]` and `res_name` vary — the first carries a
    /// sub-f32 coordinate,
    /// the second lets us probe string-column aliasing.
    fn make(coord_x0: f64, res_name: [&str; 2]) -> AtomArray {
        AtomArrayBuilder {
            n: 2,
            chain_id: StringColumn::from_str_iter(["A", "A"]).unwrap(),
            res_id: vec![1, 1],
            res_id_present: vec![true, true],
            res_name: StringColumn::from_str_iter(res_name).unwrap(),
            atom_name: StringColumn::from_str_iter(["N", "CA"]).unwrap(),
            element: StringColumn::from_str_iter(["N", "C"]).unwrap(),
            hetero: vec![false, false],
            coord_x: vec![coord_x0, 4.5],
            coord_y: vec![2.0, 5.5],
            coord_z: vec![3.0, 6.5],
            b_factor: vec![10.0, 20.0],
            occupancy: vec![1.0, 1.0],
            charge: vec![0.0, 0.0],
            label_entity_id: StringColumn::from_str_iter(["", ""]).unwrap(),
            auth_seq_id: StringColumn::from_str_iter(["1", "1"]).unwrap(),
            atom_id: StringColumn::from_str_iter(["1", "2"]).unwrap(),
            ins_code: StringColumn::from_str_iter(["", ""]).unwrap(),
            alt_id: StringColumn::from_str_iter(["", ""]).unwrap(),
            auth_asym_id: StringColumn::from_str_iter(["A", "A"]).unwrap(),
            hierarchy: Hierarchy::default(),
        }
        .build()
        .unwrap()
    }

    fn sample() -> AtomArray {
        make(1.234_567_890_123_456_7, ["ALA", "ALA"])
    }

    #[test]
    fn is_deterministic_and_matches_the_golden() {
        let arr = sample();
        // Deterministic across calls.
        assert_eq!(fingerprint(&arr), fingerprint(&arr));
        // The golden fingerprint. Computed only from to_bits/to_le_bytes + FNV-1a, so it
        // is architecture-independent BY CONSTRUCTION — this same constant holds on
        // big-endian and 32-bit targets. A change here means the canonical serialization
        // (or the data) changed, i.e. a reproducibility regression.
        assert_eq!(fingerprint(&arr), GOLDEN);
    }

    #[test]
    fn one_ulp_changes_the_fingerprint() {
        // The sub-f32 bit must matter: nudge coord_x[0] by a single ULP.
        let base = sample();
        let nudged = f64::from_bits(1.234_567_890_123_456_7_f64.to_bits().wrapping_add(1));
        assert_ne!(
            fingerprint(&base),
            fingerprint(&make(nudged, ["ALA", "ALA"]))
        );
    }

    #[test]
    fn canonical_bytes_are_stable_and_endian_neutral() {
        // canonical_bytes must produce the same stream every call, and FNV over it must
        // equal fingerprint(). The stream is built only from *_le_bytes, so it carries no
        // host endianness.
        let arr = sample();
        let mut first: Vec<u8> = Vec::new();
        let mut second: Vec<u8> = Vec::new();
        canonical_bytes(&arr, &mut |b| first.extend_from_slice(b));
        canonical_bytes(&arr, &mut |b| second.extend_from_slice(b));
        assert_eq!(first, second);
        // The header pins the schema tag up front.
        assert!(first.starts_with(b"foldparse.AtomArray.v2"));
    }

    #[test]
    fn length_prefix_prevents_string_column_aliasing() {
        // Two arrays differing only in how the same concatenated res_name text splits
        // across rows must not collide (the length prefix guards this).
        assert_ne!(
            fingerprint(&make(0.0, ["AB", "C"])),
            fingerprint(&make(0.0, ["A", "BC"]))
        );
    }

    /// [`sample`] with its first atom unresolved: coordinates and B are `nan`, built from
    /// the NaN `bits`, and occupancy is 0.
    fn unresolved(bits: u64) -> AtomArray {
        let nan = f64::from_bits(bits);
        assert!(nan.is_nan());
        first_atom([nan; 3], 0.0, nan)
    }

    /// [`sample`] with its first atom at `xyz`, with occupancy `occ` and B `b`.
    fn first_atom(xyz: [f64; 3], occ: f64, b: f64) -> AtomArray {
        let arr = sample();
        AtomArrayBuilder {
            n: 2,
            chain_id: arr.chain_id().clone(),
            res_id: arr.res_id().to_vec(),
            res_id_present: arr.res_id_present().to_vec(),
            res_name: arr.res_name().clone(),
            atom_name: arr.atom_name().clone(),
            element: arr.element().clone(),
            hetero: arr.hetero().to_vec(),
            coord_x: vec![xyz[0], 4.5],
            coord_y: vec![xyz[1], 5.5],
            coord_z: vec![xyz[2], 6.5],
            b_factor: vec![b, 20.0],
            occupancy: vec![occ, 1.0],
            charge: arr.charge().to_vec(),
            label_entity_id: arr.label_entity_id().clone(),
            auth_seq_id: arr.auth_seq_id().clone(),
            atom_id: arr.atom_id().clone(),
            ins_code: arr.ins_code().clone(),
            alt_id: arr.alt_id().clone(),
            auth_asym_id: arr.auth_asym_id().clone(),
            hierarchy: Hierarchy::default(),
        }
        .build()
        .unwrap()
    }

    #[test]
    fn every_nan_hashes_as_the_one_the_readers_store() {
        // The readers store f64::NAN; the stream writes NAN_BITS for any NaN. They agree.
        assert_eq!(f64::NAN.to_bits(), super::NAN_BITS);
        let golden = fingerprint(&unresolved(super::NAN_BITS));
        assert_eq!(golden, GOLDEN_UNRESOLVED);
        // A negative NaN, a payload and a signalling NaN are the same unresolved atom.
        for bits in [
            0xfff8_0000_0000_0000,
            0x7ff8_0000_0000_0001,
            0x7ff0_0000_0000_0001,
            0xffff_ffff_ffff_ffff,
        ] {
            assert_eq!(fingerprint(&unresolved(bits)), golden, "{bits:#x}");
        }
        assert_ne!(golden, GOLDEN);
    }

    #[test]
    fn a_nan_b_on_a_resolved_atom_hashes_as_the_one_nan_and_not_as_zero() {
        let xyz = [1.234_567_890_123_456_7, 2.0, 3.0];
        let golden = fingerprint(&first_atom(xyz, 1.0, f64::NAN));
        for bits in [0xfff8_0000_0000_0000, 0x7ff0_0000_0000_0001] {
            let b = f64::from_bits(bits);
            assert_eq!(fingerprint(&first_atom(xyz, 1.0, b)), golden, "{bits:#x}");
        }
        assert_ne!(golden, fingerprint(&first_atom(xyz, 1.0, 0.0)));
        assert_ne!(golden, GOLDEN);
    }

    /// Golden fingerprint of [`sample`]; pinned once, then constant on every architecture.
    const GOLDEN: u64 = 0x8cf7_3c48_0519_fefe;

    /// Golden fingerprint of [`unresolved`]: pins the bits a NaN is hashed as.
    const GOLDEN_UNRESOLVED: u64 = 0x1f0f_1ef6_df8c_a7c3;
}
