#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# public-text-check-selftest.sh — plant a line, see public-text-check.sh fail each
# pattern set, in a tracked file and in a packaged untracked one; remove it, see it
# pass. Runs in a throwaway repository with one tiny crate; touches nothing else.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
check="$here/public-text-check.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
cd "$tmp"

git init -q .
mkdir -p tcrate/src scripts
cat >Cargo.toml <<'EOF'
[workspace]
resolver = "2"
members = ["tcrate"]
EOF
cat >tcrate/Cargo.toml <<'EOF'
[package]
name = "tcrate"
version = "0.0.0"
edition = "2021"
EOF
echo '// clean' >tcrate/src/lib.rs
printf '# nothing allowed\n' >scripts/public-text-allowlist.tsv
printf 'other\tzzparser\nprivate\tzzprivate|zzhome\n# a comment\n\n' >"$tmp.patterns"
git add -A
git -c user.name=t -c user.email=t@t commit -q --no-gpg-sign -m base

export PTC_CRATES=tcrate
fails=0
expect() { # WANT(0|1) LABEL
  want=$1
  label=$2
  set +e
  sh "$check" "$tmp.patterns" >"$tmp.out" 2>&1
  got=$?
  set -e
  if [ "$got" -ne "$want" ]; then
    echo "FAIL: $label (exit $got, wanted $want)"
    cat "$tmp.out"
    fails=$((fails + 1))
  else
    echo "ok:   $label"
  fi
}

expect 0 "clean tree passes"

for set in other private; do
  if [ "$set" = other ]; then seed='zzparser'; else seed='see zzhome/x'; fi

  echo "$seed" >>tcrate/src/lib.rs
  git add -A
  expect 1 "$set seeded in a tracked file fails"
  if grep -q "$seed" "$tmp.out"; then
    echo "FAIL: the report echoes the matched text"
    fails=$((fails + 1))
  fi
  git reset -q --hard
  expect 0 "$set removed: passes"

  echo "$seed" >tcrate/src/extra.rs
  expect 1 "$set seeded in a packaged, untracked file fails"
  rm tcrate/src/extra.rs
  expect 0 "$set removed again: passes"
done

# A file name outside ASCII, and a file that is not valid UTF-8, are scanned too.
export LC_ALL=C.UTF-8
printf 'zzparser\n' >"$(printf 'caf\303\251').md"
git add -A
expect 1 "other in a file with a non-ASCII name fails"
git reset -q --hard
git clean -q -fd
printf 'zzhome \377\n' >tcrate/src/latin.rs
git add -A
expect 1 "private in a file with invalid UTF-8 fails"
git reset -q --hard
git clean -q -fd
unset LC_ALL
expect 0 "plants removed: passes"

# The allowlist exempts `other` for a reviewed file and never `private`.
printf 'tcrate/src/lib.rs\ta differential oracle\n' >scripts/public-text-allowlist.tsv
echo 'zzparser' >>tcrate/src/lib.rs
expect 0 "other in an allowlisted file passes"
echo 'zz zzhome' >>tcrate/src/lib.rs
expect 1 "private in an allowlisted file still fails"
git reset -q --hard
printf 'tcrate/src/lib.rs\n' >scripts/public-text-allowlist.tsv
expect 2 "an allowlist entry without a reason is refused"
git reset -q --hard
printf 'frobnicate zzparser\n' >"$tmp.patterns"
expect 2 "an unknown pattern set is refused"
printf 'other\tzzparser\n' >"$tmp.patterns"
expect 2 "a pattern file with no private patterns is refused"
printf 'private\tzzhome\n# other\n' >"$tmp.patterns"
expect 2 "a pattern file with no other patterns is refused"

# Built archives: a planted line inside a wheel (zip) and an sdist (tar.gz) is found,
# and the report names the archive and the member.
printf 'other\tzzparser\nprivate\tzzprivate|zzhome\n' >"$tmp.patterns"
printf '# nothing allowed\n' >scripts/public-text-allowlist.tsv
ar=$(mktemp -d)
mkdir -p "$ar/pkg"
echo '# clean' >"$ar/pkg/mod.py"
here_dir=$(pwd)
(cd "$ar" && zip -q -r "$ar/p-0-py3-none-any.whl" pkg && tar -czf "$ar/p-0.tar.gz" pkg)
export PTC_ARCHIVES="$ar/p-0-py3-none-any.whl $ar/p-0.tar.gz"
expect 0 "clean archives pass"
echo 'zzparser' >"$ar/pkg/mod.py"
(cd "$ar" && rm -f ./*.whl ./*.tar.gz && zip -q -r "$ar/p-0-py3-none-any.whl" pkg && tar -czf "$ar/p-0.tar.gz" pkg)
expect 1 "other planted in a wheel and an sdist fails"
if ! grep -q 'p-0-py3-none-any.whl!pkg/mod.py:1' "$tmp.out" \
  || ! grep -q 'p-0.tar.gz!pkg/mod.py:1' "$tmp.out"; then
  echo "FAIL: the report does not name both archives and the member"
  cat "$tmp.out"
  fails=$((fails + 1))
fi

# The allowlist for archive members: a plain entry names the member as a tracked path
# (an sdist's top directory dropped); `@` entries match archive members only, with *.
printf 'mod.py\tan sdist copy of a tracked file\n' >scripts/public-text-allowlist.tsv
export PTC_ARCHIVES="$ar/p-0.tar.gz"
expect 0 "other in an sdist member listed by its tracked path passes"
export PTC_ARCHIVES="$ar/p-0-py3-none-any.whl"
expect 1 "the same entry does not cover a wheel member of another path"
printf '@pkg/mod.py\ta wheel module\n' >scripts/public-text-allowlist.tsv
expect 0 "other in a wheel member listed with @ passes"
printf '@p*/m*.py\ta wheel module, globbed\n' >scripts/public-text-allowlist.tsv
expect 0 "an @ entry may use *"
printf '@pkg/other.py\tnot this one\n' >scripts/public-text-allowlist.tsv
expect 1 "an @ entry for another member does not cover it"
printf '# nothing allowed\n' >scripts/public-text-allowlist.tsv
export PTC_ARCHIVES="$ar/p-0-py3-none-any.whl $ar/p-0.tar.gz"

echo 'zz zzhome' >"$ar/pkg/mod.py"
(cd "$ar" && rm -f ./*.whl ./*.tar.gz && zip -q -r "$ar/p-0-py3-none-any.whl" pkg)
export PTC_ARCHIVES="$ar/p-0-py3-none-any.whl"
expect 1 "private planted in a wheel fails"
export PTC_ARCHIVES="$ar/none.whl"
expect 2 "a missing archive is refused"

# A scan that could not read or unpack something must fail, never report clean.
printf 'not a tarball' >"$ar/bad.tar.gz"
export PTC_ARCHIVES="$ar/bad.tar.gz"
expect 2 "a corrupt archive is refused"
printf 'not a zip' >"$ar/bad.whl"
export PTC_ARCHIVES="$ar/bad.whl"
expect 2 "a corrupt wheel is refused"
mkdir -p "$ar/m"
echo 'zz zzhome' >"$ar/m/secret.txt"
(cd "$ar" && tar --mode=a-rwx -czf "$ar/mode0.tar.gz" m)
export PTC_ARCHIVES="$ar/mode0.tar.gz"
expect 1 "private text in an unreadable (mode 000) member is still found"
mkdir -p "$ar/n"
echo 'zz zzhome' >"$ar/n/$(printf 'a\nb.txt')"
(cd "$ar" && tar -czf "$ar/nl.tar.gz" n)
export PTC_ARCHIVES="$ar/nl.tar.gz"
expect 2 "a member name holding a newline is refused"
unset PTC_ARCHIVES
printf 'private\tzz(zzhome\n' >"$tmp.patterns"
expect 2 "a broken pattern is refused, not reported clean"
printf 'other\tzzparser\nprivate\tzzprivate|zzhome\n' >"$tmp.patterns"
# An @ glob is anchored at the end: a longer member name is not covered.
printf 'zzparser\n' >"$ar/pkg/mod.py.txt"
(cd "$ar" && rm -f ./*.whl ./*.tar.gz && zip -q -r "$ar/p-0-py3-none-any.whl" pkg)
export PTC_ARCHIVES="$ar/p-0-py3-none-any.whl"
printf '@pkg/m*.py\ta wheel module\n' >scripts/public-text-allowlist.tsv
echo 'x' >"$ar/pkg/mod.py"
(cd "$ar" && rm -f ./*.whl && zip -q -r "$ar/p-0-py3-none-any.whl" pkg)
expect 1 "an @ glob does not cover a longer member name"
printf '# nothing allowed\n' >scripts/public-text-allowlist.tsv
unset PTC_ARCHIVES
cd "$here_dir"
rm -rf "$ar"

rm -f "$tmp.patterns" "$tmp.out"
if [ "$fails" -ne 0 ]; then
  echo "public-text-check-selftest: $fails failure(s)" >&2
  exit 1
fi
echo "public-text-check-selftest: passed"
