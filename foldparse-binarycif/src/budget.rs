// SPDX-License-Identifier: BSD-3-Clause
//! A decode budget shared by every category that materializes an absent column.
//!
//! A BinaryCIF category declares its own `rowCount` on the wire, and every column
//! it *omits* is still materialized as `vec![default; n]`. So the cost of a category
//! is `n x (sum of per-row widths)` whether or not the file carries any column data
//! at all, and a few hundred bytes can claim tens of millions of rows.
//!
//! [`RowCount::checked`](crate::RowCount::checked) caps `n` itself, but a row cap is
//! not an allocation cap: at the 2^26 row cap a ~19-column `_atom_site` still projects
//! to several gigabytes. This module bounds the projected *bytes*, by a budget that
//! is fixed for a small input and grows linearly with a large one
//! ([`Limits::decode_budget`]).
//!
//! **Every allocation seam that sizes on a wire `rowCount` must call
//! [`Limits::budget_check`]**, on the limits of the category it reads
//! ([`Category::limits`](crate::Category::limits)). Capping rows is not enough, and
//! `RowCount::get` deliberately makes the omission visible at the call site.

use crate::error::{BinarycifError, Result};
use crate::limits::Limits;
use core::fmt::{self, Display, Write as _};

/// The bytes `value` prints to, counted without printing it into memory: what a
/// number costs as text. An integer prints to at most 11 bytes; an `f64` to as many
/// as some 330, since `Display` writes no exponent.
pub(crate) fn printed_len<T: Display>(value: &T) -> usize {
    struct Count(usize);
    impl fmt::Write for Count {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.0 = self.0.saturating_add(s.len());
            Ok(())
        }
    }
    let mut count = Count(0);
    let _infallible: fmt::Result = write!(count, "{value}");
    count.0
}

/// The decode budget's default floor: every input may decode to this much, however
/// small it is. A larger input gets [`MAX_DECODED_BYTES_PER_INPUT_BYTE`] per byte
/// instead (see [`Limits::decode_budget`]), since a fixed figure refuses real
/// structures as they grow.
pub const MAX_DECODED_BYTES: usize = 512 * 1024 * 1024;

/// Decoded bytes one input byte may cost once that is more than [`MAX_DECODED_BYTES`],
/// by default.
/// Measured over every entry of the PDB's BinaryCIF archive whose compressed file is
/// over 1 MB: the costliest per input byte is 48.3, for the Python binding's
/// stringified category reader over a whole file; of the entries past the floor, 19.9.
/// A whole-file `decode_to_owned` costs at most 14.0. So the cost of decoding stays
/// linear in the input, and the budget refuses none of those entries.
pub const MAX_DECODED_BYTES_PER_INPUT_BYTE: usize = 64;

/// Default ceiling on rows-per-input-byte. Measured across a 2,010-structure corpus, the
/// densest real file yields **0.0223** atoms per byte — real
/// BinaryCIF needs roughly 45 input bytes per atom even after codec compression. This
/// bound is ~2,900x that maximum, so it cannot reject a plausible structure, while the
/// amplification case (a 436-byte file declaring 16.7M rows, 38,479 rows/byte) misses
/// it by four orders of magnitude.
pub const MAX_ROWS_PER_INPUT_BYTE: usize = 64;

/// Which field of [`Limits`] set a decode budget ([`Limits::decode_budget_limit`]), as
/// [`BinarycifError::DecodedSizeTooLarge`] names it. `Display` writes the field's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeBudgetLimit {
    /// `max_decoded_bytes`: the floor every input may decode to.
    MaxDecodedBytes,
    /// `max_decoded_bytes_per_input_byte`, times the input's length.
    MaxDecodedBytesPerInputByte,
}

impl Display for DecodeBudgetLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MaxDecodedBytes => "max_decoded_bytes",
            Self::MaxDecodedBytesPerInputByte => "max_decoded_bytes_per_input_byte per input byte",
        })
    }
}

impl Limits {
    /// The decode budget for an input of `input_len` bytes: `max_decoded_bytes`, or
    /// `max_decoded_bytes_per_input_byte` per input byte where that is more. `None`
    /// (no input length is known) gets the floor.
    #[must_use]
    pub const fn decode_budget(&self, input_len: Option<usize>) -> usize {
        match input_len {
            Some(len) => {
                let scaled = len.saturating_mul(self.max_decoded_bytes_per_input_byte);
                if scaled > self.max_decoded_bytes {
                    scaled
                } else {
                    self.max_decoded_bytes
                }
            }
            None => self.max_decoded_bytes,
        }
    }

    /// Reject a row count whose projected allocation exceeds
    /// [`decode_budget`](Self::decode_budget), or which no input of this size could
    /// legitimately encode. A caller that sizes its own per-row output from a
    /// [`Category`](crate::Category) `cat` calls it first, as
    /// `cat.limits().budget_check(cat.row_count().checked()?, cat.input_len(), bytes_per_row)`.
    ///
    /// `bytes_per_row` is the summed per-row width of the columns the caller will
    /// materialize. A reader of a category passes a *lower* bound, so that its refusal
    /// is never spurious; a [`Column`](crate::Column)'s own decode passes its widest
    /// result.
    /// `input_len` is the length of the whole encoded file, or `None` where it is not
    /// known — in which case only the absolute budget applies.
    ///
    /// Two independent bounds, because neither suffices alone: the absolute budget
    /// still lets a tiny file claim millions of rows, and the size ratio alone would
    /// let a genuinely huge input declare a huge count.
    ///
    /// # Errors
    /// [`BinarycifError::RowsPerByteTooHigh`] for more than `max_rows_per_input_byte`
    /// rows per input byte; [`BinarycifError::DecodedSizeTooLarge`] for a projection
    /// over the decode budget.
    pub fn budget_check(
        &self,
        n: usize,
        input_len: Option<usize>,
        bytes_per_row: usize,
    ) -> Result<()> {
        if let Some(len) = input_len {
            let plausible = len.saturating_mul(self.max_rows_per_input_byte);
            if n > plausible {
                return Err(BinarycifError::RowsPerByteTooHigh {
                    row_count: n,
                    input_len: len,
                    max_per_byte: self.max_rows_per_input_byte,
                });
            }
        }
        let projected = n.saturating_mul(bytes_per_row);
        let budget = self.decode_budget(input_len);
        if projected > budget {
            return Err(BinarycifError::DecodedSizeTooLarge {
                row_count: n,
                projected_bytes: projected,
                budget_bytes: budget,
                limit: self.decode_budget_limit(input_len),
            });
        }
        Ok(())
    }

    /// The limit that sets [`decode_budget`](Self::decode_budget) for an input of
    /// `input_len` bytes.
    #[must_use]
    pub const fn decode_budget_limit(&self, input_len: Option<usize>) -> DecodeBudgetLimit {
        match input_len {
            Some(len)
                if len.saturating_mul(self.max_decoded_bytes_per_input_byte)
                    > self.max_decoded_bytes =>
            {
                DecodeBudgetLimit::MaxDecodedBytesPerInputByte
            }
            _ => DecodeBudgetLimit::MaxDecodedBytes,
        }
    }

    /// Reject a projected allocation of `projected` bytes over `max_decoded_bytes`, for
    /// a cost that is not a fixed width per row (strings copied once per row). The
    /// floor, not [`decode_budget`](Self::decode_budget): its callers copy the text of
    /// an assembly's operator and generator categories, which are small in every real
    /// file.
    ///
    /// # Errors
    /// [`BinarycifError::DecodedSizeTooLarge`] if the budget is exceeded.
    pub(crate) fn budget_check_bytes(&self, row_count: usize, projected: usize) -> Result<()> {
        if projected > self.max_decoded_bytes {
            return Err(BinarycifError::DecodedSizeTooLarge {
                row_count,
                projected_bytes: projected,
                budget_bytes: self.max_decoded_bytes,
                limit: DecodeBudgetLimit::MaxDecodedBytes,
            });
        }
        Ok(())
    }

    /// Reject a projected allocation of `projected` bytes over
    /// [`decode_budget`](Self::decode_budget), for a cost that is not a fixed width per
    /// row and that a larger file may fairly raise: the strings a split into models
    /// copies, the chain ids an assembly generates, a float column printed as text.
    ///
    /// # Errors
    /// [`BinarycifError::DecodedSizeTooLarge`] if the budget is exceeded.
    pub(crate) fn budget_check_projected(
        &self,
        row_count: usize,
        projected: usize,
        input_len: Option<usize>,
    ) -> Result<()> {
        let budget = self.decode_budget(input_len);
        if projected > budget {
            return Err(BinarycifError::DecodedSizeTooLarge {
                row_count,
                projected_bytes: projected,
                budget_bytes: budget,
                limit: self.decode_budget_limit(input_len),
            });
        }
        Ok(())
    }
}
