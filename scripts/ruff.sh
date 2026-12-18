#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
#
# ruff.sh: run the pinned ruff (scripts/ruff-requirements.txt) with the arguments given,
# installing it first into the gitignored .venv-ruff when that holds another version or none.
# The install takes wheels only, each checked against the file's hashes.
#
# USAGE: sh scripts/ruff.sh check .        # or: format --check .
#        PYTHON=python3.12 sh scripts/ruff.sh ...
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
venv="$root/.venv-ruff"
req="$root/scripts/ruff-requirements.txt"
want=$(sed -n 's/^ruff==\([^ ]*\).*/\1/p' "$req")
[ -n "$want" ] || {
  echo "ruff.sh: no ruff== line in $req" >&2
  exit 2
}

have=$("$venv/bin/ruff" --version 2>/dev/null | sed -n 's/^ruff //p') || have=
if [ "$have" != "$want" ]; then
  py="${PYTHON:-python3}"
  command -v "$py" >/dev/null || {
    echo "ruff.sh: $py not found; set PYTHON=" >&2
    exit 2
  }
  echo "ruff.sh: installing ruff $want into $venv" >&2
  rm -rf "$venv"
  "$py" -m venv "$venv"
  "$venv/bin/python" -m pip install --quiet --disable-pip-version-check \
    --require-hashes --only-binary :all: -r "$req"
fi

cd "$root"
exec "$venv/bin/ruff" "$@"
