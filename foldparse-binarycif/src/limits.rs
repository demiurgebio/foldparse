// SPDX-License-Identifier: BSD-3-Clause
//! The input limits a caller may move.

use crate::assembly::MAX_ASSEMBLY_ATOMS;
use crate::atom_site::MAX_MODELS;
use crate::budget::{MAX_DECODED_BYTES, MAX_DECODED_BYTES_PER_INPUT_BYTE, MAX_ROWS_PER_INPUT_BYTE};
use foldparse_model::MAX_OPER_SEQUENCES;

/// The BinaryCIF reader's input limits. Each defaults to the constant it names. Raise
/// one to read a file that is over it; lower any for untrusted input. A refusal names
/// the field and the value in force.
///
/// A [`File`](crate::File) holds its limits ([`File::with_limits`](crate::File::with_limits))
/// and every read over its blocks, categories and columns applies them.
///
/// ```
/// use foldparse_binarycif::{File, Limits};
///
/// let mut limits = Limits::default();
/// limits.max_decoded_bytes = 4 << 30;
/// let bytes = [0x80]; // an empty MessagePack map
/// let file = File::from_bytes(&bytes)?.with_limits(limits);
/// assert_eq!(file.limits().max_decoded_bytes, 4 << 30);
/// # Ok::<(), foldparse_binarycif::BinarycifError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The decode budget's floor, in bytes: what any input may decode to. Default
    /// [`MAX_DECODED_BYTES`].
    pub max_decoded_bytes: usize,
    /// Decoded bytes one input byte may cost, where that is more than the floor.
    /// Default [`MAX_DECODED_BYTES_PER_INPUT_BYTE`].
    pub max_decoded_bytes_per_input_byte: usize,
    /// The most rows a category may declare per byte of input. Default
    /// [`MAX_ROWS_PER_INPUT_BYTE`].
    pub max_rows_per_input_byte: usize,
    /// The most models [`atom_array_models`](crate::atom_array_models) returns and
    /// [`atom_array_model`](crate::atom_array_model) counts. Default [`MAX_MODELS`].
    pub max_models: usize,
    /// The most atoms an assembly expands to. Default [`MAX_ASSEMBLY_ATOMS`].
    pub max_assembly_atoms: usize,
    /// The most operator sequences one `oper_expression` denotes, and the most operator
    /// ids one assembly's expressions hold. Default [`MAX_OPER_SEQUENCES`].
    pub max_oper_sequences: usize,
}

impl Limits {
    /// The defaults, as a constant.
    pub(crate) const DEFAULT: Self = Self {
        max_decoded_bytes: MAX_DECODED_BYTES,
        max_decoded_bytes_per_input_byte: MAX_DECODED_BYTES_PER_INPUT_BYTE,
        max_rows_per_input_byte: MAX_ROWS_PER_INPUT_BYTE,
        max_models: MAX_MODELS,
        max_assembly_atoms: MAX_ASSEMBLY_ATOMS,
        max_oper_sequences: MAX_OPER_SEQUENCES,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}
