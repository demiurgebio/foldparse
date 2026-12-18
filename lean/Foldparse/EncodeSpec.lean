-- SPDX-License-Identifier: BSD-3-Clause
-- Delta codec — full-domain ROUNDTRIP spec (decode ∘ encode = id), discharged
-- against the Aeneas-extracted model of `encode_i32`. encode_i32 uses `.first()`
-- and `.iter().skip(1)`, which Aeneas.Std does not model; the faithful local
-- models live in `Foldparse.Builtins` (a documented spec-TCB addition, sibling
-- to upstream AeneasVerif/aeneas#1132). The soundness gate is the per-spec
-- `#print axioms` below.
import Foldparse.DeltaSpec

set_option linter.unnecessarySeqFocus false
set_option linter.unusedSimpArgs false

open Aeneas Aeneas.Std Result

namespace foldparse_codecs

theorem skipThenNext_slice_some (s : Slice Std.I32) (j n : Nat) (h : j + n < s.val.length) :
    skipThenNext (core.iter.traits.iterator.IteratorSliceIter Std.I32) ⟨s, j⟩ n
      = ok (some s.val[j + n], ⟨s, j + n + 1⟩) := by
  induction n generalizing j with
  | zero =>
    unfold skipThenNext
    have hj : j < s.val.length := by omega
    simp only [core.slice.iter.IteratorSliceIter.next, Slice.len_val, Slice.length,
               hj, dif_pos, bind_tc_ok, Nat.add_zero]
    rfl
  | succ k ih =>
    unfold skipThenNext
    have hj : j < s.val.length := by omega
    simp only [core.slice.iter.IteratorSliceIter.next, Slice.len_val, Slice.length,
               hj, dif_pos, bind_tc_ok, show j + (k + 1) = j + 1 + k from by omega]
    exact ih (j + 1) (by omega)

theorem skipThenNext_slice_none (s : Slice Std.I32) (j n : Nat) (h : s.val.length ≤ j + n) :
    ∃ it', skipThenNext (core.iter.traits.iterator.IteratorSliceIter Std.I32) ⟨s, j⟩ n
      = ok (none, it') := by
  induction n generalizing j with
  | zero =>
    unfold skipThenNext
    have hj : ¬ j < s.val.length := by omega
    simp only [core.slice.iter.IteratorSliceIter.next, Slice.len_val, Slice.length,
               hj, dif_neg, bind_tc_ok]
    exact ⟨_, rfl⟩
  | succ k ih =>
    unfold skipThenNext
    by_cases hj : j < s.val.length
    · simp only [core.slice.iter.IteratorSliceIter.next, Slice.len_val, Slice.length,
                 hj, dif_pos, bind_tc_ok]
      exact ih (j + 1) (by omega)
    · simp only [core.slice.iter.IteratorSliceIter.next, Slice.len_val, Slice.length,
                 hj, dif_neg, bind_tc_ok]
      exact ⟨_, rfl⟩

theorem skip_next_some (s : Slice Std.I32) (j n : Nat) (h : j + n < s.val.length) :
    core.iter.adapters.skip.Skip.Insts.CoreIterTraitsIteratorIterator.next
      (core.iter.traits.iterator.IteratorSliceIter Std.I32) (⟨s, j⟩, n)
      = ok (some s.val[j + n], (⟨s, j + n + 1⟩, 0)) := by
  unfold core.iter.adapters.skip.Skip.Insts.CoreIterTraitsIteratorIterator.next
  simp only [skipThenNext_slice_some s j n h, bind_ok, bind_tc_ok]
  rfl

theorem skip_next_none (s : Slice Std.I32) (j n : Nat) (h : s.val.length ≤ j + n) :
    ∃ it', core.iter.adapters.skip.Skip.Insts.CoreIterTraitsIteratorIterator.next
      (core.iter.traits.iterator.IteratorSliceIter Std.I32) (⟨s, j⟩, n) = ok (none, it') := by
  unfold core.iter.adapters.skip.Skip.Insts.CoreIterTraitsIteratorIterator.next
  obtain ⟨it', he⟩ := skipThenNext_slice_none s j n h
  simp only [he, bind_ok, bind_tc_ok]
  exact ⟨_, rfl⟩

theorem encode_i32_loop_val (values : List Std.I32) (first : Std.I32)
    (iter0 : core.iter.adapters.skip.Skip (core.slice.iter.Iter Std.I32))
    (diffs0 : alloc.vec.Vec Std.I32) (prev0 : Std.I32)
    (hinv : iter0.1.slice.val = values ∧ iter0.1.i + iter0.2 ≤ values.length ∧
            deltaDecodeList first diffs0.val = values.take (iter0.1.i + iter0.2) ∧
            prev0 = diffs0.val.foldl wadd first) :
    codecs.delta.encode_i32_loop iter0 diffs0 prev0
      ⦃ r => deltaDecodeList first r.val = values ⦄ := by
  unfold codecs.delta.encode_i32_loop
  apply loop.spec_decr_nat
    (measure := fun s => values.length - (s.1.1.i + s.1.2))
    (inv := fun s => s.1.1.slice.val = values ∧ s.1.1.i + s.1.2 ≤ values.length ∧
            deltaDecodeList first s.2.1.val = values.take (s.1.1.i + s.1.2) ∧
            s.2.2 = s.2.1.val.foldl wadd first)
  · rintro ⟨⟨⟨islice, ii⟩, n⟩, diffs, prev⟩ hI
    obtain ⟨hs0, hl0, hd0, hp0⟩ := hI
    have hslice : islice.val = values := hs0
    have hle : ii + n ≤ values.length := hl0
    have hdec : deltaDecodeList first diffs.val = values.take (ii + n) := hd0
    have hprev : prev = diffs.val.foldl wadd first := hp0
    clear hs0 hl0 hd0 hp0
    have hdlen : diffs.val.length = ii + n := by
      have hh := congrArg List.length hdec
      rw [deltaDecodeList_length, List.length_take] at hh; omega
    have hb := islice.property
    unfold codecs.delta.encode_i32_loop.body
    dsimp only
    by_cases hm : ii + n < values.length
    · have hmm : ii + n < islice.val.length := by rw [hslice]; exact hm
      have hv : islice.val[ii + n] = values[ii + n] := by simp [hslice]
      have htk : values.take (ii + n + 1) = values.take (ii + n) ++ [values[ii + n]] := by
        rw [List.take_succ, List.getElem?_eq_getElem hm]; simp
      rw [skip_next_some islice ii n hmm]
      simp only [bind_ok, bind_tc_ok]
      step as ⟨ i1, hi1 ⟩
      step as ⟨ diffs1, hdiffs1 ⟩
      · simp only [Nat.add_zero]
        refine ⟨by simp [hslice], by omega, ?_, ?_, by omega⟩
        · rw [hdiffs1, deltaDecodeList_snoc, hdec, htk, ← hprev, hi1, hv, wadd_wsub]
        · rw [hdiffs1, List.foldl_append, List.foldl_cons, List.foldl_nil, ← hprev, hi1, hv, wadd_wsub]
    · obtain ⟨it', he⟩ := skip_next_none islice ii n (by rw [hslice]; omega)
      have heq : ii + n = values.length := by omega
      rw [he]
      simp [hdec, heq]
  · exact hinv

/-- Delta roundtrip, full domain: encoding any i32 array yields (origin, diffs)
    whose decode (deltaDecodeList = what accumulate_i32 computes, see
    accumulate_i32_decode_spec) is exactly the original array. So
    decode (encode v) = v over the whole domain. -/
theorem delta_roundtrip_spec (values : Slice Std.I32) :
    codecs.delta.encode_i32 values
      ⦃ r => deltaDecodeList r.1 r.2.val = values.val ⦄ := by
  unfold codecs.delta.encode_i32
  simp only [core.slice.Slice.first]
  cases hv : values.val with
  | nil => simp [hv, deltaDecodeList]
  | cons first rest =>
    simp only [hv, List.head?_cons, bind_ok, bind_tc_ok,
               core.slice.Slice.iter,
               core.slice.iter.Iter.Insts.CoreIterTraitsIteratorIteratorSharedAT.skip]
    refine Aeneas.Std.WP.spec_bind (alloc.vec.Vec.push_spec _ _ ?_) ?_
    · simp [alloc.vec.Vec.with_capacity, alloc.vec.Vec.new]; scalar_tac
    · intro diffs1 hd1
      refine Aeneas.Std.WP.spec_bind
        (encode_i32_loop_val values.val first (⟨values, 0⟩, 1) diffs1 first ?_) ?_
      · refine ⟨rfl, ?_, ?_, ?_⟩
        · simp [hv]
        · simp [hd1, hv, deltaDecodeList, wadd_zero, alloc.vec.Vec.with_capacity, alloc.vec.Vec.new]
        · simp [hd1, wadd_zero, alloc.vec.Vec.with_capacity, alloc.vec.Vec.new]
      · intro d hd
        rw [hv] at hd; exact hd

/-- info: 'foldparse_codecs.delta_roundtrip_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms delta_roundtrip_spec

end foldparse_codecs
