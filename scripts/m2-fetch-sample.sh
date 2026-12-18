#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# m2-fetch-sample.sh N [DEST] — pull N random current PDB entries as BinaryCIF
# from the RCSB ModelServer into DEST (default tests/data/bcif), for the
# conformance sweep. RCSB-distributed PDB data is public domain; the bytes are
# gitignored (large, regenerable) — reproducibility lives here, not in git.
# Tolerant of per-id 404s (ModelServer lacks a BCIF for a few legacy entries).
set -uo pipefail

N="${1:?usage: m2-fetch-sample.sh N [DEST]}"
DEST="${2:-$(cd "$(dirname "$0")/.." && pwd)/tests/data/bcif}"
BASE="https://models.rcsb.org"
HOLDINGS="https://data.rcsb.org/rest/v1/holdings/current/entry_ids"
mkdir -p "$DEST"

echo "fetching RCSB holdings + sampling $N ids..."
ids="$(curl -fsSL "$HOLDINGS" \
  | python3 -c "import json,sys,random; a=json.load(sys.stdin); random.shuffle(a); print(chr(10).join(x.lower() for x in a[:$N]))")"

fetch_one() {
  local id="$1" out="$DEST/$1.bcif"
  if curl -fsSL "$BASE/$id.bcif.gz" 2>/dev/null | gunzip -c >"$out" 2>/dev/null && [ -s "$out" ]; then
    return 0
  fi
  rm -f "$out"
}
export -f fetch_one
export BASE DEST

printf '%s\n' "$ids" | xargs -P 8 -I{} bash -c 'fetch_one "$@"' _ {}
echo "corpus now: $(find "$DEST" -name '*.bcif' | wc -l | tr -d ' ') files in $DEST"
