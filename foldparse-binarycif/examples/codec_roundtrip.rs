// SPDX-License-Identifier: BSD-3-Clause
//! codec-roundtrip — corpus-driven encoder validation. For every integer column
//! foldParse decodes from the real archive, re-encode it with each codec that has
//! an encoder (byte_array, delta, run_length) and decode again; the result must
//! equal the original. This exercises the encoders against real-world value
//! distributions, not just hand-written KATs.
//!
//! This is a per-codec roundtrip on decoded integer columns, not a whole-file
//! decode->encode->decode re-serialization. A
//! "mismatch" (encode->decode != original) is a hard failure; "error" counts an
//! encoder/decoder that refused the input (a documented limitation, not a defect).
//!
//! Tooling, not product code.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]

use std::path::PathBuf;

use foldparse_binarycif::File;
use foldparse_codecs::{
    Column, DataType,
    codecs::{byte_array, delta, run_length},
};

/// The `DataType` of an integer column, or `None` for floats/strings.
fn int_type(col: &Column) -> Option<DataType> {
    Some(match col {
        Column::I8(_) => DataType::I8,
        Column::I16(_) => DataType::I16,
        Column::I32(_) => DataType::I32,
        Column::U8(_) => DataType::U8,
        Column::U16(_) => DataType::U16,
        Column::U32(_) => DataType::U32,
        _ => return None,
    })
}

/// An integer column widened to `i32`, or `None` for floats/strings or a `u32`
/// value that does not fit in `i32` (delta/run_length operate on `i32` streams).
fn as_i32(col: &Column) -> Option<Vec<i32>> {
    match col {
        Column::I8(v) => Some(v.iter().map(|&x| i32::from(x)).collect()),
        Column::I16(v) => Some(v.iter().map(|&x| i32::from(x)).collect()),
        Column::I32(v) => Some(v.clone()),
        Column::U8(v) => Some(v.iter().map(|&x| i32::from(x)).collect()),
        Column::U16(v) => Some(v.iter().map(|&x| i32::from(x)).collect()),
        Column::U32(v) => v.iter().map(|&x| i32::try_from(x).ok()).collect(),
        _ => None,
    }
}

/// How one encode->decode attempt came out.
#[derive(Clone, Copy)]
enum Outcome {
    Identical,
    Mismatch,
    Error,
}

/// `[attempted, mismatch, error]` for one codec.
#[derive(Default)]
struct Tally {
    attempted: u64,
    mismatch: u64,
    error: u64,
}

impl Tally {
    fn record(&mut self, outcome: Outcome) {
        self.attempted = self.attempted.saturating_add(1);
        match outcome {
            Outcome::Identical => {}
            Outcome::Mismatch => self.mismatch = self.mismatch.saturating_add(1),
            Outcome::Error => self.error = self.error.saturating_add(1),
        }
    }
}

/// Compare a decode result against the column it should reproduce.
fn judge<E>(decoded: Result<Column, E>, target: &Column) -> Outcome {
    match decoded {
        Ok(rt) if rt == *target => Outcome::Identical,
        Ok(_) => Outcome::Mismatch,
        Err(_) => Outcome::Error,
    }
}

/// Round-trip one decoded column through every codec that applies to it.
fn roundtrip_column(decoded: &Column, ba: &mut Tally, dl: &mut Tally, rl: &mut Tally) {
    // byte_array: roundtrip the native integer column
    if let Some(dt) = int_type(decoded) {
        ba.record(match byte_array::encode(decoded) {
            Ok(b) => judge(byte_array::decode(&b, dt), decoded),
            Err(_) => Outcome::Error,
        });
    }
    // delta + run_length: i32-stream codecs
    if let Some(vals) = as_i32(decoded) {
        let target = Column::I32(vals.clone());
        let (origin, deltas) = delta::encode_i32(&vals);
        dl.record(judge(delta::decode(&Column::I32(deltas), origin), &target));
        rl.record(match run_length::encode_i32(&vals) {
            Ok(enc) => judge(
                run_length::decode(&Column::I32(enc), DataType::I32, vals.len()),
                &target,
            ),
            Err(_) => Outcome::Error,
        });
    }
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let corpus = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: codec_roundtrip <corpus_dir>")?;
    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .map_err(|e| format!("read corpus {}: {e}", corpus.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let mut files = 0u64;
    let (mut ba, mut dl, mut rl) = (Tally::default(), Tally::default(), Tally::default());

    for path in &bcifs {
        files = files.saturating_add(1);
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(file) = File::from_bytes(&bytes) else {
            continue;
        };
        for block in file.data_blocks() {
            for cat in block.categories() {
                for col in cat.columns() {
                    let Ok(decoded) = col.decode() else { continue }; // decode failures are decode-scan's job
                    roundtrip_column(&decoded, &mut ba, &mut dl, &mut rl);
                }
            }
        }
    }

    let mismatches = ba
        .mismatch
        .saturating_add(dl.mismatch)
        .saturating_add(rl.mismatch);
    println!("# codec-roundtrip (per-codec encode->decode identity on real integer columns)\n");
    println!("- files: {files}");
    println!(
        "- byte_array: attempted {} | mismatch {} | error {}",
        ba.attempted, ba.mismatch, ba.error
    );
    println!(
        "- delta:      attempted {} | mismatch {} | error {}",
        dl.attempted, dl.mismatch, dl.error
    );
    println!(
        "- run_length: attempted {} | mismatch {} | error {}",
        rl.attempted, rl.mismatch, rl.error
    );
    println!("- TOTAL roundtrip mismatches: **{mismatches}**");
    Ok(())
}
