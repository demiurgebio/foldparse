// SPDX-License-Identifier: BSD-3-Clause
//! The type tags and the typed-array value that flows through a decode chain.

use crate::error::CodecError;
use alloc::vec::Vec;
use foldparse_model::StringColumn;

/// A ByteArray element type tag (BinaryCIF `type`: 1..6 integer, 32/33 float).
///
/// Exhaustive by choice: the set is the BinaryCIF spec's closed list of `type`
/// tags, so a caller may match every variant. A tag the spec adds later is a
/// breaking change here, as it is for every reader of the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    /// `i8` (tag 1).
    I8,
    /// `i16` (tag 2).
    I16,
    /// `i32` (tag 3).
    I32,
    /// `u8` (tag 4).
    U8,
    /// `u16` (tag 5).
    U16,
    /// `u32` (tag 6).
    U32,
    /// `f32` (tag 32).
    F32,
    /// `f64` (tag 33).
    F64,
}

impl DataType {
    /// Map a wire type tag to a [`DataType`].
    ///
    /// # Errors
    /// [`CodecError::UnknownTypeTag`] for any tag outside {1..6, 32, 33}.
    pub fn from_tag(tag: u8) -> Result<Self, CodecError> {
        match tag {
            1 => Ok(Self::I8),
            2 => Ok(Self::I16),
            3 => Ok(Self::I32),
            4 => Ok(Self::U8),
            5 => Ok(Self::U16),
            6 => Ok(Self::U32),
            32 => Ok(Self::F32),
            33 => Ok(Self::F64),
            other => Err(CodecError::UnknownTypeTag(other)),
        }
    }

    /// Map a [`DataType`] back to its wire type tag — the inverse of
    /// [`DataType::from_tag`], used by the ByteArray encoder to write `type`.
    #[must_use]
    pub fn to_tag(self) -> u8 {
        match self {
            Self::I8 => 1,
            Self::I16 => 2,
            Self::I32 => 3,
            Self::U8 => 4,
            Self::U16 => 5,
            Self::U32 => 6,
            Self::F32 => 32,
            Self::F64 => 33,
        }
    }

    /// Width of one element, in bytes.
    #[must_use]
    pub fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    /// `true` for the three signed integer types (the only types Delta accepts).
    #[must_use]
    pub fn is_signed_int(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32)
    }
}

/// The decoded **output** element type of FixedPoint / IntervalQuantization.
///
/// On the wire this is `srcType` (BinaryCIF tag 32 = `f32`, 33 = `f64`). The spec
/// names the field for the *encoder's source*, which is exactly this *decoder's
/// output* — so the `src_type` fields keep the spec token verbatim (1:1 grep-back
/// to the encoding spec) even though, read in isolation, `src` names what decode
/// produces.
///
/// Exhaustive by choice, like [`DataType`]: the spec allows exactly these two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatType {
    /// `f32` (tag 32).
    F32,
    /// `f64` (tag 33).
    F64,
}

impl FloatType {
    /// Map a `srcType` tag (32 or 33) to a [`FloatType`].
    ///
    /// # Errors
    /// [`CodecError::InvalidSrcType`] for any tag other than 32 or 33.
    pub fn from_tag(tag: u8) -> Result<Self, CodecError> {
        match tag {
            32 => Ok(Self::F32),
            33 => Ok(Self::F64),
            other => Err(CodecError::InvalidSrcType(other)),
        }
    }
}

/// A decoded typed array — the value produced by every codec and passed between
/// the stages of a decode chain.
///
/// Each codec validates the variant it receives and returns the variant its
/// transform produces. The final variant of a chain is the column's decoded representation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Column {
    /// Signed 8-bit integers.
    I8(Vec<i8>),
    /// Signed 16-bit integers.
    I16(Vec<i16>),
    /// Signed 32-bit integers.
    I32(Vec<i32>),
    /// Unsigned 8-bit integers.
    U8(Vec<u8>),
    /// Unsigned 16-bit integers.
    U16(Vec<u16>),
    /// Unsigned 32-bit integers.
    U32(Vec<u32>),
    /// 32-bit floats.
    F32(Vec<f32>),
    /// 64-bit floats.
    F64(Vec<f64>),
    /// Decoded strings (StringArray output), kept in dictionary-encoded form —
    /// see [`StringColumn`].
    Strings(StringColumn),
}

impl Column {
    /// The number of elements in the column.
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

    /// `true` if the column has no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The element [`DataType`] of a numeric column, or `None` for
    /// [`Column::Strings`] (which is not a ByteArray type). The inverse mapping
    /// the ByteArray encoder needs to label its `type` tag.
    #[must_use]
    pub fn data_type(&self) -> Option<DataType> {
        Some(match self {
            Self::I8(_) => DataType::I8,
            Self::I16(_) => DataType::I16,
            Self::I32(_) => DataType::I32,
            Self::U8(_) => DataType::U8,
            Self::U16(_) => DataType::U16,
            Self::U32(_) => DataType::U32,
            Self::F32(_) => DataType::F32,
            Self::F64(_) => DataType::F64,
            Self::Strings(_) => return None,
        })
    }

    /// The `i32` slice, if this is a [`Column::I32`]. Several codecs (RunLength,
    /// FixedPoint, IntervalQuantization) require an `i32` input.
    #[must_use]
    pub fn as_i32(&self) -> Option<&[i32]> {
        match self {
            Self::I32(v) => Some(v),
            _ => None,
        }
    }
}
