#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
#
# Assert that every public `*_spec` theorem under lean/Foldparse/ carries its
# axiom-soundness gate. The gates themselves are enforced by `lake build`
# (`#guard_msgs` fails the build on any drift); this closes the COVERAGE hole —
# a new `*Spec.lean` theorem without a `#guard_msgs` twin would build green
# silently, and a `sorry` inside it would never trip a gate.
#
# A theorem `<ns.>foo_spec` is covered when the SAME file has a line
# `#print axioms <...>.foo_spec` whose previous line is exactly `#guard_msgs in`
# and whose expectation docstring pins a SUBSET of the clean basis
# `{propext, Classical.choice, Quot.sound}`. Anything else (e.g. a gate that
# grandfathers `sorryAx`) is a failure, not coverage.
#
# Usage: scripts/lean-gate-coverage.sh   (exit 1 on any uncovered spec)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/lean/Foldparse"

if [ ! -d "$dir" ]; then
  echo "lean-gate-coverage: no lean/Foldparse/ — nothing to gate"
  exit 0
fi

# Any bracketed list whose every element is from the clean triple, in Lean's
# reporting order (e.g. the full triple or [propext, Quot.sound]).
basis_re='\[((propext|Classical\.choice|Quot\.sound)(, (propext|Classical\.choice|Quot\.sound))*)?\]'
fail=0
found=0

# Coverage guard: every *Spec.lean on disk must be imported by the root module.
# `lake build Foldparse` only elaborates the import closure, so a spec file the
# root does not import is invisible to lake — its `#guard_msgs`/`#print axioms`
# gate (and any `sorry` inside it) would never run, while the text scan below
# would still count it as "covered." Assert the two sets agree.
rootmod="$root/lean/Foldparse.lean"
if [ -f "$rootmod" ]; then
  for spec in "$dir"/*Spec.lean; do
    [ -e "$spec" ] || continue
    mod="$(basename "$spec" .lean)"
    if ! grep -qE "^import Foldparse\.${mod}\b" "$rootmod"; then
      echo "UNIMPORTED SPEC: Foldparse.$mod ($spec) is not imported by lean/Foldparse.lean — lake never elaborates it, so its axiom gate is dead" >&2
      fail=1
    fi
  done
fi

while IFS= read -r file; do
  found=1
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    name="${name#_root_.}"
    gate_line="$(grep -n -E "^#print axioms ([A-Za-z0-9_'.«»]+\.)?${name}\$" "$file" | head -1 | cut -d: -f1 || true)"
    if [ -z "$gate_line" ]; then
      echo "MISSING GATE: $name ($file): no '#print axioms' for it in this file" >&2
      fail=1
      continue
    fi
    prev=$((gate_line - 1))
    if [ "$(sed -n "${prev}p" "$file")" != "#guard_msgs in" ]; then
      echo "UNGUARDED GATE: $name ($file:$gate_line): '#print axioms' not preceded by '#guard_msgs in'" >&2
      fail=1
      continue
    fi
    doc="$(awk -v end=$((prev - 1)) 'NR <= end { lines[NR] = $0 }
      END {
        start = end
        while (start >= 1 && lines[start] !~ /\/--/) start--
        if (start < 1) exit
        out = ""
        for (i = start; i <= end; i++) out = out " " lines[i]
        print out
      }' "$file")"
    if ! grep -qE "depends on axioms: ${basis_re}" <<<"$doc"; then
      echo "DIRTY BASIS: $name ($file:$gate_line): gate does not pin a subset of {propext, Classical.choice, Quot.sound}" >&2
      fail=1
    fi
  done < <(grep -hE "^theorem [A-Za-z0-9_'.«»]+_spec([ (:{]|$)" "$file" \
    | sed -E "s/^theorem ([A-Za-z0-9_'.«»]+).*/\1/")
done < <(find "$dir" -name '*.lean' | sort)

if [ "$fail" -ne 0 ]; then
  echo "lean-gate-coverage: FAILED — see above" >&2
  exit 1
fi
if [ "$found" -eq 0 ]; then
  echo "lean-gate-coverage: no *.lean specs — nothing to gate"
else
  echo "lean-gate-coverage: every public *_spec theorem carries a clean-basis gate"
fi
