// SPDX-License-Identifier: BSD-3-Clause
//! The error type of the BinaryCIF codec layer.

use core::fmt;

/// An error decoding or encoding a BinaryCIF codec or chain.
///
/// Every codec returns `Result<_, CodecError>` and never panics on adversarial
/// input — the structural checks the format leaves to the decoder (RunLength `Σcount == srcSize`,
/// IntegerPacking sentinel-loop bounds) surface here as hard errors.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodecError {
    /// A byte length is not a whole multiple of the element width, or a
    /// RunLength pair array has odd length.
    MisalignedLength,
    /// A ByteArray `type` tag outside the known set {1..6, 32, 33}.
    UnknownTypeTag(u8),
    /// A `kind` string not naming one of the seven codecs.
    UnknownCodecKind,
    /// A codec received a `Column` of the wrong element type for its input
    /// (e.g. RunLength fed a non-`i32` array, or ByteArray asked to encode strings).
    WrongInputType,
    /// An encoded value (or a run length, or a scaled coordinate) does not fit the
    /// target integer width.
    ValueOutOfRange,
    /// IntegerPacking `byteCount` outside {1, 2}.
    InvalidByteCount(u8),
    /// A `srcType` tag invalid for this codec (e.g. Delta given an unsigned type).
    InvalidSrcType(u8),
    /// IntervalQuantization `numSteps < 2` (would divide by zero).
    InvalidNumSteps,
    /// FixedPoint `factor` is not finite, or not strictly positive.
    NonFiniteFactor,
    /// IntervalQuantization `min`/`max` is not finite.
    NonFiniteInterval,
    /// An index is outside the valid range for its codec (IntervalQuantization
    /// step index, or StringArray dictionary index).
    IndexOutOfRange,
    /// A RunLength run count is zero or negative.
    NonPositiveCount,
    /// RunLength `Σcount` (or IntegerPacking decoded count) did not equal the
    /// declared `srcSize`. **The critical structural check:** the format does not tie
    /// the decoded count to `srcSize`, so a decoder must.
    #[non_exhaustive]
    SrcSizeMismatch {
        /// The declared `srcSize`.
        expected: usize,
        /// The count actually produced by decoding.
        actual: usize,
    },
    /// An IntegerPacking sentinel run reached the end of input with no
    /// terminating residual (reading on would be out of bounds).
    SentinelWithoutResidual,
    /// Decoding produced more values than `srcSize` declares.
    OutputOverrun,
    /// A RunLength `srcSize` was over the decode cap, `MAX_DECODED_LEN`: refused
    /// before any expansion.
    #[non_exhaustive]
    SrcSizeTooLarge {
        /// The declared `srcSize`.
        src_size: usize,
        /// The cap, `MAX_DECODED_LEN`.
        max: usize,
    },
    /// A value accumulation overflowed `i32` — an IntegerPacking sentinel-run sum
    /// or a RunLength count sum (pathological/malformed input).
    ValueOverflow,
    /// StringArray offsets are malformed: `offsets[0] != 0`, non-monotonic, or
    /// the last offset does not equal `stringData.len()`.
    InvalidOffsets,
    /// A StringArray byte slice was not valid UTF-8 (or split a character).
    InvalidUtf8,
    /// The encoding chain is empty.
    EmptyChain,
    /// The encoding chain does not end in ByteArray (and is not a lone
    /// StringArray), or a ByteArray appears in a non-final position.
    MalformedChain,
    /// An encoding descriptor map is missing a required field or a field has the
    /// wrong type (e.g. no `kind`, or a non-integer `srcSize`).
    MalformedDescriptor,
    /// Recursive StringArray sub-chain decoding exceeded the depth cap.
    RecursionDepthExceeded,
    /// An `encoding` chain had more steps than any real writer emits.
    #[non_exhaustive]
    ChainTooLong {
        /// The number of steps the chain declared.
        steps: usize,
        /// The limit, `MAX_CHAIN_LEN`.
        max: usize,
    },
    /// A column, or a codec's declared `srcSize`, is longer than the caller's
    /// `max_len`.
    #[non_exhaustive]
    TooLong {
        /// The length found or declared.
        len: usize,
        /// The caller's limit: the column's `rowCount` in a BinaryCIF read.
        max_len: usize,
    },
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MisalignedLength => f.write_str(
                "byte length not a multiple of element width, or a RunLength (value, count) array of odd length",
            ),
            Self::UnknownTypeTag(t) => write!(f, "unknown ByteArray type tag {t}"),
            Self::UnknownCodecKind => f.write_str("unknown codec kind"),
            Self::WrongInputType => f.write_str("codec received the wrong input element type"),
            Self::ValueOutOfRange => f.write_str("value out of range for target type"),
            Self::InvalidByteCount(b) => write!(f, "invalid IntegerPacking byteCount {b}"),
            Self::InvalidSrcType(t) => write!(f, "invalid srcType {t} for this codec"),
            Self::InvalidNumSteps => f.write_str("IntervalQuantization numSteps < 2"),
            Self::NonFiniteFactor => f.write_str("FixedPoint factor not finite or not positive"),
            Self::NonFiniteInterval => f.write_str("IntervalQuantization min/max not finite"),
            Self::IndexOutOfRange => f.write_str("index out of range"),
            Self::NonPositiveCount => f.write_str("RunLength count <= 0"),
            Self::SrcSizeMismatch { expected, actual } => {
                write!(f, "srcSize mismatch: expected {expected}, decoded {actual}")
            }
            Self::SentinelWithoutResidual => {
                f.write_str("IntegerPacking sentinel run without residual")
            }
            Self::OutputOverrun => f.write_str("decoded more values than srcSize"),
            Self::ValueOverflow => f.write_str("value accumulation overflowed i32"),
            Self::InvalidOffsets => f.write_str("StringArray offsets malformed"),
            Self::InvalidUtf8 => f.write_str("StringArray slice not valid UTF-8"),
            Self::EmptyChain => f.write_str("empty encoding chain"),
            Self::MalformedChain => f.write_str("malformed encoding chain"),
            Self::MalformedDescriptor => f.write_str("malformed encoding descriptor"),
            Self::RecursionDepthExceeded => write!(
                f,
                "StringArray sub-chains nested deeper than MAX_CHAIN_DEPTH ({})",
                crate::chain::MAX_CHAIN_DEPTH
            ),
            Self::ChainTooLong { steps, max } => {
                write!(
                    f,
                    "encoding chain has {steps} steps, over MAX_CHAIN_LEN ({max})"
                )
            }
            Self::TooLong { len, max_len } => {
                write!(
                    f,
                    "column length {len} exceeds max_len ({max_len}), the rowCount a BinaryCIF read passes"
                )
            }
            Self::SrcSizeTooLarge { src_size, max } => {
                write!(
                    f,
                    "RunLength srcSize {src_size} is over MAX_DECODED_LEN ({max})"
                )
            }
        }
    }
}

impl core::error::Error for CodecError {}
