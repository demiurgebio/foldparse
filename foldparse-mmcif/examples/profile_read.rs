// SPDX-License-Identifier: BSD-3-Clause
//! PROFILING harness (Brendan-Gregg-style): read every file in a directory via one of the
//! three foldParse front ends, `repeats` times, touching the built `AtomArray`'s fields so
//! the read path can't be optimised away. In-process (no per-file process spawn), so a
//! `perf record` CPU flamegraph or a `heaptrack` heap profile reflects the reader, not the
//! shell. Profile the SAME structures through each format for a fair cross-format compare.
//!
//! Usage: `profile_read <bcif|mmcif|pdb> <dir> [repeats]`  (default repeats = 50).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use std::path::{Path, PathBuf};

use foldparse_model::AtomArray;

fn wide(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn read_bcif(bytes: &[u8]) -> Option<AtomArray> {
    let file = foldparse_binarycif::File::from_bytes(bytes).ok()?;
    let cat = file
        .first_data_block()
        .ok()?
        .category_by_name("_atom_site")
        .ok()?;
    foldparse_binarycif::atom_array_rows(cat).ok()
}

fn read_mmcif(bytes: &[u8]) -> Option<AtomArray> {
    let text = core::str::from_utf8(bytes).ok()?;
    let doc = foldparse_mmcif::parse(text).ok()?;
    // The mmCIF DOM strips the leading `_` from category names (unlike BinaryCIF).
    let cat = doc.first_data_block()?.category_by_name("atom_site")?;
    foldparse_mmcif::atom_array_rows(cat).ok()
}

/// Every model is read (an ensemble is one `parse_models` call), so the timing covers
/// the whole file; only the first model is returned, so an ensemble's atom count is
/// that model's, where the mmCIF and BinaryCIF reads (`atom_array_rows`) count every
/// model.
fn read_pdb(bytes: &[u8]) -> Option<AtomArray> {
    let models = foldparse_pdb::parse_models(core::str::from_utf8(bytes).ok()?).ok()?;
    models.into_iter().next().map(|m| m.atoms)
}

/// Load the corpus bytes once; the loop measures the READER, not disk I/O.
fn load_corpus(dir: &Path, ext: &str) -> Vec<Vec<u8>> {
    let mut corpus: Vec<Vec<u8>> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == ext))
            .collect();
        paths.sort();
        for p in &paths {
            if let Ok(b) = std::fs::read(p) {
                corpus.push(b);
            }
        }
    }
    corpus
}

/// One read: the atom count and a checksum over the fields it touched.
#[expect(clippy::large_stack_frames, reason = "holds the AtomArray of one read")]
fn read_once(reader: fn(&[u8]) -> Option<AtomArray>, bytes: &[u8]) -> Option<(u64, u64)> {
    let arr = reader(bytes)?;
    let mut checksum = 0u64;
    // Force the read side: touch coords + a string column + occupancy.
    for ((&x, &occ), name) in arr
        .coord_x()
        .iter()
        .zip(arr.occupancy())
        .zip(arr.atom_name().iter())
    {
        checksum = checksum
            .wrapping_add(x.to_bits())
            .wrapping_add(occ.to_bits())
            .wrapping_add(wide(name.len()));
    }
    Some((wide(arr.len()), checksum))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(fmt), Some(dir)) = (args.next(), args.next().map(PathBuf::from)) else {
        eprintln!("usage: profile_read <bcif|mmcif|pdb> <dir> [repeats]");
        return;
    };
    let repeats: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(50);
    let reader: fn(&[u8]) -> Option<AtomArray> = match fmt.as_str() {
        "bcif" => read_bcif,
        "mmcif" | "cif" => read_mmcif,
        "pdb" => read_pdb,
        other => {
            eprintln!("unknown format {other:?}");
            return;
        }
    };
    let ext = match fmt.as_str() {
        "bcif" => "bcif",
        "pdb" => "pdb",
        _ => "cif",
    };

    let corpus = load_corpus(&dir, ext);
    if corpus.is_empty() {
        eprintln!("no .{ext} files in {}", dir.display());
        return;
    }

    let (mut files, mut atoms, mut checksum) = (0u64, 0u64, 0u64);
    for _ in 0..repeats {
        for bytes in &corpus {
            let Some((n, sum)) = read_once(reader, bytes) else {
                continue;
            };
            files = files.saturating_add(1);
            atoms = atoms.saturating_add(n);
            checksum = checksum.wrapping_add(sum);
        }
    }
    println!(
        "profile_read {fmt}: {} files x {repeats} = {files} reads, {atoms} atoms, checksum {checksum}",
        corpus.len()
    );
}
