// SPDX-License-Identifier: BSD-3-Clause
//! DIFFERENTIAL: for each structure present as both a `.pdb` (legacy) and a `.bcif`
//! (BinaryCIF), build the `AtomArray` by BOTH paths and compare. PDB is
//! author-numbered — no label scheme — so the fair comparison maps PDB's ids to the
//! BinaryCIF **auth_*** fields (label_asym_id / label_seq_id would legitimately
//! differ). Coordinates, atom/residue names, element, serial, and hetero must agree
//! outright.
//!
//! An ensemble is read model by model (`parse_models`); the BinaryCIF array holds every
//! model's rows in model order (`atom_array_rows`), so each PDB model is compared against the next run of
//! BinaryCIF rows, and the model sizes must sum to the BinaryCIF row count.
//!
//! Usage: `pdb_vs_binary <pdb_dir> <bcif_dir>`; pairs files by stem (PDB id).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use std::path::{Path, PathBuf};

use foldparse_binarycif::{File, atom_array_rows as bin_atom_array};
use foldparse_pdb::{AtomArray, Model, parse_models};

fn pdb_models(bytes: &[u8]) -> Option<Vec<Model>> {
    parse_models(core::str::from_utf8(bytes).ok()?).ok()
}

fn bin_array(bytes: &[u8]) -> Option<AtomArray> {
    let file = File::from_bytes(bytes).ok()?;
    let cat = file
        .first_data_block()
        .ok()?
        .category_by_name("_atom_site")
        .ok()?;
    bin_atom_array(cat).ok()
}

fn coord_diff(a: &[f64], b: &[f64]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(&x, &y)| (x - y).abs() > 1e-3 + 1e-4 * y.abs())
}

fn name_diffs(p: &AtomArray, b: &AtomArray, off: usize, out: &mut Vec<String>) {
    // Names/element: identical across formats. NOTE: atom_id (serial) is deliberately
    // NOT compared — PDB's serial is a file-level counter that spends a number on each
    // TER record and resets per MODEL, whereas mmCIF's _atom_site.id is a pure atom
    // index. They diverge by exactly one at every chain break (TER) and reset in NMR
    // ensembles; that is a format difference, not a parser disagreement.
    let strings: [(&str, &_, &_); 3] = [
        ("atom_name", p.atom_name(), b.atom_name()),
        ("res_name", p.res_name(), b.res_name()),
        ("element", p.element(), b.element()),
    ];
    for (name, pc, bc) in strings {
        if let Some(i) = pc.iter().zip(bc.iter().skip(off)).position(|(x, y)| x != y) {
            out.push(format!(
                "{name}[{i}]: {:?} != {:?}",
                pc.get(i),
                bc.get(off.saturating_add(i))
            ));
        }
    }
}

/// Author ids: PDB chain/res == BinaryCIF auth_asym_id / auth_seq_id.
fn author_diffs(p: &AtomArray, b: &AtomArray, off: usize, out: &mut Vec<String>) {
    let at = |i: usize| off.saturating_add(i);
    if let Some(i) = p
        .chain_id()
        .iter()
        .zip(b.auth_asym_id().iter().skip(off))
        .position(|(x, y)| x != y)
    {
        out.push(format!(
            "chain (auth)[{i}]: pdb {:?} != bcif auth {:?}",
            p.chain_id().get(i),
            b.auth_asym_id().get(at(i))
        ));
    }
    if let Some(i) = p
        .res_id()
        .iter()
        .zip(b.auth_seq_id().iter().skip(off))
        .position(|(&r, s)| s.parse::<i32>().ok() != Some(r))
    {
        out.push(format!(
            "resSeq (auth)[{i}]: pdb {} != bcif auth {:?}",
            p.res_id().get(i).copied().unwrap_or_default(),
            b.auth_seq_id().get(at(i))
        ));
    }
}

/// Compare the author-numbered view of one PDB model `p` against the BinaryCIF rows
/// `off .. off + p.len()` of `b`. `p`'s chain_id/res_id ARE the author fields; `b` is
/// compared through its auth_* fields. Indices in the messages are within the model.
fn compare(p: &AtomArray, b: &AtomArray, off: usize) -> Vec<String> {
    let mut out = Vec::new();
    let end = off.saturating_add(p.len());
    if end > b.len() {
        out.push(format!(
            "model rows {}..{} past binary's {} atoms",
            off,
            end,
            b.len()
        ));
        return out;
    }
    name_diffs(p, b, off, &mut out);
    author_diffs(p, b, off, &mut out);
    let (Some(bx), Some(by), Some(bz), Some(bh)) = (
        b.coord_x().get(off..),
        b.coord_y().get(off..),
        b.coord_z().get(off..),
        b.hetero().get(off..end),
    ) else {
        return out;
    };
    let floats: [(&str, &[f64], &[f64]); 3] = [
        ("coord_x", p.coord_x(), bx),
        ("coord_y", p.coord_y(), by),
        ("coord_z", p.coord_z(), bz),
    ];
    for (name, pc, bc) in floats {
        if let Some(i) = coord_diff(pc, bc)
            && let (Some(x), Some(y)) = (pc.get(i), bc.get(i))
        {
            out.push(format!("{name}[{i}]: {x} != {y}"));
        }
    }
    if p.hetero() != bh {
        out.push("hetero differs".to_string());
    }
    out
}

/// What one `.pdb` adds to the totals.
enum Outcome {
    /// No `.bcif` of that stem, or a file that could not be read.
    Absent,
    /// One path failed to build an `AtomArray`.
    Skipped,
    Compared {
        atoms: u64,
        differs: bool,
    },
}

/// Compare one `.pdb` against its `.bcif` and report it.
#[expect(
    clippy::large_stack_frames,
    reason = "holds the BinaryCIF AtomArray of one structure"
)]
fn check_pair(pdb: &Path, bcif_dir: &Path) -> Outcome {
    let stem = pdb.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
    let bcif = bcif_dir.join(format!("{stem}.bcif"));
    if !bcif.exists() {
        return Outcome::Absent;
    }
    let (Ok(pb), Ok(bb)) = (std::fs::read(pdb), std::fs::read(&bcif)) else {
        return Outcome::Absent;
    };
    let (Some(models), Some(b)) = (pdb_models(&pb), bin_array(&bb)) else {
        println!("{stem}: SKIP (one path failed to build an AtomArray)");
        return Outcome::Skipped;
    };
    let mut d = Vec::new();
    let mut off = 0;
    for Model {
        number: serial,
        atoms: p,
        ..
    } in &models
    {
        d.extend(
            compare(p, &b, off)
                .into_iter()
                .map(|m| format!("model {serial}: {m}")),
        );
        off = off.saturating_add(p.len());
    }
    if off != b.len() {
        d.push(format!("atom count {off} != binary {}", b.len()));
    }
    if d.is_empty() {
        println!("{stem}: OK ({off} atoms, {} models)", models.len());
    } else {
        println!(
            "{stem}: {} discrepancies (pdb {off} / bcif {} atoms)",
            d.len(),
            b.len()
        );
        for m in d.iter().take(6) {
            println!("    {m}");
        }
    }
    Outcome::Compared {
        atoms: u64::try_from(off).unwrap_or(u64::MAX),
        differs: !d.is_empty(),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(pdb_dir), Some(bcif_dir)) = (
        args.next().map(PathBuf::from),
        args.next().map(PathBuf::from),
    ) else {
        eprintln!("usage: pdb_vs_binary <pdb_dir> <bcif_dir>");
        std::process::exit(2);
    };
    let Ok(entries) = std::fs::read_dir(&pdb_dir) else {
        eprintln!(
            "skipping pdb_vs_binary — pdb corpus absent at {}",
            pdb_dir.display()
        );
        return;
    };
    let mut pdbs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "pdb"))
        .collect();
    pdbs.sort();

    let (mut pairs, mut atoms, mut diffs, mut skips) = (0u32, 0u64, 0u32, 0u32);
    for pdb in &pdbs {
        match check_pair(pdb, &bcif_dir) {
            Outcome::Absent => {}
            Outcome::Skipped => skips = skips.saturating_add(1),
            Outcome::Compared { atoms: n, differs } => {
                pairs = pairs.saturating_add(1);
                atoms = atoms.saturating_add(n);
                if differs {
                    diffs = diffs.saturating_add(1);
                }
            }
        }
    }
    println!(
        "\n{pairs} pairs, {atoms} pdb atoms, {diffs} structures with discrepancies, {skips} skipped"
    );

    // This example is run as a CI gate (`make pdb-differential`). Exit
    // non-zero on any discrepancy — and on an empty corpus, because "compared
    // nothing" and "compared everything and agreed" must not look identical.
    if pairs == 0 {
        eprintln!("pdb_vs_binary: FAIL — no PDB/BinaryCIF pairs found; the corpus is missing");
        std::process::exit(1);
    }
    if diffs != 0 {
        eprintln!("pdb_vs_binary: FAIL — {diffs} structures disagree");
        std::process::exit(1);
    }
    // A pair one reader refused was compared by neither; that is not agreement.
    if skips != 0 {
        eprintln!("pdb_vs_binary: FAIL — {skips} pairs could not be read by one path");
        std::process::exit(1);
    }
}
