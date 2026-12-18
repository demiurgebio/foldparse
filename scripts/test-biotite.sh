#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# test-biotite.sh — run foldParse's biotite-facing smoke tests under each biotite version
# given, default 1.5.0, the floor of the `biotite` extra (foldparse-python/pyproject.toml).
# `make python` (scripts/build-python.sh) runs them under the newest the extra allows; this
# runs them under the others. Each version gets its own venv, .venv-biotite-<version>.
#
# The compiled extension must already be built (run scripts/build-python.sh first — the
# abi3 `_core.*.so` is Python-version-independent, so this reuses it via PYTHONPATH).
#
# USAGE: scripts/test-biotite.sh [version ...]   # PYTHON= picks the interpreter (python3.12)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
pkg="$root/foldparse-python/python"
py="${PYTHON:-python3.12}"

if ! ls "$pkg"/foldparse/_core*.so >/dev/null 2>&1; then
  echo "test-biotite: extension not built; run scripts/build-python.sh first" >&2
  exit 1
fi

[ $# -gt 0 ] || set -- 1.5.0
for want in "$@"; do
  venv="$root/.venv-biotite-$want"
  "$venv/bin/python" -m pip --version >/dev/null 2>&1 || "$py" -m venv "$venv"
  # Every other package at the version scripts/python-requirements.txt pins: its lines
  # but biotite's are the constraints.
  grep -v '^biotite==' "$root/scripts/python-requirements.txt" >"$venv/constraints.txt"
  "$venv/bin/python" -m pip install --quiet --disable-pip-version-check \
    -c "$venv/constraints.txt" numpy "biotite==$want"
  ver="$("$venv/bin/python" -c 'import biotite; print(biotite.__version__)')"
  [ "$ver" = "$want" ] || {
    echo "test-biotite: asked for biotite $want, got $ver" >&2
    exit 1
  }
  # The biotite-facing tests (not the sequence-only one).
  for t in smoke smoke_text smoke_writers smoke_categories smoke_stack smoke_biotite_compat \
    smoke_strategy_b smoke_res_id smoke_limits reproducibility; do
    echo "== biotite $ver: $t =="
    PYTHONPATH="$pkg" "$venv/bin/python" "$root/foldparse-python/tests/$t.py"
  done
  echo "test-biotite: all biotite-facing tests green on biotite $ver"
done
