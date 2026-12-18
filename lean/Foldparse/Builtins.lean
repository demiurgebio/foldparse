-- SPDX-License-Identifier: BSD-3-Clause
-- Local Aeneas.Std models for std items the shipped Aeneas standard library does
-- NOT provide (they are emitted as bare `axiom`s by `aeneas -backend lean`):
--   * `core::slice::first` and the `Skip` iterator adapter (Delta `encode_i32`);
--   * the `Try` / `FromResidual` desugaring of the `?` operator on `Option`
--     (FixedPoint `checked_scale_i32`).
-- `scripts/aeneas-extract.sh` strips those axioms from `Foldparse/Funs.lean` and
-- points the references here, so the extracted models are axiom-free and provable.
--
-- These are faithful, hand-written models — they ENLARGE the spec-faithfulness
-- TCB by exactly those items. They are a WORKAROUND for upstream gaps (the
-- iterator family is a sibling to AeneasVerif/aeneas#1132; the `Try`-on-`Option`
-- model is a standard total function); the proper fix is to add them to
-- `Aeneas/Std/` upstream, after which this file and the extract-script strip
-- should be removed. We do NOT depend on that landing. The product code stays
-- idiomatic (`?`, `slice::first`, `.skip(1)`); the tool gap is absorbed HERE, in
-- the proof/tooling layer — never by reshaping `foldparse-codecs` to dodge it.
import Aeneas

open Aeneas Aeneas.Std Result

set_option linter.unusedVariables false

namespace foldparse_codecs

/-- Model of `<[T]>::first`: the head of the slice (or none). -/
def core.slice.Slice.first {T : Type} (s : Slice T) : Result (Option T) :=
  ok s.val.head?

/-- Model of the `Skip` iterator adapter: the inner iterator + remaining skip
    count (the count is consumed on the first `next`). -/
abbrev core.iter.adapters.skip.Skip (I : Type) : Type := I × Nat

/-- Advance the inner iterator past `k` elements, then return the next item.
    Mirrors Rust `Skip::next`, which `nth(n)`s the inner iterator on first call. -/
def skipThenNext {I Item : Type} (inst : core.iter.traits.iterator.Iterator I Item)
    (it : I) (k : Nat) : Result ((Option Item) × I) := do
  let (o, it') ← inst.next it
  match k with
  | 0 => ok (o, it')
  | k' + 1 =>
    match o with
    | none => ok (none, it')
    | some _ => skipThenNext inst it' k'
termination_by k

/-- Model of `Skip::next`: skip the stored count, return the next item, count → 0. -/
def core.iter.adapters.skip.Skip.Insts.CoreIterTraitsIteratorIterator.next
    {I Item : Type} (inst : core.iter.traits.iterator.Iterator I Item)
    (s : core.iter.adapters.skip.Skip I) :
    Result ((Option Item) × (core.iter.adapters.skip.Skip I)) := do
  let (o, it') ← skipThenNext inst s.1 s.2
  ok (o, (it', 0))

/-- Model of the slice iterator's `skip`: wrap with the skip count. -/
def core.slice.iter.Iter.Insts.CoreIterTraitsIteratorIteratorSharedAT.skip
    {T : Type} (it : core.slice.iter.Iter T) (n : Std.Usize) :
    Result (core.iter.adapters.skip.Skip (core.slice.iter.Iter T)) :=
  ok (it, n.val)

/-- Model of the default `Iterator::skip`. -/
def core.iter.traits.iterator.Iterator.skip.default
    {Self Item : Type} (_inst : core.iter.traits.iterator.Iterator Self Item)
    (self : Self) (n : Std.Usize) :
    Result (core.iter.adapters.skip.Skip Self) :=
  ok (self, n.val)

/-- Model of `<Option<T> as Try>::branch` — the success arm of the `?` operator:
    `some a` continues with `a`, `none` breaks with the (residual) `none`. -/
def core.option.Option.Insts.CoreOpsTry_traitTry.branch
    {T : Type} (o : Option T) :
    Result (core.ops.control_flow.ControlFlow (Option core.convert.Infallible) T) :=
  match o with
  | none => ok (.Break none)
  | some a => ok (.Continue a)

/-- Model of `<Option<T> as FromResidual<Option<Infallible>>>::from_residual` —
    the early-return arm of `?` on `Option`: a `none` residual yields `none`. -/
def core.option.Option.Insts.CoreOpsTry_traitFromResidualOptionInfallible.from_residual
    (T : Type) (_residual : Option core.convert.Infallible) :
    Result (Option T) :=
  ok none

end foldparse_codecs
