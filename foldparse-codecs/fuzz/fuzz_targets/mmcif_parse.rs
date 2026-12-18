// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the mmCIF text front end (`foldparse-mmcif`): raw bytes (valid UTF-8) ->
//! `parse` (the lexer + structural parser) -> the `_atom_site` -> `AtomArray`
//! bridge. The product contract is "never panic / OOM on adversarial input";
//! libfuzzer plus the overflow-checked profile turn any panic / OOB / arithmetic
//! overflow into a reproducible crash. The `parse` signature is `&str`, so the
//! realistic input domain is valid UTF-8 (the byte->str boundary is the caller's).
//!
//! The `_atom_site` is read by model: every selector reads what the whole split
//! (`atom_array_models`) says, and a split the grouping returns is the raw rows
//! (`atom_array_rows` and `model_column`) cut at the model numbers.
//!
//! What `atom_array_rows` returns goes to the writer: `to_mmcif` refuses it, or the
//! reader returns it from the text (`assert_mmcif_reads`).
#![no_main]

use foldparse_codecs_fuzz::{assert_column_split, assert_mmcif_reads, assert_selectors};
use foldparse_mmcif::MmcifError;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = core::str::from_utf8(data) else {
        return;
    };
    if let Ok(doc) = foldparse_mmcif::parse(text) {
        // Drive the DOM read side + the atom_site bridge. The DOM drops the leading
        // `_` from category names.
        for block in doc.data_blocks() {
            let Some(cat) = block.category_by_name("atom_site") else {
                continue;
            };
            let all = foldparse_mmcif::atom_array_models(cat);
            assert_selectors(
                &all,
                |selector| foldparse_mmcif::atom_array_model(cat, selector),
                |e| matches!(e, MmcifError::ModelNotFound { .. }),
                |e| match e {
                    MmcifError::MultipleModels { models, .. } => Some(*models),
                    _ => None,
                },
            );
            let rows = foldparse_mmcif::atom_array_rows(cat);
            let numbers = foldparse_mmcif::model_column(cat);
            if let Ok(models) = &all {
                // The grouping reads the rows and the column the raw layer reads.
                assert!(
                    rows.is_ok() && numbers.is_ok(),
                    "the split reads where the raw layer refuses: {rows:?}, {numbers:?}"
                );
                if let (Ok(flat), Ok(numbers)) = (&rows, &numbers) {
                    // The split keeps every row: model sizes sum to the flat length.
                    let total: usize = models.iter().map(|model| model.atoms.len()).sum();
                    assert_eq!(
                        total,
                        flat.len(),
                        "the models' atoms sum to the flat array's"
                    );
                    assert_column_split(models, flat, numbers.as_deref());
                    // The single-model read refuses exactly an ensemble, and is the
                    // rows else.
                    let one = foldparse_mmcif::atom_array(cat);
                    match models.len() {
                        1 => assert!(one.is_ok_and(|one| one == *flat), "one model"),
                        n => assert!(
                            matches!(
                                one,
                                Err(MmcifError::MultipleModels { models, .. })
                                    if models == n
                            ),
                            "atom_array refuses an ensemble: {one:?}"
                        ),
                    }
                }
            }
            if let Ok(flat) = rows
                && let Ok(written) = foldparse_mmcif::to_mmcif(&flat, "x")
            {
                assert_mmcif_reads(&written, &flat);
            }
        }
    }
});
