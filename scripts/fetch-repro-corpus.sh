#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# fetch-repro-corpus.sh — fetch the files of the reproducibility ledger, one per id in the
# first column of tests/data/repro-golden.tsv, as BinaryCIF from the RCSB ModelServer
# (https://models.rcsb.org/{id}.bcif.gz; PDB data is public domain) into tests/data/repro/
# (gitignored). A file already there is kept. Exits 1, naming each id, if any fetch fails.
#
# The ModelServer serves each entry's current revision. The ledger records the revision
# each fingerprint was taken at, so `make repro` tells an entry revised upstream since
# from a regression. A file can change at the same revision, when the server re-encodes it
# (FixedPoint drops a -0.0): make repro then reports MISMATCH, as for a regression.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
dest=$root/tests/data/repro

if [ "${1:-}" = --one ]; then
  id=${2:-}
  case $id in
    '' | *[!0-9a-z]*)
      echo "  bad id: '$id'" >&2
      exit 1
      ;;
    *) ;;
  esac
  out=$dest/$id.bcif
  [ -s "$out" ] && exit 0
  if curl -fsSL --retry 3 --max-time 300 "https://models.rcsb.org/$id.bcif.gz" | gunzip -c >"$out.part" \
    && [ -s "$out.part" ]; then
    mv "$out.part" "$out"
    exit 0
  fi
  rm -f "$out.part"
  echo "  $id: FETCH FAILED" >&2
  exit 1
fi

mkdir -p "$dest"
want=$(cut -f1 "$root/tests/data/repro-golden.tsv" | grep -c .)
fail=0
cut -f1 "$root/tests/data/repro-golden.tsv" | xargs -n1 -P 6 sh "$0" --one || fail=1
have=$(find "$dest" -name '*.bcif' | wc -l | tr -d ' ')
echo "repro corpus: $have files in $dest for $want ledger entries"
exit "$fail"
