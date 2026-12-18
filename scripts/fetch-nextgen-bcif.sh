#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# fetch-nextgen-bcif.sh — mirror the full RCSB BinaryCIF archive (~255k entries)
# to the mirror host as GZIPPED .bcif.gz (never expanded), resumable + shardable.
# Pulls per entry from the RCSB ModelServer over HTTPS.
# Resumable: existing non-empty <id>.bcif.gz are skipped, so re-running after a
# reboot/drop just continues. Sharded by first 2 id chars (256 buckets).
set -uo pipefail

DEST="${1:-/srv/build/nextgen-bcif}"
BASE="https://models.rcsb.org"
HOLDINGS="https://data.rcsb.org/rest/v1/holdings/current/entry_ids"
IDS="$DEST/.holdings.txt"
PAR="${PAR:-12}"

mkdir -p "$DEST"

# Holdings list fetched once and cached (drives resumability + total count).
if [ ! -s "$IDS" ]; then
  echo "[$(date -u +%H:%M:%S)] fetching holdings list..."
  curl -fsSL "$HOLDINGS" \
    | python3 -c "import json,sys; [print(x.lower()) for x in json.load(sys.stdin)]" \
      >"$IDS.tmp" && mv "$IDS.tmp" "$IDS"
fi
TOTAL=$(wc -l <"$IDS" | tr -d ' ')
echo "[$(date -u +%H:%M:%S)] target $TOTAL entries -> $DEST (parallel=$PAR)"

fetch_one() {
  id="$1"
  sub="${id:0:2}"
  out="$DEST/$sub/$id.bcif.gz"
  [ -s "$out" ] && return 0
  mkdir -p "$DEST/$sub"
  tmp="$out.part"
  if curl -fsSL --retry 2 --max-time 180 "$BASE/$id.bcif.gz" -o "$tmp" 2>/dev/null && [ -s "$tmp" ]; then
    mv "$tmp" "$out"
  else
    rm -f "$tmp"
  fi
}
export -f fetch_one
export DEST BASE

xargs -P "$PAR" -I{} bash -c 'fetch_one "$@"' _ {} <"$IDS"

HAVE=$(find "$DEST" -name '*.bcif.gz' 2>/dev/null | wc -l | tr -d ' ')
SIZE=$(du -sh "$DEST" 2>/dev/null | cut -f1)
echo "[$(date -u +%H:%M:%S)] pass complete: $HAVE/$TOTAL files, $SIZE on disk"
