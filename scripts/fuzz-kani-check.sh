#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# fuzz-kani-check.sh — every fuzz target and every Kani proof is run by its gate.
#
# Fuzz: each fuzz_targets/<t>.rs has a [[bin]] named <t> and is in FUZZ_TARGETS,
# and each FUZZ_TARGETS entry has its file. Kani: each #[kani::proof] function is
# in KANI_HARNESSES (a crate `make kani` proves harness by harness) or lives in a
# crate it proves whole; a proofs/ file holding one is compiled in by its crate's
# lib.rs; each KANI_HARNESSES entry is a proof. The lists are read from the
# Makefile with make itself. FUZZ_KANI_ROOT points the check at another tree.
set -eu

root=${FUZZ_KANI_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}
fuzz_dir=foldparse-codecs/fuzz
fail=0
bad() {
  echo "fuzz-kani-check: $*" >&2
  fail=1
}

var() { # NAME — the Makefile's value of NAME, one word per line
  printf 'include Makefile\n.PHONY: fuzz-kani-var\nfuzz-kani-var:\n\t@echo %s(%s)\n' '$' "$1" \
    | make -s --no-print-directory -C "$root" -f - fuzz-kani-var | tr ' ' '\n' | sed '/^$/d'
}
has() { # WORD LIST
  printf '%s\n' "$2" | grep -qxF -- "$1"
}

# Fuzz targets.
listed=$(var FUZZ_TARGETS)
bins=$(awk '
    /^\[\[bin\]\]/ { inbin = 1; name = ""; next }
    /^\[/ { inbin = 0 }
    inbin && /^name *=/ { name = $0; sub(/^name *= *"/, "", name); sub(/".*/, "", name) }
    inbin && /^path *=/ { p = $0; sub(/^path *= *"/, "", p); sub(/".*/, "", p); print name " " p }
' "$root/$fuzz_dir/Cargo.toml")
n_fuzz=0
for f in "$root/$fuzz_dir"/fuzz_targets/*.rs; do
  [ -f "$f" ] || continue
  t=$(basename "$f" .rs)
  n_fuzz=$((n_fuzz + 1))
  has "$t fuzz_targets/$t.rs" "$bins" || bad "fuzz target $t has no [[bin]] named $t in $fuzz_dir/Cargo.toml"
  has "$t" "$listed" || bad "fuzz target $t is not in the Makefile's FUZZ_TARGETS"
done
for t in $listed; do
  [ -f "$root/$fuzz_dir/fuzz_targets/$t.rs" ] || bad "FUZZ_TARGETS names $t, which has no $fuzz_dir/fuzz_targets/$t.rs"
done

# Kani proofs. A line of the kani recipe running `kani -p <crate>` with --harness
# proves the KANI_HARNESSES it is given; without it, the whole crate.
kani_lines=$(awk '
    /^kani:/ { r = 1; next }
    r && !/^\t/ { r = 0 }
    r && /kani -p [a-z0-9_-]/ && !/^[[:space:]]*@?#/
' "$root/Makefile")
each_crates=$(printf '%s\n' "$kani_lines" | grep -e '--harness' | sed -n 's/.*kani -p \([a-z0-9_-]*\).*/\1/p' | sort -u)
whole_crates=$(printf '%s\n' "$kani_lines" | grep -v -e '--harness' | sed -n 's/.*kani -p \([a-z0-9_-]*\).*/\1/p' | sort -u)
harnesses=$(var KANI_HARNESSES)
proofs=$(cd "$root" && find . -name '*.rs' -not -path '*/target/*' -not -path './.git/*' | sort \
  | while IFS= read -r f; do
    awk -v f="${f#./}" '
            /^[[:space:]]*#\[kani::proof\]/ { p = 1; next }
            p && /fn [A-Za-z0-9_]+/ {
                n = $0; sub(/.*fn /, "", n); sub(/[^A-Za-z0-9_].*/, "", n)
                print f " " n; p = 0
            }' "$f"
  done)
n_kani=0
each_proofs=
while IFS=' ' read -r f h; do
  [ -n "$h" ] || continue
  n_kani=$((n_kani + 1))
  crate=${f%%/*}
  case $f in
    "$crate"/proofs/*)
      grep -qF "\"../proofs/$(basename "$f")\"" "$root/$crate/src/lib.rs" 2>/dev/null \
        || bad "$f holds proof $h, but $crate/src/lib.rs does not compile it in"
      ;;
    *) ;;
  esac
  if has "$crate" "$whole_crates"; then
    :
  elif has "$crate" "$each_crates"; then
    each_proofs="$each_proofs
$h"
    has "$h" "$harnesses" || bad "Kani proof $h ($f) is not in the Makefile's KANI_HARNESSES"
  else
    bad "Kani proof $h ($f) is in $crate, which make kani does not prove"
  fi
done <<EOF
$proofs
EOF
for h in $harnesses; do
  has "$h" "$each_proofs" || bad "KANI_HARNESSES names $h, which is no #[kani::proof] in a crate proved harness by harness"
done

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "fuzz-kani-check: $n_fuzz fuzz targets and $n_kani Kani proofs, each run by its gate"
