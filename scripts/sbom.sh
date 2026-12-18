#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# make sbom — emit a Software Bill of Materials for the build surface and ASSERT
# that every published runtime crate has zero EXTERNAL (non-workspace) product-
# path Cargo dependencies. Internal workspace path deps (codecs -> msgpack) are
# the crate graph, not third-party supply chain, and are not counted.
#
# A zero-dependency gate, generalized to a multi-crate workspace:
# the core (msgpack, codecs, and the readers/model) is minimal/zero external
# deps by design (DESIGN.md), which is what makes the Kani/Lean cores
# tractable. cargo-deny (`make deny`) polices the LICENSE of anything that does
# enter the graph; this gate polices that nothing enters the *core* path at all.
# foldparse-python (PyO3) is the deliberate exception — excluded
# below and audited separately with `cargo deny --exclude-dev`.
#
# Modes:
#   scripts/sbom.sh            full: cargo tree per crate + the assertion.
#   scripts/sbom.sh --check    gate only (cargo metadata, no rebuild). Fast;
#                              wired into `make check`.
set -euo pipefail
cd "$(dirname "$0")/.."

MODE="${1:-full}"
OUT=target/sbom
mkdir -p "$OUT"

# The resolved graph for the workspace — the assertion's only required input.
# In --check mode this single `cargo metadata` (no rebuild) is all the gate runs.
cargo metadata --format-version 1 >"$OUT/metadata.json"

# The workspace-EXCLUDED crates. `cargo metadata` at the root cannot see them, and
# an excluded crate without `publish = false` is still publishable, so emit metadata
# for each to keep it in scope of the assertion below.
rm -f "$OUT"/excluded-*.json
excluded="$(scripts/workspace-excludes.sh)"
while IFS= read -r crate; do
  [ -n "$crate" ] || continue
  [ -f "$crate/Cargo.toml" ] || continue
  name="$(basename "$crate")"
  cargo metadata --format-version 1 --manifest-path "$crate/Cargo.toml" \
    >"$OUT/excluded-$name.json"
done <<EOF
$excluded
EOF

if [ "$MODE" != "--check" ]; then
  # Member names come from the same full metadata — no second `cargo metadata`.
  while IFS= read -r crate; do
    cargo tree -p "$crate" --edges normal >"$OUT/tree-$crate.txt" 2>/dev/null || true
  done < <(jq -r '.workspace_members as $ws | .packages[] | select(.id | IN($ws[])) | .name' \
    "$OUT/metadata.json")
fi

# Report + the assertion. Crates are selected BY NAME from the workspace member
# set, never by position, so the gate tracks the graph as members are added.
#
# The excluded crates, each from its own `cargo metadata`. A crate is IN SCOPE for
# the zero-dependency assertion exactly when it is publishable — `publish = false`
# is the only exemption, and it is read from the manifest rather than hardcoded.
# cargo metadata reports `publish` as null (allowed anywhere) or a list of
# registries; `publish = false` becomes an empty list.
read -r -d '' defs <<'JQ' || true
def roots: (.workspace_members // []) as $r | .packages[] | select(.id | IN($r[]));
def scope:
  [.[0] | roots] as $members | [.[1:][] | roots] as $extra
  | {names: [($members + $extra)[].name],
     in_scope: ($members + [$extra[] | select(.publish != [])] | sort_by(.name)),
     skipped: [$extra[] | select(.publish == []) | .name]};
# normal (non-dev, non-build) deps, inside or outside the workspace: inside means a
# path dependency on one of its crates, so a registry crate of the same name is outside
def deps($names; $inside):
  [.dependencies[] | select((.kind // "normal") == "normal")
   | select((.source == null and (.name | IN($names[]))) == $inside) | .name] | unique;
def list: "[" + (map("'\(.)'") | join(", ")) + "]";
def pad: . + ([range(0; 22 - length)] | map(" ") | add // "");
JQ

shopt -s nullglob
inputs=("$OUT/metadata.json" "$OUT"/excluded-*.json)

jq -r -s "$defs"'
  scope as $s
  | "PRODUCT PATH (asserted zero EXTERNAL dependencies):",
    ($s.in_scope[] | deps($s.names; false) as $ext | deps($s.names; true) as $int
     | "  \(.name | pad) external: \(if $ext == [] then "[] (none)" else $ext | list end)   internal: \($int | list)"),
    ($s.skipped[] | "  \(pad) not published (publish = false) — audited via cargo-deny")
' "${inputs[@]}"

violations="$(jq -r -s "$defs"'
  scope as $s | $s.in_scope[] | deps($s.names; false) as $ext
  | select($ext != []) | "  \(.name): \($ext | list)"
' "${inputs[@]}")"

if [ -n "$violations" ]; then
  {
    printf '\nERROR: zero-external-dependency invariant VIOLATED — these published crates gained third-party product-path deps:\n'
    printf '%s\n' "$violations"
    echo "The core must depend only on \`core\`/\`alloc\` and sibling crates (DESIGN.md). Audit and remove, or set \`publish = false\` if the crate is not shipped."
  } >&2
  exit 1
fi

if [ "$MODE" = "--check" ]; then tail="."; else tail="  Trees under $OUT/."; fi
printf '\nOK: every published crate has zero external product-path dependencies%s\n' "$tail"
