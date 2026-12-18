// SPDX-License-Identifier: BSD-3-Clause
//! Kani harnesses for the StringArray assembly core — bounded no-panic.
//!
//! String/UTF-8 output → *tested* tier. `decode` is driven with a concrete small
//! dictionary and symbolic `offsets`/`indices`, exercising the safety guards
//! the format leaves to the decoder — `offsets` start-at-0 / monotonic / end-at-len
//! (`InvalidOffsets`), UTF-8 char-boundary slicing (`InvalidUtf8`), and the
//! `[-1, n)` dictionary-index bound (`IndexOutOfRange`) — none of which may
//! panic or read out of bounds.

use crate::codecs::string_array;
use crate::{CodecError, StringColumn};

/// `decode` never panics on arbitrary 3-element `offsets` and a 1-element
/// `indices` over a fixed dictionary — proved no-panic, bounded (Kani). The
/// dictionary is concrete (symbolic UTF-8 is intractable for the model) and is one
/// two-byte character, so a middle offset inside it reaches the `str::get` boundary
/// check; the symbolic offsets/indices exercise the `InvalidOffsets`/`IndexOutOfRange`
/// guards.
#[kani::proof]
#[kani::unwind(6)]
fn string_array_decode_no_panic() {
    let offsets = alloc::vec![kani::any::<i32>(), kani::any::<i32>(), kani::any::<i32>()];
    let indices = alloc::vec![kani::any::<i32>()];
    let _decoded: Result<StringColumn, CodecError> = string_array::decode("é", &offsets, &indices);
}
