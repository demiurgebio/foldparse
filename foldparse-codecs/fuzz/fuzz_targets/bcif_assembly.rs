// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of biological-assembly expansion (`foldparse_binarycif::assembly`):
//! raw BinaryCIF bytes -> `_pdbx_struct_oper_list` + `_pdbx_struct_assembly_gen`
//! -> operator-expression parse -> transform composition -> replicated `AtomArray`.
//!
//! Assembly expansion is a MULTIPLYING operation — operator count x chain count x
//! atom count. The atom limit and the per-category decode budget are part of what is
//! under test: a growth path that escapes them should show up here as an OOM, which
//! is a finding, not noise.
//!
//! The same `_atom_site` is read by model: every selector reads what the whole split
//! (`atom_array_models`) says, and the split is the raw rows (`atom_array_rows` and
//! `model_column`).
#![no_main]

use core::num::NonZeroUsize;
use foldparse_binarycif::{
    BinarycifError, Limits, Model, ModelSelector, Result, assembly, atom_array, atom_array_model,
    atom_array_models, atom_array_rows, model_column,
};
use foldparse_codecs_fuzz::{assert_column_split, assert_selectors};
use libfuzzer_sys::fuzz_target;

/// Below `MAX_ASSEMBLY_ATOMS` (2^26), whose expansion needs about 7 GB, so a legal
/// capsid such as 1m4x (16 million atoms) is refused rather than expanded.
const MAX_ATOMS: usize = 1 << 20;

fuzz_target!(|data: &[u8]| {
    let Ok(file) = foldparse_binarycif::File::from_bytes(data) else {
        return;
    };
    let mut limits = Limits::default();
    limits.max_assembly_atoms = MAX_ATOMS;
    let file = file.with_limits(limits);
    let Ok(block) = file.first_data_block() else {
        return;
    };

    // Assembly ids are strings from the file; "1" is the overwhelmingly common
    // real id, and a mutated file can name anything, so try the conventional one
    // plus whatever the input's own first bytes spell. The first model, and the
    // only one of an ensemble.
    let first = ModelSelector::Nth(NonZeroUsize::MIN);
    let _expanded: Result<Model> = assembly(block, "1", first);
    let _expanded: Result<Model> = assembly(block, "1", ModelSelector::Only);

    if let Ok(id) = core::str::from_utf8(data.get(..4).unwrap_or_default()) {
        let _expanded: Result<Model> = assembly(block, id, first);
    }

    let Ok(atoms) = block.category_by_name("_atom_site") else {
        return;
    };
    // Every selector reads what the split says. The one exception is the decode budget:
    // the split charges every model's copy of its strings, a selector one model's, so a
    // split over the budget can leave one model under it.
    let all = atom_array_models(atoms);
    if !matches!(all, Err(BinarycifError::DecodedSizeTooLarge { .. })) {
        assert_selectors(
            &all,
            |selector| atom_array_model(atoms, selector),
            |e| matches!(e, BinarycifError::ModelNotFound { .. }),
            |e| match e {
                BinarycifError::MultipleModels { models, .. } => Some(*models),
                _ => None,
            },
        );
    }
    // The grouping reads the rows and the column the raw layer reads, so a split the
    // grouping returns is one the raw layer returns the rows of.
    let rows = atom_array_rows(atoms);
    let numbers = model_column(atoms);
    let Ok(models) = all else {
        return;
    };
    assert!(
        rows.is_ok() && numbers.is_ok(),
        "the split reads where the raw layer refuses: {rows:?}, {numbers:?}"
    );
    let (Ok(rows), Ok(numbers)) = (rows, numbers) else {
        return;
    };
    // The split keeps every row: model sizes sum to the flat length.
    let flat_len = rows.len();
    let total: usize = models.iter().map(|model| model.atoms.len()).sum();
    assert_eq!(total, flat_len, "the models' atoms sum to the flat array's");
    assert_column_split(&models, &rows, numbers.as_deref());
    // The single-model read and an assembly refuse exactly an ensemble.
    let refused = |e: Option<&BinarycifError>| {
        matches!(
            e,
            Some(BinarycifError::MultipleModels { models: n, .. }) if *n == models.len()
        )
    };
    let one = atom_array(atoms);
    assert_eq!(
        refused(one.as_ref().err()),
        models.len() > 1,
        "atom_array: {one:?}"
    );
    if models.len() > 1 {
        let whole = assembly(block, "1", ModelSelector::Only);
        assert!(
            refused(whole.as_ref().err()),
            "assembly refuses an ensemble: {whole:?}"
        );
    }
});
