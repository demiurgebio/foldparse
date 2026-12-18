#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# kani-impact.sh — emit a fingerprint of a Kani harness's impact set: its proof
# file, the codec module it proves over, and EVERY shared source file (lib / types
# / error / chain / encode + codecs/mod.rs and any future shared helper). `make
# kani` stamps this string after a green run and re-proves a harness only when the
# fingerprint changes — so unchanged proofs are skipped, changed ones re-run.
#
# The shared set is DERIVED from the src tree (every src *.rs except the OTHER
# codecs' own modules and the test-only tests.rs, which cfg(kani) never compiles)
# rather than a hand-maintained list. So a new shared file — e.g. the
# narrow_f64_to_f32 helper in codecs/mod.rs — is fingerprinted automatically.
# The sibling crates the proved crate depends on count too (their src and manifest),
# as do its own manifest, the root manifest and lockfile, the toolchain pin and the
# Kani version. The harness `hybrid_36` stands for foldparse-pdb's proofs.
# Output: a single sha256 hex digest over the relevant files' contents.
set -euo pipefail

h="${1:?usage: kani-impact.sh <harness>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
C="$root/foldparse-codecs"

# The codec each harness proves over. Its own module is kept in the impact set;
# the other codecs' modules are excluded so an unrelated codec edit does not
# re-prove this harness.
codec=""
case "$h" in
  hybrid_36) ;;
  delta_*) codec="delta" ;;
  integer_packing_*) codec="integer_packing" ;;
  run_length_*) codec="run_length" ;;
  byte_array_*) codec="byte_array" ;;
  fixed_point_*) codec="fixed_point" ;;
  interval_quantization_*) codec="interval_quantization" ;;
  string_array_*) codec="string_array" ;;
  *)
    echo "kani-impact: unknown harness '$h'" >&2
    exit 1
    ;;
esac

files=()
if [ "$h" = hybrid_36 ]; then
  crate_dir="$root/foldparse-pdb"
  deps="foldparse-model"
  while IFS= read -r f; do
    files+=("$f")
  done < <(find "$crate_dir/src" "$crate_dir/proofs" -name '*.rs' | sort)
else
  crate_dir="$C"
  deps="foldparse-model foldparse-msgpack"
  proof="$C/proofs/$codec.rs"
  if [ ! -f "$proof" ]; then
    echo "kani-impact: no proof file $proof for harness '$h'" >&2
    exit 1
  fi

  # Derive the impact set: the proof file + every src *.rs that is not another
  # codec's module and not the test-only tests.rs.
  files+=("$proof")
  while IFS= read -r f; do
    case "$f" in
      "$C/src/tests.rs") continue ;;    # #[cfg(test)] only — never in cfg(kani)
      "$C/src/codecs/mod.rs") ;;        # shared codec helpers — keep
      "$C/src/codecs/$codec.rs") ;;     # this harness's own codec — keep
      "$C"/src/codecs/*.rs) continue ;; # a different codec's module — skip
      *) ;;
    esac
    files+=("$f")
  done < <(find "$C/src" -name '*.rs' | sort)
fi

for d in $deps; do
  while IFS= read -r f; do
    files+=("$f")
  done < <(find "$root/$d/src" -name '*.rs' | sort)
  files+=("$root/$d/Cargo.toml")
done
files+=("$crate_dir/Cargo.toml" "$root/Cargo.toml" "$root/Cargo.lock" "$root/rust-toolchain.toml")

{
  cat "${files[@]}"
  if command -v cargo-kani >/dev/null 2>&1; then
    cargo kani --version
  else
    echo "kani: not installed"
  fi
} | sha256sum | cut -d' ' -f1
