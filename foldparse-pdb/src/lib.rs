// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::large_stack_frames,
        clippy::string_slice,
        reason = "tests build fixtures with plain arithmetic and slice fixed-column ASCII \
                  records, on the host stack; the non-test build lints the library"
    )
)]

//! # foldparse-pdb
//!
//! A clean-room reader for the **coordinate records of the legacy PDB flat file**
//! (fixed 80-column `ATOM`/`HETATM`), populating the shared `foldparse-model`
//! `AtomArray` — the third front end alongside `foldparse-binarycif` and
//! `foldparse-mmcif`. `MODEL`/`ENDMDL` split an ensemble into its models: [`parse`]
//! reads a single-model file and refuses an ensemble, [`parse_model`] reads the model a
//! [`ModelSelector`] names, by serial or by position, [`parse_models`] returns every
//! model as its own [`Model`], and [`parse_rows`] every atom with its serial and the
//! `MODEL` spans, grouping nothing. A serial given twice is refused by all but
//! [`parse_rows`]. Scope is otherwise deliberate: `TER`, `CONECT`, `CRYST1`, `SEQRES` and
//! `ANISOU` are **not** interpreted, so the array carries no connectivity or unit cell.
//!
//! - hybrid-36 ([`encode_hybrid36`] / [`decode_hybrid36`]) — the PDB fixed-column
//!   integer codec (atom serial > 99999, residue sequence > 9999). Named for the
//!   codec at the crate root, so a bare `decode` is never mistaken for the record
//!   parser. Pure integer/slice math, so it is
//!   the crate's one **proved**-tier component: bounded-Kani no-panic + round-trip.
//! - [`parse`] → [`AtomArray`] — the fixed-column `ATOM`/`HETATM` record parser,
//!   producing the *same* model as `foldparse-binarycif`/`foldparse-mmcif`. Column
//!   slicing + float parsing (with hybrid-36 for serial/resSeq), so it is **tested**
//!   (columns, text, the heap). PDB is author-numbered, so `label_*` == `auth_*`.
//! - [`parse_models`] → a [`Model`] per `MODEL` record — the ensemble reader (NMR
//!   models, trajectory frames), one array per model, never merged; [`parse_model`] one
//!   of them; [`model_spans`] each span's serial and atom count, building no atom; and
//!   [`parse_rows`] every atom with its serial and the spans, a [`Rows`]. The
//!   `_with_limits` readers take the model limit, a [`Limits`].
//! - [`to_pdb`] / [`write_pdb`] — the inverse: [`AtomArray`] → fixed-column PDB text.
//!   **Lossy at PDB's fixed precision** (`%8.3f` coords) — the bit-exact `f64` path is
//!   mmCIF / BinaryCIF, never PDB — but semantically round-tripping within that limit,
//!   and byte-idempotent where every atom has an element. Also **tested**.

extern crate alloc;

mod hybrid_36;
mod record;
mod writer;

pub use foldparse_model::{AtomArray, Model, ModelError, ModelSelector};
pub use hybrid_36::{Hybrid36Error, decode_hybrid36, encode_hybrid36};
pub use record::{
    Limits, MAX_MODELS, PdbError, Rows, model_spans, parse, parse_model, parse_model_with_limits,
    parse_models, parse_models_with_limits, parse_rows,
};
pub use writer::{PdbWriteError, to_pdb, write_pdb};

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod hybrid_36_vectors;
#[cfg(test)]
mod tests;

// In-tree #[cfg(kani)] harnesses, #[path]-included so they reach the crate-internal
// codec. Invisible to normal builds/tests/clippy; compiled only by `cargo kani`.
#[cfg(kani)]
#[path = "../proofs/hybrid_36.rs"]
mod hybrid_36_proofs;
