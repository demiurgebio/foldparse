// SPDX-License-Identifier: BSD-3-Clause
#![cfg_attr(not(test), no_std)]
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::large_stack_frames,
        reason = "tests build fixtures with plain arithmetic, on the host stack; the non-test \
                  build lints the library"
    )
)]

//! # foldparse-codecs
//!
//! The seven BinaryCIF codecs — `no_std`, zero external
//! dependencies. Lean full-domain proofs cover parts of four of them (Delta, RunLength,
//! IntegerPacking, FixedPoint) and bounded Kani covers all seven.
//!
//! ## Decoding a column
//!
//! [`decode_encoded_data`] is the entry point: it takes one BinaryCIF
//! `EncodedData` map (`{ encoding: [...], data: bin }`, as `foldparse-msgpack`
//! decodes it), reads the codec chain from the map, and applies it. The chain's
//! parameters come from the file, named as the spec names them, so the caller
//! passes only the most values it accepts (a reader passes `rowCount`).
//!
//! ```
//! use foldparse_codecs::{Column, decode_encoded_data};
//! use foldparse_msgpack::{OwnedValue, decode, encode};
//!
//! # fn main() -> Result<(), Box<dyn core::error::Error>> {
//! let kind = |k: &str| OwnedValue::entry("kind", OwnedValue::Str(k.into()));
//! // Seven i32 values IntegerPacking'd into nine signed bytes (128 and 131 each take
//! // the sentinel 127 plus a residual), then ByteArray'd.
//! // `encoding[]` is in encode order; decode applies it in reverse.
//! let column = OwnedValue::Map(vec![
//!     OwnedValue::entry("encoding", OwnedValue::Array(vec![
//!         OwnedValue::Map(vec![
//!             kind("IntegerPacking"),
//!             OwnedValue::entry("byteCount", OwnedValue::UInt(1)),
//!             OwnedValue::entry("isUnsigned", OwnedValue::Bool(false)),
//!             OwnedValue::entry("srcSize", OwnedValue::UInt(7)),
//!         ]),
//!         OwnedValue::Map(vec![kind("ByteArray"), OwnedValue::entry("type", OwnedValue::UInt(1))]),
//!     ])),
//!     // 1, 0, -3, 42, 127, 1, 27, 127, 4 as i8 bytes (-3 is 0xfd).
//!     OwnedValue::entry("data", OwnedValue::Bin(vec![1, 0, 0xfd, 42, 127, 1, 27, 127, 4])),
//! ]);
//! let bytes = encode(&column)?; // the column as a .bcif file holds it
//!
//! let decoded = decode_encoded_data(&decode(&bytes)?, 7)?;
//! assert_eq!(decoded, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
//! # Ok(())
//! # }
//! ```
//!
//! [`decode_chain`] does the same for a chain already parsed into
//! [`Encoding`]s, and [`encode_encoded_data`] is the inverse for the lossless
//! strategy (ByteArray and StringArray only).
//!
//! ## One codec at a time
//!
//! Each codec is also public in [`codecs`], for a caller that holds the
//! parameters already, such as a test or a proof harness. Its arguments are the
//! descriptor's fields in positional form (`byteCount`, `isUnsigned`, `srcSize`
//! below), which is why most callers want [`decode_encoded_data`] instead.
//!
//! ```
//! use foldparse_codecs::{codecs::integer_packing, Column};
//! // The golden vector: signed, byteCount=1, sentinel +127.
//! let packed = Column::I8(vec![1, 0, -3, 42, 127, 1, 27, 127, 4]);
//! let decoded = integer_packing::decode(&packed, 1, false, 7).unwrap();
//! assert_eq!(decoded, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
//! ```
//!
//! Every codec decodes over a typed [`Column`] intermediate and returns
//! `Result<_, CodecError>`; bounded Kani harnesses, the clippy deny-set and
//! fuzzing check that it does not panic. The two
//! structural checks the format leaves to the decoder are enforced as hard
//! errors: RunLength's `Σcount == srcSize` (an over-count would write out of
//! bounds) and IntegerPacking's sentinel-loop `i < n` bound (a residual-less
//! sentinel run would read out of bounds).
//!
//! ## Acceptance gate (IntegerPacking golden vector)
//!
//! decoded `[1, 0, -3, 42, 128, 27, 131]` ↔ packed
//! `[1, 0, -3, 42, 127, 1, 27, 127, 4]` (`128 = 127 + 1`, `131 = 127 + 4`).
//! Wired in as a round-trip test in the test module.

extern crate alloc;

mod chain;
pub mod codecs;
mod encode;
mod error;
mod types;

pub use chain::{Encoding, decode_chain, decode_encoded_data};
pub use encode::{OwnedEncoding, encode_chain, encode_encoded_data};
pub use error::CodecError;
pub use foldparse_model::StringColumn;
pub use types::{Column, DataType, FloatType};

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests;

// ── Kani proof modules ───────────────────────────────────────────────────────
// In-tree #[cfg(kani)] harnesses, #[path]-included so they reach crate-internal
// items via `crate::`. Invisible to normal builds/tests/clippy; compiled only by
// `cargo kani` (`make kani`).
#[cfg(kani)]
#[path = "../proofs/byte_array.rs"]
mod byte_array_proofs;
#[cfg(kani)]
#[path = "../proofs/delta.rs"]
mod delta_proofs;
#[cfg(kani)]
#[path = "../proofs/fixed_point.rs"]
mod fixed_point_proofs;
#[cfg(kani)]
#[path = "../proofs/integer_packing.rs"]
mod integer_packing_proofs;
#[cfg(kani)]
#[path = "../proofs/interval_quantization.rs"]
mod interval_quantization_proofs;
#[cfg(kani)]
#[path = "../proofs/run_length.rs"]
mod run_length_proofs;
#[cfg(kani)]
#[path = "../proofs/string_array.rs"]
mod string_array_proofs;
