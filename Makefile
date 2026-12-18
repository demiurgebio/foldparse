# SPDX-License-Identifier: BSD-3-Clause
# foldParse — local gate runner and the source of truth for how foldParse is
# checked. `make check` is the everyday gate. The workflows in .github/workflows
# parallel these targets — keep them in sync.
#
#   make            same as `make check`
#   make hooks      install the git hooks (.githooks), once per clone; `make check`
#                   refuses to run without them.
#   make check      the gate: every target in check-gates' prerequisite list.
#   make lint       the lint gates of `make check` alone (what the pre-push hook runs).
#   make msrv       build each published library on the stable rustc its
#                   rust-version states (needs those toolchains installed once:
#                   the script names the rustup command).
#   make gen        regenerate the committed msgpack conformance test from the
#                   vendored kawanet suite (gen-check fails check if it drifts).
#   make kani       Kani symbolic proofs, run SELECTIVELY (re-proves only changed
#                   code; stamps in .kani-stamps/).
#   make verify     check + kani — the full local gate.
#   make verify-lean  Aeneas->Lean proofs + the #print-axioms soundness gate
#                     (opt-in; needs the Lean toolchain).
#
# Tooling, installed once as needed (all present in the dev image):
#   cargo install --locked kani-verifier --version 0.67.0 && cargo kani setup
#   cargo install --locked cargo-deny --version 0.20.2
#   make fuzz-tools   (the fuzz toolchain, cargo-fuzz and rustfilt, at the pins below)
#   cargo install --locked cargo-mutants --version 27.1.0
#   rustup toolchain install 1.100.0 --profile minimal -c clippy -t thumbv7em-none-eabi
#   scripts/msrv.sh --toolchain | xargs -n1 rustup toolchain install --profile minimal
#   shellcheck 0.11.0, shfmt 3.14.1, rumdl 0.3.4, yamllint 1.38.0, zizmor, jq, git,
#   g++ (libFuzzer), zip and unzip (python-dist), python3 with pip (ruff: scripts/ruff.sh
#   installs the pinned one);  elan/lake (Lean)
#
# The versioned tools are pinned exactly, in one place per environment, and bumped by
# editing that place and running the targets it serves: the Rust toolchain in
# rust-toolchain.toml (with Kani, above and in proofs.yml); cargo-fuzz and rustfilt in
# this file (CARGO_FUZZ_VERSION, RUSTFILT_VERSION); cargo-deny above and in ci.yml; the
# lint tools in scripts/install-lint-tools.sh and scripts/lint-requirements.txt; ruff in
# scripts/ruff-requirements.txt; the oracles' venv in scripts/oracle-requirements.txt and
# scripts/gemmi-requirements.txt (hashed: scripts/pip-hashes.sh prints a bumped entry);
# the Python binding's build and test venvs in scripts/python-requirements.txt; rustup-init
# in scripts/build-wheel-manylinux.sh; the actions and the manylinux image by digest in
# the workflows.

CARGO  := cargo
STAMPS := .kani-stamps

# Memory ceiling for the heavy test/proof targets (test, kani, mutants,
# differential). A runaway codec allocation or a CBMC blowup is killed inside its
# own cgroup at MEM_MAX (systemd scope) rather than escalating to a global OOM
# that fells the login session — see scripts/mem-guard.sh. Override per run: `make verify MEM_MAX=24G`.
MEM_MAX ?= 16G
GUARD   := MEM_MAX=$(MEM_MAX) scripts/mem-guard.sh

# Test-thread cap for the real-corpus targets. `cargo test` defaults to one
# thread per core (32 here); a corpus tier decodes a real column per thread, so
# 32 concurrent multi-MB decodes can still crowd memory even under the per-decode
# cap. Bounding the heavy corpus runs keeps concurrent decodes few; the fast unit
# suite (`make test`) stays fully parallel. Override: `make differential TEST_THREADS=4`.
TEST_THREADS ?= 8

# The no_std crates, cross-compiled to a bare-metal target to prove they are
# core(+alloc)-only: a dep-less lib builds to an rlib (no linker), so a stray
# `std::` path on the product line fails here even though the host build is green.
# Covers EVERY workspace member via `--workspace` — the crate set is derived from
# the workspace graph, not a hand-maintained list, so a new core crate is proved
# core+alloc-only automatically (the fuzz/python crates are `exclude`d from the
# workspace, so they are correctly out of scope).
NOSTD_TARGET  := thumbv7em-none-eabi

# The lint toolchains: the pin (rust-toolchain.toml) and 1.100.0, the house standard's,
# which has cargo's unused_dependencies lint. Clippy, rustdoc and rustfmt run
# --locked in a cleared environment, so the result is a function of the commit.
PIN             := $(shell sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
LINT_TOOLCHAINS := 1.100.0 $(PIN)
CLEAN_ENV       := env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS -u CARGO_BUILD_RUSTFLAGS -u RUSTDOCFLAGS
FUZZ_MANIFEST   := foldparse-codecs/fuzz/Cargo.toml
PYTHON_MANIFEST := foldparse-python/Cargo.toml

# foldparse-codecs' Kani harnesses, by name. `make kani` proves foldparse-pdb whole;
# fuzz-kani-check fails `check` on a proof that neither covers.
KANI_HARNESSES := delta_roundtrip_i32 delta_decode_no_panic \
                  integer_packing_decode_no_panic integer_packing_roundtrip_i8_sentinels \
                  run_length_decode_no_panic run_length_bomb_cap_rejects run_length_decode_run_correct \
                  byte_array_decode_no_panic byte_array_rejects_misaligned byte_array_roundtrip_i32 \
                  fixed_point_decode_no_panic_f64 fixed_point_decode_no_panic_f32 fixed_point_rejects_bad_factor \
                  interval_quantization_decode_no_panic interval_quantization_rejects_low_numsteps \
                  string_array_decode_no_panic

# Float-output codec no-panic harnesses run with --no-overflow-checks: CBMC's
# NaN/inf float checks are IEEE value questions (not Rust panics), and value
# semantics are covered by the tested tier (differential/fuzz). These prove
# Rust-panic-/memory-safety. Integer codecs keep full overflow checks.
KANI_NOOVF := fixed_point_decode_no_panic_f64 fixed_point_decode_no_panic_f32 \
              interval_quantization_decode_no_panic

.PHONY: all check check-gates lint lint-fast hooks hooks-check verify fmt lints clippy lint-md lint-sh lint-yml lint-py gen gen-check claims-check claims workspace-invariants fuzz-kani-check milestone-check doc-check public-text-check test doc nostd msrv deny sbom sbom-check \
        excluded-check kani kani-force verify-lean funs-freshness lint-lean fmt-fuzz clippy-fuzz fuzz-tools fuzz-build fuzz fuzz-seed fuzz-cov-report mutants differential m2-sweep archive-harness \
        mmcif-differential pdb-differential pdb-roundtrip pdb-oracle mmcif-oracle repro python python-dist python-deny help

all: check

help:
	@echo "foldParse gates:"
	@echo "  make hooks       install the git hooks, once per clone (make check needs them)"
	@echo "  make check       the gate: every target in check-gates' prerequisite list"
	@echo "  make lint        the lint gates alone: format, lints-gate, clippy matrix, doc, Markdown, shell, YAML, Python"
	@echo "  make doc-check   self-test, then no dead path to a .md and no orphaned .md in the tracked tree"
	@echo "  make public-text-check  scanner self-test, then (with PUBLIC_TEXT_PATTERNS=<untracked file>) tracked + packaged files for other parsers' names and private material"
	@echo "  make msrv        build each published library on its stated stable rust-version"
	@echo "  make gen         regenerate the msgpack conformance test from the vendored suite"
	@echo "  make claims      regenerate the README claim table and DESIGN.md's crate graph"
	@echo "  make deny        cargo-deny (advisories + permissive license allowlist + source lockdown)"
	@echo "  make sbom        per-crate tree + zero-EXTERNAL-dep assertion on every published crate"
	@echo "  make nostd       cross-build the no_std crates for $(NOSTD_TARGET)"
	@echo "  make kani        Kani proofs, selective (re-proves only changed code)"
	@echo "  make verify      check + kani (full local gate)"
	@echo "  make verify-lean Aeneas->Lean proofs + axiom gate (opt-in; needs Lean)"
	@echo "  make mutants     cargo-mutants on the product crates (proves the tests bite)"
	@echo "  make differential  foldParse vs mol*/ciftools oracle over the real .bcif corpus (needs venv+corpus)"
	@echo "  make m2-sweep    conformance sweep -> disagreement-count table"
	@echo "  make archive-harness  full-archive test harness vs a gzipped mirror: decode-scan + roundtrip + file-roundtrip + conformance (batched/parallel/resumable; needs venv for conformance)"
	@echo "  make fuzz-tools  install the pinned fuzz toolchain, cargo-fuzz and rustfilt"
	@echo "  make fuzz-build  build the cargo-fuzz targets (separate workspace, pinned nightly)"
	@echo "  make fuzz        bounded fuzz smoke of every target (FUZZ_TIME=secs; seed via make fuzz-seed)"
	@echo "  make fuzz-seed   seed the corpus (real RCSB bcif + float bootstraps) so the smoke hits deep paths"
	@echo "  make fuzz-cov-report  merged per-file region% coverage of the corpus (fuzz/coverage/workspace.*)"
	@echo "  make repro       f64 content fingerprint of every structure vs the committed golden ledger (cross-platform reproducibility; fetches the ledger's 2,008 files)"
	@echo "  make pdb-differential  legacy PDB vs BinaryCIF AtomArray (author view; needs pdb+bcif corpora)"
	@echo "  make pdb-roundtrip  PDB writer round-trip: parse -> to_pdb -> parse is bit-identical (needs pdb corpus)"
	@echo "  make python-dist  build, scan and clean-install the wheel and sdist (after make python)"
	@echo "  make pdb-oracle  foldParse legacy-PDB reader vs an independent out-of-process reader (gemmi; needs gemmi + pdb corpus)"
	@echo "  make mmcif-oracle  foldParse mmCIF text reader vs an independent out-of-process CIF table (gemmi; fetches its three corpora)"

# The lint gates. The pre-commit hook runs LINT_FAST, the pre-push hook and CI's lint
# workflow run LINT_GATES.
LINT_FAST  := fmt lints lint-md lint-sh lint-yml lint-py
LINT_GATES := $(LINT_FAST) clippy doc

# check refuses to start without the hooks, then runs the gates in a sub-make, so that
# under -j no gate starts before the refusal.
check: hooks-check
	@$(MAKE) --no-print-directory check-gates

check-gates: $(LINT_GATES) gen-check claims-check workspace-invariants fuzz-kani-check milestone-check doc-check public-text-check test nostd msrv excluded-check deny python-deny sbom-check
	@echo "== foldParse: gates passed =="

lint: $(LINT_GATES)
	@echo "== foldParse: lint gates passed =="

lint-fast: $(LINT_FAST)

verify:
	@$(MAKE) --no-print-directory check
	@$(MAKE) --no-print-directory kani
	@echo "== foldParse: full local gate passed =="

hooks:
	git config core.hooksPath .githooks
	@echo "hooks: installed (.githooks: pre-commit runs make lint-fast, pre-push make lint)"

hooks-check:
	@if [ "$$(git config --get core.hooksPath)" != .githooks ] || \
	    [ ! -x .githooks/pre-commit ] || [ ! -x .githooks/pre-push ]; then \
	  echo "make check: the git hooks are not installed; run 'make hooks' first" >&2; exit 1; \
	fi

fmt:
	@echo "== FMT (workspace, fuzz, python) =="
	$(CARGO) fmt --all --check
	$(CARGO) fmt --manifest-path $(FUZZ_MANIFEST) --all --check
	$(CARGO) fmt --manifest-path $(PYTHON_MANIFEST) --check

# The repository side of the house lint standard: the vendored copy, generated blocks,
# inheritance, allowances, lint-silencing flags (.lints/std/lints-gate.sh says each).
lints:
	@echo "== LINTS-GATE (the house lint standard, .lints/standard) =="
	sh .lints/std/lints-gate.sh

# Every frame the code ships or is built in: both lint toolchains, debug and release,
# the host with all targets, the libraries on $(NOSTD_TARGET), the fuzz workspace and
# the python crate. There is no feature leg: foldparse's features gate re-exports only,
# and its default build has all of them on.
clippy:
	@echo "== CLIPPY (-D warnings; $(LINT_TOOLCHAINS); debug, release; host, $(NOSTD_TARGET), fuzz, python) =="
	@for tc in $(LINT_TOOLCHAINS); do for p in "" --release; do \
	  echo "-- clippy +$$tc $${p:---debug}"; \
	  $(CLEAN_ENV) $(CARGO) +$$tc clippy --locked $$p --workspace --all-targets -- -D warnings && \
	  $(CLEAN_ENV) $(CARGO) +$$tc clippy --locked $$p --workspace --lib --target $(NOSTD_TARGET) -- -D warnings && \
	  $(CLEAN_ENV) $(CARGO) +$$tc clippy --locked $$p --manifest-path $(FUZZ_MANIFEST) --all-targets -- -D warnings && \
	  $(CLEAN_ENV) $(CARGO) +$$tc clippy --locked $$p --manifest-path $(PYTHON_MANIFEST) --all-targets -- -D warnings || exit 1; \
	done; done

lint-md:
	@echo "== RUMDL (Markdown) =="
	rumdl check --fail-on error .

# Shellcheck and shfmt over every tracked script (.lints/sh/shell-gate.sh says how it finds them).
lint-sh:
	@echo "== SHELL-GATE (shellcheck + shfmt) =="
	sh .lints/sh/shell-gate.sh

# yamllint reads the tracked files only: given a directory it also reads gitignored venvs.
lint-yml:
	@echo "== YAMLLINT + ZIZMOR (--pedantic) =="
	yamllint -s $$(git ls-files '*.yml' '*.yaml' .yamllint)
	zizmor --pedantic .github/workflows/

lint-py:
	@echo "== RUFF (check + format) =="
	sh scripts/ruff.sh check .
	sh scripts/ruff.sh format --check .

# Regenerate the committed MessagePack conformance test from the vendored kawanet
# suite. Zero-dep by design (the no_std crate must not gain serde_json), so the
# JSON is compiled to hard-coded Rust asserts, same as the spec-derived golden
# vectors.
gen:
	@echo "== GEN (msgpack conformance test from vendored suite) =="
	scripts/gen-msgpack-suite-test.sh

# Fast staleness gate (no write) — fails check if the committed test drifts from
# the suite JSON, e.g. after a suite bump without `make gen`. Mirrors sbom-check.
gen-check:
	@echo "== GEN-CHECK (committed conformance test in sync with suite) =="
	@scripts/gen-msgpack-suite-test.sh --check

# The honesty gate: the per-codec verification claims (reference/verification-claims.tsv)
# and the README claim table generated from them must match the actual proof
# artifacts — a Lean spec, a Kani harness, a source module. Mirrors gen-check /
# sbom-check; fails `check` on any overclaim or drift (a public "proved" claim
# outrunning the proof that backs it). It also checks the
# documents' prose and DESIGN.md's generated crate graph.
claims-check:
	@echo "== CLAIMS-CHECK (self-test, then claims, crate graph and prose against the tree) =="
	@sh scripts/claims-check-selftest.sh
	@scripts/claims-check.sh --check

# Regenerate the README verification-claims table from the manifest (after editing
# reference/verification-claims.tsv) and DESIGN.md's crate graph from the
# workspace. gen/sbom-style writer half of claims-check.
claims:
	@echo "== CLAIMS (regenerate README claim table and crate graph) =="
	@scripts/claims-check.sh --write

# Assert every workspace member (derived from `cargo metadata`, not a hand list)
# carries the no_std attribute + the no-panic/attacker-math/cast floor, so a new
# crate cannot ship under-gated.
workspace-invariants:
	@echo "== WORKSPACE-INVARIANTS (every member carries no_std + the no-panic floor) =="
	@scripts/workspace-invariants.sh

# Every fuzz target is in FUZZ_TARGETS and every #[kani::proof] is run by `make kani`
# (KANI_HARNESSES, or a crate it proves whole).
fuzz-kani-check:
	@echo "== FUZZ-KANI-CHECK (self-test, then every fuzz target and proof in its gate) =="
	@sh scripts/fuzz-kani-check-selftest.sh
	@sh scripts/fuzz-kani-check.sh

milestone-check:
	@echo "== MILESTONE-CHECK (self-test, then no plan M-number in the tree) =="
	@sh scripts/milestone-check-selftest.sh
	@sh scripts/milestone-check.sh

doc-check:
	@echo "== DOC-CHECK (self-test, then no dead or orphaned Markdown) =="
	@sh scripts/doc-check-selftest.sh
	@sh scripts/doc-check.sh

# Nothing that must stay out of a public repository is in what ships: other parsers'
# names (unless scripts/public-text-allowlist.tsv lists the file) and private material.
# The patterns are untracked and hold the words themselves; give the path as
# PUBLIC_TEXT_PATTERNS=... . Without it the scan is SKIPPED and says so, since CI and
# a fresh clone do not have the file; the self-test of the scanner runs either way.
public-text-check:
	@echo "== PUBLIC-TEXT-CHECK (self-test, then the scan of tracked + packaged files) =="
	@sh scripts/public-text-check-selftest.sh
	@if [ -n "$(PUBLIC_TEXT_PATTERNS)" ]; then \
	    sh scripts/public-text-check.sh "$(PUBLIC_TEXT_PATTERNS)"; \
	else \
	    echo "public-text-check: scan SKIPPED, PUBLIC_TEXT_PATTERNS is not set"; \
	fi

test:
	@echo "== TEST (lib + doctests; mem-capped at $(MEM_MAX)) =="
	$(GUARD) $(CARGO) test --workspace

doc:
	@echo "== DOC (-D warnings; $(LINT_TOOLCHAINS)) =="
	@for tc in $(LINT_TOOLCHAINS); do \
	  $(CLEAN_ENV) RUSTDOCFLAGS="-D warnings" $(CARGO) +$$tc doc --locked --workspace --no-deps || exit 1; \
	done

# The workspace-EXCLUDED python crate is never touched by `--workspace`, so a version
# bump or API change can break it while every gate stays green — which has happened.
# A plain check keeps it honest without needing maturin.
excluded-check:
	@echo "== EXCLUDED CRATE (python) =="
	$(CARGO) check --manifest-path foldparse-python/Cargo.toml --all-targets

nostd:
	@echo "== NO_STD ($(NOSTD_TARGET) cross-build, --workspace) =="
	@rustup target add $(NOSTD_TARGET) >/dev/null 2>&1 || true
	$(CARGO) build --workspace --target $(NOSTD_TARGET)

# Each published library on its stated stable MSRV, apart from the Kani nightly
# every other target uses. The versions come from the manifests.
msrv:
	@echo "== MSRV (each published library on its stated stable rust-version) =="
	@scripts/msrv.sh

deny:
	@echo "== CARGO-DENY (advisories + licenses + bans + sources) =="
	$(CARGO) deny check

# Full SBOM + the zero-EXTERNAL-dependency assertion (forces a cargo tree per
# crate). Opt-in; the fast assertion below runs inside `make check`.
sbom:
	@echo "== SBOM (per-crate tree; zero-external-dependency assertion) =="
	scripts/sbom.sh

# Fast zero-external-dep gate (cargo metadata only, no rebuild) — part of `make
# check`, so the core's minimal-dep invariant is enforced on every run.
sbom-check:
	@echo "== SBOM-CHECK (zero-external-dependency gate; cargo metadata) =="
	@scripts/sbom.sh --check

# Selective Kani — skip a harness whose impact set (proof file + the module(s) it
# proves over) is unchanged since its last green run (scripts/kani-impact.sh).
# A blanket re-run re-proves code that did not move; this re-proves only what did.
kani:
	@mkdir -p $(STAMPS)
	@if [ -z "$(strip $(KANI_HARNESSES))" ]; then \
	  echo "== KANI: KANI_HARNESSES is empty — nothing to prove =="; \
	else \
	  ran=0; for h in $(KANI_HARNESSES); do \
	    want=$$(scripts/kani-impact.sh $$h) || exit 1; \
	    stamp=$(STAMPS)/$$h; \
	    if [ -f "$$stamp" ] && [ "$$(cat "$$stamp")" = "$$want" ]; then \
	      echo "== KANI $$h: unchanged, skip =="; \
	    else \
	      echo "== KANI $$h: impacted, proving =="; \
	      extra=; case " $(KANI_NOOVF) " in *" $$h "*) extra="--no-overflow-checks";; esac; \
	      $(GUARD) $(CARGO) kani -p foldparse-codecs -Z stubbing $$extra --harness $$h && echo "$$want" > "$$stamp" || exit 1; \
	      ran=1; \
	    fi; \
	  done; \
	  if [ "$$ran" = 0 ]; then echo "== kani: all proofs current =="; else echo "== kani: done =="; fi; \
	fi
	@# foldparse-pdb: the hybrid-36 codec — the crate's one PROVED-tier component
	@# (pure integer/slice math). Selective on `scripts/kani-impact.sh hybrid_36`;
	@# `cargo kani -p foldparse-pdb` runs every harness in the crate.
	@pdb_want=$$(scripts/kani-impact.sh hybrid_36) || exit 1; \
	 pdb_stamp="$(STAMPS)/hybrid_36"; \
	 if [ -f "$$pdb_stamp" ] && [ "$$(cat "$$pdb_stamp")" = "$$pdb_want" ]; then \
	   echo "== KANI hybrid-36 (pdb): unchanged, skip =="; \
	 else \
	   echo "== KANI hybrid-36 (pdb): impacted, proving =="; \
	   $(GUARD) $(CARGO) kani -p foldparse-pdb && echo "$$pdb_want" > "$$pdb_stamp" || exit 1; \
	 fi

kani-force:
	@rm -f $(STAMPS)/*
	@$(MAKE) kani

# The Aeneas->Lean unbounded leg — heavy, opt-in (NOT part of check/verify). The
# coverage script asserts every public *_spec carries a #print-axioms gate, then
# `lake build` re-checks the specs against Mathlib and the per-spec
# `#guard_msgs in #print axioms` gates fail the build on any drift from
# {propext, Classical.choice, Quot.sound}. NEVER gate on a green `lake build`.
verify-lean:
	@echo "== VERIFY-LEAN (Aeneas->Lean proofs + per-spec axiom-soundness gate) =="
	@scripts/lean-gate-coverage.sh
	@scripts/funs-freshness.sh
	cd lean && lake build Foldparse

# Advisory Lean lint — Mathlib's environment linter over the proofs. REPORTS,
# never fails (leading `-`). Soundness is gated by the #print-axioms check above.
lint-lean:
	@echo "== LINT-LEAN (advisory; reports, never fails) =="
	-cd lean && lake exe runLinter Foldparse

# cargo-mutants proves the tests bite (especially the Result error branches).
# Opt-in (heavy). Mutates only the published src, not proofs/ or tests. The
# corpus is required (scripts/fetch-corpus.sh): without it the real-file tests
# return early and the result depends on the machine. In place and serial by
# default; to test copies in parallel, which must take the gitignored corpus
# along: make mutants MUTANTS_FLAGS='-j 8 --gitignore false'
#
# A mutant that drops a limit check lets a test allocate up to MEM_MAX, and a
# scope that reaches its ceiling is stopped whole, which ends the run. So each
# process is also held to MUTANTS_VMEM_KIB of address space (8 GiB; the linker
# needs over 2): the test dies alone and its mutant counts as caught. With N
# jobs keep N times the cap under MEM_MAX; `unlimited` where a host has no such
# limit to set.
#
# The workspace denies `unused`, so a mutant that leaves a variable or an import
# unused does not build: it is counted unviable and never tested, which is most
# of the mutants of some files. A run that is to test them adds `--cap-lints
# true` to MUTANTS_FLAGS on its command line; the lint gate keeps that flag out
# of this file.
MUTANTS_FLAGS    ?= --in-place
MUTANTS_VMEM_KIB ?= 8388608
mutants:
	@echo "== MUTANTS (published crates; mem-capped at $(MEM_MAX), $(MUTANTS_VMEM_KIB) KiB a process) =="
	FOLDPARSE_REQUIRE_CORPUS=1 $(GUARD) sh -c 'ulimit -v $(MUTANTS_VMEM_KIB) || exit 1; \
	  exec $(CARGO) mutants $(MUTANTS_FLAGS) --exclude "**/proofs/*.rs" --exclude "**/tests.rs"'

# The PyO3 extension module — OPT-IN, off `make check` (workspace-EXCLUDED:
# std + FFI + a dependency tree). Needs python3.12 + maturin; the build script
# provisions a local venv. `python-deny` runs the crate's OWN cargo-deny policy.
# The excluded crate inherits none of the workspace lint floor, so fmt + clippy
# -D warnings are gated on its own manifest here.
python:
	@echo "== PYTHON (fmt + clippy + build + smoke-test foldparse) =="
	$(CARGO) fmt --manifest-path $(PYTHON_MANIFEST) --check
	$(CARGO) clippy --manifest-path $(PYTHON_MANIFEST) --all-targets -- -D warnings
	bash scripts/build-python.sh

# The foldparse wheel and sdist: built with the third-party notices of what the wheel
# links, listed, the notices checked against the linked crates, scanned by
# public-text-check (with PUBLIC_TEXT_PATTERNS=...), and the wheel installed into a clean
# environment to read a BinaryCIF file. Needs the venv `make python` creates. Uploads nothing.
python-dist:
	@echo "== PYTHON-DIST (wheel + sdist: build, notices, list, public-text scan, clean install) =="
	sh scripts/build-python-dist.sh

python-deny:
	@echo "== PYTHON-DENY (foldparse dependency vetting) =="
	$(CARGO) deny --manifest-path $(PYTHON_MANIFEST) check

# The biotite-facing smoke tests under each of BIOTITE_VERSIONS, by default the floor of
# the `biotite` extra; `make python` runs them under the newest. Reuses the abi3 extension
# `make python` built; each version gets a .venv-biotite-<version>.
BIOTITE_VERSIONS ?= 1.5.0
python-biotite:
	@echo "== PYTHON-BIOTITE (the smoke tests under biotite $(BIOTITE_VERSIONS)) =="
	bash scripts/test-biotite.sh $(BIOTITE_VERSIONS)

# The L3 differential: foldParse vs the mol*/ciftools oracle over every column of
# every real .bcif in the corpus. Out-of-process (oracle run via .venv-oracle,
# never ported); needs the gitignored corpus (scripts/fetch-corpus.sh) + venv
# (scripts/oracle-requirements.txt). Kept OUT of `make check` (Python + corpus
# dependent); the test self-skips there unless FOLDPARSE_DIFFERENTIAL is set.
differential:
	@echo "== DIFFERENTIAL (foldParse vs mol*/ciftools oracle, full corpus; mem-capped at $(MEM_MAX), $(TEST_THREADS) threads) =="
	FOLDPARSE_DIFFERENTIAL=1 $(GUARD) $(CARGO) test -p foldparse-codecs --test differential -- --nocapture --test-threads=$(TEST_THREADS)

# The text-vs-binary AtomArray differential — parse .cif (mmCIF text)
# and decode .bcif (BinaryCIF) for the same structures and assert the AtomArrays
# match. The strongest cross-validation of the text reader. Corpora are optional
# (the example skips cleanly if absent). MMCIF_CORPUS is the .cif dir; point it at
# any local directory of mmCIF files paired with tests/data/bcif.
MMCIF_CORPUS ?= tests/data/mmcif
mmcif-differential:
	@echo "== MMCIF-DIFFERENTIAL (text vs binary AtomArray, paired corpus) =="
	$(GUARD) $(CARGO) run --release -q -p foldparse-mmcif --example text_vs_binary -- $(MMCIF_CORPUS) tests/data/bcif

# The legacy-PDB-vs-BinaryCIF differential — parse .pdb and decode .bcif for the
# same structures, assert the author-numbered AtomArray agrees (coords, names,
# element, auth chain/seq, hetero). Fetches the .pdb corpus from RCSB on demand
# (tests/data/pdb, gitignored); the example skips cleanly if the corpus is absent.
pdb-differential:
	@echo "== PDB-DIFFERENTIAL (legacy PDB vs BinaryCIF AtomArray) =="
	@scripts/fetch-pdb-sample.sh
	$(GUARD) $(CARGO) run --release -q -p foldparse-pdb --example pdb_vs_binary -- tests/data/pdb tests/data/bcif

# PDB WRITER round-trip on the real corpus: parse -> to_pdb -> parse, assert the
# AtomArray is bit-identical (real coords are already 3-decimal, so to_pdb is lossless
# on them). Exercises to_pdb over thousands of real records; skips if the corpus absent.
pdb-roundtrip:
	@echo "== PDB-ROUNDTRIP (to_pdb write -> re-read is bit-identical) =="
	@scripts/fetch-pdb-sample.sh
	$(GUARD) $(CARGO) run --release -q -p foldparse-pdb --example pdb_roundtrip -- tests/data/pdb

# PDB ORACLE: foldParse's legacy-PDB reader vs gemmi (independent, out-of-process) on the
# real corpus. foldParse dumps
# its author-view AtomArray; scripts/gemmi-oracle.py reparses with gemmi (flattened over
# models) and counts disagreements by class, aligning atoms by coordinate (gemmi's hierarchy
# order != file order). Needs gemmi in .venv-oracle, and every entry of the id list: one
# that was not fetched fails the leg.
# A second leg does the same on PDB-REDO entries (tests/data/pdb-redo), whose legacy-PDB
# files write long residue names as aliases and residue numbers past 9999 on a shifted
# line; there gemmi reads each entry's mmCIF.
PDB_DUMP_JSON ?= /tmp/foldparse-pdb-dump.json
ORACLE_PY ?= $(shell [ -x .venv-oracle/bin/python ] && echo .venv-oracle/bin/python || echo python3)
pdb-oracle:
	@echo "== PDB-ORACLE (foldParse vs gemmi, out-of-process) =="
	@scripts/fetch-pdb-sample.sh
	$(GUARD) $(CARGO) run --release -q -p foldparse-pdb --example pdb_dump -- tests/data/pdb $(PDB_DUMP_JSON)
	@$(ORACLE_PY) scripts/gemmi-oracle.py tests/data/pdb $(PDB_DUMP_JSON) tests/data/pdb-oracle/ids.txt
	@echo "== PDB-ORACLE, PDB-REDO entries =="
	@scripts/fetch-pdb-redo-sample.sh
	$(GUARD) $(CARGO) run --release -q -p foldparse-pdb --example pdb_dump -- tests/data/pdb-redo $(PDB_DUMP_JSON)
	@$(ORACLE_PY) scripts/gemmi-oracle.py tests/data/pdb-redo $(PDB_DUMP_JSON) tests/data/pdb-oracle/redo-ids.txt

# MMCIF ORACLE: foldParse's mmCIF text reader vs gemmi (out-of-process) on the same files;
# scripts/gemmi-mmcif-oracle.py says what it compares. The second leg reads the PDB-REDO
# entries' mmCIF files, which make pdb-oracle fetches too; the third the first 200 entries
# of the repro ledger, in their own directory. Each leg first checks its files against the
# sums of the recorded run: a newer copy from the server is not that run's input.
MMCIF_DUMP_JSON ?= /tmp/foldparse-mmcif-dump.json
mmcif-oracle:
	@echo "== MMCIF-ORACLE (foldParse vs gemmi, out-of-process) =="
	@scripts/fetch-mmcif-sample.sh
	@sha256sum -c tests/data/mmcif-oracle/files.sha256
	$(GUARD) $(CARGO) run --release -q -p foldparse-mmcif --example mmcif_dump -- tests/data/mmcif $(MMCIF_DUMP_JSON)
	@$(ORACLE_PY) scripts/gemmi-mmcif-oracle.py tests/data/mmcif $(MMCIF_DUMP_JSON) tests/data/mmcif-oracle/ids.txt
	@echo "== MMCIF-ORACLE, PDB-REDO entries =="
	@scripts/fetch-pdb-redo-sample.sh
	@sha256sum -c tests/data/pdb-oracle/redo-files.sha256
	$(GUARD) $(CARGO) run --release -q -p foldparse-mmcif --example mmcif_dump -- tests/data/pdb-redo $(MMCIF_DUMP_JSON)
	@$(ORACLE_PY) scripts/gemmi-mmcif-oracle.py tests/data/pdb-redo $(MMCIF_DUMP_JSON) tests/data/pdb-oracle/redo-ids.txt
	@echo "== MMCIF-ORACLE, the ledger's first 200 entries =="
	@scripts/fetch-mmcif-sample.sh --ledger | tail -1
	@sha256sum --quiet -c tests/data/mmcif-oracle/ledger-files.sha256
	$(GUARD) $(CARGO) run --release -q -p foldparse-mmcif --example mmcif_dump -- tests/data/mmcif-ledger $(MMCIF_DUMP_JSON)
	@$(ORACLE_PY) scripts/gemmi-mmcif-oracle.py tests/data/mmcif-ledger $(MMCIF_DUMP_JSON) tests/data/mmcif-oracle/ledger-ids.txt

# CROSS-PLATFORM REPRODUCIBILITY: verify every structure's f64 content fingerprint
# (foldparse_model::fingerprint — to_bits/*_le_bytes, endian-neutral by construction)
# against the committed golden ledger (tests/data/repro-golden.tsv), on the files
# scripts/fetch-repro-corpus.sh fetches. The fingerprint hashes the DECODED f64 model, so
# the golden holds across architectures. A mismatch at the golden's revision = a
# bit-exactness regression → non-zero exit; an entry revised upstream is reported and
# not judged, up to one in twenty (the example's docs). The server can also re-encode a file
# at the same revision (FixedPoint drops a -0.0): make repro then reports MISMATCH, and the
# line is replaced once the new file reads as the archive's text does. A second ledger,
# tests/data/repro-models-golden.tsv, holds each model of the corpus's ensembles by number,
# so a change to which atoms a model number names fails too. To REGENERATE the goldens
# after an intentional schema change:
#   cargo run --release -q -p foldparse-binarycif --example repro_ledger -- \
#     tests/data/repro > tests/data/repro-golden.tsv
#   cargo run --release -q -p foldparse-binarycif --example repro_ledger -- \
#     --models tests/data/repro > tests/data/repro-models-golden.tsv
repro:
	@echo "== REPRO (f64 content fingerprint vs the golden ledger) =="
	@scripts/fetch-repro-corpus.sh
	$(GUARD) $(CARGO) run --release -q -p foldparse-binarycif --example repro_ledger -- tests/data/repro tests/data/repro-golden.tsv
	@echo "== REPRO, each model of the ensembles =="
	$(GUARD) $(CARGO) run --release -q -p foldparse-binarycif --example repro_ledger -- --models tests/data/repro tests/data/repro-models-golden.tsv

# Conformance sweep: foldParse BinaryCIF decode vs the ciftools oracle over the
# whole corpus, emitting the disagreement-count table.
# Needs .venv-oracle + a corpus (scripts/m2-fetch-sample.sh N, or fetch-corpus.sh).
# Oracle is run out-of-process and never ported.
M2_CORPUS ?= tests/data/bcif
M2_ORACLE ?= tests/data/m2-oracle
m2-sweep:
	@echo "== CONFORMANCE SWEEP (foldParse vs ciftools oracle, full corpus; mem-capped at $(MEM_MAX)) =="
	.venv-oracle/bin/python scripts/m2-oracle-dump.py $(M2_CORPUS) $(M2_ORACLE)
	$(GUARD) $(CARGO) run --quiet --release --example m2_sweep -p foldparse-binarycif -- $(M2_CORPUS) $(M2_ORACLE)

# Full-archive test harness: run foldParse's tests against a large GZIPPED BinaryCIF
# mirror (e.g. the whole ~255k-entry PDB), batched + parallel + resumable. Tiers:
# decode-scan (pure-Rust no-error decode) + roundtrip (per-codec encode->decode on
# real integer columns) + file-roundtrip (whole-file decode->encode->decode fixed
# point, the serializer) + conformance (vs the ciftools oracle; needs .venv-oracle).
# Override MIRROR/WORK/TESTS/BATCH/WORKERS; e.g. TESTS="decode-scan roundtrip
# file-roundtrip" for the fast oracle-free tiers. See scripts/archive-harness.sh.
ARCHIVE_MIRROR ?= /srv/build/nextgen-bcif
ARCHIVE_TESTS  ?= decode-scan roundtrip file-roundtrip conformance
archive-harness:
	@echo "== ARCHIVE HARNESS ($(ARCHIVE_TESTS)) over $(ARCHIVE_MIRROR) =="
	MIRROR=$(ARCHIVE_MIRROR) TESTS="$(ARCHIVE_TESTS)" bash scripts/archive-harness.sh run

# ── The fuzz tier (separate excluded workspace, cargo-fuzz). Kept out of `make check`,
# which keeps it off the cargo-fuzz path; fuzz-kani-check holds FUZZ_TARGETS to the
# targets on disk. It runs on the pinned nightly, with llvm-tools for the coverage report;
# `make fuzz-tools` installs that and the pinned cargo-fuzz and rustfilt.
FUZZ_DIR := foldparse-codecs/fuzz
FUZZ_TOOLCHAIN     := $(PIN)
CARGO_FUZZ_VERSION := 0.13.2
RUSTFILT_VERSION   := 0.2.2
fuzz-tools:
	rustup toolchain install $(FUZZ_TOOLCHAIN) --profile minimal --component rust-src,llvm-tools-preview
	$(CARGO) +$(FUZZ_TOOLCHAIN) install --locked cargo-fuzz --version $(CARGO_FUZZ_VERSION)
	$(CARGO) +$(FUZZ_TOOLCHAIN) install --locked rustfilt --version $(RUSTFILT_VERSION)
# Short bounded fuzz smoke of every target (needs `make fuzz-tools`). Seed the
# corpus first with `make fuzz-seed`; the dict lets
# the mutator reach FixedPoint/IntervalQuantization.
# The unbounded campaign is `cargo +$(FUZZ_TOOLCHAIN) fuzz run <target> -- -dict=bcif.dict`.
# Run it with `ASAN_OPTIONS=malloc_context_size=0`: AddressSanitizer's stack depot grows
# with each distinct allocation stack, and msgpack_decode hits the 2 GB RSS limit in minutes.
FUZZ_TIME ?= 30
# Extra libfuzzer args appended to every target, e.g. `make fuzz FUZZ_ARGS=-max_len=0`
# to let the real-bcif seeds (scripts/seed-fuzz-corpus.sh) drive full-length mutation.
FUZZ_ARGS ?=
FUZZ_TARGETS := msgpack_decode bcif_decode mmcif_parse pdb_parse delta_roundtrip \
                run_length_roundtrip integer_packing_roundtrip byte_array_roundtrip \
                string_array_roundtrip interval_quantization_nopanic \
                fixed_point_nopanic hybrid_36_roundtrip bcif_decode_structured \
                seq_parse bcif_assembly mmcif_write_roundtrip pdb_write_roundtrip \
                bcif_write_roundtrip bcif_limits mmcif_limits pdb_limits
fuzz:
	@echo "== FUZZ (smoke, $(FUZZ_TIME)s/target) =="
	cd $(FUZZ_DIR) && for t in $(FUZZ_TARGETS); do \
	  echo "-- fuzz $$t --"; \
	  $(CARGO) +$(FUZZ_TOOLCHAIN) fuzz run $$t -- -dict=bcif.dict -max_total_time=$(FUZZ_TIME) $(FUZZ_ARGS) || exit 1; \
	done
fmt-fuzz:
	@echo "== FMT (fuzz crate) =="
	cd $(FUZZ_DIR) && $(CARGO) +$(FUZZ_TOOLCHAIN) fmt --all --check
clippy-fuzz:
	@echo "== CLIPPY (fuzz crate, -D warnings) =="
	cd $(FUZZ_DIR) && $(CARGO) +$(FUZZ_TOOLCHAIN) clippy --all-targets -- -D warnings
fuzz-build:
	@echo "== FUZZ BUILD (all targets) =="
	cd $(FUZZ_DIR) && $(CARGO) +$(FUZZ_TOOLCHAIN) fuzz build

# Seed the fuzz corpus so the bounded smoke actually reaches deep paths (an
# unseeded run mutates from nothing and never forms a valid EncodedData — see
# scripts/seed-fuzz-corpus.sh). Best-effort: real RCSB
# bcif (needs network) for the bytes->descriptor->decode path, the network-free
# float-codec bootstraps (FixedPoint / IntervalQuantization; need python msgpack),
# and the tracked seeds in $(FUZZ_DIR)/seeds/<target>/, which need neither
# (foldparse-codecs/fuzz/seeds/README.md says which are tracked). The limit targets
# take their readers' seeds behind a header of default limits
# (scripts/seed-fuzz-limits.sh). Only that and copying the tracked
# tests/data/bcif-adversarial/ into bcif_assembly's corpus can fail it.
fuzz-seed:
	@echo "== FUZZ SEED (corpus) =="
	-@bash scripts/fetch-corpus.sh || echo "  warn: corpus fetch failed (offline?) — real-bcif seeds skipped"
	-@bash scripts/seed-fuzz-corpus.sh || echo "  warn: bcif corpus seeding skipped"
	-@python3 scripts/fuzz-seeds.py || echo "  warn: float-codec seed bootstraps skipped (need python msgpack)"
	-@if [ -d $(FUZZ_DIR)/seeds ]; then \
	  for d in $(FUZZ_DIR)/seeds/*/; do [ -d "$$d" ] || continue; t=$$(basename "$$d"); \
	    mkdir -p "$(FUZZ_DIR)/corpus/$$t"; cp -rn "$$d"* "$(FUZZ_DIR)/corpus/$$t/" 2>/dev/null || true; done; \
	  echo "  tracked regression seeds -> corpus"; fi
	@mkdir -p $(FUZZ_DIR)/corpus/bcif_assembly
	@cp tests/data/bcif-adversarial/*.bcif $(FUZZ_DIR)/corpus/bcif_assembly/
	@echo "  $$(ls tests/data/bcif-adversarial/*.bcif | wc -l) adversarial bcif -> corpus/bcif_assembly"
	@sh scripts/seed-fuzz-limits.sh

# Merged per-file SOURCE coverage of the fuzz corpus (needs cargo-fuzz + llvm-tools).
# Runs `cargo fuzz coverage` for every target, merges the profiles, and emits a
# per-file REGION% report + lcov + JSON under fuzz/coverage/. Seed first (this
# depends on fuzz-seed) or the gitignored corpus is near-empty and the number ~0.
# Renders with the toolchain-matched llvm-cov (NOT /usr/bin) — see the script.
# On demand / nightly only — NOT part of the everyday gate.
fuzz-cov-report: fuzz-seed
	@echo "== FUZZ COVERAGE REPORT (merged, per-file region%) =="
	FUZZ_TARGETS="$(FUZZ_TARGETS)" FUZZ_TOOLCHAIN=$(FUZZ_TOOLCHAIN) bash scripts/fuzz-cov-report.sh
