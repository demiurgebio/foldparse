// SPDX-License-Identifier: BSD-3-Clause
//! assembly_check — generate a biological assembly from a real `.bcif` and report
//! the asymmetric-unit atom count, the expanded assembly atom count, the implied
//! replication factor, and chain-id uniqueness. The capsid KAT
//! made runnable against real PDB
//! entries (e.g. 2BUK = 60-fold icosahedral): a parser that only reads coordinates
//! produces the asymmetric unit, not the assembly — the ratio catches that.
//!
//! Tooling, not product code.
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]

extern crate alloc;

use alloc::collections::BTreeSet;
use core::num::NonZeroUsize;
use foldparse_binarycif::{File, ModelSelector, assembly_from, atom_array_model};
use std::path::PathBuf;

/// `a / b` as a printed ratio, `0.0` when `b` is zero.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a printed ratio; counts stay far below 2^52"
)]
fn ratio(a: usize, b: usize) -> f64 {
    if b == 0 { 0.0 } else { a as f64 / b as f64 }
}

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: assembly_check <file.bcif> [assembly_id]")?;
    let id = args.next().unwrap_or_else(|| "1".to_string());
    report(&path, &id)
}

#[expect(
    clippy::large_stack_frames,
    reason = "holds the asymmetric unit and its assembly, about 1 KB of column headers each"
)]
fn report(path: &PathBuf, id: &str) -> Result<(), Box<dyn core::error::Error>> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let file = File::from_bytes(&bytes)?;
    let block = file.first_data_block()?;

    // The first model, of an ensemble as of any file.
    let first = ModelSelector::Nth(NonZeroUsize::MIN);
    let asym = atom_array_model(block.category_by_name("_atom_site")?, first)?.atoms;
    let asym_n = asym.len();
    let asym_chains: BTreeSet<&str> = asym.chain_id().iter().collect();

    println!("{}  assembly {id}", path.display());
    println!(
        "  asymmetric unit : {asym_n} atoms, {} chains",
        asym_chains.len()
    );

    match assembly_from(block, &asym, id) {
        Ok(out) => {
            let n = out.len();
            let chains: BTreeSet<&str> = out.chain_id().iter().collect();
            let ratio = ratio(n, asym_n);
            println!("  assembly        : {n} atoms, {} chains", chains.len());
            println!("  replication     : {ratio:.2}x the asymmetric unit");
        }
        Err(e) => println!("  assembly        : ERROR {e}"),
    }
    Ok(())
}
