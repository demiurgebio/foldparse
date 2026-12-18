-- SPDX-License-Identifier: BSD-3-Clause
-- FixedPoint codec — full-domain correctness spec for the integer overflow
-- guard (`checked_scale_i32`), discharged against the Aeneas-extracted model
-- (`Foldparse.Funs`, machine-generated from the UNMODIFIED `foldparse-codecs`
-- crate; see `scripts/aeneas-extract.sh`).
--
-- FixedPoint *decode* is float (`out = v / factor`) and stays in the *tested*
-- tier — Lean has no sound float semantics (decisive). The ONE pure-integer
-- sub-operation (FixedPoint,
-- `factor·v ∈ [i32::MIN, i32::MAX]`), is the encode-side i32 overflow guard —
-- the format does not bound the product (a silent overflow there is an exploit primitive). This
-- file proves it full-domain: for ALL `i64` (factor, v), `checked_scale_i32`
-- returns `some x` with `x = factor·v` exactly when the product fits `i32`, and
-- `none` otherwise.
--
-- The soundness gate is the per-spec `#print axioms` below, NOT a green
-- `lake build` (`scripts/lean-gate-coverage.sh` enforces coverage).
import Foldparse.Funs

open Aeneas Aeneas.Std Result

namespace foldparse_codecs

/-- FixedPoint integer overflow guard, full domain: for every pair of `i64`
    inputs, `checked_scale_i32 factor v` returns `some x` with `x` equal to the
    exact integer product `factor·v` precisely when that product lies in the
    `i32` range `[I32.min, I32.max]`, and `none` otherwise. The `some` branch
    carries the in-range fact and the `none` branch its negation, so together
    they fully characterise the guard (success ⇔ in range). -/
theorem checked_scale_i32_spec (factor v : Std.I64) :
    codecs.fixed_point.checked_scale_i32 factor v
      ⦃ r => match r with
             | some x => (x.val : Int) = factor.val * v.val ∧
                         I32.min ≤ factor.val * v.val ∧ factor.val * v.val ≤ I32.max
             | none   => ¬ (I32.min ≤ factor.val * v.val ∧ factor.val * v.val ≤ I32.max) ⦄ := by
  unfold codecs.fixed_point.checked_scale_i32
  have hmul := I64.checked_mul_bv_spec factor v
  -- The two i32 sentinels widened to i64 carry exactly the i32 bounds.
  have hminv : (core.convert.num.FromI64I32.from core.num.I32.MIN).val = I32.min := by
    rw [core.convert.num.FromI64I32.from_val_eq]
    unfold core.num.I32.MIN
    rw [IScalar.ofInt_val_eq (by simp [I32.rMin])]
    simp [I32.rMin, I32.min_eq]
  have hmaxv : (core.convert.num.FromI64I32.from core.num.I32.MAX).val = I32.max := by
    rw [core.convert.num.FromI64I32.from_val_eq]
    unfold core.num.I32.MAX
    rw [IScalar.ofInt_val_eq (by simp [I32.rMax])]
    simp [I32.rMax, I32.max_eq]
  cases hm : I64.checked_mul factor v with
  | none =>
    -- i64 product overflowed ⇒ a fortiori out of i32 range.
    have hm' : core.num.checked_mul_IScalar factor v = none := hm
    rw [hm'] at hmul
    simp only [lift, bind_tc_ok,
      core.option.Option.Insts.CoreOpsTry_traitTry.branch,
      core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionInfallible.from_residual,
      WP.spec_ok]
    scalar_tac
  | some s =>
    have hm' : core.num.checked_mul_IScalar factor v = some s := hm
    rw [hm'] at hmul
    obtain ⟨hlo, hhi, hval, _hbv⟩ := hmul
    simp only [lift, bind_tc_ok, core.option.Option.Insts.CoreOpsTry_traitTry.branch]
    split
    · -- s < I32.min ⇒ product below range, reject.
      rename_i hlt
      simp only [IScalar.lt_equiv, hminv] at hlt
      simp only [WP.spec_ok]
      scalar_tac
    · rename_i hge
      simp only [IScalar.lt_equiv, hminv] at hge
      split
      · -- s > I32.max ⇒ product above range, reject.
        rename_i hgt
        simp only [gt_iff_lt, IScalar.lt_equiv, hmaxv] at hgt
        simp only [WP.spec_ok]
        scalar_tac
      · -- I32.min ≤ s ≤ I32.max ⇒ narrowing cast is exact, accept.
        rename_i hle
        simp only [gt_iff_lt, IScalar.lt_equiv, hmaxv, not_lt] at hle
        have hsge : I32.min ≤ s.val := by scalar_tac
        have hsle : s.val ≤ I32.max := by scalar_tac
        have hcastval : (IScalar.cast IScalarTy.I32 s).val = s.val := by
          have h := IScalar.cast_inBounds_spec (src_ty := .I64) .I32 s ⟨by scalar_tac, by scalar_tac⟩
          simpa only [lift, WP.spec_ok] using h
        simp only [WP.spec_ok]
        refine ⟨?_, ?_, ?_⟩ <;> scalar_tac

/-- info: 'foldparse_codecs.checked_scale_i32_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms checked_scale_i32_spec

end foldparse_codecs
