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

//! # foldparse-msgpack
//!
//! A minimal, `no_std`, zero-dependency **MessagePack reader and writer** — the engine
//! beneath the BinaryCIF codec layer. BinaryCIF is a MessagePack object tree, so
//! this crate decodes exactly the value kinds that tree uses (nil, bool, all
//! integer and float widths, `str`, `bin`, `array`, `map`) and rejects the rest
//! (`ext`/`fixext`/timestamp) as a hard error. Hand-rolled for a zero-dependency
//! SBOM: no MessagePack or serialization crate, not even as a
//! dev-dependency; conformance is pinned by the kawanet conformance suite instead.
//!
//! `str` and `bin` payloads are returned **borrowed** from the input ([`Value`]),
//! so decoding the framing of a large column allocates only for the structural
//! `array`/`map` spine, not the bulk byte payloads.
//!
//! ```
//! use foldparse_msgpack::{decode, Value};
//! // fixmap{1}: "v" => 7
//! let bytes = [0x81, 0xa1, b'v', 0x07];
//! let v = decode(&bytes).unwrap();
//! assert_eq!(v.get("v").and_then(Value::as_u64), Some(7));
//! ```
//!
//! ## Wire byte order
//!
//! MessagePack multi-byte integers and floats are **big-endian** (this crate uses
//! `from_be_bytes`). That is the *framing* layer only — the BinaryCIF `ByteArray`
//! codec payloads inside `bin` fields are **little-endian** and are decoded by
//! `foldparse-codecs`, not here.
//!
//! ## Verification tier
//!
//! MessagePack touches `str`/UTF-8 and the heap, so it tops out at **tested**,
//! never **proved**. What "tested" is
//! here: the kawanet conformance suite, hand-written KATs including mutation-aware
//! depth-cap boundaries, and the `msgpack_decode` fuzz target. No Kani harness or
//! differential against another decoder exists for this crate today.

extern crate alloc;

mod error;
mod reader;
mod value;
mod writer;

pub use error::MsgpackError;
pub use reader::Reader;
pub use value::Value;
pub use writer::{OwnedValue, encode};

/// Decode a single MessagePack value from `buf`.
///
/// Any bytes trailing the first complete value are ignored: a BinaryCIF file is
/// one top-level `map`, and an outer gzip layer (if present) must be removed
/// before calling this.
///
/// # Errors
/// Propagates any [`MsgpackError`] from the [`Reader`] — truncation, an
/// unsupported format byte, an over-large length, invalid UTF-8, or depth overrun.
pub fn decode(buf: &[u8]) -> Result<Value<'_>, MsgpackError> {
    Reader::new(buf).read_value()
}

/// The README's examples, run as doctests so the front page cannot drift from
/// the API. Compiled only by `cargo test`'s doctest pass.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod tests;
