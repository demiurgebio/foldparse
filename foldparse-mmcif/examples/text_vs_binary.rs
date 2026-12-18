// SPDX-License-Identifier: BSD-3-Clause
//! DIFFERENTIAL (focused): for each structure present as both a
//! `.cif` (mmCIF text) and a `.bcif` (BinaryCIF), build the `AtomArray` by BOTH
//! paths, every row of `_atom_site` (`atom_array_rows`, so every model of an ensemble),
//! and assert the models agree. The strongest cross-validation of the text
//! reader — if the text and binary `_atom_site` bridges diverge, one is wrong.
//!
//! Usage: `text_vs_binary <cif_dir> <bcif_dir>`; pairs files by stem (PDB id).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use std::path::{Path, PathBuf};

use foldparse_binarycif::{File, atom_array_rows as bin_atom_array};
use foldparse_mmcif::{AtomArray, atom_array_rows as cif_atom_array, parse, to_mmcif};

/// Writer round-trip: `parse(to_mmcif(a))` matches `a` within tolerance.
fn round_trips(a: &AtomArray, block: &str) -> bool {
    let Ok(text) = to_mmcif(a, block) else {
        return false;
    };
    cif_array(text.as_bytes()).is_some_and(|rt| compare(a, &rt, false).is_empty())
}

fn cif_array(bytes: &[u8]) -> Option<AtomArray> {
    let text = core::str::from_utf8(bytes).ok()?;
    let doc = parse(text).ok()?;
    let cat = doc.first_data_block()?.category_by_name("atom_site")?;
    cif_atom_array(cat).ok()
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

/// First index where two float columns differ: in any bit when `exact` (both NaN
/// counts as equal), else by more than the writer round-trip's tolerance.
fn float_diff(a: &[f64], b: &[f64], exact: bool) -> Option<usize> {
    a.iter().zip(b).position(|(&x, &y)| {
        if x.is_nan() || y.is_nan() {
            x.is_nan() != y.is_nan()
        } else if exact {
            x.to_bits() != y.to_bits()
        } else {
            (x - y).abs() > 1e-3 + 1e-4 * y.abs()
        }
    })
}

fn string_diffs(t: &AtomArray, b: &AtomArray, out: &mut Vec<String>) {
    // String identity columns (dictionary-resolved to &str).
    let strings: [(&str, &_, &_); 10] = [
        ("chain_id", t.chain_id(), b.chain_id()),
        ("res_name", t.res_name(), b.res_name()),
        ("atom_name", t.atom_name(), b.atom_name()),
        ("element", t.element(), b.element()),
        ("label_entity_id", t.label_entity_id(), b.label_entity_id()),
        ("auth_seq_id", t.auth_seq_id(), b.auth_seq_id()),
        ("atom_id", t.atom_id(), b.atom_id()),
        ("ins_code", t.ins_code(), b.ins_code()),
        ("alt_id", t.alt_id(), b.alt_id()),
        ("auth_asym_id", t.auth_asym_id(), b.auth_asym_id()),
    ];
    for (name, tc, bc) in strings {
        if let Some(i) = tc.iter().zip(bc.iter()).position(|(x, y)| x != y) {
            out.push(format!("{name}[{i}]: {:?} != {:?}", tc.get(i), bc.get(i)));
        }
    }
}

fn compare(t: &AtomArray, b: &AtomArray, exact: bool) -> Vec<String> {
    let mut out = Vec::new();
    if t.len() != b.len() {
        out.push(format!("atom count {} != binary {}", t.len(), b.len()));
        return out; // length mismatch → per-row diffs are noise
    }
    string_diffs(t, b, &mut out);
    // Coordinate / scalar float columns.
    let floats: [(&str, &[f64], &[f64]); 6] = [
        ("coord_x", t.coord_x(), b.coord_x()),
        ("coord_y", t.coord_y(), b.coord_y()),
        ("coord_z", t.coord_z(), b.coord_z()),
        ("b_factor", t.b_factor(), b.b_factor()),
        ("occupancy", t.occupancy(), b.occupancy()),
        ("charge", t.charge(), b.charge()),
    ];
    for (name, tc, bc) in floats {
        if let Some(i) = float_diff(tc, bc, exact)
            && let (Some(x), Some(y)) = (tc.get(i), bc.get(i))
        {
            out.push(format!("{name}[{i}]: {x:?} != {y:?}"));
        }
    }
    if t.res_id() != b.res_id() {
        out.push("res_id differs".to_string());
    }
    if t.res_id_present() != b.res_id_present() {
        out.push("res_id_present differs".to_string());
    }
    if t.hetero() != b.hetero() {
        out.push("hetero differs".to_string());
    }
    out
}

/// What one compared pair adds to the totals.
struct Pair {
    atoms: u64,
    differs: bool,
    round_trip_failed: bool,
}

/// Compare one `.cif` against its `.bcif` and report it; `None` if the pair was not compared.
#[expect(
    clippy::large_stack_frames,
    reason = "holds the text and the binary AtomArray of one structure"
)]
fn check_pair(cif: &Path, bcif_dir: &Path) -> Option<Pair> {
    let stem = cif.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
    let bcif = bcif_dir.join(format!("{stem}.bcif"));
    if !bcif.exists() {
        return None;
    }
    let (Ok(cb), Ok(bb)) = (std::fs::read(cif), std::fs::read(&bcif)) else {
        return None;
    };
    let (Some(t), Some(b)) = (cif_array(&cb), bin_array(&bb)) else {
        println!("{stem}: SKIP (one path failed to build an AtomArray)");
        return None;
    };
    // The text and the binary of one entry hold the same floats, bit for bit.
    let d = compare(&t, &b, true);
    // Writer round-trip: parse(to_mmcif(text_array)) must equal it.
    let rt = round_trips(&t, stem);
    if d.is_empty() {
        println!(
            "{stem}: OK ({} atoms){}",
            t.len(),
            if rt { "" } else { "  WRITER ROUND-TRIP FAILED" }
        );
    } else {
        println!("{stem}: {} DISCREPANCIES ({} atoms)", d.len(), t.len());
        for m in d.iter().take(6) {
            println!("    {m}");
        }
    }
    Some(Pair {
        atoms: u64::try_from(t.len()).unwrap_or(u64::MAX),
        differs: !d.is_empty(),
        round_trip_failed: !rt,
    })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(cif_dir), Some(bcif_dir)) = (
        args.next().map(PathBuf::from),
        args.next().map(PathBuf::from),
    ) else {
        eprintln!("usage: text_vs_binary <cif_dir> <bcif_dir>");
        return;
    };
    // Corpora are gitignored/optional — skip cleanly (exit 0) on a fresh checkout.
    let Ok(entries) = std::fs::read_dir(&cif_dir) else {
        eprintln!(
            "skipping text_vs_binary — cif corpus absent at {}",
            cif_dir.display()
        );
        return;
    };
    let mut cifs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cif"))
        .collect();
    cifs.sort();

    let (mut pairs, mut atoms, mut diffs, mut rt_fail) = (0u32, 0u64, 0u32, 0u32);
    for cif in &cifs {
        let Some(pair) = check_pair(cif, &bcif_dir) else {
            continue;
        };
        pairs = pairs.saturating_add(1);
        atoms = atoms.saturating_add(pair.atoms);
        if pair.differs {
            diffs = diffs.saturating_add(1);
        }
        if pair.round_trip_failed {
            rt_fail = rt_fail.saturating_add(1);
        }
    }
    println!(
        "\n{pairs} pairs, {atoms} atoms, {diffs} with binary discrepancies, {rt_fail} with writer round-trip failures"
    );
}
