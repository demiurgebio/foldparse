// SPDX-License-Identifier: BSD-3-Clause
//! Real-entry biological-assembly KAT: generate an assembly from a
//! known icosahedral capsid and assert the replication factor. A parser that only reads coordinates produces the asymmetric
//! unit, not the assembly — the exact 60× ratio catches that regression.
//!
//! Skips when the gitignored corpus is absent, unless `FOLDPARSE_REQUIRE_CORPUS=1`. Populate it from any BinaryCIF
//! mirror, e.g. `gunzip -c <mirror>/2b/2buk.bcif.gz > tests/data/bcif/2buk.bcif`.
#![allow(
    clippy::large_stack_frames,
    reason = "the test holds the asymmetric unit and its assembly on the host stack"
)]

extern crate alloc;

mod common;

use alloc::collections::BTreeSet;
use common::corpus;
use core::num::NonZeroUsize;
use foldparse_binarycif::{
    BinarycifError, File, ModelSelector, assembly, assembly_from, atom_array, atom_array_model,
};

#[test]
fn capsid_2buk_assembly_is_exactly_60_fold() {
    let Some(bytes) = corpus("2buk") else {
        eprintln!(
            "skipping capsid_2buk_assembly — corpus absent (place tests/data/bcif/2buk.bcif)"
        );
        return;
    };
    let file = File::from_bytes(&bytes).expect("parse 2buk.bcif");
    let block = file.first_data_block().expect("data block");

    // Asymmetric unit: 1588 atoms across 5 chains (the icosahedral asymmetric set).
    let asym = atom_array(block.category_by_name("_atom_site").expect("_atom_site"))
        .expect("decode asymmetric unit");
    assert_eq!(asym.len(), 1588, "2buk asymmetric-unit atom count");
    let asym_chains: BTreeSet<&str> = asym.chain_id().iter().collect();
    assert_eq!(asym_chains.len(), 5, "2buk asymmetric-unit chain count");

    // Biological assembly "1": 60-fold icosahedral NCS — every chain replicated
    // 60×. 1588 × 60 = 95280 atoms; 5 × 60 = 300 chains, all distinct.
    let out = assembly(block, "1", ModelSelector::Only)
        .expect("generate assembly 1")
        .atoms;
    assert_eq!(out.len(), 95280, "2buk assembly atom count (1588 × 60)");
    assert_eq!(out.len(), asym.len() * 60, "exact 60-fold replication");
    let chains: BTreeSet<&str> = out.chain_id().iter().collect();
    assert_eq!(
        chains.len(),
        300,
        "2buk assembly chain count (5 × 60), all unique"
    );
}

#[test]
fn nmr_1l2y_assembly_refuses_the_ensemble_and_builds_one_model_given() {
    let Some(bytes) = corpus("1l2y") else {
        eprintln!("skipping nmr_1l2y_assembly — corpus absent (place tests/data/bcif/1l2y.bcif)");
        return;
    };
    let file = File::from_bytes(&bytes).expect("parse 1l2y.bcif");
    let block = file.first_data_block().expect("data block");
    // 38 models of 304 atoms: an ensemble, refused without a model.
    let refused = assembly(block, "1", ModelSelector::Only).err();
    assert!(
        matches!(
            refused,
            Some(BinarycifError::MultipleModels { models: 38, .. })
        ),
        "{refused:?}"
    );
    // Assembly "1" of the last model is chain A under the identity.
    let atoms = block.category_by_name("_atom_site").expect("_atom_site");
    let last = atom_array_model(atoms, ModelSelector::NthFromLast(NonZeroUsize::MIN))
        .expect("read the last model");
    assert_eq!(last.number, 38);
    let out = assembly_from(block, &last.atoms, "1").expect("generate assembly 1");
    assert_eq!(out.len(), 304, "1l2y assembly atom count (one model)");
    // assembly with the selector: the same atoms, with the number.
    let model = assembly(block, "1", ModelSelector::Number(38)).expect("model 38's assembly");
    assert_eq!((model.number, &model.atoms), (38, &out));
}
