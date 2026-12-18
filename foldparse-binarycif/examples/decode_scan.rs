// SPDX-License-Identifier: BSD-3-Clause
//! decode-scan — decode every column of every `.bcif` in a corpus with foldParse's
//! own reader and count failures. No oracle: a pure-Rust "does every column decode
//! without error" sweep — the Result-clean / no-panic guarantee exercised across
//! the real archive. The per-batch reports are summed by `archive-harness-aggregate.py`.
//!
//! This is tooling, not product code.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]

use std::path::PathBuf;

use foldparse_binarycif::File;

#[expect(
    clippy::arithmetic_side_effects,
    reason = "tallies over a local corpus, bounded by its file and column counts"
)]
fn main() -> Result<(), Box<dyn core::error::Error>> {
    let corpus = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: decode_scan <corpus_dir>")?;
    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .map_err(|e| format!("read corpus {}: {e}", corpus.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let mut files = 0u64;
    let mut files_open_error = 0u64;
    let mut files_with_error = 0u64;
    let mut cols = 0u64;
    let mut col_errors = 0u64;

    for path in &bcifs {
        files += 1;
        let Ok(bytes) = std::fs::read(path) else {
            files_open_error += 1;
            continue;
        };
        let Ok(file) = File::from_bytes(&bytes) else {
            files_open_error += 1;
            continue;
        };
        let mut ferr = false;
        for block in file.data_blocks() {
            for cat in block.categories() {
                for col in cat.columns() {
                    cols += 1;
                    if col.decode().is_err() {
                        col_errors += 1;
                        ferr = true;
                    }
                }
            }
        }
        if ferr {
            files_with_error += 1;
        }
    }

    println!("# decode-scan (foldParse pure-Rust decode, no oracle)\n");
    println!(
        "- files: {files} | files_open_error: {files_open_error} | files_with_error: {files_with_error}"
    );
    println!("- columns decoded: {cols} | column_decode_errors: {col_errors}");
    Ok(())
}
