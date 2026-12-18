// SPDX-License-Identifier: BSD-3-Clause
//! file-roundtrip — WHOLE-FILE decode→encode→decode validation over a corpus.
//!
//! For every `.bcif` in the corpus dir: parse it, decode every column + mask into
//! an owned snapshot, re-serialize that snapshot to BinaryCIF bytes, parse THOSE
//! bytes, decode again, and re-serialize. The two serializations must be
//! byte-identical — i.e. the decode→encode pipeline is a fixed point. This is the
//! whole-file upgrade of the per-codec `codec_roundtrip` tier (which only
//! re-encodes individual integer columns); it exercises the MessagePack writer,
//! the StringArray/ByteArray encoders, and the mask path on real archive data.
//!
//! Why a byte fixed-point and not `OwnedFile == OwnedFile`: real structures carry
//! NaN coordinates (unresolved atoms), and `NaN != NaN` would report false
//! mismatches. Serialization is deterministic and bitwise (floats → LE bytes), so
//! comparing the re-serialized bytes compares the data NaN-correctly.
//!
//! A "mismatch" (the two serializations differ) is a HARD failure; an "error" (a
//! file foldParse cannot even decode) is decode-scan's job, not a roundtrip
//! defect — counted and skipped. Like the other archive-harness examples this
//! always exits 0 and reports counts in its stdout; the aggregator turns a
//! non-zero mismatch total into the FAIL verdict (and the harness keys resume off
//! the saved report, so a non-zero exit here would wrongly discard it).
//!
//! Tooling, not product code.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]

use std::path::{Path, PathBuf};

use foldparse_binarycif::{File, decode_to_owned, serialize};

/// Decode→encode a file once, returning the serialized bytes, or `None` if the
/// file cannot be decoded/encoded (a decode-scan concern, not a roundtrip one).
fn reencode(bytes: &[u8]) -> Option<Vec<u8>> {
    let file = File::from_bytes(bytes).ok()?;
    let owned = decode_to_owned(&file).ok()?;
    serialize(&owned).ok()
}

/// What became of one corpus file.
enum Verdict {
    Ok,
    Mismatch,
    Error,
}

/// Decode→encode→decode→encode one file and compare the two serializations.
fn check(path: &Path) -> Verdict {
    let Ok(bytes) = std::fs::read(path) else {
        return Verdict::Error;
    };
    // First pass: original wire bytes → owned → serialized bytes1.
    let Some(bytes1) = reencode(&bytes) else {
        return Verdict::Error;
    };
    // Second pass: bytes1 → owned → serialized bytes2. The pipeline is correct
    // iff it has reached a fixed point (bytes1 == bytes2).
    let Some(bytes2) = reencode(&bytes1) else {
        return Verdict::Error;
    };
    if bytes1 == bytes2 {
        Verdict::Ok
    } else {
        Verdict::Mismatch
    }
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let corpus = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: file_roundtrip <corpus_dir>")?;
    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .map_err(|e| format!("read corpus {}: {e}", corpus.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let mut files = 0u64;
    let mut ok = 0u64;
    let mut mismatch = 0u64;
    let mut error = 0u64;
    let mut first_mismatch: Option<String> = None;

    for path in &bcifs {
        files = files.saturating_add(1);
        match check(path) {
            Verdict::Ok => ok = ok.saturating_add(1),
            Verdict::Error => error = error.saturating_add(1),
            Verdict::Mismatch => {
                mismatch = mismatch.saturating_add(1);
                if first_mismatch.is_none() {
                    first_mismatch = Some(
                        path.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into()),
                    );
                }
            }
        }
    }

    println!("# file-roundtrip (whole-file decode->encode->decode fixed point)\n");
    println!("- files:     {files}");
    println!("- ok:        {ok}");
    println!("- mismatch:  **{mismatch}**");
    println!("- error:     {error} (undecodable — decode-scan's job, not roundtrip)");
    if let Some(name) = &first_mismatch {
        println!("- first mismatch: `{name}`");
    }
    Ok(())
}
