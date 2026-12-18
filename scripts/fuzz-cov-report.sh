#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# fuzz-cov-report.sh — merged per-file SOURCE coverage of the cargo-fuzz corpus.
#
# Runs `cargo fuzz coverage` for every target, merges the per-target profdata into
# one workspace profile, and emits three artifacts under foldparse-codecs/fuzz/coverage/:
#   workspace.txt      human per-file region/line report
#   workspace.lcov     lcov (for Codecov / genhtml)
#   workspace.cov.json per-file region% (machine-readable)
#
# REGION% is the metric reported: each guard/error arm is its own region, so an
# untaken `return Err(...)` shows as a MISSED region even when its line ran — the
# honest "did the fuzzer exercise every rejection path" signal. Seed first
# (make fuzz-seed) or the gitignored corpus is near-empty and the number is ~0.
#
# CRITICAL: render with the llvm-cov from the SAME toolchain cargo-fuzz built with
# (FUZZ_TOOLCHAIN, default the nightly rust-toolchain.toml pins), NOT the system
# /usr/bin/llvm-cov, whose older LLVM cannot read this profdata format. `make fuzz-tools`
# adds llvm-tools to that toolchain.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
fuzz="$root/foldparse-codecs/fuzz"
targets="${FUZZ_TARGETS:-$*}"
[ -n "$targets" ] || {
  echo "usage: FUZZ_TARGETS='t1 t2 ...' $0" >&2
  exit 2
}
tc="${FUZZ_TOOLCHAIN:-$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml")}"

host="$(rustc "+$tc" -vV | sed -n 's/^host: //p')"
tcbin="$(rustc "+$tc" --print sysroot)/lib/rustlib/$host/bin"
llvmcov="$tcbin/llvm-cov"
llvmprof="$tcbin/llvm-profdata"
if [ ! -x "$llvmcov" ] || [ ! -x "$llvmprof" ]; then
  echo "llvm-tools missing in the $tc toolchain; run:" >&2
  echo "  rustup component add llvm-tools-preview --toolchain $tc" >&2
  exit 2
fi

cd "$fuzz"
mkdir -p coverage

# 1. per-target coverage profiles (each replays that target's corpus once).
# A target with an EMPTY corpus makes `cargo fuzz coverage` fail — expected on a
# clean clone, where only the script-seeded targets have inputs. Warn and carry
# on; step 2 merges whatever profiles were produced.
for t in $targets; do
  echo "-- coverage $t --"
  # Drop any previous profile FIRST: if this run fails (empty corpus), a stale
  # profdata from an earlier, richer corpus would otherwise be silently merged in
  # below and inflate the report.
  rm -f "coverage/$t/coverage.profdata"
  cargo "+$tc" fuzz coverage "$t" \
    || echo "  warn: no coverage for $t (empty corpus?) — skipping" >&2
done

# 2. merge all targets into one workspace profile (union: every target links the
#    same production source, so the merge is that source's true reached set)
profs=""
for t in $targets; do
  p="coverage/$t/coverage.profdata"
  [ -f "$p" ] && profs="$profs $p" || echo "  warn: no profdata for $t (empty corpus?)" >&2
done
[ -n "$profs" ] || {
  echo "no profdata produced — nothing to report" >&2
  exit 1
}
# shellcheck disable=SC2086 # $profs is a list of paths, split on purpose
"$llvmprof" merge -sparse $profs -o coverage/workspace.profdata

# 3. object set — NOTE the doubled target-triple in cargo-fuzz's coverage path
covrel="target/$host/coverage/$host/release"
objs=""
for t in $targets; do
  b="$covrel/$t"
  [ -f "$b" ] && objs="$objs -object $b"
done
ign='(/rustc/|\.cargo/registry|/fuzz/|library/std|library/core|library/alloc)'

# 4. human report
# shellcheck disable=SC2086 # $objs is a list of -object arguments, split on purpose
"$llvmcov" report $objs -instr-profile=coverage/workspace.profdata \
  -ignore-filename-regex="$ign" | tee coverage/workspace.txt

# 5. lcov (rustfilt demangles when available)
dem=""
command -v rustfilt >/dev/null 2>&1 && dem="-Xdemangler=rustfilt"
# shellcheck disable=SC2086 # $objs and $dem are argument lists, split on purpose
"$llvmcov" export $objs -instr-profile=coverage/workspace.profdata \
  -ignore-filename-regex="$ign" -format=lcov $dem >coverage/workspace.lcov

# 6. per-file region% JSON — restricted to the production crates a fuzzer targets,
#    workspace-relative, sorted.
rootslash="$root/"
# shellcheck disable=SC2086 # $objs is a list of -object arguments, split on purpose
"$llvmcov" export $objs -instr-profile=coverage/workspace.profdata \
  -ignore-filename-regex="$ign" -format=text \
  | jq -S --arg root "$rootslash" '
      [ .data[0].files[]
        | select(.filename | test($root + "foldparse-(codecs|msgpack|mmcif|pdb)/src/"))
        | { file: (.filename | ltrimstr($root)),
            regions: .summary.regions.percent,
            lines: .summary.lines.percent,
            covered_regions: .summary.regions.covered,
            total_regions: .summary.regions.count } ]
      | sort_by(.file)' >coverage/workspace.cov.json

echo "wrote: $fuzz/coverage/workspace.{txt,lcov,cov.json}"
