// SPDX-License-Identifier: BSD-3-Clause
//! BENCH (Knuth's flip quantity): the per-column cardinality + run-length
//! distribution over the corpus's string columns, weighted by rows and bytes.
//! It decides whether a uniform dictionary suffices or some columns want a
//! different representation (flat for near-unique, run-end/RLE for long runs).
//! Key output: the byte-weighted mean run length of the per-row index stream —
//! RLE only earns its tripled proof surface if that is large where the bytes are.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]
extern crate alloc;

use alloc::collections::BTreeSet;
use std::path::PathBuf;

use foldparse_binarycif::{DataColumn, File, StringColumn};

/// A count as `f64`, for the printed ratios.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a printed ratio; counts stay far below 2^52"
)]
fn f(x: u64) -> f64 {
    x as f64
}

/// A length as `u64`.
fn len64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Add one to the counter at `idx`, if there is one.
fn bump(counts: &mut [u64; 4], idx: usize, by: u64) {
    if let Some(c) = counts.get_mut(idx) {
        *c = c.saturating_add(by);
    }
}

#[derive(Default)]
struct Totals {
    cols: u64,
    rows: u64,
    uniq: u64,
    runs: u64,
    row_bytes: u64,
    dict_bytes: u64,
    // How many columns / rows fall in each unique/rows band.
    band_cols: [u64; 4], // <1%, 1-10%, 10-50%, >50%
    band_rows: [u64; 4],
    near_unique_rows: u64, // rows in columns with unique/rows > 0.5 (dict pessimizes)
}

impl Totals {
    fn add(&mut self, sc: &StringColumn) {
        let n = len64(sc.iter().count());
        if n == 0 {
            return;
        }
        self.cols = self.cols.saturating_add(1);
        self.rows = self.rows.saturating_add(n);
        let distinct = sc.iter().collect::<BTreeSet<&str>>();
        let u = len64(distinct.len());
        self.uniq = self.uniq.saturating_add(u);
        let mut r = 0u64;
        let mut prev: Option<&str> = None;
        for x in sc.iter() {
            if Some(x) != prev {
                r = r.saturating_add(1);
                prev = Some(x);
            }
        }
        self.runs = self.runs.saturating_add(r);
        self.dict_bytes = distinct
            .iter()
            .fold(self.dict_bytes, |a, s| a.saturating_add(len64(s.len())));
        self.row_bytes = sc
            .iter()
            .fold(self.row_bytes, |a, s| a.saturating_add(len64(s.len())));

        let ratio = f(u) / f(n);
        let b = if ratio < 0.01 {
            0
        } else if ratio < 0.10 {
            1
        } else if ratio < 0.50 {
            2
        } else {
            3
        };
        bump(&mut self.band_cols, b, 1);
        bump(&mut self.band_rows, b, n);
        if ratio > 0.5 {
            self.near_unique_rows = self.near_unique_rows.saturating_add(n);
        }
    }
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let corpus = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: string_dist <dir>")?;
    let mut bcifs: Vec<PathBuf> = std::fs::read_dir(&corpus)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let mut t = Totals::default();
    for path in &bcifs {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(file) = File::from_bytes(&bytes) else {
            continue;
        };
        for block in file.data_blocks() {
            for cat in block.categories() {
                for col in cat.columns() {
                    let Ok(DataColumn::Strings(sc)) = col.decode() else {
                        continue;
                    };
                    t.add(&sc);
                }
            }
        }
    }
    report(&t);
    Ok(())
}

fn report(t: &Totals) {
    let Totals {
        cols,
        rows,
        uniq,
        runs,
        row_bytes,
        dict_bytes,
        band_cols,
        band_rows,
        near_unique_rows,
    } = t;
    let pct = |x: u64, y: u64| {
        if y == 0 { 0.0 } else { 100.0 * f(x) / f(y) }
    };
    println!("string columns: {cols}");
    println!(
        "rows {rows}  uniques {uniq}  ({:.1}% redundant)",
        pct(rows.saturating_sub(*uniq), *rows)
    );
    println!(
        "runs {runs}  -> mean run length rows/runs = {:.1}",
        f(*rows) / f((*runs).max(1))
    );
    println!(
        "row bytes (expanded) {row_bytes}  |  dict bytes {dict_bytes}  ({:.1}% of expanded)",
        pct(*dict_bytes, *row_bytes)
    );
    println!(
        "byte-weighted mean run length row_bytes/runs = {:.1}  <- Knuth's L_c (RLE ceiling)",
        f(*row_bytes) / f((*runs).max(1))
    );
    println!(
        "flat idx cost 4*rows = {:.1} MB  |  RLE idx ~2*runs = {:.1} MB",
        f(rows.saturating_mul(4)) / 1e6,
        f(runs.saturating_mul(2)) / 1e6
    );
    println!(
        "near-unique rows (unique/rows > 0.5, dict pessimizes): {} ({:.1}% of rows)",
        near_unique_rows,
        pct(*near_unique_rows, *rows)
    );
    println!("unique/rows bands  [<1%, 1-10%, 10-50%, >50%]:");
    println!("  by columns: {band_cols:?}");
    println!("  by rows:    {band_rows:?}");
}
