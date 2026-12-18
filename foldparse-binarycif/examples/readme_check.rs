// SPDX-License-Identifier: BSD-3-Clause
//! Reads one BinaryCIF file's atoms and prints each atom name with its x coordinate.
//! The README's own example is checked as a doctest (`ReadmeDoctests` in lib.rs).
#![expect(
    clippy::print_stdout,
    reason = "an example program reports to its terminal"
)]
use foldparse_binarycif::{File, atom_array};

#[expect(
    clippy::large_stack_frames,
    reason = "holds an AtomArray and its Result, about 1 KB of column headers each"
)]
fn main() -> Result<(), Box<dyn core::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1abc.bcif".into());
    let bytes = std::fs::read(path)?;
    let file = File::from_bytes(&bytes)?;
    let block = file.first_data_block()?;
    let atoms = atom_array(block.category_by_name("_atom_site")?)?;

    for (name, &x) in atoms.atom_name().iter().zip(atoms.coord_x()) {
        println!("{name} {x}");
    }
    Ok(())
}
