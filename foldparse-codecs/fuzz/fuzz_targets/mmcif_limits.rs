// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the mmCIF reader's `Limits`: one text read under two limit
//! settings, the second at least the first in every field. The input is 16 bytes,
//! two for each field of each setting (`foldparse_codecs_fuzz::limit`), then the
//! text. No setting makes a read panic, and a limit only refuses: unless the tighter
//! read stopped at a limit, the looser read returns the same document, models or
//! error.
#![no_main]

use foldparse_codecs_fuzz::{limit, limit_bytes, limits_agree, ordered, outcome, same_models};
use foldparse_mmcif::{
    Limits, MAX_CODE_LEN, MAX_LINE_LEN, MAX_MODELS, MAX_NAME_LEN, MmcifError,
    atom_array_models_with_limits, parse_with_limits,
};
use libfuzzer_sys::fuzz_target;

/// A setting from its bytes, in the order of the fields of `Limits`.
fn limits(bytes: [[u8; 2]; 4]) -> [usize; 4] {
    let [line, name, code, models] = bytes;
    [
        limit(line, MAX_LINE_LEN, usize::MAX),
        limit(name, MAX_NAME_LEN, usize::MAX),
        limit(code, MAX_CODE_LEN, usize::MAX),
        limit(models, MAX_MODELS, usize::MAX),
    ]
}

fn setting(fields: [usize; 4]) -> Limits {
    let [line, name, code, models] = fields;
    let mut limits = Limits::default();
    limits.max_line_len = line;
    limits.max_name_len = name;
    limits.max_code_len = code;
    limits.max_models = models;
    limits
}

/// Whether `error` is a refusal by a field of `Limits`.
fn is_limit(error: &MmcifError) -> bool {
    matches!(
        error,
        MmcifError::LineTooLong { .. }
            | MmcifError::NameTooLong { .. }
            | MmcifError::CodeTooLong { .. }
            | MmcifError::TooManyModels { .. }
    )
}

fuzz_target!(|data: &[u8]| {
    let Some((first, data)) = limit_bytes::<4>(data) else {
        return;
    };
    let Some((second, data)) = limit_bytes::<4>(data) else {
        return;
    };
    let Ok(text) = core::str::from_utf8(data) else {
        return;
    };
    let (tight, loose) = ordered(limits(first), limits(second));

    let (a, b) = (
        parse_with_limits(text, setting(tight)),
        parse_with_limits(text, setting(loose)),
    );
    assert!(
        limits_agree(&a, &b, is_limit, |x, y| x == y),
        "parse under {tight:?} and {loose:?}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
    // The two documents are the same one, or there is none to read models from.
    let Ok(doc) = a else {
        return;
    };
    for block in doc.data_blocks() {
        let Some(atom_site) = block.category_by_name("atom_site") else {
            continue;
        };
        let (a, b) = (
            atom_array_models_with_limits(atom_site, setting(tight)),
            atom_array_models_with_limits(atom_site, setting(loose)),
        );
        assert!(
            limits_agree(&a, &b, is_limit, |x, y| same_models(x, y)),
            "models under {tight:?} and {loose:?}: {} and {}",
            outcome(&a),
            outcome(&b)
        );
    }
});
