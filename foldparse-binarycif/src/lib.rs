// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    test,
    allow(
        clippy::large_stack_frames,
        reason = "tests hold decoded arrays on the host stack; the non-test build lints the library"
    )
)]

//! # foldparse-binarycif
//!
//! The ergonomic **container reader** for BinaryCIF — the frontend over
//! [`foldparse_msgpack`] (the object tree) and [`foldparse_codecs`] (the per-column
//! codec chain). It replaces hand-walking the MessagePack `Value` tree with typed
//! navigation:
//!
//! `File{version,encoder,dataBlocks[]}` → [`DataBlock`]`{header,categories[]}` →
//! [`Category`]`{name,rowCount,columns[]}` → [`Column`]`{name,data,mask?}`.
//!
//! Decode is **lazy**: parsing builds only the skeleton; a column's codec chain
//! runs only on [`Column::decode`] / [`Column::decode_mask`] /
//! [`Column::decode_cells`]. The reader **borrows** the input bytes — [`File`] owns
//! the decoded tree and hands out `Copy` views; the input buffer must outlive it.
//!
//! ## Masks (present / `.` / `?`)
//!
//! A column may carry a per-row mask: `0` = present, `1` = `.` (not applicable),
//! `2` = `?` (unknown) — kept distinct, never collapsed. [`Column::decode_cells`]
//! overlays the mask on the typed data to yield a [`CifValueColumn`] of [`CifValue`]s; an
//! absent mask means all values are present.
//!
//! Every fallible method returns [`Result`]; the clippy deny-set and fuzzing check
//! that it does not panic.
//! This crate is **tested**, not proved (it touches strings, floats, and the heap):
//! differential vs a reference decoder + fuzz, never a Kani/Lean claim.
//!
//! ```no_run
//! use foldparse_binarycif::File;
//! # fn main() -> Result<(), Box<dyn core::error::Error>> {
//! let bytes = std::fs::read("structure.bcif")?;
//! let file = File::from_bytes(&bytes)?;
//! let atoms = file.first_data_block()?.category_by_name("_atom_site")?;
//! let cartn_x = atoms.column_by_name("Cartn_x")?.decode()?;
//! println!("{} atoms; Cartn_x = {cartn_x:?}", atoms.row_count().get());
//! # Ok(())
//! # }
//! ```
//!
//! ## Limits
//!
//! A [`File`] holds a [`Limits`]: the decode budget, the rows per input byte, the
//! model count and the assembly size. The `MAX_*` constants are its defaults, and
//! [`File::with_limits`] sets another for every read over that file, a single
//! column's decode included.

extern crate alloc;

mod assembly;
mod atom_site;
mod budget;
mod error;
mod limits;
mod mask;
mod serialize;
mod view;

pub use assembly::{MAX_ASSEMBLY_ATOMS, assembly, assembly_from};
pub use atom_site::{
    MAX_MODELS, atom_array, atom_array_model, atom_array_models, atom_array_rows, model_column,
};
pub use budget::{
    DecodeBudgetLimit, MAX_DECODED_BYTES, MAX_DECODED_BYTES_PER_INPUT_BYTE, MAX_ROWS_PER_INPUT_BYTE,
};
pub use error::{BinarycifError, Result};
pub use limits::Limits;
pub use mask::{CifStrings, CifValueColumn, Mask};
pub use serialize::{
    OwnedBlock, OwnedCategory, OwnedColumn, OwnedFile, decode_to_owned, serialize,
};
pub use view::{Categories, Category, Column, Columns, DataBlock, DataBlocks, File, RowCount};

// The decoded column type is `foldparse_codecs::Column`; re-export it as
// `DataColumn` so it does not collide with the [`Column`] *view* of this crate.
pub use foldparse_codecs::{CodecError, Column as DataColumn, DataType, StringColumn};
pub use foldparse_msgpack::{MsgpackError, Value};
// The shared model this reader populates; `CifValue`/`Presence` now live there.
pub use foldparse_model::{
    AtomArray, CifValue, Model, ModelError, ModelSelector, Presence, RES_ID_NULL,
};

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests;
