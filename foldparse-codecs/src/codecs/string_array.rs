// SPDX-License-Identifier: BSD-3-Clause
//! StringArray codec: reconstruct a string column from a concatenated
//! dictionary (`stringData`), character-index `offsets`, and integer `indices`.
//!
//! This module implements the **assembly** core: given already-decoded `offsets`
//! and `indices`, build the output strings. The recursive decode of the
//! `offsetEncoding` / `dataEncoding` sub-chains is wired in with the chain
//! dispatcher. Offsets are **byte** offsets into the UTF-8 `stringData`; every
//! slice boundary is validated to fall on a character boundary.

use crate::error::CodecError;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use foldparse_model::StringColumn;

/// Decode a StringArray column into its dictionary-encoded [`StringColumn`].
///
/// `offsets` has length `num_unique + 1`, starts at `0`, is non-decreasing, and
/// ends at `stringData.len()`. Each `index` is in `[-1, num_unique - 1]`; the
/// `-1` sentinel maps to the empty string.
///
/// This keeps the wire's dictionary structure — it does **not** expand to one
/// owned `String` per row (see [`StringColumn`]). It still validates every guard
/// the format leaves to the decoder, so the resulting `StringColumn` is well-formed and
/// [`get`](StringColumn::get) is total.
///
/// # Errors
/// [`CodecError::InvalidOffsets`] (offsets do not start at 0, are non-monotonic,
/// or do not end at `stringData.len()`), [`CodecError::InvalidUtf8`] (a slice
/// boundary splits a UTF-8 character), or [`CodecError::IndexOutOfRange`] (an
/// index outside the dictionary).
pub fn decode(
    string_data: &str,
    offsets: &[i32],
    indices: &[i32],
) -> Result<StringColumn, CodecError> {
    if offsets.first().copied() != Some(0) {
        return Err(CodecError::InvalidOffsets);
    }
    let last = offsets.last().copied().ok_or(CodecError::InvalidOffsets)?;
    let last = usize::try_from(last).map_err(|_out_of_range| CodecError::InvalidOffsets)?;
    if last != string_data.len() {
        return Err(CodecError::InvalidOffsets);
    }

    // Validate every unique slice — monotone, in-bounds, on a UTF-8 char boundary
    // (the format does not guarantee any of these). This establishes the invariant that makes
    // `StringColumn::get` total; a `None` from `str::get` means a split character.
    for window in offsets.windows(2) {
        let (a, b) = match window {
            [a, b] => (*a, *b),
            _ => return Err(CodecError::InvalidOffsets),
        };
        let start = usize::try_from(a).map_err(|_out_of_range| CodecError::InvalidOffsets)?;
        let end = usize::try_from(b).map_err(|_out_of_range| CodecError::InvalidOffsets)?;
        if end < start || end > string_data.len() {
            return Err(CodecError::InvalidOffsets);
        }
        string_data.get(start..end).ok_or(CodecError::InvalidUtf8)?;
    }

    // Freeze the dictionary rather than expand it. `data`/`bounds` mirror the wire
    // `stringData`/`offsets`; the prepended `bounds[0] = 0` makes dictionary entry
    // 0 the empty slice `data[0..0]` (the `-1` sentinel), and every wire index
    // shifts by `+1`. Three allocations, independent of row and unique count.
    let data = String::from(string_data);
    let mut bounds: Vec<u32> = Vec::with_capacity(offsets.len().saturating_add(1));
    bounds.push(0);
    for &off in offsets {
        bounds.push(u32::try_from(off).map_err(|_out_of_range| CodecError::InvalidOffsets)?);
    }

    let mut idx: Vec<u32> = Vec::with_capacity(indices.len());
    for &wire in indices {
        // -1 -> 0 (the "" sentinel); any valid dictionary index shifts up by one.
        let shifted = wire.checked_add(1).ok_or(CodecError::IndexOutOfRange)?;
        let k = u32::try_from(shifted).map_err(|_out_of_range| CodecError::IndexOutOfRange)?;
        // Dictionary entry `k` is valid iff `bounds[k+1]` exists (then `bounds[k]`
        // does too) — that is the slice `get` will read.
        let ku = usize::try_from(k).map_err(|_out_of_range| CodecError::IndexOutOfRange)?;
        let kp1 = ku.checked_add(1).ok_or(CodecError::IndexOutOfRange)?;
        if bounds.get(kp1).is_none() {
            return Err(CodecError::IndexOutOfRange);
        }
        idx.push(k);
    }

    // The checks above are the ones `from_parts` makes, so this cannot fail.
    StringColumn::from_parts(data, bounds, idx).map_err(|_bad_parts| CodecError::InvalidOffsets)
}

/// The dictionary, offsets, and indices for a string column — the three arrays a
/// StringArray descriptor carries (`stringData`, `offsets`, and the column `data`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Encoded {
    /// The concatenated unique non-empty strings (`stringData`).
    pub string_data: String,
    /// Byte offsets into `string_data`: `[0, …, string_data.len()]`, length
    /// `unique_count + 1`.
    pub offsets: Vec<i32>,
    /// Per-row dictionary index; `-1` for an empty-string row (the sentinel
    /// [`decode`] maps back to `""`).
    pub indices: Vec<i32>,
}

/// Encode a string column into a StringArray dictionary — the inverse of
/// [`decode`].
///
/// Builds a dictionary of the unique **non-empty** strings in first-appearance
/// order (an empty-string row is the `-1` sentinel, never a dictionary entry, so
/// `decode(encode(rows)) == rows` exactly). Offsets are **byte** offsets into the
/// UTF-8 `stringData`.
///
/// # Errors
/// [`CodecError::ValueOutOfRange`] if `stringData` grows past `i32::MAX` bytes (an
/// offset would not fit the i32 offsets array) — far beyond any real column.
pub fn encode<S: AsRef<str>>(rows: &[S]) -> Result<Encoded, CodecError> {
    let mut dict = Dictionary::new();
    let mut indices: Vec<i32> = Vec::with_capacity(rows.len());
    for row in rows {
        indices.push(dict.index(row.as_ref())?);
    }
    Ok(dict.encoded(indices))
}

/// Encode a [`StringColumn`]: what [`encode`] makes of its rows, with each dictionary
/// entry the rows use looked up once and not once per row, so a long string on many
/// rows is compared once.
///
/// # Errors
/// As [`encode`].
pub fn encode_string_column(column: &StringColumn) -> Result<Encoded, CodecError> {
    let mut dict = Dictionary::new();
    let mut failed = None;
    let indices = column.map_entries(|row| {
        #[cfg(test)]
        visits::count();
        // Once an entry has failed, copy no more: the column is refused.
        if failed.is_some() {
            return -1;
        }
        dict.index(row).unwrap_or_else(|e| {
            failed = Some(e);
            -1
        })
    });
    match failed {
        Some(e) => Err(e),
        None => Ok(dict.encoded(indices)),
    }
}

/// The dictionary of an [`Encoded`] column as it is built: the unique non-empty
/// strings in the order first given.
struct Dictionary<'a> {
    string_data: String,
    offsets: Vec<i32>,
    seen: BTreeMap<&'a str, i32>,
}

impl<'a> Dictionary<'a> {
    fn new() -> Self {
        Self {
            string_data: String::new(),
            offsets: alloc::vec![0],
            seen: BTreeMap::new(),
        }
    }

    /// The index of `row`, added if it is new; `-1` for the empty string.
    fn index(&mut self, row: &'a str) -> Result<i32, CodecError> {
        if row.is_empty() {
            return Ok(-1);
        }
        if let Some(&existing) = self.seen.get(row) {
            return Ok(existing);
        }
        let assigned =
            i32::try_from(self.seen.len()).map_err(|_out_of_range| CodecError::ValueOutOfRange)?;
        self.string_data.push_str(row);
        let offset = i32::try_from(self.string_data.len())
            .map_err(|_out_of_range| CodecError::ValueOutOfRange)?;
        self.offsets.push(offset);
        self.seen.insert(row, assigned);
        Ok(assigned)
    }

    fn encoded(self, indices: Vec<i32>) -> Encoded {
        Encoded {
            string_data: self.string_data,
            offsets: self.offsets,
            indices,
        }
    }
}

/// The dictionary entries [`encode_string_column`] has looked up on this thread, for a test
/// of how often the encoder reads a string.
#[cfg(test)]
pub(crate) mod visits {
    use core::cell::Cell;

    std::thread_local! {
        static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn count() {
        VISITS.with(|v| v.set(v.get().saturating_add(1)));
    }

    /// The entries looked up while `f` ran.
    pub(crate) fn during<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let before = VISITS.with(Cell::get);
        let out = f();
        (out, VISITS.with(Cell::get).saturating_sub(before))
    }
}
