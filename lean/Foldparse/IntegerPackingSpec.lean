-- SPDX-License-Identifier: BSD-3-Clause
-- IntegerPacking codec — full-domain correctness of the ENCODER (`encode_stream`),
-- discharged against the Aeneas-extracted model.
--
-- IntegerPacking DECODE (`decode_stream`) bound-checks `i < n` on every sentinel
-- advance via `stream.get(i)?`, since the format does not bound a sentinel run. That `?`-in-loop
-- is outside Aeneas's model AND is the security feature, so decode stays
-- Kani-proved (no-panic + i<n) + differential + fuzz (never refactored to suit
-- the tool). What IS extractable is `encode_stream` (clean nested loops,
-- wrapping_sub). This file proves the ENCODE side full-domain:
--
--   accDecode upper lower 0 (encode_stream values) = values
--
-- where `accDecode` is the mathematical sentinel-accumulation. NOTE (spec-TCB):
-- `accDecode` is a hand-written model of decode's semantics — unlike Delta/
-- RunLength, it CANNOT be tied to the real `decode_stream` via Aeneas (that
-- function is the blocked one), so the proved encode direction trusts `accDecode`
-- as a faithful mirror of the sentinel scheme (grounded by differential testing).
--
-- Soundness gate = the per-spec `#print axioms` below.
import Foldparse.Funs
import Foldparse.DeltaSpec

set_option linter.unusedSimpArgs false

open Aeneas Aeneas.Std Aeneas.Arith Result WP

namespace foldparse_codecs

-- ── Wrapping arithmetic facts (exact when in i32 range) ──────────────────────

/-- `wrapping_sub` is exact when `0 ≤ upper ≤ v` (the positive sentinel step). -/
theorem wsub_pos (v upper : Std.I32) (hup : 0 ≤ upper.val) (hge : upper.val ≤ v.val) :
    (core.num.I32.wrapping_sub v upper).val = v.val - upper.val := by
  rw [core.num.I32.wrapping_sub_val_eq]
  apply Int.bmod_pow2_eq_of_inBounds' 32 (v.val - upper.val) (by norm_num) <;> scalar_tac

/-- `wrapping_sub` is exact when `v ≤ low ≤ 0` (the negative sentinel step). -/
theorem wsub_neg (v low : Std.I32) (hlo : low.val ≤ 0) (hle : v.val ≤ low.val) :
    (core.num.I32.wrapping_sub v low).val = v.val - low.val := by
  rw [core.num.I32.wrapping_sub_val_eq]
  apply Int.bmod_pow2_eq_of_inBounds' 32 (v.val - low.val) (by norm_num) <;> scalar_tac

/-- The wrapping cancel used by the loop invariant: `(S + u) + (v - u) = S + v`. -/
theorem wadd_wadd_wsub (S u v : Std.I32) :
    wadd (wadd S u) (core.num.I32.wrapping_sub v u) = wadd S v := by
  apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
  simp only [wadd, core.num.I32.wrapping_add_bv_eq, core.num.I32.wrapping_sub_bv_eq]
  bv_omega

-- ── The mathematical sentinel-decode (spec-TCB) ──────────────────────────────

/-- Mathematical model of IntegerPacking decode: fold the stream, accumulating
    sentinel runs (`= upper` or `= lower`) into a wrapping sum, emitting on each
    residual and resetting. The faithful mirror of `decode_stream`'s value layer
    (minus the i<n bounds error, which never fires on a well-formed stream). -/
def accDecode (upper : Std.I32) (lower : Option Std.I32) (acc : Std.I32) :
    List Std.I32 → List Std.I32
  | [] => []
  | t :: ts =>
    if t = upper ∨ lower = some t then accDecode upper lower (wadd acc t) ts
    else wadd acc t :: accDecode upper lower 0#i32 ts

/-- A run of sentinels followed by a non-sentinel residual decodes to one value:
    the wrapping sum of (acc + the sentinels + the residual). -/
theorem accDecode_run (upper : Std.I32) (lower : Option Std.I32)
    (em : List Std.I32) (v' : Std.I32) (rest : List Std.I32) (acc : Std.I32)
    (hem : ∀ x ∈ em, x = upper ∨ lower = some x) (hv' : ¬ (v' = upper ∨ lower = some v')) :
    accDecode upper lower acc (em ++ v' :: rest)
      = wadd (em.foldl wadd acc) v' :: accDecode upper lower 0#i32 rest := by
  induction em generalizing acc with
  | nil => simp [accDecode, hv']
  | cons h t ih =>
    have hh : h = upper ∨ lower = some h := hem h (by simp)
    simp only [List.cons_append, accDecode, hh, if_true, List.foldl_cons]
    exact ih (wadd acc h) (fun x hx => hem x (by simp [hx]))

-- ── Positive inner loop (the `while v >= upper` run) ─────────────────────────

/-- Inner loop for a non-negative value: pushes `upper` sentinels until `v <
    upper`. The emitted cells are all `upper`, and folding them back into the
    residual recovers `v0`. `hfit` bounds the output so the pushes succeed. -/
theorem encode_inner_pos
    (upper : Std.I32) (out0 : alloc.vec.Vec Std.I32) (v0 : Std.I32)
    (hup : 0 < upper.val) (hv0 : 0 ≤ v0.val)
    (hfit : out0.val.length + v0.val.toNat ≤ Std.Usize.max) :
    codecs.integer_packing.encode_stream_loop0_loop0 upper out0 v0
      ⦃ (r : alloc.vec.Vec Std.I32 × Std.I32) =>
        out0.val.length ≤ r.1.val.length ∧
        (∀ x ∈ r.1.val.drop out0.val.length, x = upper) ∧
        wadd ((r.1.val.drop out0.val.length).foldl wadd 0#i32) r.2 = v0 ∧
        0 ≤ r.2.val ∧ r.2.val < upper.val ∧
        r.1.val.length ≤ out0.val.length + v0.val.toNat ∧
        r.1.val.take out0.val.length = out0.val ⦄ := by
  unfold codecs.integer_packing.encode_stream_loop0_loop0
  apply loop.spec_decr_nat
    (measure := fun s => s.2.val.toNat)
    (inv := fun s => out0.val.length ≤ s.1.val.length ∧
            (∀ x ∈ s.1.val.drop out0.val.length, x = upper) ∧
            wadd ((s.1.val.drop out0.val.length).foldl wadd 0#i32) s.2 = v0 ∧
            0 ≤ s.2.val ∧
            s.1.val.length + s.2.val.toNat ≤ out0.val.length + v0.val.toNat ∧
            s.1.val.take out0.val.length = out0.val)
  · rintro ⟨out, v⟩ ⟨hlen, hall, hfold, hvpos, hfit', hpre⟩
    dsimp only
    unfold codecs.integer_packing.encode_stream_loop0_loop0.body
    split
    · rename_i hge
      simp only [ge_iff_le, IScalar.le_equiv] at hge
      have hv1 : (core.num.I32.wrapping_sub v upper).val = v.val - upper.val :=
        wsub_pos v upper (by scalar_tac) hge
      step as ⟨ out1, hout1 ⟩
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
      · simp [hout1]; scalar_tac
      · intro x hx
        rw [hout1] at hx
        simp only [List.drop_append_of_le_length hlen, List.mem_append] at hx
        rcases hx with hx | hx
        · exact hall x hx
        · simp only [List.mem_cons, List.not_mem_nil, or_false] at hx; rw [hx]
      · rw [hout1]
        simp only [List.drop_append_of_le_length hlen, List.foldl_append, List.foldl_cons,
          List.foldl_nil]
        rw [wadd_wadd_wsub]; exact hfold
      · rw [hv1]; scalar_tac
      · rw [hout1]; simp only [List.length_append, List.length_cons, List.length_nil]
        rw [hv1]; scalar_tac
      · rw [hout1, List.take_append_of_le_length hlen]; exact hpre
      · rw [hv1]; scalar_tac
    · rename_i hlt
      exact ⟨hlen, hall, hfold, hvpos, by scalar_tac, by scalar_tac, hpre⟩
  · refine ⟨le_refl _, by simp, ?_, hv0, by scalar_tac, by simp⟩
    simp only [List.drop_length, List.foldl_nil]
    apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
    simp [wadd, core.num.I32.wrapping_add_bv_eq]

-- ── Negative inner loop (the `while v <= low` run) ───────────────────────────

/-- Inner loop for a negative value with a negative sentinel: pushes `low`
    sentinels until `v > low`. Mirror of [`encode_inner_pos`]. -/
theorem encode_inner_neg
    (low : Std.I32) (out0 : alloc.vec.Vec Std.I32) (v0 : Std.I32)
    (hlo : low.val < 0) (hv0 : v0.val ≤ 0)
    (hfit : out0.val.length + (-v0.val).toNat ≤ Std.Usize.max) :
    codecs.integer_packing.encode_stream_loop0_loop1 low out0 v0
      ⦃ (r : alloc.vec.Vec Std.I32 × Std.I32) =>
        out0.val.length ≤ r.1.val.length ∧
        (∀ x ∈ r.1.val.drop out0.val.length, x = low) ∧
        wadd ((r.1.val.drop out0.val.length).foldl wadd 0#i32) r.2 = v0 ∧
        r.2.val ≤ 0 ∧ low.val < r.2.val ∧
        r.1.val.length ≤ out0.val.length + (-v0.val).toNat ∧
        r.1.val.take out0.val.length = out0.val ⦄ := by
  unfold codecs.integer_packing.encode_stream_loop0_loop1
  apply loop.spec_decr_nat
    (measure := fun s => (-s.2.val).toNat)
    (inv := fun s => out0.val.length ≤ s.1.val.length ∧
            (∀ x ∈ s.1.val.drop out0.val.length, x = low) ∧
            wadd ((s.1.val.drop out0.val.length).foldl wadd 0#i32) s.2 = v0 ∧
            s.2.val ≤ 0 ∧
            s.1.val.length + (-s.2.val).toNat ≤ out0.val.length + (-v0.val).toNat ∧
            s.1.val.take out0.val.length = out0.val)
  · rintro ⟨out, v⟩ ⟨hlen, hall, hfold, hvneg, hfit', hpre⟩
    dsimp only
    unfold codecs.integer_packing.encode_stream_loop0_loop1.body
    split
    · rename_i hle
      simp only [IScalar.le_equiv] at hle
      have hv1 : (core.num.I32.wrapping_sub v low).val = v.val - low.val :=
        wsub_neg v low (by scalar_tac) hle
      step as ⟨ out1, hout1 ⟩
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
      · simp [hout1]; scalar_tac
      · intro x hx
        rw [hout1] at hx
        simp only [List.drop_append_of_le_length hlen, List.mem_append] at hx
        rcases hx with hx | hx
        · exact hall x hx
        · simp only [List.mem_cons, List.not_mem_nil, or_false] at hx; rw [hx]
      · rw [hout1]
        simp only [List.drop_append_of_le_length hlen, List.foldl_append, List.foldl_cons,
          List.foldl_nil]
        rw [wadd_wadd_wsub]; exact hfold
      · rw [hv1]; scalar_tac
      · rw [hout1]; simp only [List.length_append, List.length_cons, List.length_nil]
        rw [hv1]; scalar_tac
      · rw [hout1, List.take_append_of_le_length hlen]; exact hpre
      · rw [hv1]; scalar_tac
    · rename_i hgt
      exact ⟨hlen, hall, hfold, hvneg, by scalar_tac, by scalar_tac, hpre⟩
  · refine ⟨le_refl _, by simp, ?_, hv0, by scalar_tac, by simp⟩
    simp only [List.drop_length, List.foldl_nil]
    apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
    simp [wadd, core.num.I32.wrapping_add_bv_eq]

-- ── Output-size bound (so the pushes fit usize) ──────────────────────────────

/-- An upper bound on the encoded length: each value emits at most `|v| + 1`
    cells (at most `|v|` sentinels, each subtracting ≥ 1 in magnitude, plus one
    residual). -/
def cellBound : List Std.I32 → Nat
  | [] => 0
  | v :: vs => (v.val.natAbs + 1) + cellBound vs

theorem cellBound_drop_succ (l : List Std.I32) (i : Nat) (h : i < l.length) :
    cellBound (l.drop i) = (l[i].val.natAbs + 1) + cellBound (l.drop (i + 1)) := by
  rw [List.drop_eq_getElem_cons h]; simp [cellBound]

/-- `wadd 0 x = x` (left identity), the residual emit in `accDecode_run`. -/
theorem wadd_zero_left (x : Std.I32) : wadd 0#i32 x = x := by
  apply (Std.IScalar.eq_equiv_bv_eq _ _).mpr
  simp [wadd, core.num.I32.wrapping_add_bv_eq]

-- ── Outer loop + top-level roundtrip ─────────────────────────────────────────

/-- Outer loop: encode every value; the emitted stream decodes (via `accDecode`)
    back to the value list. The post is in continuation form (`∀ rest`) so the
    per-value blocks compose without a separate append lemma. -/
theorem encode_outer
    (upper : Std.I32) (lower0 : Option Std.I32) (vl : List Std.I32)
    (iter0 : core.slice.iter.Iter Std.I32) (out0 : alloc.vec.Vec Std.I32)
    (hup : 0 < upper.val) (hlow : ∀ low, lower0 = some low → low.val < 0)
    (hi0 : iter0.i = 0) (hslice0 : iter0.slice.val = vl) (hout0 : out0.val = [])
    (hfit : out0.val.length + cellBound vl ≤ Std.Usize.max) :
    codecs.integer_packing.encode_stream_loop0 iter0 upper lower0 out0
      ⦃ r => ∀ rest, accDecode upper lower0 0#i32 (r.val ++ rest)
              = vl ++ accDecode upper lower0 0#i32 rest ⦄ := by
  unfold codecs.integer_packing.encode_stream_loop0
  apply loop.spec_decr_nat
    (measure := fun s => vl.length - s.1.i)
    (inv := fun s => s.1.slice.val = vl ∧ s.1.i ≤ vl.length ∧ s.2.1 = lower0 ∧
      (∀ rest, accDecode upper lower0 0#i32 (s.2.2.val ++ rest)
        = vl.take s.1.i ++ accDecode upper lower0 0#i32 rest) ∧
      s.2.2.val.length + cellBound (vl.drop s.1.i) ≤ out0.val.length + cellBound vl)
  · rintro ⟨it, lw, out⟩ ⟨hslice, hile, hlw, hdec, hfit'⟩
    dsimp only at hslice hile hlw hdec hfit' ⊢
    rw [hlw]
    clear hslice0 hout0
    subst vl
    have hb := it.slice.property
    unfold codecs.integer_packing.encode_stream_loop0.body core.slice.iter.IteratorSliceIter.next
    simp
    split
    · rename_i hlt
      have hidx : it.i < it.slice.val.length := hlt
      have hdrop := cellBound_drop_succ it.slice.val it.i hidx
      have hts : it.slice.val.take (it.i + 1) = it.slice.val.take it.i ++ [it.slice.val[it.i]] := by
        rw [List.take_add_one, List.getElem?_eq_getElem hidx]; simp
      -- `orig = it.slice.val[it.i]` is the value being encoded.  `simp only
      -- [bind_tc_ok]` collapses the `next`-bind to a pure `let (o,iter1) :=
      -- (some …, …)`; `dsimp only` then zeta/iota-reduces that let + `match o`
      -- so the `if 0 ≤ orig` surfaces as a clean `ite` for `split_ifs`.
      -- `simp [bind_tc_ok]` collapses the `next`-bind to a pure
      -- `let (o,iter1) := (some slice[i], …)`.  That let + `match o` is a compiled
      -- `match_1` that `dsimp`/`split` won't peel, so `conv ⋯ whnf` zeta/iota-reduces
      -- it, surfacing `if 0 ≤ orig` as a raw `Decidable.rec` on `Int.decLe 0 orig`
      -- (the `match lower` stays inside the `isFalse` arm).  `cases` on the decision
      -- reduces the rec by ι — handling the positive loop once, before the `lower`
      -- split lands only in the negative arm.
      simp only [bind_tc_ok]
      conv => arg 1; whnf
      -- whnf leaves the indexed value in `Slice`-getElem form (`it.slice[it.i]`);
      -- normalise to the `List`-getElem form the value bodies use.
      simp only [Slice.getElem_Nat_eq it.slice it.i hidx]
      -- Unfold the current value's cell budget so `step`/`encode_inner_*` can
      -- auto-discharge the `push` capacity preconditions.
      rw [hdrop] at hfit'
      cases hdc : Int.decLe 0 (↑it.slice.val[it.i] : ℤ) with
      | isTrue hpos =>
        -- orig ≥ 0: positive sentinel loop (independent of `lower`)
        have hna : (it.slice.val[it.i]).val.natAbs = (it.slice.val[it.i]).val.toNat := by omega
        apply spec_bind (encode_inner_pos upper out it.slice.val[it.i] hup hpos (by scalar_tac))
        rintro ⟨out1, v'⟩ ⟨h1len, h1all, h1fold, h1lo, h1hi, h1ub, h1prefix⟩
        simp only [] at h1len h1all h1fold h1lo h1hi h1ub h1prefix
        step as ⟨ out2, hout2 ⟩
        refine ⟨by scalar_tac, ?_, ?_, by scalar_tac⟩
        · intro rest
          have hblock : accDecode upper lower0 0#i32
              (out1.val.drop out.val.length ++ v' :: rest)
              = it.slice.val[it.i] :: accDecode upper lower0 0#i32 rest := by
            rw [accDecode_run upper lower0 _ v' rest 0#i32
              (fun x hx => Or.inl (h1all x hx)) (by
                rintro (h | h)
                · exact absurd h.symm (by scalar_tac)
                · rcases hlow _ h with hl; scalar_tac)]
            rw [h1fold]
          have hsplit : out.val ++ out1.val.drop out.val.length = out1.val := by
            conv_rhs => rw [← List.take_append_drop out.val.length out1.val, h1prefix]
          have hcat : out2.val ++ rest = out.val ++ (out1.val.drop out.val.length ++ v' :: rest) := by
            rw [hout2, ← List.append_assoc, hsplit, List.append_assoc, List.singleton_append]
          rw [hcat, hdec, hblock, hts, List.append_assoc, List.singleton_append]
        · rw [hout2]; simp only [List.length_append, List.length_cons, List.length_nil]
          scalar_tac
      | isFalse hneg =>
        -- orig < 0: the `else` arm still carries `match lower`
        split
        · -- lower = none: push the (negative) residual unchanged
          step as ⟨ out1, hout1 ⟩
          refine ⟨by scalar_tac, ?_, ?_, by scalar_tac⟩
          · intro rest
            have hblock : accDecode upper none 0#i32 ([it.slice.val[it.i]] ++ rest)
                = it.slice.val[it.i] :: accDecode upper none 0#i32 rest := by
              simp only [List.cons_append, List.nil_append, accDecode]
              rw [if_neg (by
                rintro (h | h)
                · exact absurd h.symm (by scalar_tac)
                · exact absurd h.symm (by simp)), wadd_zero_left]
            have hcat : out1.val ++ rest = out.val ++ ([it.slice.val[it.i]] ++ rest) := by
              rw [hout1, List.append_assoc]; rfl
            rw [hcat, hdec, hblock, hts, List.append_assoc, List.singleton_append]
          · rw [hout1]; simp only [List.length_append, List.length_cons, List.length_nil]
            scalar_tac
        · -- lower = some low: negative sentinel loop
          rename_i low
          have hlowneg : low.val < 0 := hlow low rfl
          have hna : (it.slice.val[it.i]).val.natAbs = (-(it.slice.val[it.i]).val).toNat := by omega
          apply spec_bind (encode_inner_neg low out it.slice.val[it.i] hlowneg (by scalar_tac) (by scalar_tac))
          rintro ⟨out1, v'⟩ ⟨h1len, h1all, h1fold, h1hi, h1lo, h1ub, h1prefix⟩
          simp only [] at h1len h1all h1fold h1lo h1hi h1ub h1prefix
          step as ⟨ out2, hout2 ⟩
          refine ⟨by scalar_tac, ?_, ?_, by scalar_tac⟩
          · intro rest
            have hblock : accDecode upper (some low) 0#i32
                (out1.val.drop out.val.length ++ v' :: rest)
                = it.slice.val[it.i] :: accDecode upper (some low) 0#i32 rest := by
              rw [accDecode_run upper (some low) _ v' rest 0#i32
                (fun x hx => Or.inr (by rw [h1all x hx])) (by
                  rintro (h | h)
                  · exact absurd h.symm (by scalar_tac)
                  · have := Option.some.inj h; scalar_tac)]
              rw [h1fold]
            have hsplit : out.val ++ out1.val.drop out.val.length = out1.val := by
              conv_rhs => rw [← List.take_append_drop out.val.length out1.val, h1prefix]
            have hcat : out2.val ++ rest = out.val ++ (out1.val.drop out.val.length ++ v' :: rest) := by
              rw [hout2, ← List.append_assoc, hsplit, List.append_assoc, List.singleton_append]
            rw [hcat, hdec, hblock, hts, List.append_assoc, List.singleton_append]
          · rw [hout2]; simp only [List.length_append, List.length_cons, List.length_nil]
            scalar_tac
    · rename_i hge
      have hi : it.i = it.slice.val.length := by scalar_tac
      intro rest
      have := hdec rest
      rw [hi] at this
      simpa using this
  · refine ⟨hslice0, by simp [hi0], rfl, ?_, by simp [hi0]⟩
    intro rest; simp [hi0, hout0]

/-- IntegerPacking encoder, full domain: for any value list whose cell budget
    fits `usize`, the sentinel-decode of `encode_stream values upper lower`
    recovers `values` exactly. Decode (`decode_stream`) is the trusted spec
    `accDecode` here (it is the i<n-guarded, Aeneas-blocked direction; see header). -/
theorem encode_stream_roundtrip_spec
    (values : Slice Std.I32) (upper : Std.I32) (lower : Option Std.I32)
    (hup : 0 < upper.val) (hlow : ∀ low, lower = some low → low.val < 0)
    (hfit : cellBound values.val ≤ Std.Usize.max) :
    codecs.integer_packing.encode_stream values upper lower
      ⦃ r => accDecode upper lower 0#i32 r.val = values.val ⦄ := by
  unfold codecs.integer_packing.encode_stream
  step as ⟨ iter, hs, hi ⟩
  have hcap : (alloc.vec.Vec.new Std.I32).val.length = 0 := by simp [alloc.vec.Vec.new]
  apply spec_mono
    (encode_outer upper lower values.val iter (alloc.vec.Vec.new Std.I32)
      hup hlow hi (by rw [hs]) (by simp [alloc.vec.Vec.new]) (by rw [hcap]; simpa using hfit))
  intro r hr
  have h := hr []
  rw [List.append_nil, show accDecode upper lower 0#i32 [] = [] from rfl, List.append_nil] at h
  exact h

/-- info: 'foldparse_codecs.encode_stream_roundtrip_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms encode_stream_roundtrip_spec

end foldparse_codecs
