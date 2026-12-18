// SPDX-License-Identifier: BSD-3-Clause
//! PROFILE workload for the mmCIF lexer: tokenize every `.cif` in a directory,
//! looped enough times for a measurable run. Reports throughput; with `stream` as
//! a 2nd arg, drives `next_token()` (no `Vec<Token>`) to isolate the eager
//! token-vector allocation from the tokenizing CPU.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]
use std::path::PathBuf;
use std::time::Instant;

use foldparse_mmcif::{Lexer, atom_array_rows, parse};

/// A count as a float for a printed rate.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a printed ratio; counts stay far below 2^52"
)]
fn float(n: u64) -> f64 {
    n as f64
}

fn wide(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Sanity: parse each file, report structure + check _atom_site.
fn sanity(files: &[PathBuf], texts: &[&str]) -> Result<(), Box<dyn core::error::Error>> {
    for (path, text) in files.iter().zip(texts) {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("?");
        match parse(text) {
            Ok(doc) => {
                let block = doc.first_data_block().ok_or("data block")?;
                let report = block.category_by_name("atom_site").map_or_else(
                    || "no _atom_site".to_string(),
                    |cat| match atom_array_rows(cat) {
                        Ok(arr) => format!(
                            "AtomArray {} atoms; Cartn_x[0]={:?} element[0]={:?}",
                            arr.len(),
                            arr.coord_x().first(),
                            arr.element().get(0),
                        ),
                        Err(e) => format!("atom_array_rows error: {e}"),
                    },
                );
                println!(
                    "{name}: block {:?}  {} categories  {report}",
                    block.header(),
                    block.categories().len()
                );
            }
            Err(e) => println!("{name}: PARSE ERROR: {e}"),
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: lex_scan <dir> [stream]")?;
    let stream = std::env::args().nth(2).as_deref() == Some("stream");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cif"))
        .collect();
    files.sort();
    let blobs: Vec<Vec<u8>> = files.iter().filter_map(|p| std::fs::read(p).ok()).collect();
    let total_bytes: usize = blobs.iter().map(Vec::len).sum();
    // The caller validates UTF-8 once (outside the timing loop) — the lexer now
    // takes a &str and slices it, never re-validating per token.
    let texts: Vec<&str> = blobs
        .iter()
        .filter_map(|b| core::str::from_utf8(b).ok())
        .collect();

    if std::env::args().nth(2).as_deref() == Some("parse") {
        return sanity(&files, &texts);
    }

    let iterations = 100_usize;
    let mut tokens = 0u64;
    let t = Instant::now();
    for _ in 0..iterations {
        for text in &texts {
            if stream {
                let mut lex = Lexer::new(text);
                while let Some(_tok) = lex.next_token().unwrap_or(None) {
                    tokens = tokens.saturating_add(1);
                }
            } else {
                let toks = Lexer::tokenize(text)?;
                tokens = tokens.saturating_add(wide(toks.len()));
            }
        }
    }
    let secs = t.elapsed().as_secs_f64();
    let mb = float(wide(total_bytes.saturating_mul(iterations))) / 1e6;
    println!(
        "mode {}  files {}  {:.1} MB x{} = {:.0} MB lexed  {:.0} tokens",
        if stream { "stream" } else { "tokenize" },
        blobs.len(),
        float(wide(total_bytes)) / 1e6,
        iterations,
        mb,
        float(tokens),
    );
    println!("  {secs:.3} s   {:.0} MB/s", mb / secs);
    Ok(())
}
