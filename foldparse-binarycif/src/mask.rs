// SPDX-License-Identifier: BSD-3-Clause
//! The three-state presence model: `Presence`, `CifValue<T>`, `Mask`, `CifValueColumn`.
//!
//! A BinaryCIF mask is a per-row integer column of length `rowCount`: `0` =
//! present, `1` = `.` (not applicable), `2` = `?` (unknown). These map to
//! [`Presence`] and, overlaid on a typed data column, to [`CifValue`]s. The `.`/`?`
//! distinction is the mmCIF text grammar's and is never collapsed.

use crate::error::{BinarycifError, Result};
use alloc::vec::Vec;
use foldparse_codecs::Column as DataColumn;
// The three-state primitive lives in the shared model (every reader maps masks
// to it); the codec-coupled `Mask`/`CifValueColumn` below stay here.
use foldparse_model::{CifValue, Presence, StringColumn};

/// A decoded per-row mask of [`Presence`] codes, length `rowCount`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    codes: Vec<Presence>,
}

impl Mask {
    /// The number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.codes.len()
    }

    /// `true` if there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// The [`Presence`] of row `index`, if in range.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<Presence> {
        self.codes.get(index).copied()
    }

    /// `true` if every row is [`Presence::Present`].
    #[must_use]
    pub fn all_present(&self) -> bool {
        self.codes.iter().all(|&p| p == Presence::Present)
    }

    /// The presence codes as a slice.
    #[must_use]
    pub fn codes(&self) -> &[Presence] {
        &self.codes
    }

    /// Iterate the presence codes.
    pub fn iter(&self) -> core::slice::Iter<'_, Presence> {
        self.codes.iter()
    }
}

impl<'a> IntoIterator for &'a Mask {
    type Item = &'a Presence;
    type IntoIter = core::slice::Iter<'a, Presence>;

    fn into_iter(self) -> Self::IntoIter {
        self.codes.iter()
    }
}

impl Mask {
    /// An all-present mask of length `row_count` (the synthesized mask of a
    /// column whose wire `mask` is absent or nil).
    pub(crate) fn all_present_of_len(row_count: usize) -> Self {
        Self {
            codes: alloc::vec![Presence::Present; row_count],
        }
    }

    /// Build a mask from a decoded mask column, validating it is integer-typed,
    /// length `row_count`, and every code is in `{0, 1, 2}`.
    ///
    /// # Errors
    /// [`BinarycifError::MaskNotInteger`], [`BinarycifError::MaskLengthMismatch`],
    /// or [`BinarycifError::InvalidMaskCode`].
    pub(crate) fn from_column(column: &DataColumn, row_count: usize) -> Result<Self> {
        // Mask codes are small but the wire integer width varies, so never assume
        // `u8`. Float/string columns are not valid masks.
        let codes = match column {
            DataColumn::I8(v) => presence_codes(v, row_count),
            DataColumn::I16(v) => presence_codes(v, row_count),
            DataColumn::I32(v) => presence_codes(v, row_count),
            DataColumn::U8(v) => presence_codes(v, row_count),
            DataColumn::U16(v) => presence_codes(v, row_count),
            DataColumn::U32(v) => presence_codes(v, row_count),
            _ => Err(BinarycifError::MaskNotInteger),
        };
        Ok(Self { codes: codes? })
    }
}

/// The [`Presence`] of each code of a decoded integer mask column, read in place: the
/// only allocation is the result, one byte a row, which is what
/// [`Column::decode_mask`](crate::Column::decode_mask) is charged.
fn presence_codes<T: Copy + Into<i64>>(raw: &[T], row_count: usize) -> Result<Vec<Presence>> {
    if raw.len() != row_count {
        return Err(BinarycifError::MaskLengthMismatch {
            expected: row_count,
            actual: raw.len(),
        });
    }
    let mut codes = Vec::with_capacity(raw.len());
    for &code in raw {
        let code: i64 = code.into();
        // The model owns from_code; map its error to the wire variant so the
        // BinaryCIF mask path keeps reporting `InvalidMaskCode`.
        codes.push(
            Presence::from_code(code)
                .map_err(|_unknown_code| BinarycifError::InvalidMaskCode(code))?,
        );
    }
    Ok(codes)
}

/// A typed data column with its mask overlaid — one [`CifValue`] per row. Mirrors the
/// data-column variants; the `-1` StringArray sentinel decodes to a *present*
/// empty string, never conflated with [`CifValue::NotSpecified`]/[`CifValue::Unknown`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum CifValueColumn {
    /// Signed 8-bit cells.
    I8(Vec<CifValue<i8>>),
    /// Signed 16-bit cells.
    I16(Vec<CifValue<i16>>),
    /// Signed 32-bit cells.
    I32(Vec<CifValue<i32>>),
    /// Unsigned 8-bit cells.
    U8(Vec<CifValue<u8>>),
    /// Unsigned 16-bit cells.
    U16(Vec<CifValue<u16>>),
    /// Unsigned 32-bit cells.
    U32(Vec<CifValue<u32>>),
    /// 32-bit float cells.
    F32(Vec<CifValue<f32>>),
    /// 64-bit float cells.
    F64(Vec<CifValue<f64>>),
    /// String cells, kept in the decoded dictionary form.
    Strings(CifStrings),
}

/// String cells: a decoded [`StringColumn`] and its mask. A cell borrows its string from
/// the column's dictionary, so no string is copied per row.
#[derive(Debug, Clone)]
pub struct CifStrings {
    column: StringColumn,
    mask: Mask,
}

impl CifStrings {
    /// The number of cells.
    #[must_use]
    pub fn len(&self) -> usize {
        self.column.len()
    }

    /// `true` if there are no cells.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.column.is_empty()
    }

    /// Cell `row`, or `None` if `row` is out of range.
    #[must_use]
    pub fn get(&self, row: usize) -> Option<CifValue<&str>> {
        let value = self.column.get(row)?;
        Some(match self.mask.get(row)? {
            Presence::Present => CifValue::Present(value),
            Presence::NotSpecified => CifValue::NotSpecified,
            Presence::Unknown => CifValue::Unknown,
        })
    }

    /// The cells in row order.
    pub fn iter(&self) -> impl Iterator<Item = CifValue<&str>> + '_ {
        // The column and mask have one length (the overlay checks it), so every row
        // resolves; the fallback is unreachable.
        (0..self.len()).map(|row| self.get(row).unwrap_or(CifValue::Unknown))
    }

    /// One cell per row: `f` of a present cell's string, a masked cell as it is.
    /// `f` is called once for each dictionary entry the rows name ([`per_entry`]),
    /// so a long string on many rows is read once.
    pub(crate) fn map_present<T: Clone>(&self, f: impl FnMut(&str) -> T) -> Vec<CifValue<T>> {
        zip_cells(per_entry(&self.column, f), &self.mask)
    }
}

/// `f` of each row's string: [`StringColumn::map_entries`], which calls `f` once for
/// each dictionary entry the rows use and not once per row. A file holds a string
/// once and may name it from every row, so a reader that reads the string does it
/// through here.
pub(crate) fn per_entry<'a, T: Clone>(
    column: &'a StringColumn,
    mut f: impl FnMut(&'a str) -> T,
) -> Vec<T> {
    column.map_entries(|s| {
        #[cfg(test)]
        visits::count();
        f(s)
    })
}

impl PartialEq for CifStrings {
    /// Compares the cells: a masked row's placeholder string is not a cell.
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl CifValueColumn {
    /// The number of cells.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::I8(v) => v.len(),
            Self::I16(v) => v.len(),
            Self::I32(v) => v.len(),
            Self::U8(v) => v.len(),
            Self::U16(v) => v.len(),
            Self::U32(v) => v.len(),
            Self::F32(v) => v.len(),
            Self::F64(v) => v.len(),
            Self::Strings(v) => v.len(),
        }
    }

    /// `true` if there are no cells.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Overlay `mask` on `data` (both length `rowCount`) into cells.
    ///
    /// # Errors
    /// [`BinarycifError::MaskLengthMismatch`] if `data` and `mask` differ in
    /// length (its own precondition, not just the caller's), or
    /// [`BinarycifError::UnsupportedColumnType`] if `data` is a future
    /// `DataColumn` variant this reader does not handle (all nine current
    /// variants are handled).
    pub(crate) fn overlay(data: DataColumn, mask: &Mask) -> Result<Self> {
        if data.len() != mask.len() {
            return Err(BinarycifError::MaskLengthMismatch {
                expected: data.len(),
                actual: mask.len(),
            });
        }
        let cells = match data {
            DataColumn::I8(v) => Self::I8(zip_cells(v, mask)),
            DataColumn::I16(v) => Self::I16(zip_cells(v, mask)),
            DataColumn::I32(v) => Self::I32(zip_cells(v, mask)),
            DataColumn::U8(v) => Self::U8(zip_cells(v, mask)),
            DataColumn::U16(v) => Self::U16(zip_cells(v, mask)),
            DataColumn::U32(v) => Self::U32(zip_cells(v, mask)),
            DataColumn::F32(v) => Self::F32(zip_cells(v, mask)),
            DataColumn::F64(v) => Self::F64(zip_cells(v, mask)),
            DataColumn::Strings(column) => Self::Strings(CifStrings {
                column,
                mask: mask.clone(),
            }),
            _ => return Err(BinarycifError::UnsupportedColumnType),
        };
        Ok(cells)
    }
}

/// Zip one typed value vector against the mask. A masked row drops its
/// placeholder value (`.`/`?`); a present row keeps it.
fn zip_cells<T>(values: Vec<T>, mask: &Mask) -> Vec<CifValue<T>> {
    values
        .into_iter()
        .zip(mask.codes())
        .map(|(value, &presence)| match presence {
            Presence::Present => CifValue::Present(value),
            Presence::NotSpecified => CifValue::NotSpecified,
            Presence::Unknown => CifValue::Unknown,
        })
        .collect()
}

/// The dictionary entries the readers have read on this thread, through
/// [`per_entry`] or a pass that counts for itself, for a test of how often a reader
/// reads a string.
#[cfg(test)]
pub(crate) mod visits {
    use core::cell::Cell;

    std::thread_local! {
        static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn count() {
        VISITS.with(|v| v.set(v.get().saturating_add(1)));
    }

    /// The entries read while `f` ran.
    pub(crate) fn during<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let before = VISITS.with(Cell::get);
        let out = f();
        (out, VISITS.with(Cell::get).saturating_sub(before))
    }
}
