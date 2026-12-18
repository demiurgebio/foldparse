-- SPDX-License-Identifier: BSD-3-Clause
-- RunLength codec — full-domain length spec for the pure-integer expansion core
-- (`expand_runs`), discharged against the Aeneas-extracted model.
--
-- RunLength decode is two-pass: pass one validates counts and the structural
-- `Σcount == srcSize` invariant (its `?`-in-loop control flow is outside Aeneas's
-- model, so it stays tested-tier); pass two — the EXPANSION — is the pure-integer
-- core, factored into `expand_runs` (a total nested loop, no fallible op). This
-- file proves it full-domain: the expanded array's length equals `Σcount`.
-- Combined with pass one's `Σcount == srcSize` check, that is the
-- "decode produces exactly srcSize values" guarantee: the format does not tie Σcount
-- to srcSize, and an over-count cannot write past the output here.
--
-- Soundness gate = the per-spec `#print axioms` below.
import Foldparse.Funs

set_option linter.unusedSimpArgs false

open Aeneas Aeneas.Std Result core.ops.range WP

namespace foldparse_codecs

/-- The `start ≥ end` step spec for `IteratorRange.next` on `Range Usize` that
    Aeneas's `RangeIter.lean` provides for `U8` but (as its own NOTE flags) omits
    for `Usize`. A faithful local lemma — `next` returns `none` and leaves the
    (exhausted) range unchanged. Proved exactly as the shipped `U8` twin. -/
@[step]
theorem next_Usize_none
    (range : core.ops.range.Range Std.Usize) (hge : range.start.val ≥ range.end.val) :
    core.iter.range.IteratorRange.next core.iter.range.StepUsize range
    ⦃ (opt : Option Std.Usize) (range' : core.ops.range.Range Std.Usize) =>
      opt = none ∧ range' = range ⦄ := by
  simp only [core.iter.range.IteratorRange.next,
    core.iter.range.UScalarStep, core.iter.range.UScalarStep.forward_checked,
    core.cmp.impls.PartialOrdUsize.lt, liftFun2,
    show ¬ (range.start.val < range.end.val) from by omega]
  simp [spec_ok]

/-- Inner loop (`expand_runs`'s `for _ in 0..count`): pushing `value` once per
    range element grows the output by exactly the range size `end - start`. -/
theorem expand_inner
    (range0 : core.ops.range.Range Std.Usize) (out0 : alloc.vec.Vec Std.I32)
    (value : Std.I32) (hle0 : range0.start.val ≤ range0.end.val)
    (hfit : out0.val.length + (range0.end.val - range0.start.val) ≤ Std.Usize.max) :
    codecs.run_length.expand_runs_loop0_loop0 range0 out0 value
      ⦃ r => r.val.length = out0.val.length + (range0.end.val - range0.start.val) ⦄ := by
  unfold codecs.run_length.expand_runs_loop0_loop0
  apply loop.spec_decr_nat
    (measure := fun s => s.1.end.val - s.1.start.val)
    (inv := fun s => s.1.end = range0.end ∧ range0.start.val ≤ s.1.start.val ∧
            s.1.start.val ≤ range0.end.val ∧
            s.2.val.length = out0.val.length + (s.1.start.val - range0.start.val))
  · rintro ⟨it, out⟩ ⟨hend, hge0, hle, hlen⟩
    have hendv : it.end.val = range0.end.val := by rw [hend]
    unfold codecs.run_length.expand_runs_loop0_loop0.body
    by_cases hlt : it.start.val < it.end.val
    · apply spec_bind (core.iter.range.IteratorRange.next_Usize_spec it hlt)
      intro ⟨o, it1⟩ ⟨hopt, hst1, hend1⟩
      simp only [hopt]
      step as ⟨ out1, hout1 ⟩
      refine ⟨?_, ?_, ?_, ?_⟩
      · exact hend1.trans hend
      · scalar_tac
      · scalar_tac
      · rw [hout1]; simp only [List.length_append, List.length_cons, List.length_nil]; scalar_tac
    · have hge : it.start.val ≥ it.end.val := by omega
      apply spec_bind (next_Usize_none it hge)
      intro ⟨o, it1⟩ ⟨hopt, hit1⟩
      simp only [hopt]
      simp_all
      scalar_tac
  · exact ⟨rfl, le_refl _, hle0, by simp⟩

/-- Σcount over a list of validated runs (each count is a `Usize`, read as a `Nat`). -/
def countSum : List (Std.I32 × Std.Usize) → Nat
  | [] => 0
  | p :: ps => p.2.val + countSum ps

theorem countSum_append (xs ys : List (Std.I32 × Std.Usize)) :
    countSum (xs ++ ys) = countSum xs + countSum ys := by
  induction xs with
  | nil => simp [countSum]
  | cons h t ih => simp only [List.cons_append, countSum, ih]; omega

/-- A prefix's count-sum never exceeds the whole list's (all counts are `Nat`). -/
theorem countSum_take_le (l : List (Std.I32 × Std.Usize)) (n : Nat) :
    countSum (l.take n) ≤ countSum l := by
  conv_rhs => rw [← List.take_append_drop n l]
  rw [countSum_append]; omega

/-- Extending the consumed prefix by one run adds that run's count. -/
theorem countSum_take_succ (l : List (Std.I32 × Std.Usize)) (i : Nat) (h : i < l.length) :
    countSum (l.take (i + 1)) = countSum (l.take i) + (l[i]).2.val := by
  rw [List.take_add_one, List.getElem?_eq_getElem h, Option.toList_some, countSum_append]
  simp [countSum]

/-- Outer loop: consuming all runs grows the output by `Σcount` over the slice. -/
theorem expand_outer (rl : List (Std.I32 × Std.Usize))
    (iter0 : core.slice.iter.Iter (Std.I32 × Std.Usize)) (out0 : alloc.vec.Vec Std.I32)
    (hi0 : iter0.i = 0) (hslice0 : iter0.slice.val = rl)
    (hfit : out0.val.length + countSum rl ≤ Std.Usize.max) :
    codecs.run_length.expand_runs_loop0 iter0 out0
      ⦃ r => r.val.length = out0.val.length + countSum rl ⦄ := by
  unfold codecs.run_length.expand_runs_loop0
  apply loop.spec_decr_nat
    (measure := fun s => s.1.slice.val.length - s.1.i)
    (inv := fun s => s.1.slice.val = rl ∧ s.1.i ≤ rl.length ∧
            s.2.val.length = out0.val.length + countSum (rl.take s.1.i))
  · rintro ⟨it, out⟩ ⟨hslice, hle, hlen⟩
    clear hslice0
    subst rl
    have hb := it.slice.property
    unfold codecs.run_length.expand_runs_loop0.body core.slice.iter.IteratorSliceIter.next
    simp
    split
    · rename_i hlt
      have hidx : it.i < it.slice.val.length := hlt
      have hsnoc := countSum_take_succ it.slice.val it.i hidx
      have hle2 := countSum_take_le it.slice.val (it.i + 1)
      rw [hsnoc] at hle2
      simp only [bind_tc_ok]
      apply spec_bind
        (expand_inner { start := 0#usize, «end» := (it.slice.val[it.i]).2 } out
          (it.slice.val[it.i]).1 (by scalar_tac) (by rw [hlen]; scalar_tac))
      intro out1 hout1
      refine ⟨?_, ?_, ?_, ?_⟩
      · rfl
      · scalar_tac
      · rw [hout1, hlen, hsnoc]; scalar_tac
      · scalar_tac
    · rename_i hge
      have hi : it.i = it.slice.val.length := by scalar_tac
      rw [hi, List.take_length] at hlen
      simpa using hlen
  · exact ⟨hslice0, by simp [hi0], by simp [hi0, countSum]⟩

/-- RunLength expansion core, full domain: for every validated run list whose
    total count fits `usize`, `expand_runs` produces exactly `Σcount` values.
    With decode's pass-one check `Σcount == srcSize`, this is the
    "decode yields exactly srcSize values" guarantee. -/
theorem expand_runs_length_spec
    (runs : Slice (Std.I32 × Std.Usize)) (total : Std.Usize)
    (hfit : countSum runs.val ≤ Std.Usize.max) :
    codecs.run_length.expand_runs runs total
      ⦃ r => r.val.length = countSum runs.val ⦄ := by
  unfold codecs.run_length.expand_runs
  step as ⟨ iter, hs, hi ⟩
  have hcap : (alloc.vec.Vec.with_capacity Std.I32 total).val.length = 0 := by
    simp [alloc.vec.Vec.with_capacity, alloc.vec.Vec.new]
  apply spec_mono
    (expand_outer runs.val iter (alloc.vec.Vec.with_capacity Std.I32 total) hi (by rw [hs])
      (by rw [hcap]; simpa using hfit))
  intro r hr
  rw [hr, hcap]; simp

/-- info: 'foldparse_codecs.expand_runs_length_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms expand_runs_length_spec

end foldparse_codecs
