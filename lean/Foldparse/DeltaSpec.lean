-- SPDX-License-Identifier: BSD-3-Clause
-- Delta codec — full-domain correctness spec, discharged against the
-- Aeneas-extracted functional model (`Foldparse.Funs`, machine-generated from
-- the UNMODIFIED `foldparse-codecs` crate; see `scripts/aeneas-extract.sh`).
--
-- Scope: the `accumulate_i32` decode core — a pure `&[i32] × i32 → Vec<i32>`
-- function with a simple wrapping-prefix-sum loop, which is what Aeneas can
-- extract and Lean can model (floats/strings and `?`-in-loop control flow are
-- outside the model and stay in the *tested* tier; see `lean/README.md`).
--
-- The soundness gate is the per-spec `#print axioms` below, NOT a green
-- `lake build`: it pins the axiom basis to {propext, Classical.choice,
-- Quot.sound}; `scripts/lean-gate-coverage.sh` enforces that every `*_spec`
-- carries such a gate.
import Foldparse.Funs

set_option linter.unnecessarySeqFocus false

open Aeneas Aeneas.Std Result

namespace foldparse_codecs

/-- Loop invariant for the accumulator: it preserves `out.length = iter.i` over
    the fixed backing slice, so on exhaustion the output length equals the slice
    length. The arithmetic core of `accumulate_i32_spec`. -/
theorem accumulate_i32_loop_length
  (iter0 : core.slice.iter.Iter Std.I32) (out0 : alloc.vec.Vec Std.I32) (acc0 : Std.I32)
  (hinv0 : out0.val.length = iter0.i ∧ iter0.i ≤ iter0.slice.val.length) :
  codecs.delta.accumulate_i32_loop iter0 out0 acc0
    ⦃ r => r.val.length = iter0.slice.val.length ⦄ := by
  unfold codecs.delta.accumulate_i32_loop
  apply loop.spec_decr_nat
    (measure := fun s => s.1.slice.val.length - s.1.i)
    (inv := fun s => s.1.slice.val = iter0.slice.val ∧ s.2.1.val.length = s.1.i ∧ s.1.i ≤ s.1.slice.val.length)
  · rintro ⟨it, out, a⟩ ⟨hslice, hlen, hle⟩
    have hb := it.slice.property
    unfold codecs.delta.accumulate_i32_loop.body core.slice.iter.IteratorSliceIter.next
    simp
    split
    · rename_i hlt
      rw [hslice] at hlt
      step as ⟨ acc1 ⟩
      step as ⟨ out1, hout1 ⟩
      and_intros <;> simp_all <;> scalar_tac
    · rename_i hge
      simp_all
      scalar_tac
  · exact ⟨rfl, hinv0.1, hinv0.2⟩

/-- Delta decode core, full domain: decoding `n` differences yields exactly `n`
    values. `accumulate_i32` succeeds for every `i32` difference slice and origin,
    and the reconstructed array has the same length as the input — the structural
    "decode produces exactly srcSize values" guarantee, proved over the whole
    domain (no value-range or length bound). -/
theorem accumulate_i32_spec (diffs : Slice Std.I32) (origin : Std.I32) :
  codecs.delta.accumulate_i32 diffs origin ⦃ r => r.val.length = diffs.val.length ⦄ := by
  unfold codecs.delta.accumulate_i32
  step as ⟨ iter, hs, hi ⟩
  rw [← hs]
  apply accumulate_i32_loop_length
  simp [hi, hs, alloc.vec.Vec.with_capacity, alloc.vec.Vec.new]

/-- info: 'foldparse_codecs.accumulate_i32_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms accumulate_i32_spec

-- ── Value-level decode correctness ───────────────────────────────────────────
-- Strengthens the length spec above to full functional correctness: `decode`
-- reconstructs exactly the running wrapping prefix sums.

/-- Wrapping i32 addition — the accumulator step (`decode`'s inner op). -/
abbrev wadd (a b : Std.I32) : Std.I32 := core.num.I32.wrapping_add a b

/-- List-level Delta decode: running wrapping prefix sums from an origin. The
    mathematical spec `accumulate_i32` is proved to implement. -/
def deltaDecodeList : Std.I32 → List Std.I32 → List Std.I32
  | _, [] => []
  | o, d :: ds => wadd o d :: deltaDecodeList (wadd o d) ds

@[simp] theorem deltaDecodeList_length (o : Std.I32) (xs : List Std.I32) :
    (deltaDecodeList o xs).length = xs.length := by
  induction xs generalizing o with
  | nil => simp [deltaDecodeList]
  | cons h t ih => simp [deltaDecodeList, ih]

theorem deltaDecodeList_snoc (o : Std.I32) (xs : List Std.I32) (x : Std.I32) :
    deltaDecodeList o (xs ++ [x]) = deltaDecodeList o xs ++ [wadd (xs.foldl wadd o) x] := by
  induction xs generalizing o with
  | nil => simp [deltaDecodeList]
  | cons h t ih => simp [deltaDecodeList, ih, List.foldl_cons]

/-- Wrapping cancels: `prev + (v - prev) = v` (i32). -/
theorem wadd_wsub (prev v : Std.I32) :
    wadd prev (core.num.I32.wrapping_sub v prev) = v := by
  apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
  simp only [wadd, core.num.I32.wrapping_add_bv_eq, core.num.I32.wrapping_sub_bv_eq]
  ring

/-- Wrapping add of zero is identity. -/
theorem wadd_zero (a : Std.I32) : wadd a 0#i32 = a := by
  apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
  simp [wadd, core.num.I32.wrapping_add_bv_eq]

/-- Loop invariant: after consuming `iter.i` differences, the output equals the
    prefix sums of the consumed prefix and the accumulator equals their fold. -/
theorem accumulate_i32_loop_val
    (origin0 : Std.I32) (diffs : List Std.I32)
    (iter0 : core.slice.iter.Iter Std.I32) (out0 : alloc.vec.Vec Std.I32) (acc0 : Std.I32)
    (hinv : iter0.slice.val = diffs ∧ iter0.i ≤ diffs.length ∧
            out0.val = deltaDecodeList origin0 (diffs.take iter0.i) ∧
            acc0 = (diffs.take iter0.i).foldl wadd origin0) :
    codecs.delta.accumulate_i32_loop iter0 out0 acc0
      ⦃ r => r.val = deltaDecodeList origin0 diffs ⦄ := by
  unfold codecs.delta.accumulate_i32_loop
  apply loop.spec_decr_nat
    (measure := fun s => diffs.length - s.1.i)
    (inv := fun s => s.1.slice.val = diffs ∧ s.1.i ≤ diffs.length ∧
            s.2.1.val = deltaDecodeList origin0 (diffs.take s.1.i) ∧
            s.2.2 = (diffs.take s.1.i).foldl wadd origin0)
  · rintro ⟨it, out, a⟩ hI
    obtain ⟨hs0, hl0, ho0, ha0⟩ := hI
    have hslice : it.slice.val = diffs := hs0
    have hle : it.i ≤ diffs.length := hl0
    have hout : out.val = deltaDecodeList origin0 (diffs.take it.i) := ho0
    have hacc : a = (diffs.take it.i).foldl wadd origin0 := ha0
    clear hs0 hl0 ho0 ha0
    subst diffs
    have hb := it.slice.property
    unfold codecs.delta.accumulate_i32_loop.body core.slice.iter.IteratorSliceIter.next
    simp
    split
    · rename_i hlt
      have hidx : it.i < it.slice.val.length := hlt
      have hlen : out.val.length = it.i := by
        rw [hout]; simp only [deltaDecodeList_length, List.length_take]; omega
      have htk : it.slice.val.take (it.i + 1) = it.slice.val.take it.i ++ [it.slice.val[it.i]] := by
        rw [List.take_succ, List.getElem?_eq_getElem hidx]; simp
      step as ⟨ acc1, hacc1 ⟩
      step as ⟨ out1, hout1 ⟩
      refine ⟨by scalar_tac, ?_, ?_, by scalar_tac⟩
      · rw [hout1, hout, htk, deltaDecodeList_snoc, hacc1, hacc]; rfl
      · rw [htk, List.foldl_append, List.foldl_cons, List.foldl_nil, hacc1, hacc]; rfl
    · rename_i hge
      have hi : it.i = it.slice.val.length := by scalar_tac
      simp_all
  · exact ⟨hinv.1, hinv.2.1, hinv.2.2.1, hinv.2.2.2⟩

/-- Delta decode core, full-domain *functional correctness*: for every `i32`
    difference slice and origin, `accumulate_i32` reconstructs exactly the running
    wrapping prefix sums (`deltaDecodeList`). Strengthens `accumulate_i32_spec`
    from length-preservation to exact values. -/
theorem accumulate_i32_decode_spec (diffs : Slice Std.I32) (origin : Std.I32) :
    codecs.delta.accumulate_i32 diffs origin
      ⦃ r => r.val = deltaDecodeList origin diffs.val ⦄ := by
  unfold codecs.delta.accumulate_i32
  step as ⟨ iter, hs, hi ⟩
  apply accumulate_i32_loop_val origin diffs.val
  refine ⟨by rw [hs], by simp [hi], ?_, ?_⟩
  · simp [hi, alloc.vec.Vec.with_capacity, alloc.vec.Vec.new, deltaDecodeList]
  · simp [hi]

/-- info: 'foldparse_codecs.accumulate_i32_decode_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms accumulate_i32_decode_spec

end foldparse_codecs
