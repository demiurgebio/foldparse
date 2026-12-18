#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# seed-fuzz-corpus.sh — seed the `bcif_assembly` fuzz corpus with REAL PDB BinaryCIF.
#
# WHY: `bcif_assembly` reads a whole file (bytes -> MessagePack -> categories ->
# reverse-chain decode -> atoms, models, assembly). Random/fuzzer-discovered inputs
# almost never form a VALID file, so the readers behind the container are reached
# only shallowly. Seeding with real structures gives libFuzzer valid skeletons to
# mutate. `bcif_decode` takes one column's `EncodedData`, not a file: its real seeds
# are the columns `scripts/fuzz-seeds.py` cuts from the same files.
#
# SOURCE: tests/data/bcif/ — real RCSB BinaryCIF, public-domain, gitignored. Populate
# it first with `scripts/fetch-corpus.sh` (the 7 curated fixtures) and/or
# `scripts/m2-fetch-sample.sh N` (random current-PDB sample). NEVER seed from the
# BinaryCIF specification's example files (no license — oracle behaviour only; see reference/MANIFEST.md).
#
# WHAT IT SEEDS: the 7 curated codec-edge fixtures (always) + the N smallest real
# structures (default 30). Small = fast per-exec, and a full structure still uses the
# entire codec stack, so small files are high-value seeds. The giant entries (up to
# ~20 MB) are skipped — too slow to mutate productively.
#
# The corpus is gitignored: reproducibility lives in this script, not committed bytes
# After seeding, minimize:
#     cargo fuzz cmin bcif_assembly   (in foldparse-codecs, on the pinned toolchain)
# which keeps a coverage-covering subset (real seeds that add edges are retained).
#
# USAGE: scripts/seed-fuzz-corpus.sh [N]      # N = extra small structures (default 30)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
src="$root/tests/data/bcif"
dst="$root/foldparse-codecs/fuzz/corpus/bcif_assembly"
n="${1:-30}"

if [ ! -d "$src" ] || [ -z "$(ls -A "$src"/*.bcif 2>/dev/null)" ]; then
  echo "seed-fuzz-corpus: no real .bcif in $src" >&2
  echo "  run scripts/fetch-corpus.sh (curated 7) or scripts/m2-fetch-sample.sh N first." >&2
  exit 1
fi
mkdir -p "$dst"

copied=0
# The 7 curated codec-edge fixtures (each exists to exercise a specific codec edge).
for id in 1crn 1ake 1l2y 1m4x 1tqn 4hhb 5cmd; do
  if [ -f "$src/$id.bcif" ] && cp -n "$src/$id.bcif" "$dst/seed-$id.bcif"; then
    copied=$((copied + 1))
  fi
done

# The N smallest real structures (deterministic: sorted by size, ascending).
while IFS= read -r f; do
  base="$(basename "$f")"
  if cp -n "$f" "$dst/seed-$base"; then
    copied=$((copied + 1))
  fi
done < <(find "$src" -name "*.bcif" -type f | while IFS= read -r p; do
  printf '%s %s\n' "$(wc -c <"$p" | tr -d ' ')" "$p"
done | sort -n | head -n "$n" | cut -d' ' -f2-)

echo "seed-fuzz-corpus: seeded $copied real .bcif into $dst"
echo "  corpus now: $(find "$dst" -type f | wc -l) files, $(du -sh "$dst" | cut -f1)"
echo "  next: (cd foldparse-codecs && cargo fuzz cmin bcif_assembly) to minimize."
