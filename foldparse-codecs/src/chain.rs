// SPDX-License-Identifier: BSD-3-Clause
//! Encoding-descriptor parsing and the reverse-chain decode dispatch.
//!
//! A column's `EncodedData` is `{ encoding: [Encoding…], data: bin }`. The
//! `encoding[]` list is in **encode order** (first codec applied first, ByteArray
//! last); decode applies the inverses in **reverse**, with ByteArray the first
//! decode step. Dispatch is on the string `kind` field — any other value is a
//! hard error (`UnknownCodecKind`), never silently skipped.

use crate::codecs::{
    byte_array, delta, fixed_point, integer_packing, interval_quantization, run_length,
    string_array,
};
use crate::error::CodecError;
use crate::types::{Column, DataType, FloatType};
use alloc::vec::Vec;
use foldparse_msgpack::Value;

/// Max StringArray sub-chain nesting (`offsetEncoding`/`dataEncoding` recursion),
/// bounding stack use on hostile input.
pub(crate) const MAX_CHAIN_DEPTH: usize = 8;

/// Max steps in one `encoding[]` chain. Real writers emit at most five
/// (`[FixedPoint, Delta, RunLength, IntegerPacking, ByteArray]`); each step costs a pass over the column, so the cap leaves room to spare
/// without letting a few bytes per step buy unbounded work.
const MAX_CHAIN_LEN: usize = 16;

/// A parsed codec descriptor — one entry of an `encoding[]` chain.
///
/// Borrows `stringData`/`offsets` from the input buffer (via the MessagePack
/// [`Value`]); the integer/float variants hold only `Copy` parameters.
///
/// `#[non_exhaustive]`: a codec added to BinaryCIF after this crate's 0.1.0 is a
/// new variant, and a match outside this crate needs a wildcard arm for it. The
/// variants' fields are the spec's and stay as they are.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Encoding<'a> {
    /// Reinterpret little-endian bytes as `data_type`.
    ByteArray {
        /// Element type.
        data_type: DataType,
    },
    /// `float = int / factor`.
    FixedPoint {
        /// Scale factor.
        factor: f64,
        /// Output float type.
        src_type: FloatType,
    },
    /// `float = min + ((max-min)/(numSteps-1)) * index`.
    IntervalQuantization {
        /// Interval minimum.
        min: f64,
        /// Interval maximum.
        max: f64,
        /// Number of steps (>= 2).
        num_steps: u32,
        /// Output float type.
        src_type: FloatType,
    },
    /// Expand `(value, count)` pairs.
    RunLength {
        /// Output integer type.
        src_type: DataType,
        /// Expected output length.
        src_size: usize,
    },
    /// Prefix-sum from an origin and differences.
    Delta {
        /// Original first value.
        origin: i32,
        /// Signed integer type; validated at parse, not applied when decoding.
        src_type: DataType,
    },
    /// Sentinel-chained narrow packing.
    IntegerPacking {
        /// Packed element width (1 or 2).
        byte_count: u8,
        /// Whether packed elements are unsigned.
        is_unsigned: bool,
        /// Expected output length.
        src_size: usize,
    },
    /// Dictionary-compressed strings (appears alone in a chain).
    StringArray {
        /// Concatenated unique strings (UTF-8).
        string_data: &'a str,
        /// Raw bytes of the encoded offsets array.
        offsets: &'a [u8],
        /// Encoding chain for `offsets`.
        offset_encoding: Vec<Encoding<'a>>,
        /// Encoding chain for the index data.
        data_encoding: Vec<Encoding<'a>>,
    },
}

impl<'a> Encoding<'a> {
    /// Parse one encoding descriptor map.
    ///
    /// # Errors
    /// [`CodecError::MalformedDescriptor`] (missing/ill-typed field),
    /// [`CodecError::UnknownCodecKind`], [`CodecError::UnknownTypeTag`],
    /// [`CodecError::InvalidSrcType`] (e.g. Delta given an unsigned type).
    pub fn parse(value: &Value<'a>) -> Result<Self, CodecError> {
        let kind = value
            .get("kind")
            .and_then(Value::as_str)
            .ok_or(CodecError::MalformedDescriptor)?;
        match kind {
            "ByteArray" => Ok(Self::ByteArray {
                data_type: DataType::from_tag(u8_field(value, "type")?)?,
            }),
            "FixedPoint" => Ok(Self::FixedPoint {
                factor: f64_field(value, "factor")?,
                src_type: FloatType::from_tag(u8_field(value, "srcType")?)?,
            }),
            "IntervalQuantization" => Ok(Self::IntervalQuantization {
                min: f64_field(value, "min")?,
                max: f64_field(value, "max")?,
                num_steps: u32_field(value, "numSteps")?,
                src_type: FloatType::from_tag(u8_field(value, "srcType")?)?,
            }),
            "RunLength" => Ok(Self::RunLength {
                src_type: DataType::from_tag(u8_field(value, "srcType")?)?,
                src_size: usize_field(value, "srcSize")?,
            }),
            "Delta" => {
                let tag = u8_field(value, "srcType")?;
                let src_type = DataType::from_tag(tag)?;
                if !src_type.is_signed_int() {
                    return Err(CodecError::InvalidSrcType(tag));
                }
                Ok(Self::Delta {
                    origin: i32_field(value, "origin")?,
                    src_type,
                })
            }
            "IntegerPacking" => Ok(Self::IntegerPacking {
                byte_count: u8_field(value, "byteCount")?,
                is_unsigned: bool_field(value, "isUnsigned")?,
                src_size: usize_field(value, "srcSize")?,
            }),
            "StringArray" => Self::parse_string_array(value),
            _ => Err(CodecError::UnknownCodecKind),
        }
    }

    /// The StringArray arm of [`Encoding::parse`], the one that recurses: kept out of
    /// `parse` so the other arms' locals are not on the stack at every nesting level.
    fn parse_string_array(value: &Value<'a>) -> Result<Self, CodecError> {
        Ok(Self::StringArray {
            string_data: value
                .get("stringData")
                .and_then(Value::as_str)
                .ok_or(CodecError::MalformedDescriptor)?,
            offsets: value
                .get("offsets")
                .and_then(Value::as_bytes)
                .ok_or(CodecError::MalformedDescriptor)?,
            offset_encoding: parse_chain_field(value, "offsetEncoding")?,
            data_encoding: parse_chain_field(value, "dataEncoding")?,
        })
    }
}

/// Parse the `encoding[]` array of an `EncodedData` map into a chain.
///
/// # Errors
/// Propagates any [`Encoding::parse`] error, or [`CodecError::MalformedDescriptor`]
/// if `key` is absent or not an array, or [`CodecError::ChainTooLong`].
fn parse_chain_field<'a>(value: &Value<'a>, key: &str) -> Result<Vec<Encoding<'a>>, CodecError> {
    let steps = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or(CodecError::MalformedDescriptor)?;
    if steps.len() > MAX_CHAIN_LEN {
        return Err(CodecError::ChainTooLong {
            steps: steps.len(),
            max: MAX_CHAIN_LEN,
        });
    }
    steps.iter().map(Encoding::parse).collect()
}

/// Decode a full `EncodedData` MessagePack map (`{ encoding: [...], data: bin }`)
/// into a typed [`Column`] of at most `max_len` values (a BinaryCIF reader passes
/// the column's `rowCount`).
///
/// # Errors
/// [`CodecError::MalformedDescriptor`] if `encoding`/`data` are absent or
/// ill-typed, plus any error of [`decode_chain`].
pub fn decode_encoded_data(value: &Value<'_>, max_len: usize) -> Result<Column, CodecError> {
    let encodings = parse_chain_field(value, "encoding")?;
    let data = value
        .get("data")
        .and_then(Value::as_bytes)
        .ok_or(CodecError::MalformedDescriptor)?;
    decode_chain(&encodings, data, max_len)
}

/// Decode a column of at most `max_len` values by applying the chain's inverses
/// in reverse. A RunLength `srcSize` over `max_len` is refused before its output
/// is allocated.
///
/// The chain is either a lone `[StringArray]` or a sequence ending in ByteArray.
///
/// # Errors
/// [`CodecError::EmptyChain`], [`CodecError::MalformedChain`] (does not end in
/// ByteArray, or ByteArray/StringArray in an illegal position),
/// [`CodecError::TooLong`], or any codec error.
pub fn decode_chain(
    encodings: &[Encoding<'_>],
    data: &[u8],
    max_len: usize,
) -> Result<Column, CodecError> {
    decode_chain_depth(encodings, data, max_len, 0)
}

fn decode_chain_depth(
    encodings: &[Encoding<'_>],
    data: &[u8],
    max_len: usize,
    depth: usize,
) -> Result<Column, CodecError> {
    let column = decode_chain_unchecked_len(encodings, data, max_len, depth)?;
    if column.len() > max_len {
        return Err(CodecError::TooLong {
            len: column.len(),
            max_len,
        });
    }
    Ok(column)
}

fn decode_chain_unchecked_len(
    encodings: &[Encoding<'_>],
    data: &[u8],
    max_len: usize,
    depth: usize,
) -> Result<Column, CodecError> {
    if depth > MAX_CHAIN_DEPTH {
        return Err(CodecError::RecursionDepthExceeded);
    }
    // StringArray is the whole chain — it embeds its own sub-chains.
    if let [
        Encoding::StringArray {
            string_data,
            offsets,
            offset_encoding,
            data_encoding,
        },
    ] = encodings
    {
        let next = depth
            .checked_add(1)
            .ok_or(CodecError::RecursionDepthExceeded)?;
        // A dictionary of `k` entries has `k + 1` offsets; `k` is at most the rows,
        // or one more than the bytes when its strings are distinct.
        let max_entries = max_len.max(string_data.len().saturating_add(1));
        let offset_col = decode_chain_depth(
            offset_encoding,
            offsets,
            max_entries.saturating_add(1),
            next,
        )?;
        let index_col = decode_chain_depth(data_encoding, data, max_len, next)?;
        let offsets_i32 = widen_column_to_i32(&offset_col)?;
        let indices_i32 = widen_column_to_i32(&index_col)?;
        let strings = string_array::decode(string_data, &offsets_i32, &indices_i32)?;
        return Ok(Column::Strings(strings));
    }

    // Otherwise the last entry must be ByteArray (the first decode step).
    let (last, rest) = encodings.split_last().ok_or(CodecError::EmptyChain)?;
    let Encoding::ByteArray { data_type } = last else {
        return Err(CodecError::MalformedChain);
    };
    let mut column = byte_array::decode(data, *data_type)?;
    for enc in rest.iter().rev() {
        column = decode_step(enc, &column, max_len)?;
    }
    Ok(column)
}

/// Decode one non-ByteArray codec stage against the running column (the inverse
/// of one `encoding[]` entry). ByteArray (legal only in the final position) and
/// StringArray (legal only alone) here are malformed. A RunLength `srcSize` over
/// `max_len` is refused before the codec runs.
fn decode_step(enc: &Encoding<'_>, column: &Column, max_len: usize) -> Result<Column, CodecError> {
    if let Encoding::RunLength { src_size, .. } = *enc {
        if src_size > max_len {
            return Err(CodecError::TooLong {
                len: src_size,
                max_len,
            });
        }
    }
    match *enc {
        Encoding::ByteArray { .. } | Encoding::StringArray { .. } => {
            Err(CodecError::MalformedChain)
        }
        Encoding::FixedPoint { factor, src_type } => fixed_point::decode(column, factor, src_type),
        Encoding::IntervalQuantization {
            min,
            max,
            num_steps,
            src_type,
        } => interval_quantization::decode(column, min, max, num_steps, src_type),
        Encoding::RunLength { src_type, src_size } => {
            run_length::decode(column, src_type, src_size)
        }
        // Delta width comes from the decoded input column, by design: the upstream
        // stage (e.g. IntegerPacking, which always yields I32) fixes the arithmetic
        // width, so `srcType` is NOT re-applied here. Its role is the parse-time
        // well-formedness gate above (`is_signed_int` — reject unsigned/float
        // srcType); in a well-formed chain the column width and srcType agree.
        // `srcType` is deliberately advisory at this layer (not a strict re-check),
        // so decode matches the reference decoder rather than
        // rejecting corpus chains whose declared srcType is narrower than the I32
        // an upstream IntegerPacking produces (documented, not enforced).
        Encoding::Delta { origin, .. } => delta::decode(column, origin),
        Encoding::IntegerPacking {
            byte_count,
            is_unsigned,
            src_size,
        } => integer_packing::decode(column, byte_count, is_unsigned, src_size),
    }
}

/// Widen any integer [`Column`] to `Vec<i32>` (for StringArray offsets/indices,
/// whose sub-chains may decode to any integer width). Fallible: a `U32` value
/// exceeding `i32::MAX` is rejected, unlike the cheap `Column::as_i32` projection.
fn widen_column_to_i32(column: &Column) -> Result<Vec<i32>, CodecError> {
    match column {
        Column::I8(v) => Ok(v.iter().map(|&x| i32::from(x)).collect()),
        Column::I16(v) => Ok(v.iter().map(|&x| i32::from(x)).collect()),
        Column::I32(v) => Ok(v.clone()),
        Column::U8(v) => Ok(v.iter().map(|&x| i32::from(x)).collect()),
        Column::U16(v) => Ok(v.iter().map(|&x| i32::from(x)).collect()),
        Column::U32(v) => v
            .iter()
            .map(|&x| i32::try_from(x).map_err(|_out_of_range| CodecError::IndexOutOfRange))
            .collect(),
        _ => Err(CodecError::WrongInputType),
    }
}

fn u8_field(value: &Value<'_>, key: &str) -> Result<u8, CodecError> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|u| u8::try_from(u).ok())
        .ok_or(CodecError::MalformedDescriptor)
}

fn u32_field(value: &Value<'_>, key: &str) -> Result<u32, CodecError> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|u| u32::try_from(u).ok())
        .ok_or(CodecError::MalformedDescriptor)
}

fn usize_field(value: &Value<'_>, key: &str) -> Result<usize, CodecError> {
    value
        .get(key)
        .and_then(Value::as_usize)
        .ok_or(CodecError::MalformedDescriptor)
}

fn i32_field(value: &Value<'_>, key: &str) -> Result<i32, CodecError> {
    value
        .get(key)
        .and_then(Value::as_i32)
        .ok_or(CodecError::MalformedDescriptor)
}

fn f64_field(value: &Value<'_>, key: &str) -> Result<f64, CodecError> {
    value
        .get(key)
        .and_then(Value::as_f64)
        .ok_or(CodecError::MalformedDescriptor)
}

fn bool_field(value: &Value<'_>, key: &str) -> Result<bool, CodecError> {
    value
        .get(key)
        .and_then(Value::as_bool)
        .ok_or(CodecError::MalformedDescriptor)
}
