// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the legacy-PDB fixed-column front end (`foldparse-pdb`): raw bytes (valid
//! UTF-8) -> `parse` and `parse_models` (record dispatch, MODEL/ENDMDL grouping,
//! hybrid-36 serial/resSeq decode, fixed and whitespace-tail column extraction, the
//! resSeq-overflow path). `parse` refuses an ensemble before building it, so
//! `parse_models` is what reaches the per-model build. Any panic / OOB /
//! overflow on adversarial input is a reproducible crash under the overflow-checked
//! fuzz profile.
//!
//! Every selector of `parse_model` reads what the whole split (`parse_models`) says,
//! and a split `parse_models` returns is the raw rows (`parse_rows`) cut at the
//! `MODEL` serials; a `MODEL` span with no atoms adds no row. The raw spans hold every
//! row, each with its span's serial, and where the split reads the file they are its
//! models' serials and sizes, and `model_spans`'.
//!
//! What `parse` returns goes to the writer and back (`assert_pdb_settled`).
#![no_main]

use foldparse_codecs_fuzz::{assert_pdb_settled, assert_selectors, assert_split};
use foldparse_pdb::{AtomArray, Limits, Model, PdbError, Rows};
use libfuzzer_sys::fuzz_target;

/// The raw spans cover the rows in order, each row numbered by its span's serial.
fn assert_spans_cover(rows: &Rows) {
    let numbered: Vec<i32> = rows
        .spans
        .iter()
        .flat_map(|&(serial, len)| core::iter::repeat_n(serial, len))
        .collect();
    if rows.spans.is_empty() {
        assert!(rows.serials.iter().all(|&s| s == 1), "no span, serial 1");
    } else {
        assert_eq!(numbered, rows.serials, "the spans number the rows");
    }
    assert_eq!(rows.serials.len(), rows.atoms.len(), "one serial per row");
}

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = core::str::from_utf8(data) {
        let atoms: Result<AtomArray, PdbError> = foldparse_pdb::parse(text);
        let all: Result<Vec<Model>, PdbError> = foldparse_pdb::parse_models(text);
        assert_selectors(
            &all,
            |selector| foldparse_pdb::parse_model(text, selector),
            |e| matches!(e, PdbError::ModelNotFound { .. }),
            |e| match e {
                PdbError::MultipleModels { models, .. } => Some(*models),
                _ => None,
            },
        );
        let raw = foldparse_pdb::parse_rows(text);
        if let Ok(rows) = &raw {
            assert_spans_cover(rows);
        }
        if let Ok(models) = &all {
            // The grouping reads the rows the raw layer reads.
            assert!(
                raw.is_ok(),
                "the split reads where parse_rows refuses: {raw:?}"
            );
            if let Ok(rows) = &raw {
                assert_split(models, &rows.atoms, &rows.serials);
                let grouped: Vec<(i32, usize)> =
                    models.iter().map(|m| (m.number, m.atoms.len())).collect();
                let spans = foldparse_pdb::model_spans(text, Limits::default());
                assert_eq!(spans.as_ref(), Ok(&grouped), "model_spans is the split");
                // A file with no MODEL record has no raw span; its one model is assumed.
                if rows.spans.is_empty() {
                    assert!(
                        matches!(models.as_slice(), [m] if m.number_assumed),
                        "no MODEL record is one model, its number assumed"
                    );
                } else {
                    assert_eq!(rows.spans, grouped, "the raw spans are the split's");
                }
            }
        }
        if let Ok(atoms) = atoms {
            assert_pdb_settled(&atoms);
        }
    }
});
