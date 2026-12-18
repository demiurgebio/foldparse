# foldparse-codecs

Decoders for the seven [BinaryCIF](https://doi.org/10.1371/journal.pcbi.1008247) column
encodings (Delta, RunLength, IntegerPacking, FixedPoint, IntervalQuantization, StringArray and
ByteArray), with encoders for some of them. BinaryCIF is the compact binary form of PDBx/mmCIF
that the RCSB PDB and AlphaFold DB distribute. `no_std` with `alloc`, no dependencies outside
foldParse (`foldparse-msgpack` and `foldparse-model`). Parts of Delta, RunLength, IntegerPacking
and FixedPoint have full-domain Lean proofs, and all seven have bounded Kani checks against
panics and out-of-bounds access; the rest is tested. Most users will want `foldparse-binarycif`,
which builds on it. Part of [foldParse](https://github.com/demiurgebio/foldparse).

## Example

`decode_encoded_data` decodes one BinaryCIF column: it takes the column's `EncodedData` map
(`{ encoding: [...], data: bin }`, as `foldparse-msgpack` decodes it), reads the codec chain and
its parameters from the map, and applies the chain in reverse. The caller passes only the most
values it accepts (a reader passes the category's `rowCount`).

```rust
use foldparse_codecs::{Column, decode_encoded_data};
use foldparse_msgpack::{OwnedValue, decode, encode};

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let kind = |k: &str| OwnedValue::entry("kind", OwnedValue::Str(k.into()));
    // Seven i32 values IntegerPacking'd into nine signed bytes (128 and 131 each take the
    // marker 127 plus a remainder), then ByteArray'd.
    let column = OwnedValue::Map(vec![
        OwnedValue::entry("encoding", OwnedValue::Array(vec![
            OwnedValue::Map(vec![
                kind("IntegerPacking"),
                OwnedValue::entry("byteCount", OwnedValue::UInt(1)),
                OwnedValue::entry("isUnsigned", OwnedValue::Bool(false)),
                OwnedValue::entry("srcSize", OwnedValue::UInt(7)),
            ]),
            OwnedValue::Map(vec![kind("ByteArray"), OwnedValue::entry("type", OwnedValue::UInt(1))]),
        ])),
        // 1, 0, -3, 42, 127, 1, 27, 127, 4 as i8 bytes (-3 is 0xfd).
        OwnedValue::entry("data", OwnedValue::Bin(vec![1, 0, 0xfd, 42, 127, 1, 27, 127, 4])),
    ]);
    let bytes = encode(&column)?; // the column as a .bcif file holds it

    let decoded = decode_encoded_data(&decode(&bytes)?, 7)?;
    assert_eq!(decoded, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
    Ok(())
}
```

IntegerPacking writes a value too large for one byte as the byte's maximum, here 127, followed
by the remainder: 128 = 127 + 1.

`decode_chain` takes a chain already parsed into `Encoding`s. Each codec is also public on its
own (`codecs::integer_packing::decode` and the rest), with the descriptor's fields as
positional arguments, for a caller that already holds them.

All seven decode. On the encode side, `encode_encoded_data` writes ByteArray and StringArray
columns, Delta, RunLength and IntegerPacking have encoding helpers, and FixedPoint and
IntervalQuantization are decode-only.

What is proved: Lean, over the full input domain, covers Delta's decode and round trip, the
RunLength expansion length, the IntegerPacking encoder core against its decode specification
and FixedPoint's integer overflow guard. Kani, bounded to small inputs, checks that each of the
seven decoders neither panics nor reads out of bounds. Everything else is tested, and the
crate's lints require checked arithmetic. The table in the repository's README gives each
codec's proof in full. The crate also builds for a bare-metal target (`thumbv7em-none-eabi`).

BSD-3-Clause. Copyright (c) 2026 Demiurge.
