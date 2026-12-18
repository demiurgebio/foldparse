# Changelog

All notable changes to foldParse are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **`foldparse`** 0.1.0 — the readers in one dependency: it re-exports `foldparse-model` and,
  behind the default features `binarycif`, `mmcif` and `pdb`, the three readers. No code of
  its own; `no_std + alloc`, no dependencies outside foldParse.

## [0.1.0]

First public release. On crates.io: `foldparse-msgpack`, `foldparse-model`, `foldparse-codecs`,
`foldparse-binarycif`, `foldparse-mmcif` and `foldparse-pdb`. On PyPI: the `foldparse` wheel.
`foldparse-msa` is in the repository, not published to crates.io.

### Added
- **`foldparse-codecs`** — the seven BinaryCIF codecs. `no_std + alloc`,
  zero external dependencies. Full-domain Lean proofs on four integer cores (Delta decode and
  roundtrip; RunLength expansion core; IntegerPacking encoder roundtrip against the sentinel
  decode spec; the FixedPoint integer overflow guard) and bounded Kani no-panic/OOB harnesses
  on all seven. `decode_encoded_data` decodes one column from its `EncodedData` map and refuses
  a column longer than the caller's limit; `Encoding` and `OwnedEncoding` are
  `#[non_exhaustive]`. Decode and encode fail with one error type, `CodecError`, which
  `BinarycifError::Codec` carries. FixedPoint decodes to the quotient by its factor, so a
  three-decimal coordinate is the `f64` its mmCIF text parses to.
- **`foldparse-msgpack`** — a minimal `no_std`, zero-dependency MessagePack reader and writer.
  Nesting is capped at 64 arrays and maps; a 65th is an error, empty or not.
- **`foldparse-model`** — the columnar `AtomArray` model: dual label/auth
  identifiers as parallel columns, assembly expansion with operator-expression Cartesian
  products (counted against the atom limit before any copy is composed; at most 16 groups),
  the atom37 projections, and an f64 content fingerprint that hashes every NaN alike;
  `==` takes a NaN as equal to a NaN. atom37 is the slot map
  only (AF2 amino acids with `MSE` as `MET`, the AtomWorks nucleotide tokens, and their
  union), with no token class index; an unresolved atom fills no slot; each projection takes
  a row cap and refuses more rows (the wheel's is 524,288). The model README lists
  what it does not implement. `CifValue<T>` and `Presence` carry CIF's present, `.` and `?`
  apart. `AtomArrayBuilder` is built by struct literal, so a column added later is a
  breaking change; `Hierarchy` is `#[non_exhaustive]`. `StringColumn`'s constructors return
  a `Result`: `from_parts` checks its parts, and past 4 GiB of distinct strings a column is
  an error. `AtomArray::select_altloc` keeps every alternate location (`Altloc::All`) or one
  conformer at each residue position, the first altloc id met or the one of highest
  occupancy, with every atom that has no id; two residue types at one position count as one.
- **Toolchain.** msgpack, model and codecs build on stable Rust 1.85 and the parsers on
  1.93, their `rust-version`, checked by `make msrv`. The workspace is built, linted and
  proved on a pinned nightly (`rust-toolchain.toml`), the one Kani needs.
- **`foldparse-binarycif`** — the BinaryCIF container reader, including assembly expansion.
  `assembly` expands the model a `ModelSelector` names to at most the file's
  `max_assembly_atoms` atoms (2^26 by default) and returns it with the model's number;
  `assembly_from` expands a model the caller gives. An absent `id` or matrix column of
  `_pdbx_struct_oper_list`, a masked or unparseable matrix cell and a duplicate operator id
  are errors. A string the file holds once is charged
  to the decode budget before a read copies it per row, per model or per assembly copy, and
  is parsed or upper-cased once however many rows name it.
- **`foldparse-mmcif`** — a clean-room CIF 1.1 / DDL2 mmCIF text reader and writer. Both
  readers read `_atom_site` strictly and alike: a missing dictionary-mandatory item, a
  malformed `label_seq_id` and a duplicate block, category or data name (in BinaryCIF, a
  duplicate category or column the reader looks up) are errors, and `type_symbol` and
  `label_comp_id` are upper-cased. In both, `atom_array` reads one model and refuses an
  ensemble, `atom_array_model` reads one model, `atom_array_models` every model, and
  `atom_array_rows` and `model_column` every row with its model number (Models, below); a
  model number that is not an integer is an error. In both, a `.` or
  `?` coordinate and a coordinate, occupancy or B that is not a finite number are errors,
  but for two NaNs: a `nan` B on any atom, and an unresolved atom as AtomWorks writes one,
  all three coordinates `nan` and occupancy 0, read with NaN coordinates. The text reader
  refuses a `loop_` whose tags name two categories. It reads a bare value that starts with
  `[` or `]` and refuses a CIF 2.0 file. `to_mmcif` returns a `Result` and refuses a value or
  block name the text cannot carry; it writes both NaNs as `nan`. It
  writes one model, `pdbx_PDB_model_num` 1 on every row.
- **`foldparse-pdb`** — a reader and writer for the coordinate records (`ATOM`/`HETATM`) of the
  legacy PDB format, with real hybrid-36 proved by Kani over all `i32` at both PDB widths.
  `parse_models` reads an ensemble one model per `MODEL` record, `parse_model` one of them
  and `parse_rows` every atom with its serial and the `MODEL` spans, an empty one included;
  `parse` refuses an ensemble rather than merge it. In a file with `MODEL` records, an atom
  outside every `MODEL`/`ENDMDL` span is an error in each. A blank occupancy or B reads its
  default; any other number that is not finite is an error, but for the same two NaNs. A
  residue name written as a `~` alias reads as the long name its `HETNAM` record gives.
  A blank element column reads the symbol from atom-name columns 13-14 when that is one of the
  118 elements or deuterium, and reads empty otherwise (`OD1` is no element); the four-character
  `H` rule stays.
  `to_pdb` writes `auth_seq_id` as resSeq, so waters and ligands keep their numbers.
  It returns an error, and `write_pdb` raises `ValueError`, for a value that does not fit its
  column, a non-finite number (a NaN B and an unresolved atom's included) or a non-ASCII character,
  rather than write a shifted record.
- **Models.** A model is a maximal run of `_atom_site` rows sharing one
  `pdbx_PDB_model_num`, or a PDB `MODEL` … `ENDMDL` span, possibly empty. A number that comes
  back after another model's rows, and a PDB serial given twice, are errors in every reader
  that groups models (`ModelError::NonContiguousModel`, `PdbError::DuplicateModelSerial`),
  whichever model is asked for. `ModelSelector` names a model by position from either end
  (`Nth`, `NthFromLast`) or by number (`Number`), or asks for the only one (`Only`); a model
  that is not there is `ModelNotFound`, listing the numbers that are. Every model read is a
  `Model`: its number, `number_assumed` where the file gives none, and its atoms. The raw
  readers (`atom_array_rows` with `model_column`, `parse_rows`) refuse no numbering.
- **`foldparse-msa`** — FASTA, a3m and Stockholm readers. `parse_stockholm` reads one
  alignment and refuses a multi-family file rather than cut it to the first family.
- **`foldparse-python`** — PyO3 bindings whose readers return Python `AtomArray`s, with
  bit-exact float64 coordinates alongside the float32 `.coord`, imported as `foldparse`.
  `bit_exact_coords`, `has_bit_exact_coords` and `from_biotite` ignore a `coord_f64` that an
  edit to `.coord` has left stale. `write_mmcif` and `write_pdb` refuse columns holding
  more than one `model_num` or `MODEL` span. The single-array readers, `to_biotite`,
  `parse_assembly` and the atom37 projections refuse an ensemble; the readers and
  `parse_assembly` take `model=k`, the k-th model in file order, or `model_num=n`, the model
  numbered n, and an
  `AtomArray` carries its model's number as `pdbx_PDB_model_num`, a stack as `model_nums`,
  each beside `number_assumed`, true where the file gives no number.
  The `*_columns` dicts hold every row in file order with its `model_num`, and
  `split_models` and the stacks group them by the rule above, a PDB dict by its
  `model_spans`, so spans with one serial stay apart. The readers take `altloc=`:
  `"all"` (the default), `"first"` or `"occupancy"`. A stack refuses models that do not hold
  the same atoms. In an `AtomArray`, a water or ligand (no `label_seq_id`) takes the residue
  count the reader the wheel targets gives it, and `res_id_present` keeps the null, which `from_biotite` gives back; the column
  dicts keep the sentinel. The extra for `AtomArray`s takes versions 1.5 to 2.x. In the
  string lists of the atom columns, the atom37 names and `bcif_categories`, the rows of one
  dictionary entry are one `str` object. The conversions to `AtomArray`, `CIFBlock` and
  `CifBlock` refuse fixed-width string arrays over the read's decode budget before making
  them; an assembly's may also hold 16 bytes per character of its strings. The extension
  links no numpy binding: it returns each numeric column's bytes, and the package makes the
  numpy array. The wheel and the sdist carry `THIRD-PARTY-NOTICES`, the licence texts of the
  crates the wheel links, the Rust standard library's among them, and a licence expression
  that names each of their licences. Built
  with maturin (`make python-dist` builds, scans and installs the wheel and sdist); on PyPI,
  not on crates.io.
- **Limit refusals name the limit.** Every error that refuses input for crossing a limit
  says which limit, its value, and what the input reached (or where it was stopped), in
  `Display` and in the Python `ValueError`.
- **Errors can grow.** Every public error enum, and each struct-like variant of one, is
  `#[non_exhaustive]`: a field added later is not a breaking change, and another crate
  matches a variant with `..`. `ModelError::column_length_mismatch`,
  `ModelError::assembly_too_large` and `ModelError::non_contiguous_model` build the variants
  a caller outside `foldparse-model` gives or compares.
  `BinarycifError::DecodedSizeTooLarge` names its limit as a `DecodeBudgetLimit`, which
  `Limits::decode_budget_limit` returns.
- **Input limits are the caller's.** `foldparse-mmcif`, `foldparse-pdb` and
  `foldparse-binarycif` each have a `Limits` whose default is the crate's `MAX_*` constants;
  `parse_with_limits`, the `_with_limits` model readers and `File::with_limits` read under
  the caller's, and the Python readers take the same fields as keyword arguments, the
  column readers no `max_models` (`parse_assembly`'s `max_atoms` may pass 2^26). A refusal
  names the field and the value in force. MessagePack nesting, codec-chain depth and the codecs'
  2^26-element decode cap stay fixed (`DESIGN.md`, Input limits).

### Validated
- BinaryCIF decode is compared column by column against the reference decoder
  (`make differential`, `make m2-sweep`). No count from
  it is published: no run kept the input list a count needs.
- The legacy-PDB reader is differentially tested against an independent reader
  (`make pdb-oracle`): 8 RCSB structures fetched 2026-12-03, 40,578 atoms, and 4 PDB-REDO
  entries fetched 2026-12-07, 31,949 atoms, zero disagreements, coordinates within 1e-3 Å.
  The id lists and file checksums are in `tests/data/pdb-oracle/`.
- The mmCIF text reader is differentially tested against an independent reader's CIF table
  layer (`make mmcif-oracle`), every `_atom_site` value the reader keeps, row by row: 12 RCSB
  entries fetched 2026-12-09, 295,795 atoms; the 4 PDB-REDO entries of `make pdb-oracle`,
  31,949 atoms; the repro ledger's first 200 entries fetched 2026-12-10, 1,363,474 atoms. Zero
  disagreements, numbers bit-equal and text exact. The id lists and file checksums are in
  `tests/data/mmcif-oracle/`.
- libFuzzer targets (`foldparse-codecs/fuzz`) carrying roundtrip and no-panic oracles.

[0.1.0]: https://github.com/demiurgebio/foldparse/releases/tag/v0.1.0
