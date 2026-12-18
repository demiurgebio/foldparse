#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# milestone-check-selftest.sh — copy the tracked tree, plant one plan milestone at
# a time, and see milestone-check.sh fail on each with the message that names it;
# the tree as it is, look-alikes that are not milestones, and an allowlisted hit
# pass. Touches nothing outside a temporary directory.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
check="$here/milestone-check.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/milestone-selftest.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

mkdir "$tmp/base"
(cd "$root" && git ls-files -z | tar --null -T - -cf -) | tar -C "$tmp/base" -xf -

allow=scripts/milestone-allowlist.tsv

fresh() {
  rm -rf "$tmp/w"
  cp -R "$tmp/base" "$tmp/w"
}
also() { # FILE TEXT — append a line to the current copy
  printf '%s\n' "$2" >>"$tmp/w/$1"
}

cases=0
fails=0
expect() { # WANT(0|1) LABEL [TEXT the output must hold]
  cases=$((cases + 1))
  set +e
  MILESTONE_ROOT="$tmp/w" sh "$check" >"$tmp/out" 2>&1
  got=$?
  set -e
  if [ "$got" -ne "$1" ]; then
    echo "milestone-check-selftest: $2: exit $got, wanted $1" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  elif [ $# -ge 3 ] && ! grep -qF -- "$3" "$tmp/out"; then
    echo "milestone-check-selftest: $2: the output does not say: $3" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  fi
}

fresh
expect 0 "the tree as it is" 'no plan milestone in'

# Plants, one per copy.
fresh
also DESIGN.md '- **M2 — conformance sweep.**'
expect 1 "an M-number in DESIGN.md" 'DESIGN.md:'
fresh
also DESIGN.md 'The atom37 projection is an M5 deliverable.'
expect 1 "an M-number in a sentence of DESIGN.md" 'DESIGN.md:'
fresh
also README.md '## Milestones'
expect 1 "the word, capitalised, in README.md" 'README.md:'
fresh
also foldparse-codecs/src/lib.rs '// MILESTONE: the codec beachhead'
expect 1 "the word in capitals, in a source file" 'foldparse-codecs/src/lib.rs:'
fresh
also scripts/sbom.sh '# no harnesses yet (pre-M1)'
expect 1 "pre-M1 in a script" 'scripts/sbom.sh:'
fresh
also reference/MANIFEST.md '| x | y | z | **M1** (L3) |'
expect 1 "an M-number in a table cell" 'reference/MANIFEST.md:'
fresh
also Cargo.toml '# Listed as they are created (M1+).'
expect 1 "M1+ in a manifest comment" 'Cargo.toml:'
fresh
also DESIGN.md 'Both are forward notes, not M1–M7 scope.'
expect 1 "an M-number range" 'DESIGN.md:'

# Look-alikes that are not milestones.
fresh
also DESIGN.md 'M2_ORACLE ?= x; make m2-sweep; m2_sweep.rs; SM2 and M_left; MM10; M2x'
expect 0 "names and identifiers that are not milestones"
fresh
printf 'M2\000binary\000' >"$tmp/w/tests/data/planted.bin"
expect 0 "a binary file"
fresh
printf 'caf\351 M3 note\n' >>"$tmp/w/README.md"
expect 1 "a text file with an invalid UTF-8 byte" 'README.md:'

# The allowlist.
fresh
also README.md 'The Apple M2 build is not tested.'
expect 1 "a hit that is not a milestone, not yet listed" 'README.md:'
also "$allow" 'README.md	Apple M2	a processor name, not a milestone'
expect 0 "the same hit, listed"
fresh
also DESIGN.md 'The Apple M2 build is not tested.'
also "$allow" 'README.md	Apple M2	a processor name, not a milestone'
expect 1 "listed for another file only" 'DESIGN.md:'
fresh
also "$allow" 'README.md	no such line	stale'
expect 1 "an entry that matches nothing" 'entry matches nothing'
fresh
also README.md 'The Apple M2 build is not tested.'
also "$allow" 'README.md	Apple M2'
expect 1 "an entry without a reason" 'entry without a file, a string and a reason'

if [ "$fails" -ne 0 ]; then
  echo "milestone-check-selftest: $fails of $cases cases failed" >&2
  exit 1
fi
echo "milestone-check-selftest: $cases cases pass"
