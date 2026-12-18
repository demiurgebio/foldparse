# MessagePack conformance vectors — vendored

`msgpack-test-suite.json` is the canonical MessagePack value↔bytes suite from
[kawanet/msgpack-test-suite](https://github.com/kawanet/msgpack-test-suite),
**MIT** (LICENSE alongside). Unlike the `.bcif` corpus, this is small (12 KB) and
permissively licensed, so it is **vendored and committed**, not fetched.

## Shape

A JSON object keyed by test group; each group is a list of cases
`{ "<type>": value, "msgpack": ["<hex>", ...] }` where every hex string is a
*valid* MessagePack encoding of `value` (multiple entries = encodings a reader
must all accept; the first is canonical for the encoder roundtrip).

```json
"20.number-positive.yaml": [ { "number": 127, "msgpack": ["7f", "cc7f", "cd007f", ...] } ]
```

## Scope for `foldparse-msgpack`

`foldparse-msgpack` implements only the subset BinaryCIF's container uses — it is
not a general MessagePack library. Map each group to a verdict and hold the line:

| Group | foldparse-msgpack | Why |
|---|---|---|
| `12.binary` | **MUST pass** | `Data.data`, `StringArray.offsets`/`stringData` bytes — the core payload |
| `20.number-positive`, `21.number-negative` | **MUST pass** | `factor`, `srcSize`, `byteCount`, `origin`, `rowCount` |
| `30.string-ascii`, `31.string-utf8` | **MUST pass** | `kind`, `name`, `header`, `encoder`, `version` |
| `40.array` | **MUST pass** | `dataBlocks[]`, `categories[]`, `columns[]`, `encoding[]` |
| `41.map`, `42.nested` | **MUST pass** | every container object is a fixmap/map; nested = the whole File |
| `10.nil`, `11.bool` | **SHOULD pass** | `mask`/optional fields nil; `isUnsigned` bool |
| `32.string-emoji` | **SHOULD pass** | UTF-8 correctness; not load-bearing in real `.bcif` |
| `22.number-float`, `23.number-bignum` | **decode-no-panic** | not in the BinaryCIF container (values live in `bin`), but a hostile file may carry them — must `Err`/skip cleanly, never panic |
| `50.timestamp`, `60.ext` | **reject cleanly** | out of scope; a conforming BinaryCIF file never uses ext types — reader must return `Err`, not panic |

The "decode-no-panic" and "reject cleanly" rows are as important as the MUSTs:
they exercise the no-panic floor against a msgpack stream that is valid msgpack but
invalid *BinaryCIF*.

## How it's wired in (zero-dep)

`foldparse-msgpack` is no_std + zero-dep, so the suite is **not** parsed at
runtime (no serde_json). Instead `scripts/gen-msgpack-suite-test.sh` compiles
this JSON into a committed Rust integration test —
`foldparse-msgpack/tests/msgpack_suite.rs` — one `#[test]` per group, hard-coded
assertions (same philosophy as the spec-derived golden vectors). Regenerate
after any suite bump:

```sh
scripts/gen-msgpack-suite-test.sh  # rustfmt-clean, clippy-clean output
cargo test -p foldparse-msgpack --test msgpack_suite
```

The generated file is committed and runs under `make check`; it is never
hand-edited. Scalar groups assert decoded-value equality; containers assert
kind + length; ext/timestamp assert clean `Err` (the "reject cleanly" rows
above). Lossy float-encodings of integer values are skipped — integer encodings
carry the value coverage, and the dedicated float group (`±0.5`) covers floats.
