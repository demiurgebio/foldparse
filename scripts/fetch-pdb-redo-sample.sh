#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
#
# fetch-pdb-redo-sample.sh — fetch PDB-REDO entries (public data) for the PDB-REDO leg of
# `make pdb-oracle`, into tests/data/pdb-redo/ (gitignored): each entry's legacy-PDB file,
# which foldParse reads, and its mmCIF file, which the oracle reads. An entry is kept only
# with both.
#
# Usage: scripts/fetch-pdb-redo-sample.sh [id ...]
# The default list is tests/data/pdb-oracle/redo-ids.txt; that directory holds the files'
# checksums from the recorded run.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="$root/tests/data/pdb-redo"
mkdir -p "$out_dir"
base="https://pdb-redo.eu/db"

if [ $# -gt 0 ]; then
  ids="$*"
else
  ids="$(cat "$root/tests/data/pdb-oracle/redo-ids.txt")"
fi
ok=0
for id in $ids; do
  pdb="$out_dir/$id.pdb"
  cif="$out_dir/$id.cif"
  if [ -s "$pdb" ] && [ -s "$cif" ]; then
    echo "  $id: cached"
    ok=$((ok + 1))
    continue
  fi
  if curl -fsSL "$base/$id/${id}_final.pdb" -o "$pdb" 2>/dev/null && [ -s "$pdb" ] \
    && curl -fsSL "$base/$id/${id}_final.cif" -o "$cif" 2>/dev/null && [ -s "$cif" ]; then
    echo "  $id: fetched ($(wc -l <"$pdb") lines)"
    ok=$((ok + 1))
  else
    echo "  $id: FETCH FAILED (no such entry, or network)" >&2
    rm -f "$pdb" "$cif"
  fi
done
echo "== $ok fetched/cached in $out_dir =="
