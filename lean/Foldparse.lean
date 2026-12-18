-- SPDX-License-Identifier: BSD-3-Clause
-- foldParse — Aeneas→Lean verification project (root module).
--
-- Re-exports the machine-generated functional model of the extractable
-- pure-integer codec cores (`Foldparse.Funs`, produced by
-- `scripts/aeneas-extract.sh`: `charon --preset=aeneas` then `aeneas -backend
-- lean` from the UNMODIFIED `foldparse-codecs` crate) together with the
-- hand-written correctness specs that discharge each extracted function against
-- Mathlib.
--
-- Each spec carries a `#guard_msgs in #print axioms` gate pinning a subset of
-- {propext, Classical.choice, Quot.sound}. NEVER gate on a green `lake build` —
-- gate on the axiom basis (scripts/lean-gate-coverage.sh enforces coverage).
--
-- Scope today: the Delta `accumulate_i32` decode core (decode value-correctness
-- + encode∘decode roundtrip), FixedPoint's integer overflow guard
-- (`checked_scale_i32`, full-domain), and RunLength's expansion core
-- (`expand_runs`, full-domain length = Σcount). Aeneas cannot model
-- floats/strings or `?`/continue-in-loop control flow, so FixedPoint *decode*
-- (float), RunLength/IntegerPacking *decode* validation (`?`-in-loop), and the
-- string codecs stay in the *tested* tier (Kani-bounded + differential + fuzz).
-- See `lean/README.md`.
import Foldparse.Funs
import Foldparse.DeltaSpec
import Foldparse.EncodeSpec
import Foldparse.FixedPointSpec
import Foldparse.RunLengthSpec
import Foldparse.IntegerPackingSpec
