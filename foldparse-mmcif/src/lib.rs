// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::large_stack_frames,
        reason = "tests build fixtures with plain arithmetic, on the host stack; the non-test \
                  build lints the library"
    )
)]

//! # foldparse-mmcif
//!
//! A clean-room **CIF 1.1 / DDL2 mmCIF text** parser that populates the shared
//! [`foldparse_model`] `AtomArray` — the text analogue of `foldparse-binarycif`.
//! `no_std + alloc`, zero external runtime deps.
//!
//! - [`Lexer`] — the line-aware tokenizer state machine: data blocks,
//!   `loop_`, tags, and values (bare / quoted / column-1 `;` text fields), with the
//!   CIF quoting and limit traps.
//! - [`parse`] → [`Document`] — the structural parser: streams the
//!   tokens into a borrowed text DOM (data blocks → categories → columns) mirroring
//!   `foldparse-binarycif`'s `File → DataBlock → Category → Column`. Raw values, no
//!   type interpretation; save-frames rejected.
//! - [`atom_array`] — the `_atom_site` → [`AtomArray`] bridge: the
//!   text analogue of `foldparse-binarycif`'s `_atom_site` bridge, producing the *same*
//!   model (16 AtomWorks columns, dual `label_*`/`auth_*` ids, contract defaults).
//!   It reads one model and refuses an ensemble; [`atom_array_model`] reads the model a
//!   [`ModelSelector`] names, by number or by position, [`atom_array_models`] returns
//!   each model as its own [`Model`], and [`atom_array_rows`] with [`model_column`]
//!   every row and its model number, grouping nothing.
//!
//! - [`Limits`] — the line, name, code and model limits, for [`parse_with_limits`] and
//!   the `_with_limits` model readers; the `MAX_*` constants are its defaults.
//!
//! **Tested, never proved** — text, strings, and the heap.

extern crate alloc;

mod atom_array;
mod dom;
mod error;
mod lexer;
mod limits;
mod writer;

pub use atom_array::{
    MAX_MODELS, atom_array, atom_array_model, atom_array_model_with_limits, atom_array_models,
    atom_array_models_with_limits, atom_array_rows, model_column,
};
pub use dom::{Category, Column, DataBlock, Document, parse, parse_with_limits};
pub use error::{MmcifError, MmcifWriteError, Result};
pub use foldparse_model::{AtomArray, Model, ModelError, ModelSelector};
pub use lexer::{Lexer, MAX_CODE_LEN, MAX_LINE_LEN, MAX_NAME_LEN, Token, Value};
pub use limits::Limits;
pub use writer::{to_mmcif, write_atom_site};

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests;
