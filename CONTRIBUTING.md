# Contributing to foldParse

Contributions are welcome. This file covers the one rule that is unusual here, then the
practical mechanics.

## The one rule: never blur *tested* and *proved*

foldParse's credibility rests on this distinction, so it is enforced mechanically as well as
socially.

- **Proved** means a machine-checked theorem from exactly two tools: **Kani** (bounded model
  checking on the real compiled Rust — always "proved up to bound N", never unqualified) or
  **Lean 4 via Charon/Aeneas** (full-domain, with soundness gated on
  `#print axioms ⊆ {propext, Classical.choice, Quot.sound}`).
- **Tested / validated** means everything from running the code: doctests, known-answer
  vectors, differential comparison against independent implementations, the archive sweep,
  fuzzing. Strong and layered — but sampling, not proof.

A parser has unbounded input, strings, floats, and a heap, so the proved tier is deliberately
small: the pure-integer codec cores. Anything touching floats, strings, or unbounded state is
labelled **tested**, never "proved".

**A green build is not a proof.** Do not report "proved" off `cargo test` or `lake build` — only
off a passing Kani harness (unwinding-assertion clean) or a Lean spec with a clean
`#print axioms`.

### The claims gate

`reference/verification-claims.tsv` is the single machine-readable source of truth for what each
codec proves. `scripts/claims-check.sh` (part of `make check`) checks that every row names a
theorem that **exists and carries the axiom gate**, that every codec and harness has a row, and
that a row's rendered claim does not exceed the proof tier its key encodes. The README's table
is generated from it, and DESIGN.md's crate graph from the workspace — **do not edit either
by hand.** It also checks the documents' prose: the crates, Lean theorems and files they name
exist, and their counts of codecs and proved cores match the manifest (the script's header lists
every rule).

If you strengthen a proof, add or remove a crate, update the manifest row or the workspace and
regenerate with `scripts/claims-check.sh --write`. If the gate rejects your claim, the claim is
wrong, not the gate.

## Hard boundaries

- **No `unsafe`.** The workspace denies `unsafe_code`, and `make lint` refuses an
  `#[expect(unsafe_code)]` in any file. Reinterpret bytes with `from_le_bytes`, never a transmute.
- **No panics on the product path.** The clippy floor denies `unwrap`, `expect`, `panic`,
  indexing, and unchecked arithmetic outside `#[cfg(test)]`. Attacker-controlled header maths
  (sizes, offsets, loop products) must not overflow or index out of bounds.
- **Minimal dependencies.** The published crates have zero external dependencies and are
  `no_std + alloc`. Adding one to a published crate needs a strong argument.
- **Never vendor copyleft or unlicensed code.** Such sources may serve only as
  out-of-process oracles. Build clean-room from the published spec; match the reference
  *behaviour*, never copy its source. `reference/MANIFEST.md` lists what is safe to vendor and
  under which licence.

## Running the gates

```sh
make hooks     # once per clone: make check refuses to run without the git hooks
make check     # the everyday gate
make verify    # check + the Kani proofs
make kani      # proofs only (selective: re-proves what changed)
make fuzz      # bounded fuzz smoke over every target
```

`make check` must pass before a PR. `make verify` is worth running if you touched a codec.

Note that `foldparse-python` is **excluded from the workspace**. `make check` cargo-checks
it but does not run its full suite — use `make python` for that.

## Tests should bite

A test that passes on the first run has not yet earned trust. Where practical, verify a new test
fails against the bug it is meant to catch (revert the fix, watch it go red, restore).
`cargo-mutants` (`make mutants`) is how we check the suite bites in bulk.

## Commit and PR

Describe what the code *does*, not the process that produced it. Keep claims at their exact
scope — the same discipline the README is held to.
