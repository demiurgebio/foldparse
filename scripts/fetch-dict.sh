#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# fetch-dict.sh — pull the PDBx/mmCIF data dictionary into reference/ (gitignored).
#
# WHY A FETCH, NOT A VENDORED COPY: the dictionary is 5.7 MB, CC0 (wwPDB), stable,
# permanently published upstream, and REFERENCE-ONLY — no build, test, or script
# depends on it. Same discipline as scripts/fetch-corpus.sh: reproducibility lives
# in this script (the URL), not in the git blob store.
set -euo pipefail
url="https://mmcif.wwpdb.org/dictionaries/ascii/mmcif_pdbx_v50.dic"
out="$(cd "$(dirname "$0")/.." && pwd)/reference/mmcif_pdbx_v50.dic"
printf 'fetch %s\n  -> %s\n' "$url" "$out"
curl -fsSL "$url" -o "$out"
printf 'done: %s\n' "$(du -h "$out" | cut -f1)"
