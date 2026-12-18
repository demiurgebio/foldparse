// SPDX-License-Identifier: BSD-3-Clause
//! Models of an ensemble: which one a caller asks for ([`ModelSelector`]), what a
//! reader returns for it ([`Model`]), and the one rule every CIF reader groups rows into
//! models by ([`model_runs`]).
//!
//! A model of an mmCIF or BinaryCIF `_atom_site` is a maximal run of rows that share one
//! `pdbx_PDB_model_num`. A number that comes back after another model's rows is
//! refused ([`ModelError::NonContiguousModel`]): the file does not say whether those
//! rows are one model or two. The PDB reader's unit is the `MODEL` … `ENDMDL` span, and
//! it refuses a serial given twice in the same way.

use crate::array::AtomArray;
use crate::error::{ModelError, Result};
use crate::hierarchy::Range;
use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::fmt;
use core::num::NonZeroUsize;

/// Which model of a file to read.
///
/// - [`Only`](Self::Only): the file's one model; a file of more than one is refused.
/// - [`Number`](Self::Number)`(n)`: the model whose number is `n`, the
///   `pdbx_PDB_model_num` of its rows (mmCIF, BinaryCIF) or its `MODEL` serial (PDB).
///   Any `i32` names a model, 0 and negative numbers included. A file with no model
///   numbers is one model numbered 1 ([`Model::number_assumed`]).
/// - [`Nth`](Self::Nth)`(k)`: the `k`-th model in file order, counted from 1, whatever
///   its number.
/// - [`NthFromLast`](Self::NthFromLast)`(k)`: the `k`-th model from the end; `1` is the
///   last.
///
/// Position and number differ whenever a file's models are not numbered 1, 2, 3, … in
/// order: a file that lists model 30 before models 1 to 29 has model 30 at
/// `Nth(1)` and model 1 at `Nth(2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ModelSelector {
    /// The file's one model.
    Only,
    /// The model with this number.
    Number(i32),
    /// The `k`-th model in file order, from 1.
    Nth(NonZeroUsize),
    /// The `k`-th model from the end, from 1 (the last).
    NthFromLast(NonZeroUsize),
}

impl fmt::Display for ModelSelector {
    /// As an error message names it: `the only model`, `numbered 30`, `at position 2`,
    /// `at position 1 from the last`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Only => f.write_str("the only model"),
            Self::Number(n) => write!(f, "numbered {n}"),
            Self::Nth(k) => write!(f, "at position {k}"),
            Self::NthFromLast(k) => write!(f, "at position {k} from the last"),
        }
    }
}

/// One model of a file, as a reader returns it: its number and its atoms.
///
/// `number` is the model's `pdbx_PDB_model_num` (mmCIF, BinaryCIF) or `MODEL` serial
/// (PDB). `number_assumed` is true where the file gives no number: an `_atom_site` with
/// no `pdbx_PDB_model_num` column or no rows, or a PDB file with no `MODEL` record. The
/// readers then take the number to be 1, and [`ModelSelector::Number`]`(1)` selects the
/// model. Models are read in any numbering, though the PDB format numbers them from 1 in
/// order: a file can list model 30 first, or have no model 1.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Model {
    /// The model's number.
    pub number: i32,
    /// Whether `number` is the default 1 because the file gives none.
    pub number_assumed: bool,
    /// The model's atoms, in file order.
    pub atoms: AtomArray,
}

impl Model {
    /// A model of `atoms` numbered `number`, `number_assumed` if the file gave none.
    #[must_use]
    pub const fn new(number: i32, number_assumed: bool, atoms: AtomArray) -> Self {
        Self {
            number,
            number_assumed,
            atoms,
        }
    }

    /// `(number, number_assumed, atoms)`.
    #[must_use]
    pub fn into_parts(self) -> (i32, bool, AtomArray) {
        (self.number, self.number_assumed, self.atoms)
    }
}

/// The models of a column of model numbers, one per row: each model's number and its
/// rows, a maximal run of equal numbers, in file order.
///
/// The whole column is read, whatever model is wanted, so every reader refuses the same
/// files. In file order, a run whose number an earlier run had is
/// [`ModelError::NonContiguousModel`] (its first row), and a run past `max_models` is
/// [`ModelError::TooManyModels`], whichever comes first. An empty column has no runs.
/// Time is linear in the rows, with a set lookup per run; memory is one entry per run.
///
/// # Errors
/// [`ModelError::NonContiguousModel`] and [`ModelError::TooManyModels`], as above.
pub fn model_runs(numbers: &[i32], max_models: usize) -> Result<Vec<(i32, Range)>> {
    let mut runs: Vec<(i32, Range)> = Vec::new();
    let mut seen: BTreeSet<i32> = BTreeSet::new();
    for (row, &number) in numbers.iter().enumerate() {
        // No let-chain: this crate builds on Rust 1.85.
        if let Some((current, rows)) = runs.last_mut() {
            if *current == number {
                rows.len = rows.len.saturating_add(1);
                continue;
            }
        }
        if !seen.insert(number) {
            return Err(ModelError::NonContiguousModel { number, row });
        }
        if runs.len() >= max_models {
            return Err(ModelError::TooManyModels { max: max_models });
        }
        runs.push((number, Range { start: row, len: 1 }));
    }
    Ok(runs)
}

/// The index of the model `selector` names among models numbered `numbers`, in file
/// order, or `None` if there is none. [`ModelSelector::Only`] is index 0 of a single
/// model and `None` otherwise; the reader refuses an ensemble before asking.
#[must_use]
pub fn select_model<I>(numbers: I, selector: ModelSelector) -> Option<usize>
where
    I: IntoIterator<Item = i32>,
    I::IntoIter: ExactSizeIterator,
{
    let mut numbers = numbers.into_iter();
    let count = numbers.len();
    match selector {
        ModelSelector::Only => (count == 1).then_some(0),
        ModelSelector::Number(n) => numbers.position(|number| number == n),
        ModelSelector::Nth(k) => k.get().checked_sub(1).filter(|&i| i < count),
        ModelSelector::NthFromLast(k) => count.checked_sub(k.get()),
    }
}

/// Model numbers as an error message lists them: runs of consecutive numbers as
/// `first..last`, separated by `, `, at most ten items, then `and N more` for the
/// numbers past them. `21..40`; `30, 1..29`.
#[derive(Debug, Clone, Copy)]
pub struct ModelNumbers<'a>(pub &'a [i32]);

/// The most items [`ModelNumbers`] shows.
const SHOWN: usize = 10;

impl fmt::Display for ModelNumbers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.0;
        let mut shown = 0usize;
        while let Some((&first, tail)) = rest.split_first() {
            if shown == SHOWN {
                let more = rest.len();
                return write!(f, ", and {more} more");
            }
            // The run of consecutive numbers from `first`.
            let len = tail
                .iter()
                .zip(1i64..)
                .take_while(|&(&n, step)| i64::from(n) == i64::from(first).saturating_add(step))
                .count();
            if shown > 0 {
                f.write_str(", ")?;
            }
            match tail.get(len.saturating_sub(1)) {
                Some(last) if len > 0 => write!(f, "{first}..{last}")?,
                _ => write!(f, "{first}")?,
            }
            rest = tail.get(len..).unwrap_or_default();
            shown = shown.saturating_add(1);
        }
        Ok(())
    }
}
