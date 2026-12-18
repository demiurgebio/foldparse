#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# mem-guard.sh — run a command under a memory ceiling so a runaway test or proof
# (an unbounded codec allocation, a CBMC blowup) is killed in isolation instead
# of exhausting the box and triggering a global OOM.
#
# Why this exists: a runaway test process can exhaust the machine, and the
# kernel's global OOM-killer then takes down the whole login session. A per-job
# ceiling keeps the blast radius to the one runaway command.
#
# Ceiling: $MEM_MAX (default 16G; e.g. 8G, 512M, 24G). Preferred enforcement is a
# systemd transient scope, where MemoryMax is a cgroup limit: exceeding it kills
# only this scope's process subtree, never the login session. Where systemd-run
# is unavailable/unusable (headless, no user D-Bus, non-systemd), it falls back
# to `ulimit -v` — a per-process address-space cap (bounds the common single
# runaway allocation; a fork bomb summing across processes can still exceed it).
set -euo pipefail

MEM_MAX="${MEM_MAX:-16G}"

if [ "$#" -eq 0 ]; then
  echo "usage: MEM_MAX=<size> mem-guard.sh <command> [args...]" >&2
  exit 2
fi

# MEM_MAX (16G / 512M / 1024K / bare-bytes) -> KiB, for the ulimit -v fallback.
to_kib() {
  local v="$1" num unit kib
  num="${v%[GgMmKkBb]}"
  unit="${v##*[0-9]}"
  # Reject a non-numeric mantissa (e.g. "16Gi", "sixteen", a bare "G") up front
  # so it can't reach `$(())` and abort with a raw arithmetic error under set -e.
  case "$num" in
    '' | *[!0-9]*)
      echo "mem-guard: bad MEM_MAX '$v' (need a number with an optional G/M/K suffix)" >&2
      return 1
      ;;
    *) ;;
  esac
  case "$unit" in
    G | g) kib=$((num * 1024 * 1024)) ;;
    M | m) kib=$((num * 1024)) ;;
    K | k) kib="$num" ;;
    B | b | "") kib=$((num / 1024)) ;;
    *)
      echo "mem-guard: bad MEM_MAX '$v' (unknown unit; use G/M/K)" >&2
      return 1
      ;;
  esac
  # A sub-1 KiB ceiling would become `ulimit -v 0` and forbid all allocation —
  # reject it with a clear message instead of a baffling instant OOM.
  if [ "$kib" -lt 1 ]; then
    echo "mem-guard: MEM_MAX '$v' rounds to 0 KiB — too small" >&2
    return 1
  fi
  echo "$kib"
}

# Prefer a systemd user scope. Probe with the SAME -p MemoryMax the real exec
# uses, so the probe only succeeds where the cap is actually enforceable: a host
# with a user manager but no memory-cgroup delegation fails here and falls
# through to ulimit, rather than printing a "protected" banner over an
# unenforced limit. A missing user manager / D-Bus also falls through.
if command -v systemd-run >/dev/null 2>&1 \
  && systemd-run --user --scope -q -p MemoryMax="$MEM_MAX" -- true >/dev/null 2>&1; then
  echo "mem-guard: systemd scope, MemoryMax=$MEM_MAX (swap off)" >&2
  exec systemd-run --user --scope -q \
    -p MemoryMax="$MEM_MAX" -p MemorySwapMax=0 \
    -- "$@"
fi

# Fallback: address-space rlimit. NOTE this caps VIRTUAL memory (RLIMIT_AS), not
# RSS — mmap/reserve-heavy tools (cbmc under `make kani`, occasionally rustc) can
# reserve far more virtual than they resident, so a tight cap here may abort a run
# whose real footprint is modest. It still catches the common runaway-allocation
# case; for proof runs, raise MEM_MAX or restore the user manager for the precise
# RSS-based scope above.
if ! kib="$(to_kib "$MEM_MAX")"; then
  exit 2
fi
echo "mem-guard: no usable systemd memory scope — ulimit -v ${kib} KiB (virtual, best-effort)" >&2
ulimit -v "$kib"
exec "$@"
