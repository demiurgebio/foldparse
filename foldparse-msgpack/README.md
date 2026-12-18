# foldparse-msgpack

A MessagePack reader and writer for [BinaryCIF](https://doi.org/10.1371/journal.pcbi.1008247),
the compact binary form of PDBx/mmCIF that the RCSB PDB and AlphaFold DB distribute. BinaryCIF
uses only part of MessagePack, so this crate decodes and encodes that part (maps, arrays,
integers, floats, strings, binary, nil and booleans) and rejects `ext`. `no_std` with `alloc`,
no dependencies. Most users will want `foldparse-binarycif`, which builds on it. Part of
[foldParse](https://github.com/demiurgebio/foldparse).

## Example

```rust
use foldparse_msgpack::{Reader, Value, decode};

fn main() -> Result<(), foldparse_msgpack::MsgpackError> {
    // fixmap{2}: "kind" => "ByteArray", "data" => bin8[3]
    let bytes = [
        0x82, 0xa4, b'k', b'i', b'n', b'd', 0xa9, b'B', b'y', b't', b'e', b'A', b'r', b'r', b'a',
        b'y', 0xa4, b'd', b'a', b't', b'a', 0xc4, 0x03, 0x01, 0x02, 0x03,
    ];

    let value = decode(&bytes)?; // -> Value<'_>, borrowing `bytes`
    assert_eq!(value.get("kind").and_then(Value::as_str), Some("ByteArray"));
    assert_eq!(value.get("data").and_then(Value::as_bytes), Some(&[1u8, 2, 3][..]));

    // Or incrementally: a Reader reads one value and keeps the rest.
    let mut reader = Reader::new(&bytes);
    assert_eq!(reader.read_value()?, value);
    assert!(reader.remaining().is_empty());
    Ok(())
}
```

`Value` borrows the input, so strings and binary data are not copied; `decode` reads one value
and `Reader` reads them one at a time. `encode` writes an `OwnedValue` back to MessagePack.

Nesting is capped at 64 arrays and maps, one inside another; a 65th is an error, empty or not.
The crate also builds for a bare-metal target (`thumbv7em-none-eabi`). It is tested with a
MessagePack conformance suite, known-answer tests on both sides of the nesting cap and
a fuzz target; no formal proof covers this crate.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
