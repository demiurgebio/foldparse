// SPDX-License-Identifier: BSD-3-Clause
//! The decoded MessagePack value tree.

use alloc::vec::Vec;

/// A decoded MessagePack value.
///
/// `str` and `bin` payloads **borrow** from the input buffer (zero-copy); arrays
/// and maps own a `Vec` of children. Signed and unsigned integers are kept in
/// distinct variants so the full `i64`/`u64` ranges are preserved — use the
/// [`as_i64`](Value::as_i64) / [`as_u64`](Value::as_u64) accessors, which range-check.
///
/// Map order is preserved (BinaryCIF map keys are always `str`, but the reader
/// itself does not enforce that — the consuming layer does).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value<'a> {
    /// `nil`.
    Nil,
    /// `true` / `false`.
    Bool(bool),
    /// A signed integer (`int 8/16/32/64`, negative fixint).
    Int(i64),
    /// An unsigned integer (`uint 8/16/32/64`, positive fixint).
    UInt(u64),
    /// `float 32`.
    F32(f32),
    /// `float 64`.
    F64(f64),
    /// A UTF-8 string, borrowed from the input.
    Str(&'a str),
    /// A binary payload, borrowed from the input.
    Bin(&'a [u8]),
    /// An array of values.
    Array(Vec<Value<'a>>),
    /// A sequence of key/value pairs, in wire order.
    Map(Vec<(Value<'a>, Value<'a>)>),
}

impl<'a> Value<'a> {
    /// The borrowed string, if this is a [`Value::Str`].
    #[must_use]
    pub fn as_str(&self) -> Option<&'a str> {
        match *self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The borrowed bytes, if this is a [`Value::Bin`].
    #[must_use]
    pub fn as_bytes(&self) -> Option<&'a [u8]> {
        match *self {
            Value::Bin(b) => Some(b),
            _ => None,
        }
    }

    /// The boolean, if this is a [`Value::Bool`].
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Value::Bool(b) => Some(b),
            _ => None,
        }
    }

    /// `true` if this is [`Value::Nil`].
    #[must_use]
    pub fn is_nil(&self) -> bool {
        matches!(*self, Value::Nil)
    }

    /// The value as `i64`. Accepts [`Value::Int`] directly and [`Value::UInt`]
    /// when it fits `i64`; otherwise `None`.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Value::Int(i) => Some(i),
            Value::UInt(u) => i64::try_from(u).ok(),
            _ => None,
        }
    }

    /// The value as `u64`. Accepts [`Value::UInt`] directly and [`Value::Int`]
    /// when non-negative; otherwise `None`.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::UInt(u) => Some(u),
            Value::Int(i) => u64::try_from(i).ok(),
            _ => None,
        }
    }

    /// The value as `i32`, range-checked. Accepts either integer variant.
    /// Used for descriptor fields like Delta `origin`.
    #[must_use]
    pub fn as_i32(&self) -> Option<i32> {
        self.as_i64().and_then(|i| i32::try_from(i).ok())
    }

    /// The value as `usize`, range-checked. Used for `srcSize`, `numSteps`,
    /// `rowCount`, `byteCount`, type tags.
    #[must_use]
    pub fn as_usize(&self) -> Option<usize> {
        self.as_u64().and_then(|u| usize::try_from(u).ok())
    }

    /// The value as `f64`. Accepts both float variants and both integer
    /// variants — FixedPoint `factor` may arrive as a msgpack integer or float64.
    #[must_use]
    #[expect(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "descriptor numerics (e.g. FixedPoint factor) are small; an \
                  int->f64 cast losing precision only past 2^53 is acceptable here \
                  and matches the reference, which reads these as JS numbers (f64)"
    )]
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::F64(x) => Some(x),
            Value::F32(x) => Some(f64::from(x)),
            Value::Int(i) => Some(i as f64),
            Value::UInt(u) => Some(u as f64),
            _ => None,
        }
    }

    /// The array's elements, if this is a [`Value::Array`].
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value<'a>]> {
        match self {
            Value::Array(v) => Some(v),
            _ => None,
        }
    }

    /// The map's pairs, if this is a [`Value::Map`].
    #[must_use]
    pub fn as_map(&self) -> Option<&[(Value<'a>, Value<'a>)]> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    /// Look up `key` in a [`Value::Map`] by string key, returning the first
    /// matching value. `None` if not a map or the key is absent.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value<'a>> {
        let map = self.as_map()?;
        map.iter()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }
}
