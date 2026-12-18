# Notes for agents

`DESIGN.md` is the design; `CONTRIBUTING.md` has the rules and the gates a contributor runs.

## Gates

The tools `make check` needs are listed at the head of the `Makefile`.
Beyond that list, `make *-oracle` and `make fuzz-seed` need python3, and `make python` needs
python3.12 and maturin (`PYTHON=` names another interpreter). public-text-check scans only when
`PUBLIC_TEXT_PATTERNS` names the untracked pattern file; without it the scan is skipped.

## Claims

`make check` keeps the README's claims table in step with `reference/verification-claims.tsv`,
but does not re-run the proofs: `make kani` and `make verify-lean` do that, and they are the
authority.

Phrasing templates, used verbatim and never loosened: "proved no-panic (bounded, Kani, `len ≤ N`)";
"proved roundtrip (full-domain, Lean)"; "tested (differential vs an
independent oracle, N entries)"; "fuzzed (libFuzzer, N execs, no crash)", where N is the count the
committed run records. A cell that names nothing claims nothing.

## Kani

In-tree `#[cfg(kani)]` proof modules, `#[path]`-included into `src/lib.rs` so they reach
crate-internal items via `crate::`. They are invisible to normal builds, tests, and clippy, are
compiled only by `cargo kani`, and are never in the published dependency graph. A proof file
`proofs/delta.rs` is wired as:

```rust
#[cfg(kani)]
#[path = "../proofs/delta.rs"]
mod delta_proofs;
```

Each `#[kani::proof]` harness is added to `KANI_HARNESSES` in the workspace `Makefile`, and a new
codec gets a prefix case in `scripts/kani-impact.sh`, so `make kani` re-proves a harness only when
its impact set changed. `make check` fails on a harness that is not in `KANI_HARNESSES`.

## Clean room and oracles

Read the spec, write the Rust; never vendor code. Copyleft or unlicensed sources are
out-of-process differential oracles only: run them, never port or commit their code or their
examples. `reference/MANIFEST.md` lists the oracles and the one vendored test suite. Oracles run
unmodified from pinned packages: never edit or port them, not even to dodge a pin.

## Dependencies

No MessagePack or serialization crate, not even as a dev-dependency: `foldparse-msgpack` is
hand-rolled. Property tests are hand-rolled too, not proptest (`foldparse-codecs/src/tests.rs`).
