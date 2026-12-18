// SPDX-License-Identifier: BSD-3-Clause
//! The shared-model error type.

use core::fmt;

/// Model result alias: `Result<T, ModelError>`.
pub type Result<T> = core::result::Result<T, ModelError>;

/// An error constructing or validating the structural model. Never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModelError {
    /// A column's length did not equal the declared atom count `n`.
    #[non_exhaustive]
    ColumnLengthMismatch {
        /// The column — its source mmCIF token, or a synthetic model column name
        /// (e.g. `res_id_present`).
        column: &'static str,
        /// The declared atom count.
        expected: usize,
        /// The column's actual length.
        actual: usize,
    },
    /// A CSR range's `start + len`, or a selected row (`len` 1), overflowed `usize` or
    /// exceeded the parent.
    #[non_exhaustive]
    RangeOutOfBounds {
        /// Range start.
        start: usize,
        /// Range length.
        len: usize,
        /// The parent level's length.
        parent_len: usize,
    },
    /// CSR ranges did not abut (a gap or an overlap between adjacent ranges).
    NonContiguousPartition,
    /// CSR ranges did not cover the whole parent.
    #[non_exhaustive]
    IncompletePartition {
        /// How much of the parent the ranges covered.
        covered: usize,
        /// The parent level's length.
        parent_len: usize,
    },
    /// A mask code was outside `{0, 1, 2}` (present / `.` / `?`).
    InvalidMaskCode(i64),
    /// `res_id_present[i]` disagreed with `res_id[i] != RES_ID_NULL` — the
    /// present/absent flag and the sentinel value must be consistent.
    #[non_exhaustive]
    ResIdSentinelMismatch {
        /// The row where the flag and sentinel disagree.
        index: usize,
    },
    /// An `oper_expression` was empty or all-whitespace.
    EmptyOperExpression,
    /// An `oper_expression` was malformed.
    OperExpressionSyntax,
    /// An operator expression had more than `max` groups.
    #[non_exhaustive]
    TooManyOperGroups {
        /// The limit, `MAX_OPER_GROUPS`.
        max: usize,
    },
    /// An assembly's generated size (operator-sequence product, or expanded atom
    /// count) exceeded its cap — a memory-bomb guard on attacker-controlled
    /// header counts.
    #[non_exhaustive]
    AssemblyTooLarge {
        /// The (lower-bounded) count, of operator sequences or atoms, that tripped
        /// the guard.
        count: usize,
        /// The cap it exceeded.
        cap: usize,
        /// The name of that cap: `max_oper_sequences` ([`crate::MAX_OPER_SEQUENCES`]
        /// by default), `max_atoms`, or the name a reader gives its own.
        limit: &'static str,
    },
    /// [`StringColumn::from_parts`](crate::StringColumn::from_parts) was given
    /// parts that break the column's invariants.
    InvalidStringColumn,
    /// A string column's distinct strings exceed 4 GiB, past its `u32` offsets.
    StringColumnTooLarge,
    /// An atom37 projection would have more rows than the caller's cap.
    #[non_exhaustive]
    TooManyResidues {
        /// The cap.
        cap: usize,
    },
    /// A model number came back after another model's rows ([`crate::model_runs`]): a
    /// model is one run of rows, and the file does not say whether these rows are the
    /// same model as the earlier run or another. The raw layer still reads the file: a
    /// reader's `atom_array_rows` and `model_column` give every row and its number.
    #[non_exhaustive]
    NonContiguousModel {
        /// The number that came back.
        number: i32,
        /// The 0-based row where it came back: the first row of its second run.
        row: usize,
    },
    /// [`crate::model_runs`] reached more than `max` models. The readers return their own
    /// `TooManyModels` in its place, naming their limit.
    #[non_exhaustive]
    TooManyModels {
        /// The limit in force.
        max: usize,
    },
}

impl ModelError {
    /// [`ModelError::ColumnLengthMismatch`], for a reader that checks a column of its
    /// own against the atom count. Its variant is `#[non_exhaustive]`, so another crate
    /// builds it here.
    #[must_use]
    pub const fn column_length_mismatch(
        column: &'static str,
        expected: usize,
        actual: usize,
    ) -> Self {
        Self::ColumnLengthMismatch {
            column,
            expected,
            actual,
        }
    }

    /// [`ModelError::NonContiguousModel`], for a caller that compares a reader's refusal
    /// with the one it expects. Its variant is `#[non_exhaustive]`, so another crate
    /// builds it here.
    #[must_use]
    pub const fn non_contiguous_model(number: i32, row: usize) -> Self {
        Self::NonContiguousModel { number, row }
    }

    /// [`ModelError::AssemblyTooLarge`], for a reader whose own limit bounds an
    /// assembly: `limit` is that limit's name, as the caller sets it. Its variant is
    /// `#[non_exhaustive]`, so another crate builds it here.
    #[must_use]
    pub const fn assembly_too_large(count: usize, cap: usize, limit: &'static str) -> Self {
        Self::AssemblyTooLarge { count, cap, limit }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ColumnLengthMismatch {
                column,
                expected,
                actual,
            } => write!(
                f,
                "column `{column}` length {actual} != atom count {expected}"
            ),
            Self::RangeOutOfBounds {
                start,
                len,
                parent_len,
            } => write!(
                f,
                "range start {start} + len {len} out of bounds (parent {parent_len})"
            ),
            Self::NonContiguousPartition => f.write_str("CSR ranges are not contiguous"),
            Self::IncompletePartition {
                covered,
                parent_len,
            } => write!(f, "CSR ranges cover {covered} of {parent_len}"),
            Self::InvalidMaskCode(code) => write!(f, "invalid mask code {code} (not 0/1/2)"),
            Self::ResIdSentinelMismatch { index } => {
                write!(f, "res_id/res_id_present sentinel mismatch at row {index}")
            }
            Self::EmptyOperExpression => f.write_str("empty oper_expression"),
            Self::OperExpressionSyntax => f.write_str("malformed oper_expression"),
            Self::TooManyOperGroups { max } => {
                write!(
                    f,
                    "oper_expression has more than MAX_OPER_GROUPS ({max}) groups"
                )
            }
            Self::AssemblyTooLarge { count, cap, limit } => {
                write!(
                    f,
                    "assembly too large: at least {count}, over {limit} ({cap})"
                )
            }
            Self::InvalidStringColumn => f.write_str("malformed string column parts"),
            Self::StringColumnTooLarge => {
                f.write_str("string column's distinct strings are over 4 GiB (its u32 offsets)")
            }
            Self::TooManyResidues { cap } => write!(
                f,
                "reached {} residues, over the residue limit ({cap}); not counted further",
                cap.saturating_add(1)
            ),
            Self::NonContiguousModel { number, row } => write!(
                f,
                "model {number} comes back at row {row} after another model's rows, so its \
                 rows are not one model; atom_array_rows and model_column read every row \
                 with its number"
            ),
            Self::TooManyModels { max } => write!(
                f,
                "reached {} models, over max_models ({max}); not counted further",
                max.saturating_add(1)
            ),
        }
    }
}

impl core::error::Error for ModelError {}
