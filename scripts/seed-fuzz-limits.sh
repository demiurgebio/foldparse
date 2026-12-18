#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# seed-fuzz-limits.sh — seed the limit targets' corpora from their readers' seeds.
#
# A limit target's input is a header, two bytes for each field of two limit settings,
# then what the reader reads. A seed is a reader's seed behind a header of `01 00`
# pairs, each the setting the target reads as its field's default.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
fuzz=$root/foldparse-codecs/fuzz

seed() { # TARGET FIELDS FILE...
  target=$1
  pairs=$(($2 * 2))
  shift 2
  mkdir -p "$fuzz/corpus/$target"
  n=0
  for f in "$@"; do
    [ -f "$f" ] || continue
    {
      i=0
      while [ "$i" -lt "$pairs" ]; do
        printf '\001\000'
        i=$((i + 1))
      done
      cat "$f"
    } >"$fuzz/corpus/$target/$(basename "$f")"
    n=$((n + 1))
  done
  echo "  $n seeds -> corpus/$target"
}

seed mmcif_limits 4 "$fuzz"/seeds/mmcif_parse/*
seed pdb_limits 1 "$fuzz"/seeds/pdb_parse/*
seed bcif_limits 6 "$root"/tests/data/bcif-adversarial/*.bcif \
  "$fuzz"/corpus/bcif_assembly/seed-*.bcif
