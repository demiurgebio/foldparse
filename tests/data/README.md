# tests/data — the codec test corpus

Four tiers of test data behind `foldparse-msgpack` + `foldparse-codecs`. What is
committed vs fetched, and why, is deliberate.

| Tier | Location | Committed? | Source / license |
|---|---|---|---|
| 1. The IntegerPacking gate vector | this file, Tier 1 | yes | project-authored |
| 2. Real BinaryCIF corpus | `bcif/*.bcif`, `repro/*.bcif` | **no** (gitignored) | RCSB ModelServer; public-domain PDB data; `scripts/fetch-corpus.sh`, `scripts/fetch-repro-corpus.sh` |
| 3. MessagePack conformance | `msgpack-suite/` | yes | kawanet/msgpack-test-suite, MIT |
| 4. Fuzz seeds + adversarial | hand-written, and derived from 2; `bcif-adversarial/` | `bcif-adversarial/` only | public-domain PDB data; Tier 4 below |

## Tier 1 — the acceptance gate

**Little-endian everywhere. Decode applies the `encoding[]` inverses in reverse
order** (ByteArray is the last list entry and the first decode step).

The project-authored IntegerPacking fixture (`byteCount = 1`, signed → sentinel `+127`):

```text
decoded  [1, 0, -3, 42, 128, 27, 131]
packed   [1, 0, -3, 42, 127, 1, 27, 127, 4]        (128 = 127+1, 131 = 127+4)
{ byteCount = 1, srcSize = 7, isUnsigned = false }
```

This roundtrip is the first conformance test and the codecs' acceptance gate
(`foldparse-codecs/src/tests.rs`, `tests/chain_decode.rs`). The other codecs' tests
are in `foldparse-codecs/src/tests.rs`.

## Tier 2 — real BinaryCIF (fetched, not vendored)

```sh
scripts/fetch-corpus.sh           # the ten-file smoke set, into bcif/
scripts/fetch-corpus.sh --large   # + six large entries (7o7y ribosome, >99999 atoms, ...)
scripts/fetch-repro-corpus.sh     # the ledger's 2,008 files (repro-golden.tsv), into repro/;
                                  # repro-models-golden.tsv holds each model of their ensembles
```

Bytes are gitignored — regenerable and RCSB-owned. Reproducibility is the script
(IDs + the feature each covers), not a committed blob. Do NOT swap in the
molstar/BinaryCIF example files (no license — oracle-behavior only, per reference/MANIFEST.md).

### The differential oracle

`scripts/oracle-decode.py` drives the mol* reference decoder (the pinned ciftools
package's `decode_cif_data`) over a whole `.bcif` and emits decoded
columns as JSON — the reference `foldparse-binarycif` is diffed against (L3).

```sh
python3.12 -m venv .venv-oracle && . .venv-oracle/bin/activate
pip install -r scripts/oracle-requirements.txt          # numpy<2 — see that file
python scripts/oracle-decode.py tests/data/bcif/1crn.bcif
python scripts/oracle-decode.py tests/data/bcif/1crn.bcif --json /tmp/1crn.json
```

The oracle runs on numpy<2, hence python3.12; build the venv with python3.12. See
`scripts/oracle-requirements.txt`.

## Tier 3 — MessagePack conformance

Vendored MIT suite + a scope table (which groups foldparse-msgpack MUST pass vs
must reject-without-panic). See `msgpack-suite/README.md`.

## Tier 4 — fuzz + adversarial

Seed `foldparse-codecs/fuzz` corpus from `bcif/` (and the inner per-column byte
arrays once decode lands). Hand-crafted attacker-math cases are listed below — they
must `Err`, never panic.

### Adversarial / attacker-math cases (no-panic floor, not from the spec)

These exist to bite the floor's `arithmetic_side_effects` and `indexing_slicing` denies — header
fields are attacker-controlled:

- IntegerPacking `srcSize` that disagrees with the decoded element count.
- IntegerPacking `byteCount` ∉ {1, 2}; overflow chain that never terminates
  (all-sentinel input with no final residual).
- Delta `srcSize`/origin at `i32::MIN`/`MAX` (difference overflow).
- RunLength run-count whose product overflows `usize` / exceeds `srcSize`.
- StringArray offset out of range, non-monotonic offsets, offset past
  `stringData` length.
- Truncated ByteArray (length not a multiple of the type width).

Each must return `Err`, never panic or index OOB.

`bcif-adversarial/` holds 1CRN with one malicious field each, committed: the typed error
each must raise is asserted in `foldparse-binarycif/tests/adversarial.rs`, and
`make fuzz-seed` seeds them into `bcif_assembly`.
