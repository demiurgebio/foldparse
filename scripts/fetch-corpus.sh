#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# fetch-corpus.sh — pull the curated real-world BinaryCIF differential corpus
# from the RCSB ModelServer into tests/data/bcif/ (gitignored — not vendored).
#
# WHY THIS EXISTS, and why it is a fetch script and not committed bytes:
#   • The codecs need real .bcif input to differential-test against the
#     reference decoder (reference/MANIFEST.md). Hand-written tests prove the
#     codecs against the spec; this corpus proves them against the wild.
#   • Source is the RCSB ModelServer (https://models.rcsb.org/{id}.bcif.gz).
#     RCSB-distributed PDB data is public-domain. This is the CLEAN source. Do NOT
#     substitute the BinaryCIF specification's example files: that repo carries NO
#     LICENSE and reference/MANIFEST.md
#     forbids vendoring it (oracle-behavior only, never its bytes or code).
#   • The bytes are gitignored, not committed: they are large, regenerable, and
#     belong to RCSB. Reproducibility lives in this script (the ID list + the
#     feature each ID covers), not in the git blob store.
#
# USAGE:
#   scripts/fetch-corpus.sh          # smoke set (small; everything but the ribosome)
#   scripts/fetch-corpus.sh --large  # also fetch 7o7y (~3 MB gz, >99999 atoms)
#
# Each ID is paired with the feature/codec-edge it exists to exercise. Keep the
# comment in sync with the ID — a fixture with no recorded reason is dead weight.
set -euo pipefail

DEST="$(cd "$(dirname "$0")/.." && pwd)/tests/data/bcif"
BASE="https://models.rcsb.org"
mkdir -p "$DEST"

# id        feature covered (why it is in the corpus)
SMOKE=(
  "1crn" # minimal: 46 res, no hetero — fast smoke; still drives all 7 codecs
  "1tqn" # HEM ligand
  "1l2y" # NMR, 38 models — multi-model AtomArrayStack path
  "4hhb" # hemoglobin: multi-chain + ANISOU + hetero groups
  "1ake" # altlocs + insertion codes (auth/label + altloc resolution)
  "5cmd" # altlocs + bulk waters
  "1ejg" # two residue types at one position (Pro/Ser 22, Leu/Ile 25): the altloc= rule
  "1m4x" # icosahedral capsid — assembly oper_expression Cartesian product
  "1bna" # B-DNA dodecamer — primed atom names (C1'/O2'/OP1), DNA comp ids: widens StringArray
  "1ehz" # tRNA-Phe — modified nucleotides (1MA/PSU/2MG/H2U): rare comp_id strings
  "2buk" # capsid asymmetric unit — the Python smoke test and the 60-fold assembly test read it
)
# Larger / edge structures — fetch on demand (--large). Kept out of the committed
# smoke set for size, but each forces a branch the small set can't.
LARGE=(
  "7o7y" # 70S ribosome, 237,077 atoms — wide IntegerPacking (>65535 serial) + hybrid-36 encode
  "3j3q" # HIV-1 capsid, 2,440,800 atoms — the extreme: full 32-bit serial path
  "4v9d" # 70S ribosome, 292,354 atoms — wide IntegerPacking
  "6vxx" # SARS-CoV-2 spike — branched/carbohydrate entities (pdbx_entity_branch), homotrimer
  "2k39" # ubiquitin, 116-model NMR ensemble — deep AtomArrayStack stress
  "1igt" # intact IgG — dense Kabat insertion codes in CDRs (100A/100B…)
)
# NOTE: 1HTQ (97,872 atoms) is NOT here — famously large but *under* the 99,999
# hybrid-36 threshold, so it stays decimal; a negative control, not a trigger. The
# hybrid-36 *decode* base-36 branches are unreachable from any RCSB file (giant
# entries ship as PDB bundles) — cover them with synthetic fixtures, not the archive.

ids=("${SMOKE[@]}")
[[ "${1:-}" == "--large" ]] && ids+=("${LARGE[@]}")

for id in "${ids[@]}"; do
  out="$DEST/$id.bcif"
  printf 'fetch %-6s -> %s\n' "$id" "$out"
  curl -fsSL "$BASE/$id.bcif.gz" | gunzip -c >"$out"
done

got=("$DEST"/*.bcif)
echo "done: ${#got[@]} files in $DEST"
