// SPDX-License-Identifier: BSD-3-Clause
//! Real-data: build the shared-model `AtomArray` from a real `_atom_site` through
//! the bytes→model bridge, checking atom count, coordinates, the dual
//! identifiers, and the AtomWorks-contract defaults (ins_code "", `.`→NULL res
//! ids). Skips when the gitignored corpus is absent, unless `FOLDPARSE_REQUIRE_CORPUS=1`.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::large_stack_frames,
    reason = "the fixture helper outside #[test] functions unwraps, and a test holds an array and \
              its selections on the host stack; a bad fixture fails the test"
)]

extern crate alloc;

mod common;

use common::corpus;
use foldparse_binarycif::{AtomArray, File, RES_ID_NULL, atom_array};

fn atom_array_of(bytes: &[u8]) -> AtomArray {
    let file = File::from_bytes(bytes).expect("decode .bcif");
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    atom_array(atoms).expect("build AtomArray")
}

#[test]
fn atom_array_1crn() {
    let Some(bytes) = corpus("1crn") else {
        eprintln!("skipping atom_array_1crn — corpus absent");
        return;
    };
    let a = atom_array_of(&bytes);
    assert_eq!(a.len(), 327);
    // every column is length n
    assert_eq!(a.coord_x().len(), 327);
    assert_eq!(a.chain_id().len(), 327);
    assert_eq!(a.auth_asym_id().len(), 327);
    // first x = 17.047 (oracle), narrowed to f32
    assert!(
        (a.coord_x()[0] - 17.047).abs() < 1e-3,
        "x0 = {}",
        a.coord_x()[0]
    );
    // element census: 6 sulfurs (3 disulfides)
    assert_eq!(a.element().iter().filter(|&s| s == "S").count(), 6);
    // crambin: single conformer, no insertion codes -> ins_code all "" (never ".")
    assert!(a.ins_code().iter().all(str::is_empty));
    // all-polymer: label_seq_id present for every atom
    assert!(a.res_id_present().iter().all(|&p| p));
}

#[test]
fn atom_array_4hhb_dual_ids_and_nulls() {
    let Some(bytes) = corpus("4hhb") else {
        eprintln!("skipping atom_array_4hhb_dual_ids_and_nulls — corpus absent");
        return;
    };
    let a = atom_array_of(&bytes);
    assert_eq!(a.len(), 4779);
    // label_seq_id: 4384 present, 395 '.' (waters/hetero) -> res_id_present (oracle).
    assert_eq!(a.res_id_present().iter().filter(|&&p| p).count(), 4384);
    assert_eq!(a.res_id_present().iter().filter(|&&p| !p).count(), 395);
    // res_id_present[i] iff res_id[i] != RES_ID_NULL (the sentinel invariant).
    for (i, &present) in a.res_id_present().iter().enumerate() {
        assert_eq!(present, a.res_id()[i] != RES_ID_NULL);
    }
    // both identifier systems populated, index-aligned, neither derived.
    assert_eq!(a.chain_id().len(), a.auth_asym_id().len());
    assert!(a.chain_id().iter().any(|s| !s.is_empty()));
    assert!(a.auth_asym_id().iter().any(|s| !s.is_empty()));
    // HEM / waters are HETATM.
    assert!(a.hetero().iter().any(|&h| h));
    // pdbx_PDB_ins_code all masked -> all "".
    assert!(a.ins_code().iter().all(str::is_empty));
}

#[test]
fn altloc_1ejg_keeps_one_residue_type_and_one_conformer_per_position() {
    use alloc::collections::{BTreeMap, BTreeSet};
    use foldparse_model::Altloc;
    let Some(bytes) = corpus("1ejg") else {
        eprintln!("skipping altloc_1ejg — corpus absent");
        return;
    };
    let a = atom_array_of(&bytes);
    assert_eq!(a.len(), 843);
    for (altloc, kept) in [(Altloc::First, 637), (Altloc::Occupancy, 637)] {
        let k = a.select_altloc(altloc).unwrap();
        assert_eq!(k.len(), kept, "{altloc:?}");
        // Position 22 holds Pro (A, 0.57) and Ser (B 0.21, C 0.22); 25 Leu (A) and Ile.
        let names_at = |seq: i32| -> BTreeSet<&str> {
            k.res_id()
                .iter()
                .zip(k.res_name().iter())
                .filter(|&(&id, _)| id == seq)
                .map(|(_, name)| name)
                .collect()
        };
        assert_eq!(names_at(22), BTreeSet::from(["PRO"]), "{altloc:?}");
        assert_eq!(names_at(25), BTreeSet::from(["LEU"]), "{altloc:?}");
        // One altloc id at each residue position, and no atom twice.
        let mut ids = BTreeMap::new();
        let mut atoms = BTreeSet::new();
        for i in 0..k.len() {
            let site = (k.chain_id().get(i), k.res_id()[i], k.auth_seq_id().get(i));
            let id = k.alt_id().get(i).unwrap();
            if !id.is_empty() {
                assert_eq!(*ids.entry(site).or_insert(id), id, "{altloc:?} {site:?}");
            }
            assert!(
                atoms.insert((site, k.atom_name().get(i))),
                "{altloc:?} {site:?}"
            );
        }
    }
    // Thr 39: A (0.57) has three atoms, B (0.43) the same and four hydrogens. The
    // highest occupancy is A's, so A is kept whole, without B's hydrogens.
    let k = a.select_altloc(Altloc::Occupancy).unwrap();
    let thr39: Vec<&str> = (0..k.len())
        .filter(|&i| k.res_id()[i] == 39)
        .map(|i| k.atom_name().get(i).unwrap())
        .collect();
    assert!(!thr39.contains(&"HB"), "{thr39:?}");
}
