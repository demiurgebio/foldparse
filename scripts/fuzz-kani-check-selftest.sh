#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# fuzz-kani-check-selftest.sh — copy the tracked tree, plant one gap at a time, and
# see fuzz-kani-check.sh fail on each with the message that names it; the tree as
# it is, and each plant once listed, pass. Touches nothing outside a temporary
# directory.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
check="$here/fuzz-kani-check.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/fuzz-kani-selftest.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

mkdir "$tmp/base"
(cd "$root" && git ls-files -z | tar --null -T - -cf -) | tar -C "$tmp/base" -xf -

fz=foldparse-codecs/fuzz
proof='#[kani::proof]
fn planted_proof() {}'

fresh() {
  rm -rf "$tmp/w"
  cp -R "$tmp/base" "$tmp/w"
}
also() { # FILE TEXT — append to the current copy
  printf '%s\n' "$2" >>"$tmp/w/$1"
}
sub() { # FILE OLD NEW — every occurrence, in the current copy
  awk -v o="$2" -v n="$3" '{
        out = ""
        while ((i = index($0, o)) > 0) {
            out = out substr($0, 1, i - 1) n
            $0 = substr($0, i + length(o))
        }
        print out $0
    }' "$tmp/w/$1" >"$tmp/w/$1.new"
  mv "$tmp/w/$1.new" "$tmp/w/$1"
}
target() { # NAME — a target file and its [[bin]]
  also "$fz/fuzz_targets/$1.rs" '#![no_main]'
  also "$fz/Cargo.toml" "
[[bin]]
name = \"$1\"
path = \"fuzz_targets/$1.rs\""
}

cases=0
fails=0
expect() { # WANT(0|1) LABEL [TEXT the output must hold]
  cases=$((cases + 1))
  set +e
  FUZZ_KANI_ROOT="$tmp/w" sh "$check" >"$tmp/out" 2>&1
  got=$?
  set -e
  if [ "$got" -ne "$1" ]; then
    echo "fuzz-kani-check-selftest: $2: exit $got, wanted $1" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  elif [ $# -ge 3 ] && ! grep -qF -- "$3" "$tmp/out"; then
    echo "fuzz-kani-check-selftest: $2: the output does not say: $3" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  fi
}

fresh
expect 0 "the tree as it is"

# Fuzz targets.
fresh
target planted_target
expect 1 "a target on disk, not in FUZZ_TARGETS" 'fuzz target planted_target is not in the Makefile'
sub Makefile 'seq_parse bcif_assembly' 'seq_parse bcif_assembly planted_target'
expect 0 "the same target, listed"
fresh
also "$fz/fuzz_targets/planted_target.rs" '#![no_main]'
sub Makefile 'seq_parse bcif_assembly' 'seq_parse bcif_assembly planted_target'
expect 1 "a listed target with no [[bin]]" 'fuzz target planted_target has no [[bin]]'
fresh
target planted_target
sub "$fz/Cargo.toml" 'path = "fuzz_targets/planted_target.rs"' 'path = "fuzz_targets/other.rs"'
sub Makefile 'seq_parse bcif_assembly' 'seq_parse bcif_assembly planted_target'
expect 1 "a target whose [[bin]] has another path" 'fuzz target planted_target has no [[bin]]'
fresh
sub Makefile 'seq_parse bcif_assembly' 'seq_parse'
expect 1 "a target dropped from FUZZ_TARGETS" 'fuzz target bcif_assembly is not in the Makefile'
fresh
sub Makefile 'seq_parse bcif_assembly' 'seq_parse bcif_assembly no_such_target'
expect 1 "FUZZ_TARGETS names a missing target" 'FUZZ_TARGETS names no_such_target'

# Kani proofs.
fresh
also foldparse-codecs/proofs/delta.rs "$proof"
expect 1 "a codecs proof in neither list" 'Kani proof planted_proof (foldparse-codecs/proofs/delta.rs) is not in'
sub Makefile 'string_array_decode_no_panic' 'string_array_decode_no_panic planted_proof'
expect 0 "the same proof, listed"
fresh
also foldparse-pdb/proofs/hybrid_36.rs "$proof"
expect 0 "a proof in foldparse-pdb, which make kani proves whole"
fresh
also foldparse-pdb/proofs/planted.rs "$proof"
expect 1 "a proofs/ file its crate does not compile in" 'foldparse-pdb/src/lib.rs does not compile it in'
fresh
also foldparse-msa/src/lib.rs "$proof"
expect 1 "a proof in a crate make kani does not prove" 'is in foldparse-msa, which make kani does not prove'
also Makefile 'help-kani:
	@echo "cargo kani -p foldparse-msa"'
expect 1 "the same, with the command named outside the kani recipe" 'is in foldparse-msa, which make kani does not prove'
fresh
sub Makefile 'kani -p foldparse-pdb &&' 'true &&'
expect 1 "the foldparse-pdb stanza gone" 'Kani proof hy36_roundtrip_w4 (foldparse-pdb/proofs/hybrid_36.rs) is in foldparse-pdb'
fresh
sub Makefile 'string_array_decode_no_panic' 'string_array_decode_no_panic no_such_proof'
expect 1 "KANI_HARNESSES names a missing proof" 'KANI_HARNESSES names no_such_proof'

if [ "$fails" -ne 0 ]; then
  echo "fuzz-kani-check-selftest: $fails of $cases cases failed" >&2
  exit 1
fi
echo "fuzz-kani-check-selftest: $cases cases pass"
