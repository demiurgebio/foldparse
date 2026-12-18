// SPDX-License-Identifier: BSD-3-Clause
//! Lazy, borrowed navigation over the BinaryCIF container tree.
//!
//! [`File`] owns the decoded MessagePack tree; [`DataBlock`], [`Category`] and
//! [`Column`] are `Copy` views borrowing into it (a single lifetime, via the
//! covariance of `Value`). Being pointer-sized `Copy` handles, the views take
//! `self` by value. Navigation decodes nothing — only the `decode*` methods run a
//! column's codec chain.

use crate::error::{BinarycifError, Result};
use crate::limits::Limits;
use crate::mask::{CifValueColumn, Mask};
use foldparse_codecs::{Column as DataColumn, decode_encoded_data};
use foldparse_msgpack::{Value, decode};

/// A category's declared `rowCount`, wrapped so an untrusted wire count cannot
/// flow into an allocation without passing the cap.
///
/// An absent column is materialized as `vec![default; rowCount]` and a
/// mask-less column synthesizes `rowCount` present-cells — neither is bounded by
/// a codec, so a tiny header claiming an enormous `rowCount` is a memory bomb.
/// [`row_count`](Category::row_count) hands out this newtype rather than a bare
/// `usize`: [`get`](RowCount::get) is the raw value for length *comparison*
/// (never an allocation size), and [`checked`](RowCount::checked) is the only
/// way to obtain a count you may allocate against. A new allocation seam that
/// forgets the cap does not type-check without one call or the other, making the
/// omission a conscious `get()` rather than a silent default.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RowCount(usize);

impl RowCount {
    /// Cap on any `rowCount`-sized allocation. `2^26` rows (~67M) is an order of
    /// magnitude above the largest real structure yet bounds the allocation;
    /// tracks the codec layer's `MAX_DECODED_LEN`.
    pub const MAX: usize = 1 << 26;

    /// The raw declared count — use ONLY where it is not an allocation size
    /// (length comparison, column-length validation).
    #[must_use]
    pub fn get(self) -> usize {
        self.0
    }

    /// The count to allocate against, rejected past [`RowCount::MAX`].
    ///
    /// # Errors
    /// [`BinarycifError::RowCountTooLarge`] if the declared count exceeds the cap.
    pub fn checked(self) -> Result<usize> {
        if self.0 > Self::MAX {
            return Err(BinarycifError::RowCountTooLarge { row_count: self.0 });
        }
        Ok(self.0)
    }
}

/// The array element whose `name` field equals `name`, ignoring ASCII case (CIF
/// names are case-insensitive): `Ok(None)` if there is none, `Err(())` if there are
/// two, so no lookup silently picks one of them. Scans the whole array.
fn find_by_name<'t>(
    items: &'t [Value<'t>],
    name: &str,
) -> core::result::Result<Option<&'t Value<'t>>, ()> {
    let mut matching = items.iter().filter(|v| {
        v.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    });
    let first = matching.next();
    match matching.next() {
        Some(_) => Err(()),
        None => Ok(first),
    }
}

/// A parsed BinaryCIF file: `version`, `encoder`, and the data blocks.
///
/// Owns the decoded MessagePack tree and borrows the input bytes (which must
/// outlive it); hands out `Copy` views. Decode is lazy.
pub struct File<'a> {
    root: Value<'a>,
    /// Length of the input the tree was parsed from, or `None` when the caller
    /// supplied an already-decoded value. Used to reject a `rowCount` no file of
    /// this size could legitimately encode — see [`Category::input_len`].
    input_len: Option<usize>,
    /// The limits the readers over this file apply.
    limits: Limits,
}

impl<'a> File<'a> {
    /// Parse the MessagePack object tree of a BinaryCIF file, with the default
    /// [`Limits`]. Codec chains are NOT run here — only [`Column::decode`] and friends
    /// decode.
    ///
    /// # Errors
    /// [`BinarycifError::Msgpack`] if `bytes` is not valid MessagePack.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self> {
        Ok(Self {
            root: decode(bytes)?,
            input_len: Some(bytes.len()),
            limits: Limits::DEFAULT,
        })
    }

    /// Wrap an already-decoded MessagePack value as a file root, with the default
    /// [`Limits`]. No input length is known for it, so the reads over it apply the
    /// byte budget's floor and not the rows per input byte.
    #[must_use]
    pub fn from_value(root: Value<'a>) -> Self {
        // No input length is knowable here, so the size-plausibility guard is skipped
        // for this path; the absolute decode budget still applies.
        Self {
            root,
            input_len: None,
            limits: Limits::DEFAULT,
        }
    }

    /// This file with `limits` in place of the default: every read over its blocks,
    /// categories and columns applies them.
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The limits the readers over this file apply.
    #[must_use]
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Length of the bytes this file was parsed from; `None` for [`File::from_value`].
    pub(crate) const fn input_len(&self) -> Option<usize> {
        self.input_len
    }

    /// The `version` string, if present.
    #[must_use]
    pub fn version(&self) -> Option<&'a str> {
        self.root.get("version").and_then(Value::as_str)
    }

    /// The `encoder` string, if present.
    #[must_use]
    pub fn encoder(&self) -> Option<&'a str> {
        self.root.get("encoder").and_then(Value::as_str)
    }

    fn blocks(&self) -> Result<&[Value<'a>]> {
        self.root
            .get("dataBlocks")
            .and_then(Value::as_array)
            .ok_or(BinarycifError::MissingField("dataBlocks"))
    }

    /// The number of data blocks (`0` if `dataBlocks` is absent).
    #[must_use]
    pub fn data_block_count(&self) -> usize {
        match self.blocks() {
            Ok(blocks) => blocks.len(),
            Err(_) => 0,
        }
    }

    /// The data block at `index`.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] (`dataBlocks` absent) or
    /// [`BinarycifError::DataBlockIndexOutOfRange`].
    pub fn data_block(&self, index: usize) -> Result<DataBlock<'_>> {
        let value = self
            .blocks()?
            .get(index)
            .ok_or(BinarycifError::DataBlockIndexOutOfRange)?;
        Ok(DataBlock {
            value,
            input_len: self.input_len,
            limits: &self.limits,
        })
    }

    /// The first data block (the common single-block case).
    ///
    /// # Errors
    /// As [`File::data_block`] with index `0`.
    pub fn first_data_block(&self) -> Result<DataBlock<'_>> {
        self.data_block(0)
    }

    /// Iterate the data blocks.
    #[must_use]
    pub fn data_blocks(&self) -> DataBlocks<'_> {
        DataBlocks {
            items: self.blocks().unwrap_or(&[]),
            pos: 0,
            input_len: self.input_len,
            limits: &self.limits,
        }
    }
}

/// A data block: a `header` and its categories.
#[derive(Clone, Copy)]
pub struct DataBlock<'t> {
    value: &'t Value<'t>,
    input_len: Option<usize>,
    limits: &'t Limits,
}

impl<'t> DataBlock<'t> {
    /// The limits of the file this block was read from.
    #[must_use]
    pub fn limits(self) -> &'t Limits {
        self.limits
    }

    /// The length of the whole encoded file, if known: [`Category::input_len`].
    pub(crate) const fn input_len(self) -> Option<usize> {
        self.input_len
    }

    /// The block `header` (e.g. the PDB id), if present.
    #[must_use]
    pub fn header(self) -> Option<&'t str> {
        self.value.get("header").and_then(Value::as_str)
    }

    fn categories_array(self) -> Result<&'t [Value<'t>]> {
        self.value
            .get("categories")
            .and_then(Value::as_array)
            .ok_or(BinarycifError::MissingField("categories"))
    }

    /// The number of categories (`0` if `categories` is absent).
    #[must_use]
    pub fn category_count(self) -> usize {
        match self.categories_array() {
            Ok(categories) => categories.len(),
            Err(_) => 0,
        }
    }

    /// The category at `index`.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] or [`BinarycifError::CategoryIndexOutOfRange`].
    pub fn category(self, index: usize) -> Result<Category<'t>> {
        let value = self
            .categories_array()?
            .get(index)
            .ok_or(BinarycifError::CategoryIndexOutOfRange)?;
        Ok(Category::new(value, self.input_len, self.limits))
    }

    /// The category named `name` (e.g. `_atom_site`), matched ignoring ASCII case.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`], [`BinarycifError::CategoryNotFound`], or
    /// [`BinarycifError::DuplicateCategory`] if two categories carry the name.
    pub fn category_by_name(self, name: &str) -> Result<Category<'t>> {
        let value = find_by_name(self.categories_array()?, name)
            .map_err(|()| BinarycifError::DuplicateCategory)?
            .ok_or(BinarycifError::CategoryNotFound)?;
        Ok(Category::new(value, self.input_len, self.limits))
    }

    /// Iterate the categories.
    #[must_use]
    pub fn categories(self) -> Categories<'t> {
        Categories {
            items: self.categories_array().unwrap_or(&[]),
            pos: 0,
            input_len: self.input_len,
            limits: self.limits,
        }
    }
}

/// A category (an mmCIF table): a `name`, a `rowCount`, and its columns.
#[derive(Clone, Copy)]
pub struct Category<'t> {
    value: &'t Value<'t>,
    row_count: Option<usize>,
    input_len: Option<usize>,
    limits: &'t Limits,
}

impl<'t> Category<'t> {
    fn new(value: &'t Value<'t>, input_len: Option<usize>, limits: &'t Limits) -> Self {
        let row_count = value.get("rowCount").and_then(Value::as_usize);
        Self {
            value,
            row_count,
            input_len,
            limits,
        }
    }

    /// The limits of the file this category was read from: what a read sized on its
    /// `rowCount` is checked against ([`Limits::budget_check`]).
    #[must_use]
    pub fn limits(self) -> &'t Limits {
        self.limits
    }

    /// Length of the file this category was parsed from, when known. `None` for a
    /// caller-supplied value tree.
    #[must_use]
    pub fn input_len(self) -> Option<usize> {
        self.input_len
    }

    /// The category `name`, e.g. `_atom_site` (with the leading underscore).
    #[must_use]
    pub fn name(self) -> Option<&'t str> {
        self.value.get("name").and_then(Value::as_str)
    }

    /// The declared `rowCount` — the length every column decodes to (`0` if the
    /// field is absent; [`Column::decode`] then errors `MissingField("rowCount")`).
    ///
    /// Returns a [`RowCount`] guard, not a bare `usize`: call
    /// [`get`](RowCount::get) for a length comparison or [`checked`](RowCount::checked)
    /// to obtain an allocation size bounded by [`RowCount::MAX`].
    #[must_use]
    pub fn row_count(self) -> RowCount {
        RowCount(self.row_count.unwrap_or(0))
    }

    fn columns_array(self) -> Result<&'t [Value<'t>]> {
        self.value
            .get("columns")
            .and_then(Value::as_array)
            .ok_or(BinarycifError::MissingField("columns"))
    }

    /// The number of columns (`0` if `columns` is absent).
    #[must_use]
    pub fn column_count(self) -> usize {
        match self.columns_array() {
            Ok(columns) => columns.len(),
            Err(_) => 0,
        }
    }

    /// The column at `index`.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] or [`BinarycifError::ColumnIndexOutOfRange`].
    pub fn column(self, index: usize) -> Result<Column<'t>> {
        let value = self
            .columns_array()?
            .get(index)
            .ok_or(BinarycifError::ColumnIndexOutOfRange)?;
        Ok(self.column_of(value))
    }

    /// The view of one of this category's columns: its row count, and the file's
    /// length and limits for its decodes.
    const fn column_of(self, value: &'t Value<'t>) -> Column<'t> {
        Column {
            value,
            row_count: self.row_count,
            input_len: self.input_len,
            limits: self.limits,
        }
    }

    /// The column named `name` (e.g. `Cartn_x`), matched ignoring ASCII case.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`], [`BinarycifError::ColumnNotFound`], or
    /// [`BinarycifError::DuplicateColumn`] if two columns carry the name.
    pub fn column_by_name(self, name: &str) -> Result<Column<'t>> {
        let value = find_by_name(self.columns_array()?, name)
            .map_err(|()| BinarycifError::DuplicateColumn)?
            .ok_or(BinarycifError::ColumnNotFound)?;
        Ok(self.column_of(value))
    }

    /// Iterate the columns.
    #[must_use]
    pub fn columns(self) -> Columns<'t> {
        Columns {
            items: self.columns_array().unwrap_or(&[]),
            pos: 0,
            category: self,
        }
    }
}

/// What a decoded column is charged per row: its widest element, an `f64`.
pub(crate) const COLUMN_BYTES_PER_ROW: usize = 8;

/// What a decoded mask is charged per row: one presence code.
const MASK_BYTES_PER_ROW: usize = 1;

/// What [`Column::decode_cells`] is charged per row: the data and the mask it decodes
/// and the cell it makes of them, 16 bytes for an `f64`.
const CELLS_BYTES_PER_ROW: usize = 25;

/// A column: a `name`, its `EncodedData`, and an optional mask. Carries the
/// category's `rowCount` so decode can validate length, and the file's
/// [`Limits`], which its decodes apply: the `rowCount` is checked by
/// [`Limits::budget_check`] before a codec runs, at 8 bytes a row for
/// [`decode`](Column::decode), 1 for [`decode_mask`](Column::decode_mask) and 25 for
/// [`decode_cells`](Column::decode_cells). Eight and one are the widest data and mask
/// a row decodes to, whatever the column's type, and 25 is both with the 16-byte cell
/// made of them. A decode holds more while it runs: each step of a codec chain, and a
/// mask's codes at their wire width.
#[derive(Clone, Copy)]
pub struct Column<'t> {
    value: &'t Value<'t>,
    row_count: Option<usize>,
    input_len: Option<usize>,
    limits: &'t Limits,
}

impl<'t> Column<'t> {
    /// The column `name`, e.g. `Cartn_x`.
    #[must_use]
    pub fn name(self) -> Option<&'t str> {
        self.value.get("name").and_then(Value::as_str)
    }

    /// The owning category's declared `rowCount` (`0` if it is absent), guarded as
    /// [`Category::row_count`] is.
    #[must_use]
    pub fn row_count(self) -> RowCount {
        RowCount(self.row_count.unwrap_or(0))
    }

    /// The owning category's `rowCount`, or `MissingField` if it was absent — the
    /// length the codec output must match.
    fn require_row_count(self) -> Result<usize> {
        self.row_count
            .ok_or(BinarycifError::MissingField("rowCount"))
    }

    /// Whether this column carries a non-nil mask (some values are `.`/`?`).
    #[must_use]
    pub fn has_mask(self) -> bool {
        matches!(self.value.get("mask"), Some(m) if !m.is_nil())
    }

    /// The raw `EncodedData` value (`{ encoding, data }`) — the input to the codec
    /// chain. A caller that decodes it by hand does so outside the file's [`Limits`].
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] if `data` is absent.
    pub fn encoded_data(self) -> Result<&'t Value<'t>> {
        self.value
            .get("data")
            .ok_or(BinarycifError::MissingField("data"))
    }

    /// Decode this column's data (running its codec chain), validating the result
    /// is `rowCount` long.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] (incl. an absent `rowCount`),
    /// [`BinarycifError::RowsPerByteTooHigh`] or
    /// [`BinarycifError::DecodedSizeTooLarge`] (the `rowCount` is over the file's
    /// [`Limits`], at 8 bytes a row),
    /// [`BinarycifError::Codec`] (a column longer than `rowCount` is refused before
    /// it is expanded), or [`BinarycifError::RowCountMismatch`].
    pub fn decode(self) -> Result<DataColumn> {
        let row_count = self.require_row_count()?;
        self.limits
            .budget_check(row_count, self.input_len, COLUMN_BYTES_PER_ROW)?;
        let column = decode_encoded_data(self.encoded_data()?, row_count)?;
        if column.len() != row_count {
            return Err(BinarycifError::RowCountMismatch {
                expected: row_count,
                actual: column.len(),
            });
        }
        Ok(column)
    }

    /// Decode this column's mask. An absent or nil mask yields an all-present mask
    /// of length `rowCount`.
    ///
    /// # Errors
    /// [`BinarycifError::MissingField`] (incl. an absent `rowCount`),
    /// [`BinarycifError::RowsPerByteTooHigh`] or
    /// [`BinarycifError::DecodedSizeTooLarge`] (the `rowCount` is over the file's
    /// [`Limits`], at 1 byte a row),
    /// [`BinarycifError::RowCountTooLarge`] (a synthesized mask past the cap),
    /// [`BinarycifError::Codec`], [`BinarycifError::MaskNotInteger`],
    /// [`BinarycifError::MaskLengthMismatch`], or [`BinarycifError::InvalidMaskCode`].
    pub fn decode_mask(self) -> Result<Mask> {
        let row_count = self.require_row_count()?;
        self.limits
            .budget_check(row_count, self.input_len, MASK_BYTES_PER_ROW)?;
        match self.value.get("mask") {
            Some(m) if !m.is_nil() => {
                let column = decode_encoded_data(m, row_count)?;
                Mask::from_column(&column, row_count)
            }
            // No codec bounds this allocation, so cap the raw wire rowCount.
            _ if row_count > RowCount::MAX => Err(BinarycifError::RowCountTooLarge { row_count }),
            _ => Ok(Mask::all_present_of_len(row_count)),
        }
    }

    /// Decode this column's data and mask and overlay them into a [`CifValueColumn`]
    /// (one [`crate::CifValue`] per row; `.`/`?` rows carry no value).
    ///
    /// # Errors
    /// As [`Column::decode`] and [`Column::decode_mask`], the `rowCount` checked at
    /// 25 bytes a row, plus [`BinarycifError::UnsupportedColumnType`].
    pub fn decode_cells(self) -> Result<CifValueColumn> {
        let row_count = self.require_row_count()?;
        self.limits
            .budget_check(row_count, self.input_len, CELLS_BYTES_PER_ROW)?;
        let data = self.decode()?;
        let mask = self.decode_mask()?;
        CifValueColumn::overlay(data, &mask)
    }
}

/// Iterator over a file's data blocks.
pub struct DataBlocks<'t> {
    items: &'t [Value<'t>],
    pos: usize,
    input_len: Option<usize>,
    limits: &'t Limits,
}

impl<'t> Iterator for DataBlocks<'t> {
    type Item = DataBlock<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.items.get(self.pos)?;
        self.pos = self.pos.saturating_add(1);
        Some(DataBlock {
            value,
            input_len: self.input_len,
            limits: self.limits,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.items.len().saturating_sub(self.pos);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for DataBlocks<'_> {}

/// Iterator over a block's categories.
pub struct Categories<'t> {
    items: &'t [Value<'t>],
    pos: usize,
    input_len: Option<usize>,
    limits: &'t Limits,
}

impl<'t> Iterator for Categories<'t> {
    type Item = Category<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.items.get(self.pos)?;
        self.pos = self.pos.saturating_add(1);
        Some(Category::new(value, self.input_len, self.limits))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.items.len().saturating_sub(self.pos);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Categories<'_> {}

/// Iterator over a category's columns; threads the category's `rowCount` and the
/// file's limits.
pub struct Columns<'t> {
    items: &'t [Value<'t>],
    pos: usize,
    category: Category<'t>,
}

impl<'t> Iterator for Columns<'t> {
    type Item = Column<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.items.get(self.pos)?;
        self.pos = self.pos.saturating_add(1);
        Some(self.category.column_of(value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.items.len().saturating_sub(self.pos);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Columns<'_> {}
