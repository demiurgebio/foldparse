#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# check-dist.sh DIR — DIR holds one wheel and one sdist. Install the wheel into a clean
# environment, then unpack the sdist apart from the checkout and run its smoke scripts
# there. The sdist has no corpus, so each script must exit 0 and print a SKIP: line,
# never fail or pass silently on nothing. Needs the network: pip fetches biotite, and every
# package it pulls in, at the versions scripts/python-requirements.txt pins.
# FOLDPARSE_REQUIRE_CORPUS is unset for them. PYTHON overrides the interpreter (default python3),
# which must be 3.12 or later: the pinned biotite and numpy need it.
set -eu

dir=${1:?usage: check-dist.sh DIR}
root=$(cd "$(dirname "$0")/.." && pwd)
py=${PYTHON:-python3}
whl=$(ls "$dir"/*.whl)
sdist=$(ls "$dir"/*.tar.gz)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

"$py" -m venv "$work/venv"
# The smoke scripts import biotite (the extra).
"$work/venv/bin/pip" install --quiet --disable-pip-version-check \
  -c "$root/scripts/python-requirements.txt" "${whl}[biotite]"
mkdir "$work/sdist"
tar -xzf "$sdist" -C "$work/sdist"
tests=$(ls -d "$work"/sdist/*/foldparse-python/tests)

total=0
skipped=0
for t in "$tests"/smoke*.py "$tests"/reproducibility.py; do
  # -I, run from an empty directory: the import must come from the wheel.
  out=$(cd "$work" && env -u FOLDPARSE_REQUIRE_CORPUS "$work/venv/bin/python" -I "$t") || {
    echo "check-dist: $(basename "$t") failed:" >&2
    echo "$out" >&2
    exit 1
  }
  total=$((total + 1))
  case $out in *SKIP:*) skipped=$((skipped + 1)) ;; *) ;; esac
done
# The scripts that need the corpus skip (smoke_seq needs none); one that did not say so
# would have failed above, and a corpus that leaked in would show as no skip at all.
[ "$skipped" -gt 0 ] || {
  echo "check-dist: no sdist smoke script skipped; is a corpus present?" >&2
  exit 1
}
echo "check-dist: the wheel installs clean; $skipped of $total sdist smoke scripts skip without the corpus, the rest pass"
