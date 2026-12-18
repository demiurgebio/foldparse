#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# archive-harness.sh — run foldParse's test suite against a large GZIPPED BinaryCIF
# mirror (e.g. the full ~255k-entry PDB archive), batched + parallel + resumable.
#
# Tests (select via TESTS env or args; default all four):
#   decode-scan    pure-Rust: every column of every file decodes without error (no oracle)
#   roundtrip      per-codec encode->decode identity on real integer columns (no oracle)
#   file-roundtrip WHOLE-FILE decode->encode->decode fixed point (serializer; no oracle)
#   conformance    foldParse decode vs the reference decoder (needs .venv-oracle + python)
#
# Each batch is decompressed to a temp dir, the selected tests run, per-(batch,test)
# reports are saved, and the temp is deleted (disk bounded to in-flight batches).
# Resumable: a saved report is skipped, so a reboot/restart just continues. Smaller
# BATCH = finer-grained resume (use 200-500 on a host that reboots mid-run).
#
# Config (env): MIRROR WORK TESTS BATCH WORKERS REPO. Defaults target the local archive mirror.
# Usage:
#   scripts/archive-harness.sh run [WORKERS]      # build examples, run all pending, aggregate
#   scripts/archive-harness.sh status             # aggregate + pass/fail of current reports
#   scripts/archive-harness.sh worker <batchfile> # (internal) one batch, all selected tests
set -uo pipefail

REPO="${REPO:-$(cd "$(dirname "$0")/.." && pwd)}"
VENV="$REPO/.venv-oracle"
MIRROR="${MIRROR:-/srv/build/nextgen-bcif}"
WORK="${WORK:-/srv/build/archive-harness-work}"
TESTS="${TESTS:-decode-scan roundtrip file-roundtrip conformance}"
BATCH="${BATCH:-1000}"
WORKERS="${WORKERS:-24}"
STATE="$WORK/state"
BATCHES="$WORK/batches"

DECODE_SCAN="$REPO/target/release/examples/decode_scan"
ROUNDTRIP="$REPO/target/release/examples/codec_roundtrip"
FILE_ROUNDTRIP="$REPO/target/release/examples/file_roundtrip"
M2_SWEEP="$REPO/target/release/examples/m2_sweep"
AGG="$(dirname "$0")/archive-harness-aggregate.py"

# Atomically produce $rep from a command: capture stdout, keep it only if the
# command succeeds; on failure drop the partial so the (batch,test) stays pending
# and a rerun retries it (resumability hinges on a non-empty $rep). Replaces the
# `cmd && mv || rm` one-liners, so `mv` failing does not also trigger the `rm` (SC2015).
emit() { # <rep> <cmd> [args...]
  local rep="$1"
  shift
  if "$@" >"$rep.tmp" 2>/dev/null; then
    mv "$rep.tmp" "$rep"
  else
    rm -f "$rep.tmp"
  fi
}

run_test() { # <test> <batchid> <tmp>
  local test="$1" id="$2" tmp="$3" rep="$STATE/$2.$1.report"
  [ -s "$rep" ] && return 0
  case "$test" in
    decode-scan) emit "$rep" "$DECODE_SCAN" "$tmp/corpus" ;;
    roundtrip) emit "$rep" "$ROUNDTRIP" "$tmp/corpus" ;;
    file-roundtrip) emit "$rep" "$FILE_ROUNDTRIP" "$tmp/corpus" ;;
    conformance)
      "$VENV/bin/python" "$REPO/scripts/m2-oracle-dump.py" "$tmp/corpus" "$tmp/oracle" >/dev/null 2>&1
      emit "$rep" "$M2_SWEEP" "$tmp/corpus" "$tmp/oracle"
      ;;
    *) echo "unknown test: $test" >&2 ;;
  esac
}

worker() {
  local bf="$1" id
  id="$(basename "$bf")"
  # any selected test still pending?
  local pending=0 t
  for t in $TESTS; do [ -s "$STATE/$id.$t.report" ] || pending=1; done
  [ "$pending" -eq 0 ] && return 0
  local tmp="$WORK/tmp/$id" f n
  rm -rf "$tmp"
  mkdir -p "$tmp/corpus"
  while read -r f; do
    [ -n "$f" ] || continue
    n="$(basename "$f" .gz)"
    gunzip -c "$f" >"$tmp/corpus/$n" 2>/dev/null || rm -f "$tmp/corpus/$n"
  done <"$bf"
  for t in $TESTS; do run_test "$t" "$id" "$tmp"; done
  rm -rf "$tmp"
}

prepare() {
  mkdir -p "$STATE" "$BATCHES" "$WORK/tmp"
  [ -s "$WORK/all.list" ] || find "$MIRROR" -name '*.bcif.gz' | sort >"$WORK/all.list"
  ls "$BATCHES"/b* >/dev/null 2>&1 || split -l "$BATCH" -d -a 4 "$WORK/all.list" "$BATCHES/b"
}

aggregate() {
  local total
  total=$(find "$BATCHES" -maxdepth 1 -name 'b*' -type f 2>/dev/null | wc -l | tr -d ' ')
  local rc=0 t
  for t in $TESTS; do
    echo
    python3 "$AGG" "$STATE" "$t" "$total" || rc=1
  done
  return $rc
}

case "${1:-}" in
  worker) worker "$2" ;;
  run)
    W="${2:-$WORKERS}"
    cd "$REPO" || {
      echo "cannot cd to $REPO" >&2
      exit 1
    }
    (
      export PATH="$HOME/.local/bin:$PATH"
      cargo build --quiet --release \
        --example decode_scan --example codec_roundtrip --example file_roundtrip \
        --example m2_sweep -p foldparse-binarycif
    ) || {
      echo "build failed"
      exit 1
    }
    prepare
    total=$(find "$BATCHES" -maxdepth 1 -name 'b*' -type f | wc -l | tr -d ' ')
    pend="$WORK/pending.list"
    : >"$pend"
    for bf in "$BATCHES"/b*; do
      id="$(basename "$bf")"
      need=0
      for t in $TESTS; do [ -s "$STATE/$id.$t.report" ] || need=1; done
      [ "$need" -eq 1 ] && echo "$bf" >>"$pend"
    done
    echo "[$(date -u +%H:%M:%S)] tests='$TESTS' batches=$total pending=$(wc -l <"$pend") workers=$W batch=$BATCH"
    xargs -P "$W" -I{} bash "$0" worker {} <"$pend"
    echo "[$(date -u +%H:%M:%S)] run pass complete"
    aggregate
    ;;
  status) aggregate ;;
  *)
    echo "usage: $0 {run [W]|status|worker <batchfile>}  (env: MIRROR WORK TESTS BATCH WORKERS)"
    exit 2
    ;;
esac
