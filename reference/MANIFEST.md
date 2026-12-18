# reference/ — specs and oracles

`foldparse` is written clean-room from the published specs below. Nothing here is part of any
published crate: nothing in `reference/` is ever `include!`d, linked, or shipped. The rule is
**read the spec, write the Rust; never vendor copyleft or unlicensed code.**

This directory holds `verification-claims.tsv`, the per-codec claims `make check` validates, and
this file. The only third-party files in the repository are the kawanet MessagePack test suite
(MIT), in `tests/data/msgpack-suite/` with its `LICENSE`, and the test generated from it.

## Oracles

- **BinaryCIF codecs** — the mol\* reference decoder, `decode_cif_data` of the `ciftools` package
  (MIT), pinned in `scripts/oracle-requirements.txt` and run out of process by
  `scripts/oracle-decode.py` and `scripts/m2-oracle-dump.py`; never ported.
- **Legacy PDB and mmCIF text** — gemmi, pinned in `scripts/gemmi-requirements.txt`, fetched
  at test time (`make pdb-oracle`, `make mmcif-oracle`).

## Pointers — read upstream, do NOT vendor

- **BinaryCIF encoding specification** — the codec spec. The `molstar/BinaryCIF` repo carries
  **NO LICENSE**, so it must be **clean-room read, never committed here**, its examples
  included. Read it at <https://github.com/molstar/BinaryCIF/blob/master/encoding.md>.
- **MessagePack** — the wire format `foldparse-msgpack` reads:
  <https://github.com/msgpack/msgpack/blob/master/spec.md>.
- **CIF 1.1 syntax** — the grammar `foldparse-mmcif` tokenizes:
  <https://www.iucr.org/resources/cif/spec/version1.1/cifsyntax>. The RCSB archive is CIF 1.1/DDL2,
  not CIF2.
- **PDBx/mmCIF data dictionary** (CC0, wwPDB) — fetched by `scripts/fetch-dict.sh`, not vendored.
- **hybrid-36** — the PDB fixed-column integer encoding `foldparse-pdb` reads and writes:
  <http://cci.lbl.gov/hybrid_36/> (no journal paper). Its test vectors are worked from this
  definition.
- **The full source corpus** (PDFs, the verification-stack papers, sequence specs, the larger
  dictionaries incl. `ccd-components.cif.gz`) is maintained separately.

## The non-negotiable boundary (restated so it travels with the specs)

Copyleft / no-license sources are **out-of-process differential oracles only, never vendored**:
gemmi (MPL/LGPL), HH-suite (GPLv3), molstar/BinaryCIF (no license). The scope stop is hard:
`foldparse` halts at the integer-encoded MSA stack and emits no pair representation, no
triangle/row-column attention, no frame diffusion. See `DESIGN.md` §"Licensing and provenance".
