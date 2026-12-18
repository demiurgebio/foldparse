// SPDX-License-Identifier: BSD-3-Clause
//! Out-of-process differential: foldParse vs the mol\*/ciftools oracle over the
//! whole real `.bcif` corpus — **every column of every category**.
//!
//! Gated on `FOLDPARSE_DIFFERENTIAL=1` (set by `make differential`) so the
//! default `make check` stays fast and Python-free. For each corpus file it runs
//! `scripts/oracle-decode.py --msgpack` to get the reference decode of every
//! column as MessagePack, decodes that with foldParse's *own* reader, decodes
//! the same `.bcif` with foldParse, and compares column-by-column: integers and
//! strings exactly, floats bit for bit.
//!
//! The oracle is run verbatim out-of-process and is NEVER ported into Rust.
//! The `.bcif` corpus and `.venv-oracle`
//! are gitignored; when either is absent the test skips.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    reason = "the comparison helpers outside #[test] functions count and expect freely; a \
              missing oracle field fails the test"
)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use foldparse_codecs::{Column, decode_encoded_data};
use foldparse_msgpack::{Value, decode};

const CORPUS: &[&str] = &["1crn", "1ake", "1l2y", "1m4x", "1tqn", "4hhb", "5cmd"];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root is the crate dir's parent")
        .to_path_buf()
}

/// The same bits, or both NaN: a raw ByteArray float is the file's bytes, and
/// FixedPoint divides by its factor as the oracle does.
fn float_eq(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn value_to_i64(v: &Value<'_>) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
}

fn column_ints(col: &Column) -> Vec<i64> {
    match col {
        Column::I8(v) => v.iter().map(|&x| i64::from(x)).collect(),
        Column::I16(v) => v.iter().map(|&x| i64::from(x)).collect(),
        Column::I32(v) => v.iter().map(|&x| i64::from(x)).collect(),
        Column::U8(v) => v.iter().map(|&x| i64::from(x)).collect(),
        Column::U16(v) => v.iter().map(|&x| i64::from(x)).collect(),
        Column::U32(v) => v.iter().map(|&x| i64::from(x)).collect(),
        _ => Vec::new(),
    }
}

fn cmp_floats(vals: impl Iterator<Item = f64>, oracle: &[Value<'_>]) -> Option<String> {
    for (i, (a, o)) in vals.zip(oracle).enumerate() {
        let Some(b) = o.as_f64() else {
            return Some(format!(
                "type: foldParse float, oracle non-numeric at [{i}]"
            ));
        };
        if !float_eq(a, b) {
            return Some(format!("float[{i}] {a} != oracle {b}"));
        }
    }
    None
}

/// Compare one decoded column against the oracle's value list; `None` = match.
fn compare_column(col: &Column, oracle: &[Value<'_>]) -> Option<String> {
    if col.len() != oracle.len() {
        return Some(format!("length {} != oracle {}", col.len(), oracle.len()));
    }
    match col {
        Column::Strings(v) => {
            for (i, (a, o)) in v.iter().zip(oracle).enumerate() {
                let Some(b) = o.as_str() else {
                    return Some(format!(
                        "type: foldParse string, oracle non-string at [{i}]"
                    ));
                };
                if a != b {
                    return Some(format!("string[{i}] {a:?} != oracle {b:?}"));
                }
            }
            None
        }
        Column::F32(v) => cmp_floats(v.iter().map(|&x| f64::from(x)), oracle),
        Column::F64(v) => cmp_floats(v.iter().copied(), oracle),
        _ => {
            for (i, (a, o)) in column_ints(col).iter().zip(oracle).enumerate() {
                let Some(b) = value_to_i64(o) else {
                    return Some(format!("type: foldParse int, oracle non-int at [{i}]"));
                };
                if *a != b {
                    return Some(format!("int[{i}] {a} != oracle {b}"));
                }
            }
            None
        }
    }
}

/// Compare every column of every category in one file; returns columns compared.
fn compare_file(id: &str, top: &Value<'_>, oracle: &Value<'_>, out: &mut Vec<String>) -> usize {
    let mut n = 0;
    let blocks = top
        .get("dataBlocks")
        .and_then(Value::as_array)
        .expect("dataBlocks");
    let o_blocks = oracle
        .get("dataBlocks")
        .and_then(Value::as_array)
        .expect("oracle dataBlocks");

    for (bi, block) in blocks.iter().enumerate() {
        let Some(o_block) = o_blocks.get(bi) else {
            out.push(format!("{id}: oracle missing data block {bi}"));
            continue;
        };
        let o_cats = o_block.get("categories").expect("oracle categories map");
        let cats = block
            .get("categories")
            .and_then(Value::as_array)
            .expect("categories");

        for cat in cats {
            let cat_name = cat.get("name").and_then(Value::as_str).unwrap_or("");
            let Some(o_cat) = o_cats.get(cat_name.trim_start_matches('_')) else {
                out.push(format!("{id}: oracle missing category {cat_name}"));
                continue;
            };
            let cols = cat
                .get("columns")
                .and_then(Value::as_array)
                .expect("columns");

            for col in cols {
                let col_name = col.get("name").and_then(Value::as_str).unwrap_or("");
                let Some(o_col) = o_cat.get(col_name) else {
                    out.push(format!("{id}: oracle missing column {cat_name}.{col_name}"));
                    continue;
                };
                // Skip columns the oracle itself could not decode — nothing to diff.
                if o_col.get("error").is_some() {
                    continue;
                }
                let Some(o_vals) = o_col.get("values").and_then(Value::as_array) else {
                    out.push(format!("{id}: {cat_name}.{col_name}: oracle has no values"));
                    continue;
                };
                let data = col.get("data").expect("column EncodedData");
                let row_count = cat
                    .get("rowCount")
                    .and_then(Value::as_usize)
                    .expect("rowCount");
                match decode_encoded_data(data, row_count) {
                    Ok(column) => {
                        if let Some(msg) = compare_column(&column, o_vals) {
                            out.push(format!("{id}: {cat_name}.{col_name}: {msg}"));
                        }
                        n += 1;
                    }
                    Err(e) => out.push(format!(
                        "{id}: {cat_name}.{col_name}: foldParse error {e:?} (oracle decoded {} values)",
                        o_vals.len()
                    )),
                }
            }
        }
    }
    n
}

#[test]
fn differential_vs_oracle_full_corpus() {
    if std::env::var_os("FOLDPARSE_DIFFERENTIAL").is_none() {
        eprintln!(
            "skipping differential — set FOLDPARSE_DIFFERENTIAL=1 (or run `make differential`)"
        );
        return;
    }
    let root = workspace_root();
    let py = root.join(".venv-oracle/bin/python");
    if !py.exists() {
        eprintln!("skipping differential — .venv-oracle absent (scripts/oracle-requirements.txt)");
        return;
    }

    let mut discrepancies: Vec<String> = Vec::new();
    let mut compared = 0usize;
    let mut files = 0usize;

    for id in CORPUS {
        let bcif = root.join(format!("tests/data/bcif/{id}.bcif"));
        if common::read_corpus(&bcif).is_none() {
            eprintln!("  {id}: corpus file absent, skipping");
            continue;
        }
        let mp = std::env::temp_dir().join(format!("foldparse-oracle-{id}.mp"));
        let run = Command::new(&py)
            .arg(root.join("scripts/oracle-decode.py"))
            .arg(&bcif)
            .arg("--msgpack")
            .arg(&mp)
            .current_dir(&root)
            .output()
            .expect("spawn oracle-decode.py");
        if !run.status.success() {
            discrepancies.push(format!(
                "{id}: oracle-decode.py failed: {}",
                String::from_utf8_lossy(&run.stderr)
            ));
            continue;
        }

        let oracle_bytes = std::fs::read(&mp).expect("read oracle msgpack");
        let fp_bytes = std::fs::read(&bcif).expect("read .bcif");
        let oracle = decode(&oracle_bytes).expect("foldParse decode of oracle msgpack");
        let top = decode(&fp_bytes).expect("foldParse decode of .bcif");
        let n = compare_file(id, &top, &oracle, &mut discrepancies);
        eprintln!("  {id}: {n} columns compared");
        compared += n;
        files += 1;
    }

    eprintln!(
        "differential: {files} files, {compared} columns compared, {} discrepancies",
        discrepancies.len()
    );
    if !discrepancies.is_empty() {
        let shown: Vec<&String> = discrepancies.iter().take(60).collect();
        panic!(
            "{} differential discrepancies (first {}):\n{}",
            discrepancies.len(),
            shown.len(),
            shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    assert!(compared > 0, "no columns compared — corpus/venv missing?");
}
