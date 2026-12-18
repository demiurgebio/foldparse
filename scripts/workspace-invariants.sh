#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# workspace-invariants.sh — assert every crate carries the `no_std` attribute and the
# no-panic / attacker-math floor.
#
# WHY THIS IS NOT A GREP. Checking that a lib.rs mentions the lint names, or contains
# `deny(` and `not(test)`, is satisfied just as well by an `allow(...)` block, and
# `cargo clippy -- -D warnings` stays green too, because these are restriction lints
# that fire only via the crate attribute. A gate that checks for the NAME of a rule
# rather than its EFFECT reports success while the property is false. So the floor
# is enforced by running clippy with the levels on the command line.
#
# Two tiers, because they are not the same claim:
#
#   FORBID  unwrap_used, expect_used, panic — no exemption is ever legitimate on
#           the product path, and `forbid` makes a local `allow` a hard COMPILE
#           ERROR (E0453) rather than a silent override. `-D` does not: an
#           `#![allow]` in source beats a `-D` on the command line, which is
#           exactly the hole above.
#
#   DENY    indexing_slicing, arithmetic_side_effects — these have genuinely
#           legitimate local exemptions (float geometry cannot wrap or trap; fixed
#           4x4 matrix indices are statically in bounds), so they are denied rather
#           than forbidden, and the hygiene pass below constrains how an exemption
#           may be written.
#
# HYGIENE. A crate-level `#![allow(...)]` of a floor lint fails, and an item-level
# `#[allow(...)]` of one must carry a `reason = "..."`.
#
# Coverage is DERIVED, not hand-maintained: workspace members come from `cargo
# metadata`, and the `exclude`d crates are enumerated from the workspace manifest.
# `foldparse-python` is covered too. Run by `make check`.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

readonly FORBID=(unwrap_used expect_used panic)
readonly DENY=(indexing_slicing arithmetic_side_effects)
readonly FLOOR_LINTS=("${FORBID[@]}" "${DENY[@]}")

flags=()
for lint in "${FORBID[@]}"; do flags+=(-F "clippy::$lint"); done
for lint in "${DENY[@]}"; do flags+=(-D "clippy::$lint"); done

fail=0

# ---------------------------------------------------------------------------
# 1. no_std, per workspace member. Not expressible as a lint, so still a source
#    check — but it is an attribute whose absence breaks the build for a no_std
#    consumer, not a claim about enforcement.
# ---------------------------------------------------------------------------
libs="$(cargo metadata --no-deps --format-version 1 | jq -r '
  .packages[]
  | first(.targets[] | select(any(.kind[]; . == "lib" or . == "rlib"))) as $lib
  | "\(.name)\t\($lib.src_path)"')"
if [ -z "$libs" ]; then
  echo "workspace-invariants: FAILED — cargo metadata listed no lib crates" >&2
  exit 1
fi
while IFS=$'\t' read -r name src; do
  [ -n "$src" ] || continue
  if [ ! -f "$src" ]; then
    echo "workspace-invariants: $name — lib root '$src' not found" >&2
    fail=1
    continue
  fi
  if ! grep -qE 'cfg_attr\(\s*not\(test\)\s*,\s*no_std' "$src"; then
    echo "workspace-invariants: $name — $src is missing #![cfg_attr(not(test), no_std)]" >&2
    fail=1
  fi
done <<EOF
$libs
EOF

# ---------------------------------------------------------------------------
# 2. The floor, ENFORCED BY THE BUILD. Lib targets only (no --all-targets):
#    tests/examples/benches use unwrap and indexing deliberately.
# ---------------------------------------------------------------------------
echo "workspace-invariants: enforcing the no-panic floor via clippy (forbid: ${FORBID[*]})"
if ! cargo clippy --quiet --workspace -- "${flags[@]}"; then
  echo "workspace-invariants: FAILED — clippy with the floor on the command line failed on the workspace (its output is above)" >&2
  fail=1
fi

# The `exclude`d crates, read from the workspace manifest rather than listed here,
# so a newly excluded crate cannot quietly leave the gate the way these two did.
excluded="$(scripts/workspace-excludes.sh)"
while IFS= read -r crate; do
  [ -n "$crate" ] || continue
  manifest="$crate/Cargo.toml"
  [ -f "$manifest" ] || continue
  # Fuzz harnesses are out of scope by policy — SECURITY.md excludes "panics in
  # #[cfg(test)] code, examples, benchmarks, or the fuzz harnesses, where asserts
  # are deliberate". They have no `src/` product path, only `fuzz_targets/`.
  if [ ! -d "$crate/src" ]; then
    continue
  fi
  echo "workspace-invariants: enforcing the floor on excluded crate $crate"
  if ! cargo clippy --quiet --lib --manifest-path "$manifest" -- "${flags[@]}"; then
    echo "workspace-invariants: FAILED — clippy with the floor on the command line failed on $crate (its output is above)" >&2
    fail=1
  fi
done <<EOF
$excluded
EOF

# ---------------------------------------------------------------------------
# 3. Exemption hygiene, over the PRODUCT PATH only (`*/src/`). Examples, tests,
#    benches and fuzz targets are out of scope by policy — SECURITY.md excludes
#    them because their asserts and unwraps are deliberate.
# ---------------------------------------------------------------------------
product_src() {
  find . -type f -name '*.rs' -path '*/src/*' \
    -not -path './target/*' -not -path '*/fuzz/*' 2>/dev/null | sort
}

for lint in "${FLOOR_LINTS[@]}"; do
  while IFS= read -r hit; do
    [ -n "$hit" ] || continue
    echo "workspace-invariants: crate-level #![allow(clippy::$lint)] disables the floor — $hit" >&2
    fail=1
  done < <(product_src | xargs -r grep -n "#!\[allow(.*clippy::$lint" 2>/dev/null || true)
done

# An item-level allow is fine, but must say why. `reason` may sit on a later line
# of the same attribute, so check the attribute block, not the single line.
allow_files=()
while IFS= read -r f; do
  allow_files+=("$f")
done < <(product_src | xargs -r grep -l 'clippy::' 2>/dev/null || true)
if [ "${#allow_files[@]}" -gt 0 ]; then
  LC_ALL=C awk -v lints="${FLOOR_LINTS[*]}" '
    function check(path, src,   rest, off, block, i, pre) {
      rest = src; off = 0
      while (match(rest, /#\[allow\(([^()]|\([^()]*\))*\)\]/)) {
        block = substr(rest, RSTART, RLENGTH)
        if (index(block, "reason") == 0) {
          for (i = 1; i <= n; i++) {
            if (index(block, "clippy::" lint[i])) {
              pre = substr(src, 1, off + RSTART - 1)
              printf "workspace-invariants: %s:%d — allow of a floor lint with no reason = \"...\"\n",
                path, gsub(/\n/, "", pre) + 1 > "/dev/stderr"
              bad = 1
              break
            }
          }
        }
        off += RSTART + RLENGTH - 1
        rest = substr(rest, RSTART + RLENGTH)
      }
    }
    BEGIN { n = split(lints, lint, " ") }
    FNR == 1 && NR > 1 { check(path, src) }
    FNR == 1 { path = FILENAME; src = $0; next }
    { src = src "\n" $0 }
    END { if (NR) check(path, src); exit bad }
  ' "${allow_files[@]}" || fail=1
fi

if [ "$fail" -ne 0 ]; then
  echo "workspace-invariants: FAILED — see the lines above" >&2
  exit 1
fi
echo "workspace-invariants: every crate carries no_std + a build-enforced no-panic floor"
