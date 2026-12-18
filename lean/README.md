# `lean/` — the Aeneas→Lean full-domain proof leg

The unbounded, full-domain verification tier (L5). **Zero footprint in the shipped
crates** — this is a separate, non-Cargo `lake` project, fed Charon/Aeneas LLBC.

## The pipeline

`scripts/aeneas-extract.sh` runs it end to end:

1. `charon cargo --preset=aeneas` extracts the **unmodified** `foldparse-codecs`
   MIR → LLBC.
2. `aeneas -backend lean` emits the functional model (`Foldparse/Funs.lean`).
3. Hand-written `*Spec.lean` theorems discharge each extracted function against
   Mathlib (`DeltaSpec.lean`, `EncodeSpec.lean`, `RunLengthSpec.lean`,
   `IntegerPackingSpec.lean`, `FixedPointSpec.lean`).

The toolchain (Charon + Aeneas) is an **external, build-from-source dev dependency** — it is not
vendored. The `lakefile.lean` finds Aeneas's Lean base lib via `AENEAS_LEAN_DIR` (default
`../../aeneas/backends/lean`, an Aeneas checkout beside this repository), which transitively pins
Mathlib at the toolchain version — so we `require aeneas` and never a separate `require mathlib`.

## The soundness gate — never a green `lake build`

Each public `*_spec` theorem carries:

```lean
/-- info: 'foldparse_codecs.accumulate_i32_decode_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms accumulate_i32_decode_spec
```

`lake build` fails on any drift of the axiom basis from
`{propext, Classical.choice, Quot.sound}` — a stray `sorryAx` a green build would
absorb silently trips the `#guard_msgs`. `scripts/lean-gate-coverage.sh` (run by
`make verify-lean`) additionally asserts **coverage**: every `*_spec` has such a
gate, so a new spec cannot dodge the check. The TCB is the Lean kernel +
Charon/Aeneas extraction faithfulness + spec faithfulness + the hand-written
models in `Foldparse/Builtins.lean` — stated out loud.

## Scope (what reaches L5) — narrower than the wish-list

The aspiration is the pure-integer cores (Delta, RunLength, IntegerPacking,
FixedPoint-int). Reality, found by actually running the pipeline:
**Aeneas only models a simple-loop, pure-`Vec<i32>` subset.**
It cannot translate

- **floats** — `Column::F32/F64` → universe-metavariable errors; any function
  *returning* `Column` (e.g. `delta::decode`) therefore won't compile, so specs
  target the `Vec<i32>`-level helpers;
- **`?` / `continue` inside loops** — which silently drops the bodies of
  `run_length::decode`, `integer_packing::decode_stream`,
  `interval_quantization`/`string_array::decode`;
- strings/recursive types and derived `Debug`/`Clone`/`PartialEq` impls.

So **proved at L5 today: the full Delta core, both directions** —
`accumulate_i32` (decode = wrapping prefix sum, value-level correct) *and* the
`encode ∘ decode = id` roundtrip (`EncodeSpec.delta_roundtrip_spec`), over the
whole `i32` domain — and one core each of RunLength (the expansion length),
IntegerPacking (the encode roundtrip) and FixedPoint (the integer overflow
guard). `reference/verification-claims.tsv` names the theorem behind each.
Delta's encode side needs `slice::first` + the `Skip` adapter, and FixedPoint the
`?` operator on `Option`, which Aeneas.Std lacks; we supply faithful models in
`Foldparse/Builtins.lean` (a documented spec-TCB addition, stripped into
`Funs.lean` by `scripts/aeneas-extract.sh`) — a local workaround.

FixedPoint-int is the encode-side i32 overflow guard
`fixed_point::checked_scale_i32(i64,i64) -> Option<i32>` (the format stores Int32,
so an encoder must check that the scaled value fits), proved full-domain in
`Foldparse/FixedPointSpec.lean`: returns `some(factor·v)` iff the product fits
i32, else `None`, ∀ i64. FixedPoint *decode* is float, so permanently
tested-tier; "FixedPoint-int" means this guard, not decode.

RunLength decode would need its control flow refactored to be
Aeneas-extractable; until then it stays **tested** (Kani-bounded no-panic +
differential + fuzz), never **proved**. IntegerPacking *decode* stays Kani-tier
because its `i<n` `?`-in-loop **is** the security check, never refactored to
suit the tool. The float/string codecs are tested-tier permanently. **ByteArray** does
**not** reach L5 either: it tops out at bounded-Kani no-panic/no-OOB.

## Build (opt-in)

```sh
AENEAS_LEAN_DIR=… make verify-lean   # coverage gate + lake build + per-spec axiom gates
scripts/aeneas-extract.sh            # regenerate Foldparse/Funs.lean from the crate
make lint-lean                       # advisory Mathlib environment linter (reports, never fails)
```

Needs the Lean toolchain (`elan`; pinned in `lean-toolchain`) **and** a built
Charon+Aeneas checkout (see `AENEAS_LEAN_DIR` above). First build pulls Mathlib
oleans via `lake exe cache get` (run automatically by lake on first `verify-lean`,
or run it once in `lean/`).
