// SPDX-License-Identifier: BSD-3-Clause
//! ByteArray codec: reinterpret little-endian bytes as a typed array.
//!
//! Always the first decode step and the last encode step. No `unsafe`: every
//! element is assembled with `from_le_bytes`, never a transmute or pointer cast.

use crate::error::CodecError;
use crate::types::{Column, DataType};
use alloc::vec::Vec;

/// Decode raw little-endian bytes into a typed [`Column`].
///
/// All multi-byte types are little-endian on the wire (fixed, not negotiated);
/// `U8` is a zero-reinterpret passthrough and `I8` a sign reinterpret.
///
/// # Errors
/// [`CodecError::MisalignedLength`] if `data.len()` is not a whole multiple of
/// the element width (rejected, never rounded down).
pub fn decode(data: &[u8], data_type: DataType) -> Result<Column, CodecError> {
    let width = data_type.width();
    if data.len().checked_rem(width) != Some(0) {
        return Err(CodecError::MisalignedLength);
    }
    Ok(match data_type {
        DataType::I8 => Column::I8(map_le::<1, i8>(data, i8::from_le_bytes)),
        DataType::U8 => Column::U8(data.to_vec()),
        DataType::I16 => Column::I16(map_le::<2, i16>(data, i16::from_le_bytes)),
        DataType::U16 => Column::U16(map_le::<2, u16>(data, u16::from_le_bytes)),
        DataType::I32 => Column::I32(map_le::<4, i32>(data, i32::from_le_bytes)),
        DataType::U32 => Column::U32(map_le::<4, u32>(data, u32::from_le_bytes)),
        DataType::F32 => Column::F32(map_le::<4, f32>(data, f32::from_le_bytes)),
        DataType::F64 => Column::F64(map_le::<8, f64>(data, f64::from_le_bytes)),
    })
}

/// Assemble each `W`-byte little-endian chunk with `f`. The caller has already
/// verified `data.len()` is a multiple of `W`, so `chunks_exact` leaves no
/// remainder and every `try_into` succeeds.
fn map_le<const W: usize, T>(data: &[u8], f: fn([u8; W]) -> T) -> Vec<T> {
    data.chunks_exact(W)
        .filter_map(|chunk| <[u8; W]>::try_from(chunk).ok().map(f))
        .collect()
}

/// Encode a typed [`Column`] to little-endian bytes (the inverse of [`decode`]).
///
/// `Strings` columns are not byte arrays and are rejected.
///
/// # Errors
/// [`CodecError::WrongInputType`] if given a [`Column::Strings`].
pub fn encode(column: &Column) -> Result<Vec<u8>, CodecError> {
    let bytes = match column {
        Column::I8(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::U8(v) => v.clone(),
        Column::I16(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::U16(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::I32(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::U32(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::F32(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::F64(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        Column::Strings(_) => return Err(CodecError::WrongInputType),
    };
    Ok(bytes)
}
