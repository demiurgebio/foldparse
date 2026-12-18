// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]

//! # foldparse
//!
//! The foldParse readers in one dependency. This crate has no code of its own: it
//! re-exports [`model`] (`foldparse-model`) and, behind default features, the three
//! readers that fill its [`AtomArray`]:
//!
//! - `binarycif` (`foldparse-binarycif`): BinaryCIF.
//! - `mmcif` (`foldparse-mmcif`): PDBx/mmCIF text.
//! - `pdb` (`foldparse-pdb`): the legacy PDB format.
//!
//! Each feature adds the module of the same name. To build fewer readers, turn off default
//! features and enable the ones you need.

pub use foldparse_model as model;
pub use foldparse_model::{AtomArray, Model, ModelError, ModelSelector};

#[cfg(feature = "binarycif")]
pub use foldparse_binarycif as binarycif;
#[cfg(feature = "mmcif")]
pub use foldparse_mmcif as mmcif;
#[cfg(feature = "pdb")]
pub use foldparse_pdb as pdb;

/// The README's example, run as a doctest so the front page cannot drift from the API.
/// It uses the `pdb` and `mmcif` readers, so it runs when both are on.
#[cfg(all(doctest, feature = "pdb", feature = "mmcif"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
