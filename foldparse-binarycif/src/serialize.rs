// SPDX-License-Identifier: BSD-3-Clause
//! BinaryCIF **serializer** — the inverse of the [`crate::File`] reader.
//!
//! The reader decodes a borrowed MessagePack tree into typed columns; this module
//! goes the other way. [`OwnedFile`] is a fully-owned, decoded snapshot of a file
//! (every column already a [`DataColumn`], every mask its raw presence codes);
//! [`OwnedFile::to_value`] rebuilds the `{ version, encoder, dataBlocks }`
//! [`OwnedValue`] tree, and [`serialize`] writes it to MessagePack bytes.
//!
//! [`decode_to_owned`] captures a parsed [`File`] *as* an [`OwnedFile`], so
//! `serialize(&decode_to_owned(&file)?)` is the whole-file
//! **decode → encode → re-decode** loop. The
//! guarantee is **semantic** roundtrip — re-decoding the output
//! yields the same typed columns and masks — *not* byte-identical re-encoding
//! (the encoder uses the trivial lossless chain, not the archive's codec choices). The
//! [`File::reencode`] convenience and the `file_roundtrip` example drive exactly
//! this loop.

use crate::error::{BinarycifError, Result};
use crate::view::{COLUMN_BYTES_PER_ROW, File};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use foldparse_codecs::{Column as DataColumn, encode_encoded_data};
use foldparse_msgpack::OwnedValue;

/// A fully-decoded, owned snapshot of a BinaryCIF file — the serializer's input.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedFile {
    /// The `version` string, if any.
    pub version: Option<String>,
    /// The `encoder` string, if any.
    pub encoder: Option<String>,
    /// The data blocks.
    pub data_blocks: Vec<OwnedBlock>,
}

/// An owned data block: a `header` and its categories.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedBlock {
    /// The block `header` (e.g. the PDB id), if any.
    pub header: Option<String>,
    /// The categories.
    pub categories: Vec<OwnedCategory>,
}

/// An owned category: a `name`, a `rowCount`, and its columns.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedCategory {
    /// The category `name`, e.g. `_atom_site`.
    pub name: String,
    /// The row count (the length every column must have).
    pub row_count: usize,
    /// The columns.
    pub columns: Vec<OwnedColumn>,
}

/// An owned column: a `name`, its decoded data, and an optional decoded mask.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedColumn {
    /// The column `name`, e.g. `Cartn_x`.
    pub name: String,
    /// The decoded typed data.
    pub data: DataColumn,
    /// The decoded mask as raw presence codes (`0`/`1`/`2`), or `None` if the
    /// column carried no wire mask. Re-encoded as a `ByteArray` `U8` column.
    pub mask: Option<Vec<u8>>,
}

impl OwnedColumn {
    fn to_value(&self) -> Result<OwnedValue> {
        let data = encode_encoded_data(&self.data)?;
        let mask = match &self.mask {
            Some(codes) => encode_encoded_data(&DataColumn::U8(codes.clone()))?,
            None => OwnedValue::Nil,
        };
        Ok(OwnedValue::Map(vec![
            OwnedValue::entry("name", OwnedValue::Str(self.name.clone())),
            OwnedValue::entry("data", data),
            OwnedValue::entry("mask", mask),
        ]))
    }
}

impl OwnedCategory {
    fn to_value(&self) -> Result<OwnedValue> {
        let row_count = row_count_u64(self.row_count);
        let columns = self
            .columns
            .iter()
            .map(OwnedColumn::to_value)
            .collect::<Result<Vec<_>>>()?;
        Ok(OwnedValue::Map(vec![
            OwnedValue::entry("name", OwnedValue::Str(self.name.clone())),
            OwnedValue::entry("columns", OwnedValue::Array(columns)),
            OwnedValue::entry("rowCount", OwnedValue::UInt(row_count)),
        ]))
    }
}

/// A `rowCount` as the wire's `u64`.
#[expect(
    clippy::as_conversions,
    reason = "usize is at most 64 bits on every target Rust supports, so the cast is exact"
)]
const fn row_count_u64(row_count: usize) -> u64 {
    row_count as u64
}

impl OwnedBlock {
    fn to_value(&self) -> Result<OwnedValue> {
        let categories = self
            .categories
            .iter()
            .map(OwnedCategory::to_value)
            .collect::<Result<Vec<_>>>()?;
        let header = match &self.header {
            Some(h) => OwnedValue::Str(h.clone()),
            None => OwnedValue::Nil,
        };
        Ok(OwnedValue::Map(vec![
            OwnedValue::entry("header", header),
            OwnedValue::entry("categories", OwnedValue::Array(categories)),
        ]))
    }
}

impl OwnedFile {
    /// Build the MessagePack `{ encoder, version, dataBlocks }` tree for this file.
    ///
    /// # Errors
    /// [`BinarycifError::Codec`] if a column will not encode.
    pub fn to_value(&self) -> Result<OwnedValue> {
        let blocks = self
            .data_blocks
            .iter()
            .map(OwnedBlock::to_value)
            .collect::<Result<Vec<_>>>()?;
        let mut map = Vec::with_capacity(3);
        if let Some(encoder) = &self.encoder {
            map.push(OwnedValue::entry(
                "encoder",
                OwnedValue::Str(encoder.clone()),
            ));
        }
        if let Some(version) = &self.version {
            map.push(OwnedValue::entry(
                "version",
                OwnedValue::Str(version.clone()),
            ));
        }
        map.push(OwnedValue::entry("dataBlocks", OwnedValue::Array(blocks)));
        Ok(OwnedValue::Map(map))
    }
}

/// Serialize an [`OwnedFile`] to BinaryCIF (MessagePack) bytes.
///
/// # Errors
/// [`BinarycifError::Codec`] (a column would not encode) or
/// [`BinarycifError::Msgpack`] (a collection longer than `u32::MAX`).
pub fn serialize(file: &OwnedFile) -> Result<Vec<u8>> {
    let value = file.to_value()?;
    Ok(foldparse_msgpack::encode(&value)?)
}

/// Capture a parsed [`File`] as a fully-decoded [`OwnedFile`] — decoding every
/// column (and mask) eagerly. The input to [`serialize`] for the roundtrip loop.
///
/// # Errors
/// [`BinarycifError::RowCountTooLarge`], [`BinarycifError::RowsPerByteTooHigh`] or
/// [`BinarycifError::DecodedSizeTooLarge`] if a category's `rowCount` is past the row
/// cap, implausible for the input size, or the columns of the whole file would decode
/// past its [`decode_budget`](crate::Limits::decode_budget), under the file's
/// [`Limits`](crate::Limits). Any [`Column::decode`](crate::Column::decode) /
/// [`Column::decode_mask`](crate::Column::decode_mask) error (a column whose codec
/// chain or mask is malformed).
pub fn decode_to_owned(file: &File<'_>) -> Result<OwnedFile> {
    let mut budget_used: usize = 0;
    let limits = file.limits();
    let budget = limits.decode_budget(file.input_len());
    let mut data_blocks = Vec::with_capacity(file.data_block_count());
    for block in file.data_blocks() {
        let mut categories = Vec::with_capacity(block.category_count());
        for category in block.categories() {
            let n = category.row_count().checked()?;
            limits.budget_check(n, category.input_len(), COLUMN_BYTES_PER_ROW)?;
            let mut columns = Vec::with_capacity(category.column_count());
            for column in category.columns() {
                // Debit the column before decoding it: the budget is per file.
                let cost = n.saturating_mul(COLUMN_BYTES_PER_ROW);
                budget_used = budget_used.saturating_add(cost);
                if budget_used > budget {
                    return Err(BinarycifError::DecodedSizeTooLarge {
                        row_count: n,
                        projected_bytes: budget_used,
                        budget_bytes: budget,
                        limit: limits.decode_budget_limit(file.input_len()),
                    });
                }
                let name = String::from(column.name().unwrap_or(""));
                let data = column.decode()?;
                let mask = if column.has_mask() {
                    let codes = column.decode_mask()?;
                    Some(codes.codes().iter().map(|p| p.code()).collect())
                } else {
                    None
                };
                columns.push(OwnedColumn { name, data, mask });
            }
            categories.push(OwnedCategory {
                name: String::from(category.name().unwrap_or("")),
                row_count: category.row_count().get(),
                columns,
            });
        }
        data_blocks.push(OwnedBlock {
            header: block.header().map(String::from),
            categories,
        });
    }
    Ok(OwnedFile {
        version: file.version().map(String::from),
        encoder: file.encoder().map(String::from),
        data_blocks,
    })
}

impl File<'_> {
    /// Decode this file fully and re-serialize it to BinaryCIF bytes — the
    /// whole-file **decode → encode** half of the roundtrip. Re-parsing the output
    /// and decoding it yields columns and masks equal to this file's
    /// (`decode_to_owned(File::from_bytes(&file.reencode()?)?) == decode_to_owned(file)`).
    ///
    /// # Errors
    /// As [`decode_to_owned`] and [`serialize`].
    pub fn reencode(&self) -> Result<Vec<u8>> {
        serialize(&decode_to_owned(self)?)
    }
}
