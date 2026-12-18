#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# workspace-excludes.sh — print the `exclude`d crates of the root Cargo.toml, one per
# line, sorted. `cargo metadata` does not report them, so they are read from the
# manifest's `exclude = [...]` array; comments in it are ignored.
set -eu
cd "$(dirname "$0")/.."
list="$(awk '
  !inside && /^[ \t]*exclude[ \t]*=[ \t]*\[/ { inside = 1; sub(/^[^[]*\[/, "") }
  inside {
    while (match($0, /"[^"]*"|'\''[^'\'']*'\''|#|\]/)) {
      tok = substr($0, RSTART, RLENGTH)
      $0 = substr($0, RSTART + RLENGTH)
      if (tok == "#") next
      if (tok == "]") exit
      print substr(tok, 2, length(tok) - 2)
    }
  }
' Cargo.toml)"
[ -z "$list" ] || printf '%s\n' "$list" | sort -u
