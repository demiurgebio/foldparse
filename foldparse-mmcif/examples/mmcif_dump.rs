// SPDX-License-Identifier: BSD-3-Clause
//! DIFFERENTIAL dump: read every `.cif` in a directory with foldParse's mmCIF text reader and
//! emit its AtomArray columns as JSON, for `scripts/gemmi-mmcif-oracle.py` to compare against
//! gemmi's CIF table layer (an out-of-process oracle — clean-room, behavior only).
//!
//! Emits, per structure, parallel columns, one row per `_atom_site` row of the first data
//! block, every model's rows in file order (`atom_array_models`): model, id, label_asym,
//! label_seq (`null` for `.`/`?`), entity, auth_asym, auth_seq, ins, alt, resname, name,
//! elem, x / y / z, occ, b, charge, het. Floats are written in Rust's shortest round-trip
//! form, so the reader of the JSON gets the same `f64` bits; a non-finite value is `null`.
//!
//! A file that does not read is listed under `"failed"` with its error, not skipped.
//!
//! Usage: `mmcif_dump <cif_dir> [out.json]` (default `/tmp/foldparse-mmcif-dump.json`).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
use core::fmt::Write as _;
use std::path::{Path, PathBuf};

use foldparse_mmcif::{AtomArray, Model, atom_array_models, parse};

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let mut args = std::env::args().skip(1);
    let Some(dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: mmcif_dump <cif_dir> [out.json]");
        return Ok(());
    };
    let out = args
        .next()
        .unwrap_or_else(|| "/tmp/foldparse-mmcif-dump.json".to_string());

    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!(
            "skipping mmcif_dump — mmCIF corpus absent at {}",
            dir.display()
        );
        return Ok(());
    };
    let mut cifs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cif"))
        .collect();
    cifs.sort();

    let mut json = String::from("{\"structures\":[");
    let mut failed = String::new();
    let (mut n_struct, mut n_failed, mut n_atoms) = (0u32, 0u32, 0u64);
    for path in &cifs {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
        let models = match read_models(path) {
            Ok(models) => models,
            Err(e) => {
                eprintln!("{stem}: read failed ({e})");
                if n_failed != 0 {
                    failed.push(',');
                }
                write!(failed, "{{\"stem\":")?;
                json_str(&mut failed, stem)?;
                write!(failed, ",\"error\":")?;
                json_str(&mut failed, &e)?;
                failed.push('}');
                n_failed = n_failed.saturating_add(1);
                continue;
            }
        };
        if n_struct != 0 {
            json.push(',');
        }
        let found: usize = models.iter().map(|m| m.atoms.len()).sum();
        n_atoms = n_atoms.saturating_add(u64::try_from(found).unwrap_or(u64::MAX));
        structure_json(&mut json, stem, &models)?;
        n_struct = n_struct.saturating_add(1);
    }
    write!(json, "],\"failed\":[{failed}]}}")?;
    std::fs::write(&out, &json)?;
    println!("mmcif_dump: {n_struct} structures, {n_atoms} atoms, {n_failed} failed -> {out}");
    Ok(())
}

/// One file's models, or the reason it did not read.
fn read_models(path: &Path) -> Result<Vec<Model>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("io: {e}"))?;
    let text = core::str::from_utf8(&bytes).map_err(|e| format!("utf-8: {e}"))?;
    let doc = parse(text).map_err(|e| format!("parse: {e}"))?;
    let block = doc.first_data_block().ok_or("no data block")?;
    let atoms = block
        .category_by_name("atom_site")
        .ok_or("no _atom_site category")?;
    atom_array_models(atoms).map_err(|e| format!("atom_site: {e}"))
}

/// One structure's columns, its models' rows in file order.
fn structure_json(json: &mut String, stem: &str, models: &[Model]) -> core::fmt::Result {
    let arrays = || models.iter().map(|m| &m.atoms);
    write!(json, "{{\"stem\":")?;
    json_str(json, stem)?;
    let n: usize = arrays().map(AtomArray::len).sum();
    write!(json, ",\"n\":{n}")?;
    int_col(
        json,
        "model",
        models
            .iter()
            .flat_map(|m| core::iter::repeat_n(Some(m.number), m.atoms.len())),
    )?;
    str_col(json, "id", arrays().flat_map(|a| a.atom_id().iter()))?;
    str_col(
        json,
        "label_asym",
        arrays().flat_map(|a| a.chain_id().iter()),
    )?;
    int_col(
        json,
        "label_seq",
        arrays().flat_map(|a| {
            a.res_id()
                .iter()
                .zip(a.res_id_present())
                .map(|(&id, &present)| present.then_some(id))
        }),
    )?;
    str_col(
        json,
        "entity",
        arrays().flat_map(|a| a.label_entity_id().iter()),
    )?;
    str_col(
        json,
        "auth_asym",
        arrays().flat_map(|a| a.auth_asym_id().iter()),
    )?;
    str_col(
        json,
        "auth_seq",
        arrays().flat_map(|a| a.auth_seq_id().iter()),
    )?;
    str_col(json, "ins", arrays().flat_map(|a| a.ins_code().iter()))?;
    str_col(json, "alt", arrays().flat_map(|a| a.alt_id().iter()))?;
    str_col(json, "resname", arrays().flat_map(|a| a.res_name().iter()))?;
    str_col(json, "name", arrays().flat_map(|a| a.atom_name().iter()))?;
    str_col(json, "elem", arrays().flat_map(|a| a.element().iter()))?;
    float_col(json, "x", arrays().flat_map(AtomArray::coord_x))?;
    float_col(json, "y", arrays().flat_map(AtomArray::coord_y))?;
    float_col(json, "z", arrays().flat_map(AtomArray::coord_z))?;
    float_col(json, "occ", arrays().flat_map(AtomArray::occupancy))?;
    float_col(json, "b", arrays().flat_map(AtomArray::b_factor))?;
    float_col(json, "charge", arrays().flat_map(AtomArray::charge))?;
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

fn int_col(
    json: &mut String,
    key: &str,
    values: impl Iterator<Item = Option<i32>>,
) -> core::fmt::Result {
    write!(json, ",\"{key}\":[")?;
    for (i, value) in values.enumerate() {
        json.push_str(if i != 0 { "," } else { "" });
        match value {
            Some(v) => write!(json, "{v}")?,
            None => json.push_str("null"),
        }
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
        json.push_str(if i != 0 { "," } else { "" });
        if value.is_finite() {
            // `{:?}` keeps a trailing `.0`, so the JSON reader sees a float, never an int.
            write!(json, "{value:?}")?;
        } else {
            json.push_str("null");
        }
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
