// SPDX-License-Identifier: BSD-3-Clause
//! BENCH (Gregg's realistic workload): the "load a structure" path — decode each
//! file's `_atom_site`, every row, into an `AtomArray` and iterate every atom reading its
//! fields. Unlike `decode_scan` (decode-everything-and-discard), this exercises
//! the columns users actually touch AND the read side, so it (a) weights any win
//! toward real usage and (b) exposes whether the model boundary re-materializes
//! the strings the codec decode now keeps compact (the (B) question).
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]
use std::path::PathBuf;

use foldparse_binarycif::{File, atom_array_rows};

/// Decode one file's `_atom_site` and fold every atom's fields into a checksum;
/// returns `(atoms, checksum)`, or `None` if any step fails.
#[expect(
    clippy::large_stack_frames,
    reason = "holds an AtomArray and its Result, about 1 KB of column headers each"
)]
fn scan(path: &PathBuf) -> Option<(u64, u64)> {
    let bytes = std::fs::read(path).ok()?;
    let file = File::from_bytes(&bytes).ok()?;
    let block = file.first_data_block().ok()?;
    let cat = block.category_by_name("_atom_site").ok()?;
    let arr = atom_array_rows(cat).ok()?;
    let atoms = u64::try_from(arr.len()).unwrap_or(u64::MAX);
    let mut checksum = 0u64;
    // Iterate every atom, reading string + coord fields (force the read path,
    // defeat dead-code elimination).
    for (((cid, rn), an), &x) in arr
        .chain_id()
        .iter()
        .zip(arr.res_name().iter())
        .zip(arr.atom_name().iter())
        .zip(arr.coord_x())
    {
        checksum = checksum
            .wrapping_add(u64::try_from(cid.len()).unwrap_or(u64::MAX))
            .wrapping_add(u64::try_from(rn.len()).unwrap_or(u64::MAX))
            .wrapping_add(u64::try_from(an.len()).unwrap_or(u64::MAX))
            .wrapping_add(x.to_bits());
    }
    Some((atoms, checksum))
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let corpus = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: decode_atomarray <dir>")?;
    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let (mut files, mut atoms, mut checksum) = (0u64, 0u64, 0u64);
    for path in &bcifs {
        let Some((n, sum)) = scan(path) else {
            continue;
        };
        files = files.saturating_add(1);
        atoms = atoms.saturating_add(n);
        checksum = checksum.wrapping_add(sum);
    }
    println!("decode_atomarray: {files} files, {atoms} atoms, checksum {checksum}");
    Ok(())
}
