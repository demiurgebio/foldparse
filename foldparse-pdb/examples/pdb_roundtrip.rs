// SPDX-License-Identifier: BSD-3-Clause
//! DIFFERENTIAL: writer round-trip on the real .pdb corpus. For each deposited file,
//! `parse_models`, then each model `to_pdb` → `parse` again, and compare the two
//! `AtomArray`s. Deposited PDB
//! coordinates are already at the format's 3-decimal precision, so the write is lossless
//! on them and the re-parse must be **bit-identical** — this exercises `to_pdb` against
//! thousands of real records (two-char chains, insertion codes, HETATM, hybrid-36 serials
//! and resSeqs, formal charges) that the in-crate KATs only sample.
//!
//! Usage: `pdb_roundtrip <pdb_dir>`; skips cleanly if the corpus is absent.
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use std::path::PathBuf;

use foldparse_pdb::{AtomArray, Model, parse, parse_models, to_pdb};

/// The first column that differs between two arrays of equal length, or `None`.
fn first_diff(a: &AtomArray, b: &AtomArray) -> Option<String> {
    if a.len() != b.len() {
        return Some(format!("atom count {} != {}", a.len(), b.len()));
    }
    let floats: [(&str, &[f64], &[f64]); 6] = [
        ("coord_x", a.coord_x(), b.coord_x()),
        ("coord_y", a.coord_y(), b.coord_y()),
        ("coord_z", a.coord_z(), b.coord_z()),
        ("occupancy", a.occupancy(), b.occupancy()),
        ("b_factor", a.b_factor(), b.b_factor()),
        ("charge", a.charge(), b.charge()),
    ];
    for (name, ac, bc) in floats {
        // Exact equality: the round-trip is lossless on already-3-decimal data.
        if let Some(i) = ac
            .iter()
            .zip(bc)
            .position(|(x, y)| x.to_bits() != y.to_bits())
            && let (Some(x), Some(y)) = (ac.get(i), bc.get(i))
        {
            return Some(format!("{name}[{i}]: {x} != {y}"));
        }
    }
    string_diff(a, b).or_else(|| {
        if a.res_id() != b.res_id() {
            return Some("res_id differs".to_string());
        }
        if a.hetero() != b.hetero() {
            return Some("hetero differs".to_string());
        }
        None
    })
}

/// The first string column that differs, or `None`.
fn string_diff(a: &AtomArray, b: &AtomArray) -> Option<String> {
    let strings: [(&str, &_, &_); 5] = [
        ("atom_name", a.atom_name(), b.atom_name()),
        ("res_name", a.res_name(), b.res_name()),
        ("element", a.element(), b.element()),
        ("chain_id", a.chain_id(), b.chain_id()),
        ("ins_code", a.ins_code(), b.ins_code()),
    ];
    for (name, ac, bc) in strings {
        if let Some(i) = ac.iter().zip(bc.iter()).position(|(x, y)| x != y) {
            return Some(format!("{name}[{i}]: {:?} != {:?}", ac.get(i), bc.get(i)));
        }
    }
    None
}

/// `to_pdb` writes one model, so an ensemble round-trips model by model: the
/// atom count and the first discrepancy, if any.
fn roundtrip_models(models: &[Model]) -> (usize, Option<String>) {
    let mut file_atoms = 0usize;
    let mut file_diff = None;
    for Model {
        number: serial,
        atoms: original,
        ..
    } in models
    {
        file_atoms = file_atoms.saturating_add(original.len());
        let found = match to_pdb(original) {
            Ok(text) => match parse(&text) {
                Ok(reparsed) => first_diff(original, &reparsed),
                Err(e) => Some(format!("re-parse of to_pdb output FAILED: {e:?}")),
            },
            Err(e) => Some(format!("to_pdb FAILED: {e}")),
        };
        if let Some(m) = found {
            file_diff.get_or_insert(format!("model {serial}: {m}"));
        }
    }
    (file_atoms, file_diff)
}

fn main() {
    let Some(pdb_dir) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: pdb_roundtrip <pdb_dir>");
        return;
    };
    let Ok(entries) = std::fs::read_dir(&pdb_dir) else {
        eprintln!(
            "skipping pdb_roundtrip — pdb corpus absent at {}",
            pdb_dir.display()
        );
        return;
    };
    let mut pdbs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "pdb"))
        .collect();
    pdbs.sort();

    let (mut files, mut atoms, mut diffs, mut skips) = (0u32, 0u64, 0u32, 0u32);
    for pdb in &pdbs {
        let stem = pdb.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
        let Ok(bytes) = std::fs::read(pdb) else {
            continue;
        };
        let Some(text) = core::str::from_utf8(&bytes).ok() else {
            continue;
        };
        let models = match parse_models(text) {
            Ok(models) => models,
            Err(e) => {
                skips = skips.saturating_add(1);
                println!("{stem}: SKIP (parse failed: {e})");
                continue;
            }
        };
        files = files.saturating_add(1);
        let (file_atoms, file_diff) = roundtrip_models(&models);
        atoms = atoms.saturating_add(u64::try_from(file_atoms).unwrap_or(u64::MAX));
        match file_diff {
            None => println!("{stem}: OK ({file_atoms} atoms, {} models)", models.len()),
            Some(m) => {
                diffs = diffs.saturating_add(1);
                println!("{stem}: DIFF ({file_atoms} atoms) — {m}");
            }
        }
    }
    println!(
        "\n{files} files, {atoms} atoms round-tripped, {diffs} with discrepancies, {skips} skipped"
    );
    // A file the reader refused was not round-tripped; that is not a pass.
    if diffs != 0 || skips != 0 {
        std::process::exit(1);
    }
}
