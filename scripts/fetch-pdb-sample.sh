#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
#
# fetch-pdb-sample.sh — fetch legacy-PDB files from RCSB (public data) for the
# text-vs-binary differential, into tests/data/pdb/ (gitignored). Mirrors
# fetch-corpus.sh (curl from an RCSB endpoint). The .pdb path is then validated by
# examples/pdb_vs_binary.rs against the SAME structures' BinaryCIF AtomArrays.
#
# Usage: scripts/fetch-pdb-sample.sh [id ...]
# The default list is tests/data/pdb-oracle/ids.txt, the input of the pdb-oracle figure the
# README quotes; that directory holds the files' checksums from the recorded run.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="$root/tests/data/pdb"
mkdir -p "$out_dir"
base="https://files.rcsb.org/download"

if [ $# -gt 0 ]; then
  ids="$*"
else
  ids="$(cat "$root/tests/data/pdb-oracle/ids.txt")"
fi
ok=0
for id in $ids; do
  up="$(echo "$id" | tr '[:lower:]' '[:upper:]')"
  out="$out_dir/$id.pdb"
  if [ -s "$out" ]; then
    echo "  $id: cached"
    ok=$((ok + 1))
    continue
  fi
  if curl -fsSL "$base/$up.pdb" -o "$out" 2>/dev/null && [ -s "$out" ]; then
    echo "  $id: fetched ($(wc -l <"$out") lines)"
    ok=$((ok + 1))
  else
    echo "  $id: FETCH FAILED (no legacy PDB, or network)" >&2
    rm -f "$out"
  fi
done
echo "== $ok fetched/cached in $out_dir =="
