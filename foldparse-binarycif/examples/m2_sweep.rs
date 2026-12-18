// SPDX-License-Identifier: BSD-3-Clause
//! Conformance sweep: foldParse's BinaryCIF decode vs the mol*/ciftools
//! reference, over a whole corpus, emitting the disagreement-count table.
//!
//! Two-process, oracle-out-of-process: first
//! `scripts/m2-oracle-dump.py <corpus> <oracle>` writes each file's reference
//! decode to `<oracle>/<id>.mp`; this runner then decodes each `<corpus>/<id>.bcif`
//! with foldParse's *own* reader, walks every category/column via the container
//! API, and buckets every disagreement into a class. `make m2-sweep` runs both.
//!
//! This is tooling, not product code.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]

use std::path::{Path, PathBuf};

use foldparse_binarycif::{DataColumn, File, Value};
use foldparse_msgpack::decode;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    AtomCount,
    Coordinates,
    Ids,
    Altloc,
    Assemblies,
    Other,
}

const CLASSES: [Class; 6] = [
    Class::AtomCount,
    Class::Coordinates,
    Class::Ids,
    Class::Altloc,
    Class::Assemblies,
    Class::Other,
];

impl Class {
    fn label(self) -> &'static str {
        match self {
            Class::AtomCount => "atom count",
            Class::Coordinates => "coordinates",
            Class::Ids => "auth/label IDs",
            Class::Altloc => "altloc",
            Class::Assemblies => "assemblies",
            Class::Other => "other",
        }
    }
    fn idx(self) -> usize {
        match self {
            Class::AtomCount => 0,
            Class::Coordinates => 1,
            Class::Ids => 2,
            Class::Altloc => 3,
            Class::Assemblies => 4,
            Class::Other => 5,
        }
    }
}

/// The class of a value-level disagreement in `cat.col`.
fn classify(cat: &str, col: &str) -> Class {
    if cat == "_atom_site" {
        match col {
            "Cartn_x" | "Cartn_y" | "Cartn_z" => Class::Coordinates,
            "label_alt_id" => Class::Altloc,
            "label_asym_id" | "auth_asym_id" | "label_seq_id" | "auth_seq_id" | "label_comp_id"
            | "auth_comp_id" | "label_atom_id" | "auth_atom_id" | "label_entity_id" => Class::Ids,
            _ => Class::Other,
        }
    } else if cat.starts_with("_pdbx_struct_assembly")
        || cat == "_pdbx_struct_oper_list"
        || cat == "_struct_assembly"
    {
        Class::Assemblies
    } else {
        Class::Other
    }
}

/// The same bits, or both NaN: the oracle and foldParse do the same float arithmetic.
fn float_eq(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}
fn value_i64(v: &Value<'_>) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
}

/// Does foldParse's decoded column disagree with the oracle values? (value-level)
fn values_disagree(col: &DataColumn, oracle: &[Value<'_>]) -> bool {
    match col {
        DataColumn::Strings(v) => v.iter().zip(oracle).any(|(a, o)| o.as_str() != Some(a)),
        DataColumn::F32(v) => v.iter().zip(oracle).any(|(&a, o)| match o.as_f64() {
            Some(b) => !float_eq(f64::from(a), b),
            None => true,
        }),
        DataColumn::F64(v) => v.iter().zip(oracle).any(|(&a, o)| match o.as_f64() {
            Some(b) => !float_eq(a, b),
            None => true,
        }),
        _ => {
            let ints = column_ints(col);
            ints.iter()
                .zip(oracle)
                .any(|(a, o)| value_i64(o) != Some(*a))
        }
    }
}

fn column_ints(col: &DataColumn) -> Vec<i64> {
    match col {
        DataColumn::I8(v) => v.iter().map(|&x| i64::from(x)).collect(),
        DataColumn::I16(v) => v.iter().map(|&x| i64::from(x)).collect(),
        DataColumn::I32(v) => v.iter().map(|&x| i64::from(x)).collect(),
        DataColumn::U8(v) => v.iter().map(|&x| i64::from(x)).collect(),
        DataColumn::U16(v) => v.iter().map(|&x| i64::from(x)).collect(),
        DataColumn::U32(v) => v.iter().map(|&x| i64::from(x)).collect(),
        _ => Vec::new(),
    }
}

#[derive(Default, Clone, Copy)]
struct Stat {
    cols_compared: u64,
    cols_disagree: u64,
    files_affected: u64,
}

/// The tallies of one sweep.
#[derive(Default)]
struct Sweep {
    stats: [Stat; 6],
    files_total: u64,
    files_compared: u64,
    oracle_missing: u64,
    fp_col_errors: u64,
}

fn bump(n: &mut u64) {
    *n = n.saturating_add(1);
}

/// Compare every column of one corpus file against its oracle dump.
fn compare_file(path: &Path, oracle: &Path, sweep: &mut Sweep) {
    bump(&mut sweep.files_total);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let mp_path = oracle.join(format!("{stem}.mp"));
    let (Ok(fp_bytes), Ok(oracle_bytes)) = (std::fs::read(path), std::fs::read(&mp_path)) else {
        bump(&mut sweep.oracle_missing);
        return;
    };
    let (Ok(file), Ok(odoc)) = (File::from_bytes(&fp_bytes), decode(&oracle_bytes)) else {
        bump(&mut sweep.oracle_missing);
        return;
    };
    bump(&mut sweep.files_compared);

    let mut file_hit = [false; 6];
    let Ok(block) = file.first_data_block() else {
        return;
    };
    let o_cats = odoc
        .get("dataBlocks")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|b| b.get("categories"));

    for cat in block.categories() {
        let cat_name = cat.name().unwrap_or("");
        let o_cat = o_cats.and_then(|c| c.get(cat_name.trim_start_matches('_')));
        for col in cat.columns() {
            let col_name = col.name().unwrap_or("");
            let Some(o_col) = o_cat.and_then(|c| c.get(col_name)) else {
                continue; // oracle didn't carry this column
            };
            if o_col.get("error").is_some() {
                continue; // oracle could not decode it
            }
            let Some(o_vals) = o_col.get("values").and_then(Value::as_array) else {
                continue;
            };
            let Ok(decoded) = col.decode() else {
                bump(&mut sweep.fp_col_errors);
                record(
                    &mut sweep.stats,
                    &mut file_hit,
                    classify(cat_name, col_name),
                    true,
                );
                continue;
            };
            let length_mismatch = decoded.len() != o_vals.len();
            let class = if length_mismatch && cat_name == "_atom_site" {
                Class::AtomCount
            } else {
                classify(cat_name, col_name)
            };
            let disagree = length_mismatch || values_disagree(&decoded, o_vals);
            record(&mut sweep.stats, &mut file_hit, class, disagree);
        }
    }
    for (stat, hit) in sweep.stats.iter_mut().zip(file_hit) {
        if hit {
            bump(&mut stat.files_affected);
        }
    }
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let mut args = std::env::args().skip(1);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("CARGO_MANIFEST_DIR has no parent")?
        .to_path_buf();
    let corpus = args
        .next()
        .map_or_else(|| root.join("tests/data/bcif"), PathBuf::from);
    let oracle = args
        .next()
        .map_or_else(|| root.join("tests/data/m2-oracle"), PathBuf::from);

    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .map_err(|e| format!("read corpus {}: {e}", corpus.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let mut sweep = Sweep::default();
    for path in &bcifs {
        compare_file(path, &oracle, &mut sweep);
    }

    print_report(
        &sweep.stats,
        sweep.files_total,
        sweep.files_compared,
        sweep.oracle_missing,
        sweep.fp_col_errors,
        &corpus,
    );
    Ok(())
}

fn record(stats: &mut [Stat; 6], file_hit: &mut [bool; 6], class: Class, disagree: bool) {
    let i = class.idx();
    if let Some(s) = stats.get_mut(i) {
        bump(&mut s.cols_compared);
        if disagree {
            bump(&mut s.cols_disagree);
            if let Some(h) = file_hit.get_mut(i) {
                *h = true;
            }
        }
    }
}

fn print_report(
    stats: &[Stat; 6],
    files_total: u64,
    files_compared: u64,
    oracle_missing: u64,
    fp_col_errors: u64,
    corpus: &Path,
) {
    let cols_cmp: u64 = stats.iter().map(|s| s.cols_compared).sum();
    let cols_dis: u64 = stats.iter().map(|s| s.cols_disagree).sum();

    println!("# BinaryCIF conformance sweep — foldParse vs ciftools oracle\n");
    println!("corpus: `{}`", corpus.display());
    println!(
        "- files: {files_total} | both-decoded & compared: {files_compared} | oracle-missing/undecodable: {oracle_missing}"
    );
    println!(
        "- foldParse per-column decode errors (oracle decoded, foldParse did not): {fp_col_errors}"
    );
    println!("- columns compared: {cols_cmp} | columns disagreeing: **{cols_dis}**\n");

    println!("| disagreement class | columns compared | columns disagreeing | files affected |");
    println!("|---|---:|---:|---:|");
    for (c, s) in CLASSES.iter().zip(stats) {
        println!(
            "| {} | {} | {} | {} |",
            c.label(),
            s.cols_compared,
            s.cols_disagree,
            s.files_affected
        );
    }
    println!("| **TOTAL** | **{cols_cmp}** | **{cols_dis}** | — |\n");

    println!(
        "NOT YET TESTED: the mmCIF text path (foldparse-mmcif) — this sweep is BinaryCIF only; \
         and only the ciftools reference-decoder oracle is run."
    );
}
