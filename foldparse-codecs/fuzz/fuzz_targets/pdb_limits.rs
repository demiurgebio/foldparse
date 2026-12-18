// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the PDB reader's `Limits`: one text read under two settings of
//! `max_models`, the second at least the first. The input is 4 bytes, two for each
//! setting (`foldparse_codecs_fuzz::limit`), then the text. No setting makes the
//! read panic, and the limit only refuses: unless the tighter read stopped at it,
//! the looser read returns the same models or error.
#![no_main]

use foldparse_codecs_fuzz::{limit, limit_bytes, limits_agree, ordered, outcome, same_models};
use foldparse_pdb::{Limits, MAX_MODELS, PdbError, parse_models_with_limits};
use libfuzzer_sys::fuzz_target;

fn setting(max_models: usize) -> Limits {
    let mut limits = Limits::default();
    limits.max_models = max_models;
    limits
}

fuzz_target!(|data: &[u8]| {
    let Some(([first, second], data)) = limit_bytes::<2>(data) else {
        return;
    };
    let Ok(text) = core::str::from_utf8(data) else {
        return;
    };
    let ([tight], [loose]) = ordered(
        [limit(first, MAX_MODELS, usize::MAX)],
        [limit(second, MAX_MODELS, usize::MAX)],
    );
    let (a, b) = (
        parse_models_with_limits(text, setting(tight)),
        parse_models_with_limits(text, setting(loose)),
    );
    assert!(
        limits_agree(
            &a,
            &b,
            |error| matches!(error, PdbError::TooManyModels { .. }),
            |x, y| same_models(x, y)
        ),
        "parse_models under max_models {tight} and {loose}: {} and {}",
        outcome(&a),
        outcome(&b)
    );
});
