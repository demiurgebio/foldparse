// SPDX-License-Identifier: BSD-3-Clause
//! Real-data navigation + mask decode over the public reader API — the
//! `foldparse-binarycif` analogue of the codec crate's hand-walk test, now
//! through `File`/`Category`/`Column` instead of walking the `Value` tree, and
//! exercising the three-state mask (present / `.` / `?`) against ground truth
//! from the mol\*/ciftools oracle.
//!
//! Skips when the gitignored corpus (scripts/fetch-corpus.sh) is absent, unless `FOLDPARSE_REQUIRE_CORPUS=1`.

mod common;

use common::corpus;
use foldparse_binarycif::{DataColumn, File, Presence};

#[test]
fn navigate_and_decode_1crn() {
    let Some(bytes) = corpus("1crn") else {
        eprintln!("skipping navigate_and_decode_1crn — corpus absent");
        return;
    };
    let file = File::from_bytes(&bytes).expect("parse 1crn.bcif");
    let block = file.first_data_block().expect("data block");
    assert_eq!(block.header(), Some("1CRN"));

    let atoms = block.category_by_name("_atom_site").expect("_atom_site");
    assert_eq!(atoms.row_count().get(), 327);

    // Cartn_x: raw f64, 327 atoms, first x = 17.047 (oracle).
    let DataColumn::F64(xs) = atoms.column_by_name("Cartn_x").unwrap().decode().unwrap() else {
        panic!("Cartn_x should be F64");
    };
    assert_eq!(xs.len(), 327);
    assert!((xs[0] - 17.047).abs() < 1e-3);

    // type_symbol: recursive StringArray; element census C=202 O=64 N=55 S=6.
    let DataColumn::Strings(sym) = atoms
        .column_by_name("type_symbol")
        .unwrap()
        .decode()
        .unwrap()
    else {
        panic!("type_symbol should be Strings");
    };
    assert_eq!(sym.iter().filter(|&s| s == "S").count(), 6);
    assert_eq!(sym.iter().filter(|&s| s == "C").count(), 202);
}

#[test]
fn iterate_categories_and_columns_1crn() {
    let Some(bytes) = corpus("1crn") else {
        eprintln!("skipping iterate_categories_and_columns_1crn — corpus absent");
        return;
    };
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    // 1CRN has 53 categories; _atom_site has 21 columns.
    assert_eq!(block.categories().count(), 53);
    let atoms = block.category_by_name("_atom_site").unwrap();
    assert_eq!(atoms.columns().count(), 21);
    // Every column decodes to exactly row_count values.
    let n = atoms.row_count().get();
    for col in atoms.columns() {
        assert_eq!(col.decode().unwrap().len(), n, "{:?}", col.name());
    }
}

fn count_presence(mask: &foldparse_binarycif::Mask) -> (usize, usize, usize) {
    let present = mask
        .codes()
        .iter()
        .filter(|&&p| p == Presence::Present)
        .count();
    let na = mask
        .codes()
        .iter()
        .filter(|&&p| p == Presence::NotSpecified)
        .count();
    let unknown = mask
        .codes()
        .iter()
        .filter(|&&p| p == Presence::Unknown)
        .count();
    (present, na, unknown)
}

#[test]
fn masks_1crn_present_dot_question() {
    let Some(bytes) = corpus("1crn") else {
        eprintln!("skipping masks_1crn_present_dot_question — corpus absent");
        return;
    };
    let file = File::from_bytes(&bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();

    // Cartn_x: nil mask -> all present synthesized.
    let cartn_x = atoms.column_by_name("Cartn_x").unwrap();
    assert!(!cartn_x.has_mask());
    assert!(cartn_x.decode_mask().unwrap().all_present());

    // label_alt_id: all '.' (NotSpecified) in this single-conformer structure.
    let alt = atoms.column_by_name("label_alt_id").unwrap();
    assert!(alt.has_mask());
    assert_eq!(count_presence(&alt.decode_mask().unwrap()), (0, 327, 0));
    // decode_cells materializes the same — no stale placeholder string.
    assert_eq!(alt.decode_cells().unwrap().len(), 327);

    // pdbx_PDB_ins_code: all '?' (Unknown), distinct from NotSpecified.
    let ins = atoms.column_by_name("pdbx_PDB_ins_code").unwrap();
    assert_eq!(count_presence(&ins.decode_mask().unwrap()), (0, 0, 327));
}

#[test]
fn mask_4hhb_label_seq_id_mixed() {
    let Some(bytes) = corpus("4hhb") else {
        eprintln!("skipping mask_4hhb_label_seq_id_mixed — corpus absent");
        return;
    };
    let file = File::from_bytes(&bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    assert_eq!(atoms.row_count().get(), 4779);

    // label_seq_id mixes present (waters/hetero get '.'): 4384 present, 395 '.'.
    let seq = atoms.column_by_name("label_seq_id").unwrap();
    assert!(seq.has_mask());
    assert_eq!(count_presence(&seq.decode_mask().unwrap()), (4384, 395, 0));
    assert_eq!(seq.decode_cells().unwrap().len(), 4779);
}
