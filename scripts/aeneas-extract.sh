#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# aeneas-extract.sh — regenerate the Aeneas->Lean functional model of the
# extractable pure-integer codec cores into lean/Foldparse/Funs.lean.
#
# Charon (rustc driver, its own nightly) extracts the UNMODIFIED foldparse-codecs
# crate to LLBC; Aeneas translates it to a Lean functional model. Aeneas cannot
# model floats, strings, recursive types, derived trait impls, or `?`/continue
# inside loops, so we scope the extraction with
# `--exclude` to exactly the simple-loop pure-`Vec<i32>` functions that translate
# AND typecheck clean. At present that is the Delta core (`accumulate_i32`,
# `encode_i32`), FixedPoint's integer overflow guard
# (`fixed_point::checked_scale_i32`, builtin-clean: checked_mul + From + cast),
# RunLength's `expand_runs`, and IntegerPacking's `encode_stream`;
# widen the keep-set here as more functions become extractable.
#
# NOT part of `make check`/`verify` — opt-in, needs the external toolchain:
#   CHARON_BIN  (default ../charon/bin, a checkout beside this repository)
#   AENEAS_BIN  (default ../aeneas/bin, a checkout beside this repository)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
charon_bin="${CHARON_BIN:-$root/../charon/bin}"
aeneas_bin="${AENEAS_BIN:-$root/../aeneas/bin}"
export PATH="$charon_bin:$aeneas_bin:$PATH"

# ── Translation TCB, pinned ───────────────────────────────────────────────────
# Lean proves theorems about the Aeneas-EXTRACTED model, not the compiled Rust.
# Charon+Aeneas are therefore part of the trusted base, and "which toolchain
# produced the committed Funs.lean" must be answerable. These are the versions it
# was generated with; a mismatch is reported (not fatal — a newer toolchain may be
# fine — but it must never pass silently, or the model/source correspondence is
# unaudited). Verify with: git -C <checkout> rev-parse --short HEAD
CHARON_PIN="${CHARON_PIN:-6f058254}" # nightly-2026.06.13-7-g6f058254
AENEAS_PIN="${AENEAS_PIN:-34d3b27}"  # nightly-2026.06.24

check_pin() {
  _name="$1" _dir="$2" _want="$3"
  [ -d "$_dir/.git" ] || {
    echo "$_name: no git checkout at $_dir — cannot verify pin" >&2
    return 0
  }
  _have="$(git -C "$_dir" rev-parse --short HEAD 2>/dev/null || echo unknown)"
  case "$_have" in
    "$_want"*) ;;
    *)
      echo "WARNING: $_name is at $_have but Funs.lean was generated with $_want —" >&2
      echo "  re-extract and re-check the proofs before trusting the committed model." >&2
      ;;
  esac
}
check_pin charon "${charon_bin%/bin}" "$CHARON_PIN"
check_pin aeneas "${aeneas_bin%/bin}" "$AENEAS_PIN"

llbc="$root/foldparse_codecs.llbc"
# Where the generated Funs.lean lands. Defaults to the committed location; the
# freshness gate (scripts/funs-freshness.sh) overrides it to a scratch dir so it
# can regenerate and diff without touching the tree.
out="${FUNS_OUT_DIR:-$root/lean/Foldparse}"
mkdir -p "$out"

# Everything except the Delta simple-loop helpers and fixed_point::checked_scale_i32
# is excluded: the other codecs
# (`?`/continue-in-loop — unsupported), the Column-returning `decode` (the float
# variants of `Column` don't typecheck), `delta::decode` itself (returns Column),
# the i8/i16 accumulators (narrowing casts), the chain/encode/types/error modules,
# and the f64->f32 helper (Aeneas emits a broken partial def for the cast).
echo "== charon: extracting pure-integer codec cores from foldparse-codecs =="
(cd "$root/foldparse-codecs" && charon cargo --preset=aeneas \
  --exclude 'crate::codecs::byte_array::_' \
  --exclude 'crate::codecs::string_array::_' \
  --exclude 'crate::codecs::fixed_point::decode' \
  --exclude 'crate::codecs::interval_quantization::_' \
  --exclude 'crate::codecs::run_length::decode' \
  --exclude 'crate::codecs::run_length::encode_i32' \
  --exclude 'crate::codecs::run_length::narrow_to' \
  --exclude 'crate::codecs::integer_packing::encode' \
  --exclude 'crate::codecs::integer_packing::narrow' \
  --exclude 'crate::codecs::integer_packing::decode' \
  --exclude 'crate::codecs::integer_packing::decode_stream' \
  --exclude 'crate::codecs::integer_packing::sentinel_limits' \
  --exclude 'crate::codecs::delta::decode' \
  --exclude 'crate::codecs::delta::accumulate_i8' \
  --exclude 'crate::codecs::delta::accumulate_i16' \
  --exclude 'crate::codecs::narrow_f64_to_f32' \
  --exclude 'crate::chain::_' --exclude 'crate::encode::_' \
  --exclude 'crate::types::_' --exclude 'crate::error::_')

echo "== aeneas: translating LLBC -> Lean =="
aeneas -backend lean -dest "$out" "$llbc"

# Aeneas names the file after the crate; rename to the committed Funs.lean.
mv -f "$out/FoldparseCodecs.lean" "$out/Funs.lean"
rm -f "$llbc"

# Aeneas.Std has no model for `slice::first` / the `Skip` adapter, so it emits
# them as bare `axiom`s (sibling to AeneasVerif/aeneas#1132). Strip those axioms
# and point the references at our faithful `Foldparse.Builtins` models, so
# `encode_i32`'s model is axiom-free. Remove this step once upstream models land.
python3 - "$out/Funs.lean" <<'PY'
import sys
f = sys.argv[1]; s = open(f).read()
s = s.replace("import Aeneas\n", "import Aeneas\nimport Foldparse.Builtins\n", 1)
a = s.index("namespace foldparse_codecs\n") + len("namespace foldparse_codecs\n")
b = s.index("/-- [foldparse_codecs::codecs::delta::accumulate_i32]: loop body")
s = s[:a] + "\n" + s[b:]
assert "axiom" not in s, "unexpected residual axiom after strip"
open(f, "w").write(s)
PY
{
  echo '-- SPDX-License-Identifier: BSD-3-Clause'
  cat "$out/Funs.lean"
} >"$out/Funs.lean.tmp"
mv -f "$out/Funs.lean.tmp" "$out/Funs.lean"
echo "== wrote $out/Funs.lean (axioms stripped, Builtins imported) =="
