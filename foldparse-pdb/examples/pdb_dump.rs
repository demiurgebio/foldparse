// SPDX-License-Identifier: BSD-3-Clause
//! DIFFERENTIAL dump: parse every `.pdb` in a directory with foldParse and emit its
//! author-view AtomArray columns as JSON, for `scripts/gemmi-oracle.py` to compare against
//! gemmi's independent reader (an out-of-process oracle — clean-room, behavior only).
//!
//! Emits, per structure, parallel columns: chain / seq / resname / name / elem (upper) /
//! x / y / z / occ / b / het. Atoms are every model's ATOM/HETATM records in file order
//! (`parse_models`, TER skipped), matching the oracle flattened over its models.
//!
//! Usage: `pdb_dump <pdb_dir> [out.json]` (default `/tmp/foldparse-pdb-dump.json`).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use core::fmt::Write as _;
use std::path::PathBuf;

use foldparse_pdb::{AtomArray, Model, parse_models};

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: pdb_dump <pdb_dir> [out.json]");
        return Ok(());
    };
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/foldparse-pdb-dump.json".to_string());

    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipping pdb_dump — pdb corpus absent at {}", dir.display());
        return Ok(());
    };
    let mut pdbs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "pdb"))
        .collect();
    pdbs.sort();

    let mut json = String::from("{\"structures\":[");
    let (mut n_struct, mut n_atoms) = (0u32, 0u64);
    for path in &pdbs {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Some(text) = core::str::from_utf8(&bytes).ok() else {
            continue;
        };
        let Ok(models) = parse_models(text) else {
            eprintln!("{stem}: parse failed");
            continue;
        };
        if n_struct != 0 {
            json.push(',');
        }
        let found: usize = models.iter().map(|m| m.atoms.len()).sum();
        n_atoms = n_atoms.saturating_add(u64::try_from(found).unwrap_or(u64::MAX));
        structure_json(&mut json, stem, &models)?;
        n_struct = n_struct.saturating_add(1);
    }
    json.push_str("]}");
    std::fs::write(&out, &json)?;
    println!("pdb_dump: {n_struct} structures, {n_atoms} atoms -> {out}");
    Ok(())
}

/// One structure's columns, its models' atoms in file order.
fn structure_json(json: &mut String, stem: &str, models: &[Model]) -> core::fmt::Result {
    let arrays = || models.iter().map(|m| &m.atoms);
    write!(json, "{{\"stem\":")?;
    json_str(json, stem)?;
    let n: usize = arrays().map(AtomArray::len).sum();
    write!(json, ",\"n\":{n}")?;
    // String columns (author view: chain_id == auth in PDB).
    str_col(json, "chain", arrays().flat_map(|a| a.chain_id().iter()))?;
    str_col(json, "resname", arrays().flat_map(|a| a.res_name().iter()))?;
    str_col(json, "name", arrays().flat_map(|a| a.atom_name().iter()))?;
    str_col(json, "elem", arrays().flat_map(|a| a.element().iter()))?;
    // Integer + float columns.
    int_col(json, "seq", arrays().flat_map(AtomArray::res_id))?;
    float_col(json, "x", arrays().flat_map(AtomArray::coord_x))?;
    float_col(json, "y", arrays().flat_map(AtomArray::coord_y))?;
    float_col(json, "z", arrays().flat_map(AtomArray::coord_z))?;
    float_col(json, "occ", arrays().flat_map(AtomArray::occupancy))?;
    float_col(json, "b", arrays().flat_map(AtomArray::b_factor))?;
    bool_col(json, "het", arrays().flat_map(AtomArray::hetero))?;
    json.push('}');
    Ok(())
}

fn str_col<'a>(
    json: &mut String,
    key: &str,
    values: impl Iterator<Item = &'a str>,
) -> core::fmt::Result {
    write!(json, ",\"{key}\":[")?;
    for (i, value) in values.enumerate() {
        if i != 0 {
            json.push(',');
        }
        json_str(json, value)?;
    }
    json.push(']');
    Ok(())
}

fn int_col<'a>(
    json: &mut String,
    key: &str,
    values: impl Iterator<Item = &'a i32>,
) -> core::fmt::Result {
    write!(json, ",\"{key}\":[")?;
    for (i, value) in values.enumerate() {
        write!(json, "{}{value}", if i != 0 { "," } else { "" })?;
    }
    json.push(']');
    Ok(())
}

fn float_col<'a>(
    json: &mut String,
    key: &str,
    values: impl Iterator<Item = &'a f64>,
) -> core::fmt::Result {
    write!(json, ",\"{key}\":[")?;
    for (i, value) in values.enumerate() {
        write!(json, "{}{value}", if i != 0 { "," } else { "" })?;
    }
    json.push(']');
    Ok(())
}

fn bool_col<'a>(
    json: &mut String,
    key: &str,
    values: impl Iterator<Item = &'a bool>,
) -> core::fmt::Result {
    write!(json, ",\"{key}\":[")?;
    for (i, value) in values.enumerate() {
        write!(
            json,
            "{}{}",
            if i != 0 { "," } else { "" },
            u8::from(*value)
        )?;
    }
    json.push(']');
    Ok(())
}

fn json_str(json: &mut String, s: &str) -> core::fmt::Result {
    json.push('"');
    for c in s.chars() {
        match c {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                write!(json, "\\u{:04x}", u32::from(c))?;
            }
            c => json.push(c),
        }
    }
    json.push('"');
    Ok(())
}
