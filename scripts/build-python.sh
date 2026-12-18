#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# build-python.sh — build + smoke-test the foldparse PyO3 extension via maturin in
# a local venv. OPT-IN: the binding crate is workspace-excluded (PyO3, std,
# FFI), so it is OFF `make check`; build it explicitly.
#
# The venv (.venv-build, default python3.12 — a PyO3-supported interpreter; the
# system 3.14 is newer than the cached wheels target) is gitignored and
# regenerable. abi3-py38 means the resulting wheel runs on any CPython >= 3.8.
#
# USAGE: scripts/build-python.sh        # or PYTHON=python3.13 scripts/build-python.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
venv="$root/.venv-build"
py="${PYTHON:-python3.12}"

# A venv is not relocatable: its Python console scripts (bin/pip) carry the
# absolute interpreter path the venv was created at in their shebang, while
# bin/python is a symlink that keeps working after the checkout moves. So pip and
# maturin are run as `python -m`, and the venv is recreated only when its
# interpreter or pip is gone.
if ! "$venv/bin/python" -m pip --version >/dev/null 2>&1; then
  command -v "$py" >/dev/null || {
    echo "build-python: $py not found; set PYTHON=" >&2
    exit 1
  }
  if [ -e "$venv" ]; then
    echo "build-python: $venv is unusable (no interpreter or no pip); recreating"
    rm -rf "$venv"
  fi
  echo "build-python: creating $venv ($py)"
  "$py" -m venv "$venv"
fi
# maturin and the newest biotite the extra allows, every package at the version
# scripts/python-requirements.txt pins; scripts/test-biotite.sh runs the floor.
"$venv/bin/python" -m pip install --quiet --disable-pip-version-check \
  -r "$root/scripts/python-requirements.txt"

echo "build-python: maturin develop foldparse"
(cd "$root/foldparse-python" && VIRTUAL_ENV="$venv" "$venv/bin/python" -m maturin develop --release --locked)

echo "build-python: smoke test foldparse"
# A script without the corpus prints a SKIP: line and exits 0, so the count at the end
# is what tells a run that skipped from one that passed.
ran=0
skipped=0
skips=""
for t in smoke smoke_text smoke_writers smoke_categories smoke_stack smoke_biotite_compat \
  smoke_strategy_b smoke_res_id smoke_seq smoke_limits reproducibility; do
  out=$("$venv/bin/python" "$root/foldparse-python/tests/$t.py") || {
    printf '%s\n' "$out"
    echo "build-python: $t.py failed" >&2
    exit 1
  }
  printf '%s\n' "$out"
  ran=$((ran + 1))
  while IFS= read -r line; do
    case $line in
      *SKIP:*)
        skipped=$((skipped + 1))
        skips="$skips  $line"$'\n'
        ;;
      *) ;;
    esac
  done <<<"$out"
done
echo "build-python: $ran smoke scripts run, $skipped skipped"
printf '%s' "$skips"
