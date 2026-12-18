// SPDX-License-Identifier: BSD-3-Clause
//! The mmCIF reader error type. Never panics; every limit/quoting trap is a typed
//! error carrying the 1-based line for diagnostics.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use foldparse_model::{ModelError, ModelNumbers, ModelSelector};

/// mmCIF result alias: `Result<T, MmcifError>`.
pub type Result<T> = core::result::Result<T, MmcifError>;

/// A lexing/parsing error. Never panics — the tokenizer's limit and quoting traps
/// surface here instead.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MmcifError {
    /// A line exceeded `max_line_len` of the [`crate::Limits`] in force: by default
    /// [`crate::MAX_LINE_LEN`], a heap-bomb DoS ceiling sized to the deposited wwPDB
    /// archive, not the CIF 1.1 §L1 spec limit of 2048.
    #[non_exhaustive]
    LineTooLong {
        /// The 1-based line where the limit was hit.
        line: usize,
        /// The limit in force. The line is not measured past it.
        max: usize,
    },
    /// A data name (tag) exceeded `max_name_len` of the [`crate::Limits`] in force: by
    /// default [`crate::MAX_NAME_LEN`], a DoS bound above the dictionary's longest item
    /// name, not the CIF 1.1 §L2 limit of 75.
    #[non_exhaustive]
    NameTooLong {
        /// The 1-based line.
        line: usize,
        /// The name's length in bytes, with its leading `_`.
        len: usize,
        /// The limit in force.
        max: usize,
    },
    /// A data-block or save-frame code exceeded `max_code_len` of the [`crate::Limits`]
    /// in force: by default [`crate::MAX_CODE_LEN`], a DoS bound.
    #[non_exhaustive]
    CodeTooLong {
        /// The 1-based line.
        line: usize,
        /// The code's length in bytes.
        len: usize,
        /// The limit in force.
        max: usize,
    },
    /// A byte outside the CIF 1.1 character set — `0x09`, `0x0A`, `0x0D`, or
    /// `0x20..=0x7E` (L5). Notably rejects VT (`0x0B`) and FF (`0x0C`), which many
    /// libraries mis-treat as whitespace.
    #[non_exhaustive]
    InvalidChar {
        /// The offending byte.
        byte: u8,
        /// The 1-based line.
        line: usize,
    },
    /// A quoted string was not closed on its line by a delimiter followed by
    /// whitespace/EOL (Q2).
    #[non_exhaustive]
    UnterminatedQuote {
        /// The 1-based line where the quote opened.
        line: usize,
    },
    /// A column-1 `;` multi-line text field was never closed by a column-1 `;` (Q4).
    #[non_exhaustive]
    UnterminatedTextField {
        /// The 1-based line where the field opened.
        line: usize,
    },
    /// An unquoted token used a reserved word (`stop_`, `global_`) or the reserved
    /// leading character `$` in value position (Q6/Q7). A leading `[` or `]`, which
    /// CIF 1.1 also reserves, reads as a bare value.
    #[non_exhaustive]
    UnsupportedReserved {
        /// The 1-based line.
        line: usize,
    },
    /// The file opens with the CIF 2.0 magic code `#\#CIF_2.0`. CIF 2.0 is a
    /// different grammar (lists, tables, triple quotes); this reader reads CIF 1.1.
    #[non_exhaustive]
    Cif2Unsupported {
        /// The 1-based line of the magic code (1).
        line: usize,
    },
    /// A tag or `loop_` appeared before any `data_` block header.
    #[non_exhaustive]
    DataOutsideBlock {
        /// The 1-based line.
        line: usize,
    },
    /// A value appeared where a tag, `loop_`, or `data_` was expected (a bare value
    /// not preceded by its tag).
    #[non_exhaustive]
    ValueWithoutTag {
        /// The 1-based line.
        line: usize,
    },
    /// A `_tag` in key-value position was not followed by a value.
    #[non_exhaustive]
    MissingValue {
        /// The 1-based line.
        line: usize,
    },
    /// A `loop_` header carried no tags before its values.
    #[non_exhaustive]
    EmptyLoop {
        /// The 1-based line.
        line: usize,
    },
    /// A `loop_`'s value count was not a whole multiple of its tag count
    /// (`len(values) % len(tags) != 0`).
    #[non_exhaustive]
    LoopValueCountMismatch {
        /// The 1-based line.
        line: usize,
    },
    /// A `save_` save-frame was encountered — out of scope for the mmCIF data path.
    #[non_exhaustive]
    SaveFramesUnsupported {
        /// The 1-based line.
        line: usize,
    },
    /// A second `data_` block carried a block code already used in this file (CIF 1.1
    /// §6: block codes are unique; compared ignoring ASCII case, §26).
    #[non_exhaustive]
    DuplicateBlock {
        /// The 1-based line of the second header.
        line: usize,
    },
    /// A category was given twice in one data block: as two `loop_`s, or as a
    /// `loop_` and key-value pairs. A DDL2 category is one table, so the reader has
    /// no single answer for it. Names are compared ignoring ASCII case (§26).
    #[non_exhaustive]
    DuplicateCategory {
        /// The 1-based line where the second occurrence was found.
        line: usize,
    },
    /// A `loop_` header named tags of two categories; a loop is one category's table.
    /// Categories are compared ignoring ASCII case (§26).
    #[non_exhaustive]
    MixedCategoryLoop {
        /// The 1-based line of the offending tag's loop.
        line: usize,
        /// The category of the loop's first tag.
        first: String,
        /// The first tag's category that differs from it.
        other: String,
    },
    /// A data name appeared twice in one data block, in one `loop_` header or as two
    /// key-value pairs (CIF 1.1 §7: a tag appears at most once per data block).
    /// Names are compared ignoring ASCII case (§26).
    #[non_exhaustive]
    DuplicateTag {
        /// The 1-based line of the second occurrence.
        line: usize,
    },
    /// A column [`crate::atom_array`] needs was absent from `_atom_site`: one the
    /// PDBx/mmCIF dictionary marks mandatory, or a coordinate.
    #[non_exhaustive]
    MissingColumn {
        /// The absent column's item name.
        column: &'static str,
    },
    /// An `_atom_site` value that is not a valid value of its column.
    #[non_exhaustive]
    InvalidValue {
        /// The column's item name.
        column: &'static str,
        /// The 0-based row of `_atom_site`.
        row: usize,
    },
    /// The shared model rejected the built columns (e.g. inconsistent length).
    Model(ModelError),
    /// [`crate::atom_array_models`] or [`crate::atom_array_model`] found more than `max`
    /// models.
    #[non_exhaustive]
    TooManyModels {
        /// The limit in force: `max_models` of [`crate::Limits`], by default
        /// [`crate::MAX_MODELS`].
        max: usize,
    },
    /// [`crate::atom_array`], or [`crate::atom_array_model`] with
    /// [`ModelSelector::Only`], was given an ensemble: `_atom_site` holds more than one
    /// model. Read one model with [`crate::atom_array_model`], every one with
    /// [`crate::atom_array_models`], or every row with [`crate::atom_array_rows`] and
    /// [`crate::model_column`].
    #[non_exhaustive]
    MultipleModels {
        /// The number of models.
        models: usize,
    },
    /// [`crate::atom_array_model`] was asked for a model the file does not hold.
    #[non_exhaustive]
    ModelNotFound {
        /// The model asked for.
        selector: ModelSelector,
        /// The numbers of the models the file holds, in file order; at most
        /// `max_models` of them.
        present: Vec<i32>,
    },
}

impl fmt::Display for MmcifError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LineTooLong { line, max } => write!(
                f,
                "line {line}: longer than max_line_len ({max} bytes); not measured further"
            ),
            Self::NameTooLong { line, len, max } => write!(
                f,
                "line {line}: data name is {len} bytes, over max_name_len ({max})"
            ),
            Self::CodeTooLong { line, len, max } => write!(
                f,
                "line {line}: block/frame code is {len} bytes, over max_code_len ({max})"
            ),
            Self::InvalidChar { byte, line } => {
                write!(
                    f,
                    "line {line}: byte 0x{byte:02x} outside the CIF character set"
                )
            }
            Self::UnterminatedQuote { line } => {
                write!(f, "line {line}: unterminated quoted string")
            }
            Self::UnterminatedTextField { line } => {
                write!(f, "line {line}: unterminated `;` text field")
            }
            Self::UnsupportedReserved { line } => {
                write!(
                    f,
                    "line {line}: reserved word or leading character in value position"
                )
            }
            Self::Cif2Unsupported { line } => {
                write!(
                    f,
                    "line {line}: a CIF 2.0 file (`#\\#CIF_2.0`); this reader reads CIF 1.1"
                )
            }
            Self::DataOutsideBlock { line } => {
                write!(f, "line {line}: tag or loop_ before any data_ block")
            }
            Self::ValueWithoutTag { line } => {
                write!(f, "line {line}: value with no preceding tag")
            }
            Self::MissingValue { line } => {
                write!(f, "line {line}: tag not followed by a value")
            }
            Self::EmptyLoop { line } => write!(f, "line {line}: loop_ has no tags"),
            Self::LoopValueCountMismatch { line } => {
                write!(
                    f,
                    "line {line}: loop_ value count is not a multiple of tags"
                )
            }
            Self::SaveFramesUnsupported { line } => {
                write!(f, "line {line}: save_ frames are unsupported")
            }
            Self::DuplicateBlock { line } => {
                write!(f, "line {line}: data block code already used in this file")
            }
            Self::DuplicateCategory { line } => {
                write!(f, "line {line}: category given twice in one data block")
            }
            Self::MixedCategoryLoop { line, first, other } => {
                write!(
                    f,
                    "line {line}: loop_ mixes categories `{first}` and `{other}`"
                )
            }
            Self::DuplicateTag { line } => {
                write!(f, "line {line}: data name given twice in one data block")
            }
            Self::MissingColumn { column } => {
                write!(f, "_atom_site is missing the required column `{column}`")
            }
            Self::InvalidValue { column, row } => write!(
                f,
                "_atom_site.{column}, row {row} (0-based): not a valid value of its type{}",
                nan_rule(column)
            ),
            Self::Model(e) => write!(f, "model: {e}"),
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

impl core::error::Error for MmcifError {}

/// For a coordinate, occupancy or B column, where `nan` is read; else nothing.
fn nan_rule(column: &str) -> &'static str {
    const NUMBERS: [&str; 5] = [
        "Cartn_x",
        "Cartn_y",
        "Cartn_z",
        "occupancy",
        "B_iso_or_equiv",
    ];
    if NUMBERS.contains(&column) {
        "; a number must be finite, and nan is read only in B and in the coordinates of an \
         unresolved atom (all three nan, occupancy 0)"
    } else {
        ""
    }
}

/// A failure writing mmCIF text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MmcifWriteError {
    /// The block name is empty, longer than [`crate::MAX_CODE_LEN`], or holds a byte
    /// other than printable non-space ASCII.
    InvalidBlockName,
    /// An `_atom_site` value that mmCIF text cannot carry: a string with a byte outside
    /// tab and printable ASCII, or one that no quote style delimits, or a number that
    /// is not finite, other than a NaN B or an unresolved atom's NaN coordinates.
    #[non_exhaustive]
    UnwritableValue {
        /// The column's item name.
        column: &'static str,
        /// The 0-based row.
        row: usize,
    },
    /// The output sink failed.
    Sink(fmt::Error),
}

impl fmt::Display for MmcifWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBlockName => write!(f, "block name is not a valid data block code"),
            Self::UnwritableValue { column, row } => {
                write!(
                    f,
                    "_atom_site.{column}, row {row} (0-based): not writable as mmCIF text"
                )
            }
            Self::Sink(e) => write!(f, "write: {e}"),
        }
    }
}

impl core::error::Error for MmcifWriteError {}

impl From<fmt::Error> for MmcifWriteError {
    fn from(e: fmt::Error) -> Self {
        Self::Sink(e)
    }
}
