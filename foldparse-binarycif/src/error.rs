// SPDX-License-Identifier: BSD-3-Clause
//! The container-reader error type.

use crate::budget::DecodeBudgetLimit;
use alloc::vec::Vec;
use core::fmt;
use foldparse_codecs::CodecError;
use foldparse_model::{ModelNumbers, ModelSelector};
use foldparse_msgpack::MsgpackError;

/// Reader result alias: `Result<T, BinarycifError>`.
pub type Result<T> = core::result::Result<T, BinarycifError>;

/// An error reading a BinaryCIF container.
///
/// Wraps the two lower layers ([`MsgpackError`] from the object-tree reader,
/// [`CodecError`] from a column's codec chain) via `From`, and adds the
/// structural conditions only the container layer can observe — a missing wire
/// field, an out-of-range index, an unknown category/column, a decoded length
/// that disagrees with `rowCount`, or a malformed mask. Never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BinarycifError {
    /// The MessagePack object tree could not be decoded.
    Msgpack(MsgpackError),
    /// A column's codec chain could not be decoded, or a column re-encoded.
    Codec(CodecError),
    /// A required wire field was absent or ill-typed; carries the camelCase token.
    MissingField(&'static str),
    /// A data-block index was past the end of `dataBlocks`.
    DataBlockIndexOutOfRange,
    /// A category index was past the end of a block's `categories`.
    CategoryIndexOutOfRange,
    /// A column index was past the end of a category's `columns`.
    ColumnIndexOutOfRange,
    /// No category in the block had the requested name.
    CategoryNotFound,
    /// No column in the category had the requested name.
    ColumnNotFound,
    /// Two categories in one block carry the requested name (compared ignoring ASCII
    /// case, as CIF names are), so a lookup has no single answer.
    DuplicateCategory,
    /// Two columns in one category carry the requested name (compared ignoring
    /// ASCII case).
    DuplicateColumn,
    /// A column a reader needs was absent: an `_atom_site` item the PDBx/mmCIF
    /// dictionary marks mandatory or a coordinate, or an `id`, matrix or vector
    /// column of `_pdbx_struct_oper_list`.
    #[non_exhaustive]
    MissingColumn {
        /// The absent column's item name.
        column: &'static str,
    },
    /// Two rows of `_pdbx_struct_oper_list` carry the same operator `id`.
    DuplicateOperator,
    /// An `_atom_site` or `_pdbx_struct_oper_list` value that is not a valid value of
    /// its column.
    #[non_exhaustive]
    InvalidValue {
        /// The column's item name.
        column: &'static str,
        /// The 0-based row.
        row: usize,
    },
    /// A decoded column's length did not equal the category's `rowCount`.
    #[non_exhaustive]
    RowCountMismatch {
        /// The category's declared `rowCount`.
        expected: usize,
        /// The length the column actually decoded to.
        actual: usize,
    },
    /// A decoded mask's length did not equal the column's `rowCount`.
    #[non_exhaustive]
    MaskLengthMismatch {
        /// The column's `rowCount`.
        expected: usize,
        /// The length the mask actually decoded to.
        actual: usize,
    },
    /// A mask code was outside `{0, 1, 2}` (present / `.` / `?`).
    InvalidMaskCode(i64),
    /// A `rowCount` exceeded the allocation cap (`2^26`) — a tiny header
    /// claiming an enormous row count is a memory-bomb, not a real structure.
    #[non_exhaustive]
    RowCountTooLarge {
        /// The offending `rowCount`.
        row_count: usize,
    },
    /// A projected allocation exceeded the decode budget: the columns of a declared
    /// `rowCount` (an absent column is materialized as `vec![default; rowCount]`), or
    /// the strings a read copies.
    #[non_exhaustive]
    DecodedSizeTooLarge {
        /// The rows of the category or array the charge was made for.
        row_count: usize,
        /// The bytes projected when the budget was passed.
        projected_bytes: usize,
        /// The budget it exceeded, under the [`crate::Limits`] in force.
        budget_bytes: usize,
        /// The limit that set the budget: `max_decoded_bytes`, or
        /// `max_decoded_bytes_per_input_byte` per byte of input.
        limit: DecodeBudgetLimit,
    },
    /// A category declared more rows per byte of input than `max_rows_per_input_byte`
    /// of the [`crate::Limits`] in force (by default
    /// [`crate::MAX_ROWS_PER_INPUT_BYTE`]): no input this size could encode them.
    #[non_exhaustive]
    RowsPerByteTooHigh {
        /// The declared row count.
        row_count: usize,
        /// The length of the whole encoded file in bytes.
        input_len: usize,
        /// The limit in force.
        max_per_byte: usize,
    },
    /// A mask column did not decode to an integer type.
    MaskNotInteger,
    /// A decoded column was a variant this reader cannot overlay into cells
    /// (a future `DataColumn` variant; today all nine are handled).
    UnsupportedColumnType,
    /// Building the shared SoA model from decoded columns failed (a column-length
    /// invariant in `foldparse-model`).
    Model(foldparse_model::ModelError),
    /// An `oper_expression` referenced an operator id absent from
    /// `_pdbx_struct_oper_list`.
    OperNotFound,
    /// The requested `assembly_id` was not present in `_pdbx_struct_assembly_gen`.
    AssemblyNotFound,
    /// [`crate::atom_array_models`] or [`crate::atom_array_model`] found more than `max`
    /// models.
    #[non_exhaustive]
    TooManyModels {
        /// The limit in force: `max_models` of [`crate::Limits`], by default
        /// [`crate::MAX_MODELS`].
        max: usize,
    },
    /// [`crate::atom_array`], [`crate::atom_array_model`] with
    /// [`ModelSelector::Only`], or [`crate::assembly`] with it was given an ensemble:
    /// `_atom_site` holds more than one model. Read one model with
    /// [`crate::atom_array_model`], every one with [`crate::atom_array_models`], or every
    /// row with [`crate::atom_array_rows`] and [`crate::model_column`].
    #[non_exhaustive]
    MultipleModels {
        /// The number of models.
        models: usize,
    },
    /// [`crate::atom_array_model`] or [`crate::assembly`] was asked for a model the file
    /// does not hold.
    #[non_exhaustive]
    ModelNotFound {
        /// The model asked for.
        selector: ModelSelector,
        /// The numbers of the models the file holds, in file order; at most
        /// `max_models` of them.
        present: Vec<i32>,
    },
}

impl From<MsgpackError> for BinarycifError {
    fn from(error: MsgpackError) -> Self {
        Self::Msgpack(error)
    }
}

impl From<foldparse_model::ModelError> for BinarycifError {
    fn from(error: foldparse_model::ModelError) -> Self {
        Self::Model(error)
    }
}

impl From<CodecError> for BinarycifError {
    fn from(error: CodecError) -> Self {
        Self::Codec(error)
    }
}

impl fmt::Display for BinarycifError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Msgpack(e) => write!(f, "MessagePack decode: {e}"),
            Self::Codec(e) => write!(f, "codec: {e}"),
            Self::MissingField(field) => write!(f, "missing or ill-typed field `{field}`"),
            Self::DataBlockIndexOutOfRange => f.write_str("data-block index out of range"),
            Self::CategoryIndexOutOfRange => f.write_str("category index out of range"),
            Self::ColumnIndexOutOfRange => f.write_str("column index out of range"),
            Self::CategoryNotFound => f.write_str("category not found"),
            Self::ColumnNotFound => f.write_str("column not found"),
            Self::DuplicateCategory => f.write_str("two categories share the requested name"),
            Self::DuplicateColumn => f.write_str("two columns share the requested name"),
            Self::MissingColumn { column } => {
                write!(f, "missing the required column `{column}`")
            }
            Self::DuplicateOperator => {
                f.write_str("two _pdbx_struct_oper_list rows share an operator id")
            }
            Self::InvalidValue { column, row } => write!(
                f,
                "column `{column}`, row {row} (0-based): not a valid value of its type{}",
                nan_rule(column)
            ),
            Self::RowCountMismatch { expected, actual } => {
                write!(
                    f,
                    "rowCount mismatch: expected {expected}, decoded {actual}"
                )
            }
            Self::MaskLengthMismatch { expected, actual } => {
                write!(
                    f,
                    "mask length mismatch: expected {expected}, decoded {actual}"
                )
            }
            Self::InvalidMaskCode(code) => write!(f, "invalid mask code {code} (not 0/1/2)"),
            Self::RowCountTooLarge { row_count } => {
                write!(
                    f,
                    "rowCount {row_count} exceeds RowCount::MAX ({})",
                    crate::RowCount::MAX
                )
            }
            Self::DecodedSizeTooLarge {
                row_count,
                projected_bytes,
                budget_bytes,
                limit,
            } => write!(
                f,
                "rowCount {row_count} would allocate ~{projected_bytes} bytes, over the {budget_bytes}-byte decode budget ({limit})"
            ),
            Self::RowsPerByteTooHigh {
                row_count,
                input_len,
                max_per_byte,
            } => write!(
                f,
                "rowCount {row_count} in a {input_len}-byte input is over max_rows_per_input_byte ({max_per_byte} rows per byte)"
            ),
            Self::MaskNotInteger => f.write_str("mask column is not an integer type"),
            Self::UnsupportedColumnType => f.write_str("unsupported column type for cells"),
            Self::Model(e) => write!(f, "model: {e}"),
            Self::OperNotFound => f.write_str("oper_expression references an unknown operator id"),
            Self::AssemblyNotFound => f.write_str("requested assembly_id not found"),
            Self::TooManyModels { max } => write!(
                f,
                "_atom_site reached {} models, over max_models ({max}); not counted further",
                max.saturating_add(1)
            ),
            Self::MultipleModels { models } => write!(
                f,
                "_atom_site holds {models} models: an ensemble, read one with \
                 atom_array_model, every one with atom_array_models, or every row with \
                 atom_array_rows and model_column"
            ),
            Self::ModelNotFound { selector, present } => write!(
                f,
                "_atom_site has no model {selector}; its models, in file order: {}",
                ModelNumbers(present)
            ),
        }
    }
}

impl core::error::Error for BinarycifError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Msgpack(e) => Some(e),
            Self::Codec(e) => Some(e),
            Self::Model(e) => Some(e),
            _ => None,
        }
    }
}

/// For a coordinate, occupancy or B column, where NaN is read; else nothing.
fn nan_rule(column: &str) -> &'static str {
    const NUMBERS: [&str; 5] = [
        "Cartn_x",
        "Cartn_y",
        "Cartn_z",
        "occupancy",
        "B_iso_or_equiv",
    ];
    if NUMBERS.contains(&column) {
        "; a number must be finite, and NaN is read only in B and in the coordinates of an \
         unresolved atom (all three NaN, occupancy 0)"
    } else {
        ""
    }
}
