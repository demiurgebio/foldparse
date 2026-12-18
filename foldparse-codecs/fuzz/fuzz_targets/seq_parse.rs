// SPDX-License-Identifier: BSD-3-Clause
//! No-panic fuzz of the sequence front end (`foldparse-msa`): FASTA, A3M and
//! Stockholm, plus the alphabet encoder and the A3M match-column projection.
//!
//! Why this target exists: `foldparse-msa` is file-reachable, exposed to Python as
//! `parse_fasta` / `parse_a3m` / `parse_stockholm`, and was neither proved nor
//! fuzzed — covered only by the no-panic lint floor, which is a compile-time
//! *discipline*, not evidence about adversarial input. Every other reachable-from-a-
//! file surface in the workspace has a target; this closes one of three gaps.
//!
//! All three parsers take `&str`, so the input domain is valid UTF-8 — the
//! byte->str boundary belongs to the caller. One input drives all three so the
//! fuzzer's mutations are shared rather than split three ways.
#![no_main]

use foldparse_msa::SeqError;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = core::str::from_utf8(data) else {
        return;
    };

    // The three parsers over the same input: a FASTA-shaped mutation is a useful
    // A3M input and vice versa, so sharing the corpus is strictly better here.
    if let Ok(records) = foldparse_msa::parse_fasta(text) {
        // Drive the read side, and the width check that a consumer would call.
        let _width: Result<usize, SeqError> = foldparse_msa::alignment_width(&records);
        for record in &records {
            let _columns: Vec<u8> = foldparse_msa::a3m_match_columns(&record.sequence);
        }
    }

    if let Ok(records) = foldparse_msa::parse_a3m(text) {
        let _width: Result<usize, SeqError> = foldparse_msa::alignment_width(&records);
        for record in &records {
            // The integer-encode path an ML consumer actually uses. The alphabet
            // is taken from the input too, so degenerate alphabets (empty,
            // duplicate symbols, every byte) are in the search space rather than
            // fixed to the well-behaved 20-residue case.
            let alphabet: Vec<u8> = data.iter().copied().take(64).collect();
            let _encoded: Vec<u8> = foldparse_msa::encode(&record.sequence, &alphabet, b'X');
        }
    }

    if let Ok(records) = foldparse_msa::parse_stockholm(text) {
        let _width: Result<usize, SeqError> = foldparse_msa::alignment_width(&records);
    }
});
