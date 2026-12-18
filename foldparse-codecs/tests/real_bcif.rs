// SPDX-License-Identifier: BSD-3-Clause
//! First end-to-end decode of a **real** BinaryCIF structure — PDB `1CRN`
//! (crambin), exactly the bytes the RCSB ships.
//!
//! Unlike the hand-built KATs (synthetic golden vectors, hand-encoded
//! MessagePack), this drives the public API over a real file: read the `.bcif`,
//! MessagePack-decode to a [`Value`] tree, walk
//! `dataBlocks → categories[_atom_site] → columns`, and decode three columns
//! that between them exercise both real chains PDB uses:
//!   * `Cartn_x`      → `[ByteArray type=33]` (raw little-endian `f64`), and
//!   * `type_symbol` / `label_atom_id` → the full recursive **StringArray**:
//!     indices via `Delta → IntegerPacking → ByteArray`, offsets via
//!     `IntegerPacking → ByteArray`.
//!
//! Ground-truth values are the mol\*/ciftools oracle's decode of the same file
//! (`scripts/oracle-decode.py`). The `.bcif` corpus is gitignored (regenerable
//! via `scripts/fetch-corpus.sh`); when it is absent this test **skips** (unless
//! `FOLDPARSE_REQUIRE_CORPUS=1`), so
//! `make check` stays green on a fresh checkout without the corpus.
#![allow(
    clippy::expect_used,
    reason = "the walk to `_atom_site` outside #[test] functions expects each level; a \
              missing one fails the test"
)]

mod common;

use foldparse_codecs::{Column, decode_encoded_data};
use foldparse_msgpack::{Value, decode};

const BCIF_1CRN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/data/bcif/1crn.bcif");

/// Read the corpus file, or `None` if it has not been fetched (a panic under `FOLDPARSE_REQUIRE_CORPUS=1`).
fn read_corpus() -> Option<Vec<u8>> {
    common::read_corpus(std::path::Path::new(BCIF_1CRN))
}

/// Find the array element whose `name` field equals `name`.
fn by_name<'a>(items: &'a [Value<'a>], name: &str) -> Option<&'a Value<'a>> {
    items
        .iter()
        .find(|v| v.get("name").and_then(Value::as_str) == Some(name))
}

/// Walk to `_atom_site`'s column `col` and return its `EncodedData` value
/// (the `{ encoding, data }` map fed to [`decode_encoded_data`]).
fn atom_site_column<'a>(top: &'a Value<'a>, col: &str) -> &'a Value<'a> {
    let blocks = top
        .get("dataBlocks")
        .and_then(Value::as_array)
        .expect("dataBlocks array");
    let block = blocks.first().expect("at least one data block");
    let cats = block
        .get("categories")
        .and_then(Value::as_array)
        .expect("categories array");
    let atom_site = by_name(cats, "_atom_site").expect("_atom_site category");
    let cols = atom_site
        .get("columns")
        .and_then(Value::as_array)
        .expect("columns array");
    by_name(cols, col)
        .expect("named column present")
        .get("data")
        .expect("column EncodedData")
}

#[test]
fn cartn_x_is_raw_f64_coordinates() {
    let Some(bytes) = read_corpus() else {
        eprintln!(
            "skipping real_bcif::cartn_x_is_raw_f64_coordinates — corpus absent (scripts/fetch-corpus.sh)"
        );
        return;
    };
    let top = decode(&bytes).expect("MessagePack decode of 1crn.bcif");
    let column = decode_encoded_data(atom_site_column(&top, "Cartn_x"), 327)
        .expect("decode atom_site.Cartn_x");

    let Column::F64(xs) = column else {
        panic!("Cartn_x: expected F64, got {column:?}");
    };
    assert_eq!(xs.len(), 327, "crambin (1CRN) has 327 atoms");
    assert!(xs.iter().all(|v| v.is_finite()), "all coordinates finite");
    // Oracle (ciftools): first x = 17.047, bounding box x ∈ [-3.097, 24.284].
    assert!((xs[0] - 17.047).abs() < 1e-3, "first x = {}", xs[0]);
    let min = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let max = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!((min - (-3.097)).abs() < 1e-3, "min x = {min}");
    assert!((max - 24.284).abs() < 1e-3, "max x = {max}");
}

#[test]
fn type_symbol_via_recursive_string_array() {
    let Some(bytes) = read_corpus() else {
        eprintln!("skipping real_bcif::type_symbol_via_recursive_string_array — corpus absent");
        return;
    };
    let top = decode(&bytes).expect("MessagePack decode of 1crn.bcif");
    let column = decode_encoded_data(atom_site_column(&top, "type_symbol"), 327)
        .expect("decode atom_site.type_symbol (StringArray over Delta+IntegerPacking)");

    let Column::Strings(sym) = column else {
        panic!("type_symbol: expected Strings, got {column:?}");
    };
    assert_eq!(sym.len(), 327);
    let head: Vec<&str> = sym.iter().take(12).collect();
    assert_eq!(
        head,
        ["N", "C", "C", "O", "C", "O", "C", "N", "C", "C", "O", "C"]
    );
    // Element census (oracle): C=202, O=64, N=55, S=6. Crambin's three
    // disulfide bonds account for exactly the 6 sulfur atoms.
    assert_eq!(sym.iter().filter(|&s| s == "C").count(), 202);
    assert_eq!(sym.iter().filter(|&s| s == "O").count(), 64);
    assert_eq!(sym.iter().filter(|&s| s == "N").count(), 55);
    assert_eq!(
        sym.iter().filter(|&s| s == "S").count(),
        6,
        "crambin has 6 cysteine-sulfur atoms (3 disulfides)"
    );
}

#[test]
fn label_atom_id_via_recursive_string_array() {
    let Some(bytes) = read_corpus() else {
        eprintln!("skipping real_bcif::label_atom_id_via_recursive_string_array — corpus absent");
        return;
    };
    let top = decode(&bytes).expect("MessagePack decode of 1crn.bcif");
    let column = decode_encoded_data(atom_site_column(&top, "label_atom_id"), 327)
        .expect("decode atom_site.label_atom_id");

    let Column::Strings(ids) = column else {
        panic!("label_atom_id: expected Strings, got {column:?}");
    };
    assert_eq!(ids.len(), 327);
    // The first residue (Thr1) backbone+sidechain atom names, per the oracle.
    let head: Vec<&str> = ids.iter().take(10).collect();
    assert_eq!(
        head,
        ["N", "CA", "C", "O", "CB", "OG1", "CG2", "N", "CA", "C"]
    );
}
