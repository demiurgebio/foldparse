#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# build-python-dist.sh [OUTDIR] — build the foldparse wheel and sdist with the
# third-party notices of what the wheel links, list what each holds, check the notices
# against the linked crates, scan both with public-text-check.sh, then install the wheel
# into a clean environment and read a BinaryCIF file with it.
#
# Needs the build venv: run scripts/build-python.sh once (it creates .venv-build with
# maturin). PUBLIC_TEXT_PATTERNS=<untracked file> turns the scan on; without it the scan
# is SKIPPED and says so, as in `make public-text-check`. The install check reads
# tests/data/bcif/1crn.bcif (scripts/fetch-corpus.sh) and is skipped without it.
# PYTHON overrides the interpreter of the clean environment (default python3), which must
# be 3.12 or later: the pinned numpy needs it.
# Nothing is uploaded: publishing is a separate step.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
venv="$root/.venv-build"
py=${PYTHON:-python3}

"$venv/bin/python" -m maturin --version >/dev/null 2>&1 || {
  echo "build-python-dist: no maturin in $venv; run scripts/build-python.sh first" >&2
  exit 2
}

# OUTDIR is made absolute (the build runs in foldparse-python/) and is replaced only
# when it is the default or does not exist or is empty: this script never clears a
# directory it did not make.
default="$root/target/python-dist"
out=${1:-$default}
case $out in /*) ;; *) out="$(pwd)/$out" ;; esac
if [ "$out" = "$default" ]; then
  rm -rf "$out"
elif [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
  echo "build-python-dist: $out exists and is not empty; give an empty or new directory" >&2
  exit 2
fi
mkdir -p "$out"

# The home directory, the cargo registry and the checkout path must not end up in the
# extension's panic and debug strings: remap them, then the scan below reads the binary too.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
# (rustc applies the last matching prefix, so the home directory comes first.)
RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$root=/foldparse"
export RUSTFLAGS
sh "$root/scripts/third-party-notices.sh" write "$root/foldparse-python/THIRD-PARTY-NOTICES"
(cd "$root/foldparse-python" && VIRTUAL_ENV="$venv" "$venv/bin/python" -m maturin build --release --locked --sdist -o "$out")

whl=$(ls "$out"/*.whl)
sdist=$(ls "$out"/*.tar.gz)
echo "== wheel: $(basename "$whl")"
unzip -l "$whl"
echo "== sdist: $(basename "$sdist")"
tar -tzf "$sdist"
sh "$root/scripts/third-party-notices.sh" check "$out"

# No file of either archive names the build: not a file:// URL, the checkout, or the temp
# directory the build ran in (maturin makes .tmpXXXX under TMPDIR), whatever TMPDIR is.
unpacked=$(mktemp -d)
trap 'rm -rf "$unpacked"' EXIT
mkdir "$unpacked/wheel" "$unpacked/sdist"
unzip -q "$whl" -d "$unpacked/wheel"
tar -xzf "$sdist" -C "$unpacked/sdist"
if hits=$(grep -rlaF -e 'file://' -e "$root" -e "${TMPDIR:-/tmp}/.tmp" "$unpacked/wheel" "$unpacked/sdist"); then
  echo "build-python-dist: a build path is in the archives:" >&2
  echo "$hits" | sed "s|^$unpacked/||" >&2
  exit 1
fi
rm -rf "$unpacked"

if [ -n "${PUBLIC_TEXT_PATTERNS-}" ]; then
  PTC_ARCHIVES="$whl $sdist" sh "$root/scripts/public-text-check.sh" "$PUBLIC_TEXT_PATTERNS"
else
  echo "build-python-dist: archive scan SKIPPED, PUBLIC_TEXT_PATTERNS is not set"
fi

clean=$(mktemp -d)
trap 'rm -rf "$clean"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$py" -m venv "$clean/venv"
"$clean/venv/bin/pip" install --quiet --disable-pip-version-check \
  -c "$root/scripts/python-requirements.txt" "$whl"
bcif="$root/tests/data/bcif/1crn.bcif"
if [ -f "$bcif" ]; then
  # -I and a directory with nothing in it: the import must come from the wheel.
  (cd "$clean" && "$clean/venv/bin/python" -I -c '
import sys
import foldparse
assert "site-packages" in foldparse.__file__, foldparse.__file__
cols = foldparse.read_bcif_columns(sys.argv[1])
assert cols["n"] > 0, cols["n"]
print("build-python-dist: the wheel installs clean and reads", cols["n"], "atoms")
' "$bcif")
else
  echo "build-python-dist: read check SKIPPED, no $bcif"
fi
PYTHON="$py" sh "$root/scripts/check-dist.sh" "$out"
echo "build-python-dist: done ($out)"
