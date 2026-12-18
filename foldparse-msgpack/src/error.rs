// SPDX-License-Identifier: BSD-3-Clause
//! Error type for the MessagePack read subset.

use core::fmt;

/// An error decoding a MessagePack value.
///
/// The reader never panics on any input: a truncated stream, an unsupported
/// format byte, an over-large length field, or invalid UTF-8 all surface here.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MsgpackError {
    /// The byte stream ended before a complete value could be read.
    Truncated,
    /// A format byte this read subset does not support: `ext`/`fixext`
    /// (`0xc7..=0xc9`, `0xd4..=0xd8`) or the never-used `0xc1`. BinaryCIF does
    /// not use these; they are a hard error, never silently skipped.
    Unsupported(u8),
    /// A length, count, or element total exceeds `usize` on this platform.
    LengthOverflow,
    /// A `str` payload was not valid UTF-8.
    InvalidUtf8,
    /// Nesting exceeded the depth cap — malformed or hostile input.
    DepthExceeded,
}

impl fmt::Display for MsgpackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("truncated MessagePack stream"),
            Self::Unsupported(b) => write!(f, "unsupported MessagePack format byte 0x{b:02x}"),
            Self::LengthOverflow => f.write_str("MessagePack length field exceeds usize"),
            Self::InvalidUtf8 => f.write_str("MessagePack str payload is not valid UTF-8"),
            Self::DepthExceeded => write!(
                f,
                "MessagePack nesting reached {} levels, over MAX_DEPTH ({})",
                crate::reader::MAX_DEPTH.saturating_add(1),
                crate::reader::MAX_DEPTH
            ),
        }
    }
}

impl core::error::Error for MsgpackError {}
