#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
#
# fetch-mmcif-sample.sh — fetch mmCIF files from RCSB (public data) for `make mmcif-oracle`,
# into tests/data/mmcif/ (gitignored), the directory `make mmcif-differential` reads too.
# Mirrors fetch-pdb-sample.sh.
#
# Usage: scripts/fetch-mmcif-sample.sh [--ledger] [id ...]
# The default list is tests/data/mmcif-oracle/ids.txt, the input of the mmcif-oracle figure
# the README quotes; that directory holds the files' checksums from the recorded run.
# With --ledger the list is tests/data/mmcif-oracle/ledger-ids.txt (the first 200 ids of
# tests/data/repro-golden.tsv) and the files go to tests/data/mmcif-ledger/ (gitignored), so
# the tools that read tests/data/mmcif/ do not read them.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="$root/tests/data/mmcif"
list="$root/tests/data/mmcif-oracle/ids.txt"
if [ "${1:-}" = "--ledger" ]; then
  shift
  out_dir="$root/tests/data/mmcif-ledger"
  list="$root/tests/data/mmcif-oracle/ledger-ids.txt"
fi
mkdir -p "$out_dir"
base="https://files.rcsb.org/download"

if [ $# -gt 0 ]; then
  ids="$*"
else
  ids="$(cat "$list")"
fi
ok=0
for id in $ids; do
  up="$(echo "$id" | tr '[:lower:]' '[:upper:]')"
  out="$out_dir/$id.cif"
  if [ -s "$out" ]; then
    echo "  $id: cached"
    ok=$((ok + 1))
    continue
  fi
  if curl -fsSL "$base/$up.cif" -o "$out" 2>/dev/null && [ -s "$out" ]; then
    echo "  $id: fetched ($(wc -l <"$out") lines)"
    ok=$((ok + 1))
  else
    echo "  $id: FETCH FAILED (no such entry, or network)" >&2
    rm -f "$out"
  fi
done
echo "== $ok fetched/cached in $out_dir =="
