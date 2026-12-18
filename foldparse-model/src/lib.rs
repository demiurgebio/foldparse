// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::large_stack_frames,
        reason = "tests build fixtures with plain arithmetic and casts, on the host stack; \
                  the non-test build lints the library"
    )
)]

//! # foldparse-model
//!
//! The shared, typed, columnar **struct-of-arrays** structural model — the base
//! of the foldParse reader graph. The readers (`foldparse-binarycif`, `-mmcif`,
//! `-pdb`) decode a format and **populate** this model; nothing here
//! depends on them (`no_std + alloc`, **zero internal and external deps**).
//!
//! - [`AtomArray`] — a flat owned SoA of the AtomWorks-contract atom columns,
//!   storing **both** identifier systems (`label_*` and `auth_*`) without loss;
//!   built only through the validated [`AtomArrayBuilder`].
//! - [`CifValue`] / [`Presence`] — the three-state presence primitive (present / `.`
//!   / `?`) every reader maps its masks to; never collapsed.
//! - [`Hierarchy`] / [`Range`] — the `(start, len)` CSR model→chain→residue→atom
//!   index ranges, with a checked partition validator. No reader populates it.
//! - [`ModelSelector`] / [`Model`] / [`model_runs`] — which model of an ensemble a
//!   reader returns (the only one, by number, or by position from either end), the
//!   model with its number, and the rule every CIF reader groups rows by: a model is
//!   one run of rows sharing a `pdbx_PDB_model_num`, and a number that comes back after
//!   another model's rows is refused.
//! - [`misplaced_nan`] — the rule every reader applies to a NaN: in B on any atom, in
//!   the coordinates only of an unresolved atom, never in occupancy.
//! - [`Transform`] / [`parse_oper_expression`] — the biological-assembly affine
//!   algebra and the `oper_expression` mini-language (Cartesian product of
//!   operator groups, `M_left · M_right` composition), bounded by
//!   [`MAX_OPER_SEQUENCES`] or the caller's limit. The category-reading bridge is in
//!   `foldparse-binarycif`.
//!
//! The bytes→model **bridge lives one crate up** in `foldparse-binarycif`
//! (`atom_array`) — the model cannot see the codec/container layer it sits below.
//!
//! This crate is **tested**, not proved — it touches floats, strings, and the
//! heap.

extern crate alloc;

mod altloc;
mod array;
mod assembly;
mod atom37;
mod cif_value;
mod error;
mod fingerprint;
mod hierarchy;
mod model;
mod nan;
mod string_column;

pub use altloc::Altloc;
pub use array::{AtomArray, AtomArrayBuilder, RES_ID_NULL};
pub use assembly::{
    AssemblyGen, MAX_OPER_SEQUENCES, OperExpression, Transform, assembly_chain_id_bytes,
    build_assembly, parse_oper_expression, parse_oper_expression_with_limit,
};
pub use atom37::{ATOM_TYPES, Atom37, NUM_ATOM37, atom37, na_atom37, unified_atom37};
pub use cif_value::{CifValue, Presence};
pub use error::{ModelError, Result};
pub use fingerprint::{canonical_bytes, fingerprint};
pub use hierarchy::{Hierarchy, Range};
pub use model::{Model, ModelNumbers, ModelSelector, model_runs, select_model};
pub use nan::misplaced_nan;
pub use string_column::StringColumn;

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests;
