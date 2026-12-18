#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# claims-check-selftest.sh — copy the tracked tree, seed one false claim at a time,
# and see claims-check.sh fail on each with the message that names it; the unseeded
# copy, and a negated mention, pass. Touches nothing outside a temporary directory.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
check="$here/claims-check.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/claims-selftest.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

mkdir "$tmp/base"
(cd "$root" && git ls-files -z | tar --null -T - -cf -) | tar -C "$tmp/base" -xf -

fresh() {
  rm -rf "$tmp/w"
  cp -R "$tmp/base" "$tmp/w"
}
append() { # FILE LINE
  fresh
  printf '%s\n' "$2" >>"$tmp/w/$1"
}
also() { # FILE LINE — append to the current copy
  printf '%s\n' "$2" >>"$tmp/w/$1"
}
replace() { # FILE OLD NEW — every occurrence
  fresh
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
drop_line() { # FILE LINE
  fresh
  awk -v s="$2" '$0 != s' "$tmp/w/$1" >"$tmp/w/$1.new"
  mv "$tmp/w/$1.new" "$tmp/w/$1"
}
chomp() { # FILE — drop the final newline
  fresh
  printf '%s' "$(cat "$tmp/w/$1")" >"$tmp/w/$1.new"
  mv "$tmp/w/$1.new" "$tmp/w/$1"
}
tab=$(printf '\t')

cases=0
fails=0
expect() { # WANT(0|1) LABEL [TEXT the output must hold]
  cases=$((cases + 1))
  set +e
  CLAIMS_ROOT="$tmp/w" bash "$check" --check >"$tmp/out" 2>&1
  got=$?
  set -e
  if [ "$got" -ne "$1" ]; then
    echo "claims-check-selftest: $2: exit $got, wanted $1" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  elif [ $# -ge 3 ] && ! grep -qF -- "$3" "$tmp/out"; then
    echo "claims-check-selftest: $2: the output does not say: $3" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  fi
}

fresh
expect 0 "the tree as it is"

replace README.md 'Builtins.lean' ''
expect 1 "README.md drops the trusted Lean models" 'does not name lean/Foldparse/Builtins.lean'
append README.md 'Lean full-domain proofs cover the five Lean-cored codecs.'
expect 1 "README.md miscounts" 'says "five lean-cored codecs"'
replace README.md '| Delta | decode + roundtrip, full-domain | yes |' '| Delta | decode + roundtrip, full-domain | no |'
expect 1 "README.md claim table edited by hand" 'README verification-claims table is stale'

append DESIGN.md 'foldparse-align superposes two structures.'
expect 1 "DESIGN.md names a crate that does not exist" 'names foldparse-align'
drop_line DESIGN.md 'foldparse-msa'
expect 1 "DESIGN.md crate graph edited by hand" 'crate graph is stale'
replace DESIGN.md '<!-- END crate-graph -->' '<!-- BEGIN crate-graph -->'
expect 1 "DESIGN.md crate graph markers broken" 'needs its generated-block markers'
append DESIGN.md 'The readers are validated against the full PDB archive.'
expect 1 "DESIGN.md claims an archive run" 'claims a run over the PDB archive'

append DESIGN.md 'Lean 4 full-domain proofs on the five pure-integer cores.'
expect 1 "DESIGN.md miscounts" 'says "five pure-integer cores"'
append CHANGELOG.md '- The six BinaryCIF codecs.'
expect 1 "CHANGELOG.md miscounts" 'the manifest has 7'

append foldparse-msgpack/README.md 'Every entry point has a Kani harness.'
expect 1 "the msgpack README claims Kani" 'says Kani'
append foldparse-msgpack/README.md 'Kani proves no panics on the read path.'
expect 1 "the msgpack README claims Kani before a negation" 'says Kani'
append foldparse-msgpack/README.md 'Not every path is covered, but each entry point has a Kani harness.'
expect 1 "the msgpack README claims Kani after a negated clause" 'says Kani'
append foldparse-msgpack/README.md 'A no_std reader, Kani-verified on every entry point.'
expect 1 "the msgpack README claims Kani after no_std" 'says Kani'
append foldparse-msgpack/README.md 'The no-panic floor is checked by Kani.'
expect 1 "the msgpack README claims Kani after no-panic" 'says Kani'
append foldparse-msgpack/README.md '| Unsafe | none | Kani |'
expect 1 "the msgpack README claims Kani in a table cell after none" 'says Kani'
append foldparse-msgpack/README.md 'Every entry point has a Kani harness, #[kani::proof].'
expect 1 "the msgpack README quotes a harness it does not have" 'says Kani'
append foldparse-msgpack/src/lib.rs '// No kani::proof harness here.'
also foldparse-msgpack/README.md 'Every entry point has a Kani harness.'
expect 1 "a comment naming kani::proof is not a harness" 'says Kani'
append foldparse-msgpack/README.md 'Lean proves the decoder total.'
expect 1 "the msgpack README claims Lean" 'says Lean'
append foldparse-msgpack/README.md 'It has no Kani harness, but Lean proofs cover it.'
expect 1 "the msgpack README claims Lean after a negated clause" 'says Lean'
append foldparse-msgpack/README.md 'The decoder is proved panic-free.'
expect 1 "the msgpack README claims a proof" 'says proved'
append foldparse-msgpack/README.md 'It has no Lean proof and is not proved; a lean reader.'
expect 0 "the msgpack README denies a proof"

replace lean/README.md 'RunLengthSpec.lean' ''
expect 1 "lean/README.md drops a spec" 'does not name RunLengthSpec.lean'
append lean/README.md 'foldparse_codecs.delta_decode_spec proves decode.'
expect 1 "lean/README.md names a theorem that does not exist" 'names Lean theorem delta_decode_spec'
append lean/README.md 'The models are in Foldparse/FunsExternal.lean.'
expect 1 "lean/README.md names a file that does not exist" 'names FunsExternal.lean'

append Cargo.toml '# foldparse-spatial joins later.'
expect 1 "Cargo.toml names a crate that does not exist" 'names foldparse-spatial'
append reference/MANIFEST.md 'The MRC byte table is for foldparse-map.'
expect 1 "reference/ names a crate that does not exist" 'names foldparse-map'

replace reference/verification-claims.tsv 'checked_scale_i32_spec' 'checked_scale_i32_specx'
expect 1 "the manifest names a theorem that does not exist" "no '#print axioms checked_scale_i32_specx'"
chomp reference/verification-claims.tsv
expect 0 "the manifest's last row has no newline"
replace reference/verification-claims.tsv "$tab— (float; tested-tier only)$tab" "$tab$tab"
expect 1 "the manifest has an empty lean_display" 'interval_quantization: a manifest cell is empty'

want=30
if [ "$cases" -ne "$want" ]; then
  echo "claims-check-selftest: ran $cases cases, expected $want" >&2
  fails=$((fails + 1))
fi
if [ "$fails" -ne 0 ]; then
  echo "claims-check-selftest: $fails of $cases cases FAILED" >&2
  exit 1
fi
echo "claims-check-selftest: $cases cases passed"
