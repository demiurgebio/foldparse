# Design — foldParse

## The crate graph

A virtual Cargo workspace. Each crate, and the foldParse crates it depends on at run time:

<!-- BEGIN crate-graph: generated from the workspace by `scripts/claims-check.sh --write`; do not edit by hand -->
```text
foldparse-msgpack
foldparse-codecs     → foldparse-model, foldparse-msgpack
foldparse-model
foldparse-binarycif  → foldparse-codecs, foldparse-model, foldparse-msgpack
foldparse-mmcif      → foldparse-model
foldparse-pdb        → foldparse-model
foldparse            → foldparse-binarycif, foldparse-mmcif, foldparse-model, foldparse-pdb
foldparse-msa
foldparse-python     → foldparse-binarycif, foldparse-mmcif, foldparse-model, foldparse-msa, foldparse-pdb
```
<!-- END crate-graph -->

Every crate but `foldparse-python` is `no_std` + `alloc`, and has no external dependency.

Dev-only / proof-only — **never in the published dependency graph**, audited with `cargo deny
--exclude-dev`:

```text
foldparse-codecs/fuzz/  publish=false, own Cargo.toml — libfuzzer-sys + arbitrary
proofs/    in-tree #[cfg(kani)] modules in foldparse-codecs and foldparse-pdb, #[path]-included — compiled only by `cargo kani`
lean/      separate non-Cargo lake project (lakefile.lean), fed Charon/Aeneas .llbc — zero Cargo coupling
```

**Why this shape — three decisions, each load-bearing:**

1. **Two codec crates, not one, not seven.** The 7 codecs only ever compose as one decode pipeline
   and share one error type → **one crate** (`foldparse-codecs`). The MessagePack reader is a
   distinct, reusable engine below it → its own crate (`foldparse-msgpack`). Crate-per-codec
   (RustCrypto's per-algorithm pattern) is wrong here: BinaryCIF codecs are *never* chosen à la
   carte, and seven fragments fragment the proof harness for nothing. A small `no_std`, zero-dep
   crate is dramatically more Kani/Lean-tractable —
   **verification isolation is the decisive criterion.**

2. **`foldparse-python` is a separate crate, outside the workspace,** built only via Maturin. The
   core stays `no_std`/minimal, and the wheel's dep graph (pyo3) is *independently*
   `cargo-deny`-auditable.

3. **Metrics and chemistry are not in this repository.** They live in foldaudit, which depends on
   foldParse; a parsing consumer shouldn't compile metrics.

---

## The distinction that governs everything: tested vs. proved

We keep two words apart and never blur them. It is the one rule the whole project is held to.

**Tested / swept** is evidence from *running the code on inputs*: doctests, known-answer vectors,
differential comparison against an independent, out-of-process oracle, conformance sweeps, and
coverage-guided fuzzing. The evidence is strong and layered, but it is **sampling, not proof**. A
conformance sweep attains *breadth*, not exhaustion — it is a finite computation over enumerated
inputs, never a machine-checked theorem, and this document never calls it one.

**Proved** is a machine-checked theorem from one of exactly **two** formal tools, used only with the
exact scope stated in the matrix:

- **Kani** — a bounded model checker (drives CBMC) that runs on the **real compiled Rust**. A Kani
  proof is exhaustive over a **bounded symbolic slice** — a width of input — not the full input
  domain. It honors real overflow and wrapping; you cannot lie to it with an `assume`.
- **Lean 4 via Charon/Aeneas** — **unbounded**, full-domain proofs, with **zero** footprint in the
  shipped crate. Charon extracts Rust MIR → LLBC; Aeneas gives a functional model; the proofs live
  in `lean/` against Mathlib. The soundness gate is `#print axioms` ⊆
  `{propext, Classical.choice, Quot.sound}` — **never a green `lake build`**.

> **A parser is not number theory.** It has unbounded input length, heap, strings, and floats. Lean
> **cannot** model floats (no sound float semantics), strings/UTF-8, or the heap. So the "proved"
> tier is *smaller* here, and the "tested" tier carries more of the load. The honest consequence:
> the **pure-integer codec cores** reach the proved bar (Delta, RunLength, IntegerPacking and
> FixedPoint-int on the specific cores/directions Aeneas extracts; all seven codecs bounded-Kani
> no-panic). Everything touching floats, strings, or unbounded text tops out at
> **bounded-Kani no-panic + differential + fuzz**, and is *labelled that way* — "tested," never
> "proved." A `PROOF:` label in a test name pins a *property*; it is not a machine proof.

---

## The lint floor (enforced, not asserted)

Every member denies `unsafe_code` and carries the always-on clippy lints. The no-panic floor —
`unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `arithmetic_side_effects`,
`unreachable`, `todo`, `panic_in_result_fn` — is denied on the product path; oracle and test code
use asserts freely.

**Lints REDUCE panic sites; they do not PROVE panic-freedom** — the compiler still inserts
`panic_bounds_check`. Three things actually establish it: (a) Kani (sound, bounded — the L4 layer);
(b) **checked arithmetic returning `Result`/`Option`** so there is no panic site to reach — the
discipline the deny-set *forces*; the `no-panic` crate is too fragile to be primary. `no_std`
shrinks the panic surface; `alloc` reintroduces `handle_alloc_error`. `cargo-mutants` proves the
tests bite (especially the `Result` error branches). The `make check` gate cross-builds a `no_std`
member to a bare-metal target so a stray `std::` path on the product line fails locally.

Note one deliberate split from the general form: elsewhere `arithmetic_side_effects` is *not* denied
because the arithmetic is the proven subject. Here it **is** denied, because parser/header
arithmetic is attacker-controlled size math (declared lengths and counts, loop-length products)
where overflow is an exploit primitive, not a proven quantity — checked/saturating arithmetic
returning `Result` is the contract.

---

## The shared data model — `foldparse-model`

**Struct-of-arrays, columnar.** Parallel `Vec`s (x/y/z as `f64`, occupancy, B-iso, serial, element).

**One NaN.** A coordinate, occupancy or B a reader cannot use is an error, never a silent
default. Two NaNs are read, stored as `f64::NAN`'s bit pattern: a B of `nan` on any atom, and
the coordinates of AtomWorks' unresolved atom (three `nan` coordinates, occupancy 0). B takes
no part in which atoms are unresolved, and a file's NaN B is NaN, not 0. A NaN occupancy, and a
NaN coordinate on any other atom, are errors in every reader and layer
(`foldparse_model::misplaced_nan`). `to_mmcif` writes a NaN B as `nan`; `to_pdb` refuses it. The
fingerprint hashes any NaN as that pattern, and `==` takes NaN as equal to NaN.

**Store both identifier systems — neither is derivable from the other:**

- `label_*` — wwPDB-canonical: chains A,B,…; residues from 1; **no insertion codes**; `label_seq_id`
  is **null for waters/ligands/non-polymers**; all waters share one `label_asym_id`.
- `auth_*` — author/legacy: matches the PDB file + the literature; **carries insertion codes**;
  `auth_seq_id` is a *string/code* (may be non-numeric or negative); always present.

**Residue identity key = `(auth_asym_id, auth_seq_id, pdbx_PDB_ins_code)`** — the ins-code is
*in the key* because `auth_seq_id` alone is not unique (100, 100A, 100B). The polymer-only label key
`(label_asym_id, label_seq_id)` fails for non-polymers; fall back to the author key.

**First-class, never destructively merged:** altloc, insertion codes, microheterogeneity (same
`num`, different `mon_id`), multi-model (below). `struct_conn`
declared bonds (disulfides, covalent, metal coordination) are **not derivable from coordinates** and
are preserved; `conn_type_id` is the closed vocabulary {covale, covale_base, covale_phosphate,
covale_sugar, disulf, hydrog, metalc, mismat, modres, saltbr}.

**Models — one rule, two layers.** A model is a maximal run of `_atom_site` rows sharing one
`pdbx_PDB_model_num` (mmCIF, BinaryCIF), or a `MODEL` … `ENDMDL` span, possibly empty (PDB). A
number that comes back after another model's rows, and a PDB serial given twice even on adjacent
spans, are refused: the file does not say whether those rows are one model or two. The formats
agree only on inputs both can express. One grouping, `model_runs` in `foldparse-model`, serves
both CIF readers; it scans the whole column whatever model is asked for, so every selector
refuses the same files, and checks, in file order, a number coming back and `max_models`. A
model is selected by position (`ModelSelector::Nth`, `NthFromLast`) or by number (`Number`),
never one integer for both, and every result carries its number (`Model`; `number_assumed` where
the file gives none). Below the grouping, the raw layer (`atom_array_rows` with `model_column`;
PDB `parse_rows`) reads every row with its number and refuses no numbering, so no file is
unreadable for how its models are numbered. PDB's raw layer also keeps the spans, each
`MODEL` record's serial and atom count: a list, not a span index per row, because only a list
holds an empty span and its serial; where a file has `MODEL` records, it is what `model_spans`
returns.
The wheel's PDB dict carries it (`model_spans`), so the dict's models are its spans, and MD
frames that repeat their serials read one model per frame there.

**Assemblies — bounded.** `pdbx_struct_assembly_gen.oper_expression` is a mini-language: list
`(1,2,5)`, inclusive range `(1-4)`, and **Cartesian product** of adjacent groups `(1-60)(61-88)` =
60×28 = 1680 operators → easily millions of atoms.
**Generate transforms on demand under a bounded copy cap**; never materialise eagerly.
**Composition order is a flagged conflict**: implement `combined = M_left · M_right` per the wwPDB
reference and **unit-test against a known capsid entry** rather than trusting prose. Assembly
translations are *not* wrapped to [0,1).

**Model invariants to verify (Kani + property/fuzz):** every `(start,len)` satisfies
`start + len ≤ parent.len()`; child ranges partition the parent contiguously; all annotation `Vec`s
and the coord array share length `n`; `label_*`/`auth_*` arrays are equal-length and index-aligned;
hierarchy ranges nest and order monotonically.

---

## Input limits

A reader refuses input past a limit rather than allocate for it. Each limit is one of two kinds.

**Movable: a resource limit, the caller's to set.** Each reader crate has one `Limits` struct,
`#[non_exhaustive]`, with a public `usize` field per limit; its `Default` is the crate's `MAX_*`
constants, and every function that takes no `Limits` reads under the default.

| Crate | `Limits` fields | Given to |
|---|---|---|
| `foldparse-mmcif` | `max_line_len`, `max_name_len`, `max_code_len`, `max_models` | `parse_with_limits`, `Lexer::with_limits`, `atom_array_model_with_limits`, `atom_array_models_with_limits` |
| `foldparse-pdb` | `max_models` | `parse_model_with_limits`, `parse_models_with_limits` |
| `foldparse-binarycif` | `max_decoded_bytes`, `max_decoded_bytes_per_input_byte`, `max_rows_per_input_byte`, `max_models`, `max_assembly_atoms`, `max_oper_sequences` | `File::with_limits` |

The text readers take the value per call. A BinaryCIF `File` holds it, because its views decode
lazily: a block, category or column read from the file carries the file's limits, so every read
over them applies those and none takes a new argument. `foldparse-model` takes its one limit as an
argument (`parse_oper_expression_with_limit`, `AssemblyGen::with_limit`). The wheel takes the
fields as keyword arguments of the same names, `max_atoms` for `max_assembly_atoms`, and
`max_residues` for its atom37 row limit. A refusal names the field and the value in force.

The BinaryCIF decode budget covers what a read copies as well as what it decodes. A string the
file holds once, and a read would copy per row, per model or per assembly copy, is charged
before the copy; so is a float printed as an identifier. Where a read only looks at such a
string (a number held as text, a name to upper-case, a chain id to match), it does so once for
each dictionary entry and not once per row; the encoder does the same, and in a list of
strings the wheel returns, the rows that name one entry share one `str` object. The wheel's
`AtomArray` and `CIFBlock` conversions make fixed-width arrays, every row as wide as its
column's longest string, and charge them to the read's decode budget before making any (after
a text read, `max_decoded_bytes` or a fixed 64 bytes per input byte); an assembly, which grows
with its copies and not its file, may also hold a fixed 16 bytes per character of its strings.

**Fixed: a structural guard, or a bound a proof rests on.** MessagePack nesting (64); a codec
chain's depth (8) and length (16); the codecs' decoded length (2^26, which `RowCount::MAX`
follows and the RunLength proofs are stated against); the groups of one `oper_expression` (16);
the 4 GiB of distinct strings a `StringColumn`'s `u32` offsets address; the block name the mmCIF
writer accepts. No `Limits` field reaches these, so each `len ≤ N` claim holds whatever a caller
sets.

---

## Text-parser round trip

**Round-trip reality, stated honestly:** byte-identical mmCIF round-trip is **not achievable**
(whitespace, quoting choice, loop-vs-pair layout, numeric reformatting, comment loss). The
guarantees we *do* claim: **writer byte-idempotence** (`write(parse(write(m))) == write(m)`;
mmCIF where residue names and elements are upper case, PDB where every atom has an element) and
**semantic round-trip** on modelled categories. Cross-writer byte identity is explicitly **not**
claimed — a "bit-identical roundtrip" posture does not transfer, and we say so.

An unquoted mmCIF value may start with `[` or `]`, which CIF 1.1 reserves; a leading `$` and the
words `stop_` and `global_` are still refused. So that a CIF 2.0 list cannot read as plain values, the
reader refuses a file that opens with the CIF 2.0 magic code.

---

## Verification & testing architecture

A five-layer pyramid. Every codec and format earns a row in the status matrix; a row that names
nothing in a column claims nothing in it.

```text
L5  Lean / Aeneas full-domain     ∀ in domain      — pure-integer cores Aeneas extracts (Delta decode+roundtrip; RunLength/IntegerPacking/FixedPoint cores)
L4  Kani bounded model checking   ∀ up to N         — every codec and hybrid-36: no-panic, no-OOB, termination, bounded roundtrip
L3  Differential oracle sweep     agrees-on-sample  — independent oracles, out-of-process
L2  Fuzzing (libFuzzer+arbitrary) ∃-sampled         — coverage-guided crashes/OOB/OOM + roundtrip
L1  clippy no-panic floor                           — reduced panic surface (the CI gate)
```

- **L4 Kani** gives no-panic / no-OOB within a bound (default checks: panic reachability, overflow,
  index-OOB, div0, UB), **termination** via unwinding assertions, and **bounded roundtrip** via
  `assert_eq!` over `kani::any()` (the s2n-quic `rfc_decoder` pattern). Bounded ≠ full — watch
  vacuous passes from over-constrained harnesses.
- **L5 Lean via Charon/Aeneas** is full-domain because the target is functions over mathematical
  integers. It **covers** the pure-integer cores Aeneas can extract — Delta (decode + roundtrip),
  RunLength's expansion core, IntegerPacking's encode roundtrip, FixedPoint's integer guard
  (precedent: jxl-rs' bit-reader proved panic-free + in-bounds over all inputs). It **cannot** cover
  the float/string codecs or the text parsers — floats, strings/UTF-8, heap, trait objects are
  outside the model. Soundness gate: `#print axioms` ⊆ `{propext, Classical.choice, Quot.sound}`;
  any `sorryAx` is disqualifying. **Never gate on a green `lake build`** (Lean #8840). TCB to state
  out loud: the Lean kernel + Charon/Aeneas extraction faithfulness + spec faithfulness.
- **L3** is the **conformance sweep** — parse each entry with both the Rust parser and the
  oracle, and compare. Each oracle is an independent reader run out of process.

**Master status matrix** — the *planned/required* verification tier per component (yes:
planned/required · partial: with the stated caveat · no: out of a tool's reach — *by nature*, not
backlog). This is the target map, **not** a record of what is proved today: for that,
`reference/verification-claims.tsv` is the authoritative, `make check`-gated source of truth. Read
the two together.

| Component | L1 floor | L2 fuzz | L3 oracle | L4 Kani | L5 Lean |
|---|:--:|:--:|:--:|:--:|:--:|
| ByteArray | yes | yes | yes | yes no-panic/OOB | partial: no-`unsafe` reinterpret only |
| FixedPoint | yes | yes | yes | yes | partial: int core only — float scaling not Lean-provable |
| IntervalQuantization | yes | yes | yes (tol) | yes + div0 guard | no: float |
| RunLength | yes | yes | yes | yes + **Σcount==srcSize** (critical: the format does not bound Σcount, so an unchecked decoder writes OOB) | yes pure integer |
| Delta | yes | yes | yes | yes + roundtrip + **wrapping_add required** (narrow-type correctness) | yes prefix-sum |
| **IntegerPacking** | yes | yes | yes | yes + roundtrip + **i<n sentinel-loop guard** (critical: a sentinel run with no residual reads OOB in an unchecked decoder — prime Kani target) | yes **best fit** |
| StringArray | yes | yes | yes | yes no-panic + bounds | no: UTF-8/heap |
| mmCIF parser | yes | yes grammar | yes | — | no: strings/heap |
| PDB parser | yes | yes grammar | yes | — | no: strings/heap |
| hybrid-36 | yes | n/a (Kani ∀) | yes golden vectors + PDB differential | yes **round-trip ∀ `i32` + no-panic (N=4,5)** | — |

**Per-codec obligation matrix:** the two decoder
requirements the format implies — RunLength Σcount==srcSize (else an OOB write) and the
IntegerPacking sentinel-loop i<n guard (else an OOB read) — are the primary Kani targets.

**Oracles.** Each is run out of process; none is called by the product.

| Surface | Oracle | Source |
|---|---|---|
| BinaryCIF codecs and decode | the ciftools-python decoder (MIT) | `ciftools` pinned in `scripts/oracle-requirements.txt` |
| hybrid-36 | none | its vectors are worked from the format's definition; Kani proves the round trip |
| legacy PDB | gemmi 0.7.5 | pinned in `scripts/gemmi-requirements.txt`; run and corpus in `tests/data/pdb-oracle/` |
| mmCIF text | gemmi 0.7.5's CIF table layer | pinned in `scripts/gemmi-requirements.txt`; run and corpus in `tests/data/mmcif-oracle/` |

---

## Licensing and provenance — the boundaries that never move

- **Clean-room from published specs only.** **Never vendor copyleft or unlicensed code** — such
  sources may serve *only* as out-of-process behaviour oracles. `reference/MANIFEST.md` lists the
  oracles and the one vendored test suite; the PDBx/mmCIF + DDL2 dictionaries are CC0.
- **Permissive deps only**, enforced by a `cargo-deny` allow-list (MIT/Apache-2.0/BSD-2-3/ISC/Zlib/
  Unicode-3.0). Audit the PyO3 wheel graph independently (`--exclude-dev`).
- **Scope stops at the integer-encoded MSA stack** (`[N_seq, N_match]` + insertion features).
  foldParse emits no pair representation, no outer-product-mean and no triangle or row/column
  attention.
- **Data provenance.** PDB/EMDB/BMRB are CC0; AlphaFold DB / ESM Atlas are CC-BY — clean.
  **Xaira X-Atlas/Orion are CC-BY-NC-SA** — one record poisons a commercial corpus; record
  provenance per-record and hard-segregate at ingestion.
