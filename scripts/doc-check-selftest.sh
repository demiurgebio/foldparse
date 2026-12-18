#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# doc-check-selftest.sh — copy the tracked tree, plant one fault at a time, and
# see doc-check.sh fail on each with the message that names it; the tree as it
# is and the look-alikes that are not faults pass. Touches nothing outside a
# temporary directory.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
check="$here/doc-check.sh"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/doc-selftest.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' INT TERM

mkdir "$tmp/base"
(cd "$root" && git ls-files -z | tar --null -T - -cf -) | tar -C "$tmp/base" -xf -

allow=scripts/doc-check-allowlist.tsv

fresh() {
  rm -rf "$tmp/w"
  cp -R "$tmp/base" "$tmp/w"
}
also() { # FILE TEXT — append a line to the current copy
  mkdir -p "$(dirname "$tmp/w/$1")"
  printf '%s\n' "$2" >>"$tmp/w/$1"
}

cases=0
fails=0
expect() { # WANT(0|1) LABEL [TEXT the output must hold]
  cases=$((cases + 1))
  set +e
  DOC_ROOT="$tmp/w" sh "$check" >"$tmp/out" 2>&1
  got=$?
  set -e
  if [ "$got" -ne "$1" ]; then
    echo "doc-check-selftest: $2: exit $got, wanted $1" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  elif [ $# -ge 3 ] && ! grep -qF -- "$3" "$tmp/out"; then
    echo "doc-check-selftest: $2: the output does not say: $3" >&2
    sed 's/^/  /' "$tmp/out" >&2
    fails=$((fails + 1))
  fi
}

fresh
expect 0 "the tree as it is" 'no dead or orphaned Markdown'

# Orphans.
fresh
also reference/new-note.md 'A note nothing names.'
expect 1 "an orphan .md" 'reference/new-note.md: orphan'
fresh
also reference/new-note.md 'A note that names itself: reference/new-note.md.'
expect 1 "a .md that only names itself" 'reference/new-note.md: orphan'
fresh
also reference/new-note.md 'A note.'
also CHANGELOG.md 'Added reference/new-note.md.'
expect 1 "a .md named only by CHANGELOG.md" 'reference/new-note.md: orphan'
fresh
also reference/new-note.md 'A note.'
also DESIGN.md 'See reference/new-note.md.'
expect 0 "a .md named by another file"
fresh
also reference/new-note.md 'A note.'
also reference/MANIFEST.md 'See new-note.md.'
expect 0 "a .md named by a relative path from its neighbour"
fresh
also reference/new-note.md 'A note.'
also foldparse-codecs/src/lib.rs '// See reference/new-note.md.'
expect 0 "a .md named from a source file"
fresh
also foldparse-codecs/proofs/extra.md 'A note.'
also foldparse-codecs/src/lib.rs '// See proofs/extra.md.'
expect 0 "a .md named by a path from the crate root, in a .rs file"
fresh
also foldparse-codecs/proofs/extra.md 'A note.'
also foldparse-codecs/tests/data/cfg.toml '# See proofs/extra.md.'
expect 0 "a .md named by a path from the crate root, in a .toml file below it"
fresh
also foldparse-codecs/src/new-note.md 'A note.'
also scripts/sbom.sh '# See reference/../foldparse-codecs/src/new-note.md.'
expect 0 "a .md named by a path with a .. in it"

# Dead paths.
fresh
also foldparse-codecs/src/lib.rs '// See reference/no-such-note.md.'
expect 1 "a .rs comment naming a missing .md" 'dead path: reference/no-such-note.md'
fresh
also foldparse-codecs/src/lib.rs 'let s = "see reference/no-such-note.md\n";'
expect 1 "a .rs string ending the path in an escape" 'dead path: reference/no-such-note.md'
fresh
# shellcheck disable=SC1003 # the trailing backslash is the plant
also Makefile '	@echo reference/no-such-note.md \'
expect 1 "a path before a line continuation" 'dead path: reference/no-such-note.md'
fresh
printf 'See reference/no-such-note.md\r\n' >>"$tmp/w/DESIGN.md"
expect 1 "a path at the end of a CRLF line" 'dead path: reference/no-such-note.md'
fresh
also README.md 'See "reference/no-such-note.md" and '"'"'reference/no-such-note.md'"'"'.'
expect 1 "a path in quotes" 'dead path: reference/no-such-note.md'
fresh
also DESIGN.md '../README.md.'
expect 1 "a .. from the root that climbs out, naming a file that exists" 'dead path: ../README.md'
fresh
also README.md 'See [the note](reference/no-such-note.md#top).'
expect 1 "a link to a missing .md, with an anchor" 'dead path: reference/no-such-note.md'
fresh
also README.md 'See **reference/no-such-note.md**.'
expect 1 "a bold path to a missing .md" 'dead path: reference/no-such-note.md'
fresh
also scripts/sbom.sh '# See reference/../no-such-note.md:12'
expect 1 "a .. path to a missing .md, with a line number" 'dead path: reference/../no-such-note.md'
fresh
also foldparse-codecs/proofs/extra.md 'A note.'
also foldparse-codecs/src/lib.rs '// See proofs/extra.md.'
also foldparse-codecs/src/README.md 'See proofs/extra.md.'
expect 1 "the crate root does not resolve a path named in a .md file" 'dead path: proofs/extra.md'
fresh
mv "$tmp/w/reference/MANIFEST.md" "$tmp/w/reference/MANIFEST-renamed.md"
also DESIGN.md 'The manifest is in reference/MANIFEST-renamed.md.'
expect 1 "a renamed file whose citers were not repointed" 'dead path: reference/MANIFEST.md'
fresh
also DESIGN.md 'Escapes the tree: ../../outside.md.'
expect 1 "a path that climbs out of the tree" 'dead path: ../../outside.md'

# Look-alikes that are not paths.
fresh
also DESIGN.md 'See https://example.org/docs/no-such-note.md and <https://example.org/x.md>.'
expect 0 "a URL ending .md"
fresh
also DESIGN.md 'The files docs/*.md and *.md are globs; so are **.md and "**/CHANGELOG.md".'
expect 0 "a glob ending .md"
fresh
also DESIGN.md 'Write the note as a .md file; foo.md.bak is not one, nor is x.mdx.'
expect 0 "a bare extension and other extensions"
fresh
# shellcheck disable=SC2016 # the text is the plant, not an expansion
also scripts/sbom.sh 'f="${d#"$root"/}/README.md"'
expect 0 "a shell expansion"
fresh
printf 'reference/no-such-note.md\n\000\n' >"$tmp/w/tests/data/planted.bin"
expect 0 "a binary file"

# The allowlist.
fresh
also reference/new-note.md 'A note nothing names.'
also "$allow" 'reference/new-note.md	listed on purpose'
expect 0 "an orphan, listed"
fresh
also reference/new-note.md 'A note nothing names.'
also "$allow" 'reference/zzz.md	see reference/new-note.md'
expect 1 "an orphan named only in an allowlist reason" 'reference/new-note.md: orphan'
fresh
also "$allow" 'reference/no-such-note.md	nothing here'
expect 1 "an entry that matches nothing" 'entry matches nothing'
fresh
also reference/new-note.md 'A note nothing names.'
also "$allow" 'reference/new-note.md'
expect 1 "an entry without a reason" 'entry without a glob and a reason'
fresh
also foldparse-codecs/fuzz/deeper/README.md 'A page one level too deep for the crate-page glob.'
expect 1 "the crate-page glob does not reach a deeper README" 'foldparse-codecs/fuzz/deeper/README.md: orphan'

if [ "$fails" -ne 0 ]; then
  echo "doc-check-selftest: $fails of $cases cases failed" >&2
  exit 1
fi
echo "doc-check-selftest: $cases cases pass"
