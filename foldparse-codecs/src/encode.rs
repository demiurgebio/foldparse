// SPDX-License-Identifier: BSD-3-Clause
//! Chain-level **encode** — the mirror of [`crate::chain`]'s decode.
//!
//! [`encode_encoded_data`] is the inverse of [`crate::decode_encoded_data`]: it
//! takes a decoded [`Column`] and produces the `{ encoding: [...], data: bin }`
//! [`OwnedValue`] map a BinaryCIF column carries on the wire.
//!
//! ## Strategy: lossless, not maximally-compressed
//!
//! foldParse's encoder uses the **trivial lossless chain** for each column — a
//! single `ByteArray` for a numeric column, a `StringArray` over plain-`ByteArray`
//! `i32` offset/index sub-chains for a string column. It does *not* reproduce
//! the archive encoder's codec *choices* (Delta + IntegerPacking on coordinates, RunLength on
//! masks, …); those are size optimisations, and a byte-identical re-encode is
//! explicitly **not** claimed. What is
//! claimed — and what the whole-file roundtrip tier proves — is **semantic**
//! roundtrip: `decode(encode(decode(file))) == decode(file)`. The trivial chain is
//! the safest way to guarantee that: no lossy codec (FixedPoint, IntervalQuant) is
//! ever on the encode path, so no quantisation is introduced.

use crate::codecs::{byte_array, string_array};
use crate::error::CodecError;
use crate::types::{Column, DataType};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use foldparse_msgpack::OwnedValue;

/// A codec descriptor on the **encode** side — the owned mirror of the borrowed
/// [`crate::Encoding`]. Only the two codecs the lossless encoder emits are
/// represented; the lossy/compressing codecs are decode-only by design (see the
/// module docs).
///
/// `#[non_exhaustive]`, like [`crate::Encoding`]: the encoder emitting a further
/// codec adds a variant, and a match outside this crate needs a wildcard arm.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OwnedEncoding {
    /// Reinterpret a typed array as little-endian bytes (the last encode step).
    ByteArray {
        /// Element type.
        data_type: DataType,
    },
    /// Dictionary-compress strings; carries its own offset/index sub-chains.
    StringArray {
        /// Concatenated unique strings (`stringData`).
        string_data: String,
        /// Encoded bytes of the offsets array.
        offsets: Vec<u8>,
        /// Encoding chain that produced `offsets`.
        offset_encoding: Vec<OwnedEncoding>,
        /// Encoding chain that produced the column `data` (the indices).
        data_encoding: Vec<OwnedEncoding>,
    },
}

impl OwnedEncoding {
    /// Build the MessagePack descriptor map for this encoding (the inverse of
    /// [`crate::Encoding::parse`]).
    #[must_use]
    pub fn to_value(&self) -> OwnedValue {
        match self {
            Self::ByteArray { data_type } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("ByteArray"))),
                OwnedValue::entry("type", OwnedValue::UInt(u64::from(data_type.to_tag()))),
            ]),
            Self::StringArray {
                string_data,
                offsets,
                offset_encoding,
                data_encoding,
            } => OwnedValue::Map(vec![
                OwnedValue::entry("kind", OwnedValue::Str(String::from("StringArray"))),
                OwnedValue::entry("dataEncoding", chain_to_value(data_encoding)),
                OwnedValue::entry("stringData", OwnedValue::Str(string_data.clone())),
                OwnedValue::entry("offsetEncoding", chain_to_value(offset_encoding)),
                OwnedValue::entry("offsets", OwnedValue::Bin(offsets.clone())),
            ]),
        }
    }
}

/// Serialize an `encoding[]` chain to a MessagePack array of descriptor maps.
fn chain_to_value(chain: &[OwnedEncoding]) -> OwnedValue {
    OwnedValue::Array(chain.iter().map(OwnedEncoding::to_value).collect())
}

/// Encode a [`Column`] into its `encoding[]` chain and the raw `data` bytes — the
/// inverse of [`crate::decode_chain`] for the lossless strategy.
///
/// A numeric column becomes `([ByteArray{type}], le_bytes)`; a string column
/// becomes a single `StringArray` whose `data` bytes are the encoded index array.
///
/// # Errors
/// [`CodecError::ValueOutOfRange`] if a string column's `stringData` exceeds
/// `i32::MAX` bytes.
pub fn encode_chain(column: &Column) -> Result<(Vec<OwnedEncoding>, Vec<u8>), CodecError> {
    if let Column::Strings(sc) = column {
        // Encoded from the column's dictionary: a long entry is neither copied nor
        // compared once for every row that holds it.
        let dict = string_array::encode_string_column(sc)?;
        let offsets_bytes = byte_array::encode(&Column::I32(dict.offsets))?;
        let index_bytes = byte_array::encode(&Column::I32(dict.indices))?;
        let encoding = vec![OwnedEncoding::StringArray {
            string_data: dict.string_data,
            offsets: offsets_bytes,
            offset_encoding: vec![OwnedEncoding::ByteArray {
                data_type: DataType::I32,
            }],
            data_encoding: vec![OwnedEncoding::ByteArray {
                data_type: DataType::I32,
            }],
        }];
        return Ok((encoding, index_bytes));
    }

    let data_type = column.data_type().ok_or(CodecError::WrongInputType)?;
    let data = byte_array::encode(column)?;
    Ok((vec![OwnedEncoding::ByteArray { data_type }], data))
}

/// Encode a [`Column`] into the `{ encoding: [...], data: bin }` [`OwnedValue`] map
/// — the inverse of [`crate::decode_encoded_data`].
///
/// # Errors
/// As [`encode_chain`].
pub fn encode_encoded_data(column: &Column) -> Result<OwnedValue, CodecError> {
    let (encoding, data) = encode_chain(column)?;
    Ok(OwnedValue::Map(vec![
        OwnedValue::entry("encoding", chain_to_value(&encoding)),
        OwnedValue::entry("data", OwnedValue::Bin(data)),
    ]))
}

#[cfg(test)]
mod tests {
    use super::encode_encoded_data;
    use crate::codecs::string_array::{self, visits};
    use crate::{Column, decode_encoded_data};
    use alloc::string::String;
    use alloc::vec;
    use foldparse_model::StringColumn;

    /// encode → msgpack bytes → decode framing → `decode_encoded_data`. The whole
    /// column-level inverse loop, exactly as the file serializer + reader compose.
    fn roundtrip(column: &Column) -> Column {
        let owned = encode_encoded_data(column).expect("encode");
        let bytes = foldparse_msgpack::encode(&owned).expect("serialize");
        let value = foldparse_msgpack::decode(&bytes).expect("decode framing");
        decode_encoded_data(&value, column.len()).expect("decode column")
    }

    #[test]
    fn numeric_columns_roundtrip() {
        let cases = [
            Column::I8(vec![0, -1, 127, -128]),
            Column::I16(vec![0, -1, 32767, -32768]),
            Column::I32(vec![1, 0, -3, 42, 128, 27, 131]),
            Column::U8(vec![0, 255, 7]),
            Column::U16(vec![0, 65535, 256]),
            Column::U32(vec![0, 4_000_000_000, 1]),
            Column::F32(vec![1.5, -2.25, 0.0, f32::MIN, f32::MAX]),
            Column::F64(vec![1.5, -2.25, 0.0, core::f64::consts::PI]),
        ];
        for col in &cases {
            assert_eq!(&roundtrip(col), col, "column {col:?} did not roundtrip");
        }
    }

    #[test]
    fn empty_numeric_column_roundtrips() {
        assert_eq!(roundtrip(&Column::I32(vec![])), Column::I32(vec![]));
    }

    #[test]
    fn string_column_roundtrips_with_dupes_and_empties() {
        // Duplicates share a dictionary entry; empty strings are the -1 sentinel,
        // never dictionary entries; non-ASCII exercises byte (not char) offsets.
        let rows = vec![
            String::from("ALA"),
            String::new(),
            String::from("GLY"),
            String::from("ALA"),
            String::new(),
            String::from("Å·Ω"),
            String::from("GLY"),
        ];
        assert_eq!(
            strings_of(roundtrip(&Column::Strings(
                rows.clone().try_into().unwrap()
            ))),
            rows
        );
    }

    #[test]
    fn all_empty_string_column_roundtrips() {
        let rows = vec![String::new(), String::new(), String::new()];
        assert_eq!(
            strings_of(roundtrip(&Column::Strings(
                rows.clone().try_into().unwrap()
            ))),
            rows
        );
    }

    #[test]
    fn empty_string_column_roundtrips() {
        let rows: Vec<String> = vec![];
        assert_eq!(
            strings_of(roundtrip(&Column::Strings(
                rows.clone().try_into().unwrap()
            ))),
            rows
        );
    }

    /// A long entry on many rows is encoded from the dictionary: 4096 rows of one
    /// 1 MiB entry, 4 GiB at a `String` a row.
    #[test]
    fn a_long_repeated_entry_is_encoded_without_a_copy_per_row() {
        let (len, rows) = (1usize << 20, 4096usize);
        let entry = "a".repeat(len);
        let bounds = vec![0, 0, u32::try_from(len).unwrap()];
        let column = StringColumn::from_parts(entry.clone(), bounds, vec![1; rows]).unwrap();
        let Column::Strings(back) = roundtrip(&Column::Strings(column)) else {
            panic!("not a Strings column");
        };
        assert_eq!(back.len(), rows);
        assert!(back.iter().all(|row| row == entry));
    }

    /// The encoder looks a string up once for each dictionary entry the rows use,
    /// and writes what it writes of the rows one by one.
    #[test]
    fn a_dictionary_entry_is_looked_up_once_however_many_rows_hold_it() {
        // Entries "x", "yy", "yy" again and one no row names; rows x yy yy "" x ….
        let column = StringColumn::from_parts(
            String::from("xyyyyunused"),
            vec![0, 0, 1, 3, 5, 11],
            (0..4000).map(|i| [1u32, 2, 3, 0][i % 4]).collect(),
        )
        .unwrap();
        let (dict, read) = visits::during(|| string_array::encode_string_column(&column).unwrap());
        assert_eq!(read, 4);
        assert_eq!(dict.string_data, "xyy");
        assert_eq!(dict.offsets, [0, 1, 3]);
        assert_eq!(dict.indices.get(..5), Some(&[0, 1, 1, -1, 0][..]));
        assert_eq!(dict, string_array::encode(&column.to_vec()).unwrap());

        // Through the chain encoder too, which is what a file is written with.
        let (back, read) = visits::during(|| roundtrip(&Column::Strings(column.clone())));
        assert_eq!(read, 4);
        assert_eq!(back, Column::Strings(column));
    }

    /// Extract a Strings column's rows as owned `String`s.
    fn strings_of(col: Column) -> Vec<String> {
        match col {
            Column::Strings(sc) => sc.to_vec(),
            other => panic!("expected a Strings column, got {other:?}"),
        }
    }
}
