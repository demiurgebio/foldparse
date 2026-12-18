// SPDX-License-Identifier: BSD-3-Clause
//! The input limits a caller may move.

use crate::atom_array::MAX_MODELS;
use crate::lexer::{MAX_CODE_LEN, MAX_LINE_LEN, MAX_NAME_LEN};

/// The mmCIF reader's input limits. Each defaults to the constant it names. Raise one
/// to read a file that is over it; lower any for untrusted input. A refusal names the
/// field and the value in force.
///
/// ```
/// let mut limits = foldparse_mmcif::Limits::default();
/// limits.max_name_len = 4;
/// let refused = foldparse_mmcif::parse_with_limits("data_x\n_a.bc 1\n", limits);
/// assert_eq!(
///     refused.unwrap_err().to_string(),
///     "line 2: data name is 5 bytes, over max_name_len (4)"
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The longest line, in bytes without its terminator. Default [`MAX_LINE_LEN`].
    pub max_line_len: usize,
    /// The longest data name, in bytes with its leading `_`. Default [`MAX_NAME_LEN`].
    pub max_name_len: usize,
    /// The longest data-block or save-frame code, in bytes. Default [`MAX_CODE_LEN`].
    pub max_code_len: usize,
    /// The most models [`atom_array_models_with_limits`](crate::atom_array_models_with_limits)
    /// returns. Default [`MAX_MODELS`].
    pub max_models: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_line_len: MAX_LINE_LEN,
            max_name_len: MAX_NAME_LEN,
            max_code_len: MAX_CODE_LEN,
            max_models: MAX_MODELS,
        }
    }
}
