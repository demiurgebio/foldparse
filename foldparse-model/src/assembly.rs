// SPDX-License-Identifier: BSD-3-Clause
//! Biological-assembly primitives: the affine [`Transform`] and the
//! `pdbx_struct_assembly_gen.oper_expression` mini-language parser.
//!
//! These are the *pure, verification-critical* halves of assembly generation:
//! the transform algebra and the operator-expression grammar, with no dependency
//! on the container/codec layer. The bytes→assembly **bridge** (reading
//! `pdbx_struct_oper_list` / `pdbx_struct_assembly_gen` categories and folding the
//! per-copy [`Transform`]s onto an [`AtomArray`]) lives one crate up in
//! `foldparse-binarycif`, exactly like the `_atom_site` bridge.
//!
//! Two correctness points the prose gets wrong and the tests pin:
//! - **Composition order is `M_left · M_right`** — the right/inner group's operator
//!   is applied to the coordinate *first*, then the left/outer group's. Folding an
//!   operator sequence left-to-right with [`Transform::compose`] yields exactly
//!   this (`id · M_a · M_b = M_a · M_b`).
//! - **`oper_expression` is a Cartesian product of adjacent groups**, not a flat
//!   list: `(1,2)(3,4)` is 4 copies, `(1-60)(61-88)` is 60×28 = 1680 — a naive
//!   flat read silently drops copies. The product is bounded by [`MAX_OPER_SEQUENCES`].

use crate::error::{ModelError, Result};
use crate::{AtomArray, AtomArrayBuilder, Hierarchy, RES_ID_NULL, StringColumn};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

/// The default cap on the number of operator sequences a single `oper_expression`
/// may expand to (the product of its group sizes). A capsid is ~60–2130; a header
/// claiming a 10⁹-operator product is a memory bomb, so the product is computed
/// with `checked_mul` and rejected past the cap before any allocation.
/// [`parse_oper_expression_with_limit`] and [`AssemblyGen::with_limit`] take another.
pub const MAX_OPER_SEQUENCES: usize = 1 << 20;

/// A 3×4 affine transform: a 3×3 rotation/scale `rot` plus a 3-vector
/// translation `trans`, applied as `x' = rot · x + trans`. Held in `f64` (the
/// `pdbx_struct_oper_list` matrices are full precision); the transformed
/// coordinates stay `f64` in the model — bit-exact, no narrowing.
///
/// **Assembly translations are not wrapped to `[0, 1)`** — these are Cartesian
/// operators, not fractional symmetry, so the raw translation is kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Row-major 3×3 rotation/scale.
    pub rot: [[f64; 3]; 3],
    /// Translation 3-vector.
    pub trans: [f64; 3],
}

impl Transform {
    /// The identity transform (the seed for folding an operator sequence).
    pub const IDENTITY: Self = Self {
        rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        trans: [0.0, 0.0, 0.0],
    };

    /// Compose `self · inner`: the transform that applies `inner` first, then
    /// `self` (`(self · inner)(x) = self(inner(x))`). This is the operation that,
    /// folded left-to-right over an operator sequence from the seed
    /// [`Transform::IDENTITY`], realises the wwPDB `M_left · M_right` rule.
    #[must_use]
    pub fn compose(&self, inner: &Self) -> Self {
        let [[a00, a01, a02], [a10, a11, a12], [a20, a21, a22]] = self.rot;
        let [[b00, b01, b02], [b10, b11, b12], [b20, b21, b22]] = inner.rot;
        let [ix, iy, iz] = inner.trans;
        let [sx, sy, sz] = self.trans;
        Self {
            rot: [
                [
                    a00 * b00 + a01 * b10 + a02 * b20,
                    a00 * b01 + a01 * b11 + a02 * b21,
                    a00 * b02 + a01 * b12 + a02 * b22,
                ],
                [
                    a10 * b00 + a11 * b10 + a12 * b20,
                    a10 * b01 + a11 * b11 + a12 * b21,
                    a10 * b02 + a11 * b12 + a12 * b22,
                ],
                [
                    a20 * b00 + a21 * b10 + a22 * b20,
                    a20 * b01 + a21 * b11 + a22 * b21,
                    a20 * b02 + a21 * b12 + a22 * b22,
                ],
            ],
            trans: [
                a00 * ix + a01 * iy + a02 * iz + sx,
                a10 * ix + a11 * iy + a12 * iz + sy,
                a20 * ix + a21 * iy + a22 * iz + sz,
            ],
        }
    }

    /// Apply the transform to a coordinate: `rot · (x, y, z) + trans`.
    #[must_use]
    pub fn apply(&self, x: f64, y: f64, z: f64) -> (f64, f64, f64) {
        let [[a00, a01, a02], [a10, a11, a12], [a20, a21, a22]] = self.rot;
        let [tx, ty, tz] = self.trans;
        (
            a00 * x + a01 * y + a02 * z + tx,
            a10 * x + a11 * y + a12 * z + ty,
            a20 * x + a21 * y + a22 * z + tz,
        )
    }
}

/// The most groups an operator expression may have. Real ones have one or two;
/// expansion composes one transform per group for each copy.
const MAX_OPER_GROUPS: usize = 16;

/// A parsed `oper_expression`: its groups of operator ids, whose Cartesian product
/// (left group first) is the operator sequences it denotes. The product is counted,
/// not built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperExpression {
    groups: Vec<Vec<String>>,
    count: usize,
}

impl OperExpression {
    /// The groups, each its operator ids in order (ranges enumerated).
    #[must_use]
    pub fn groups(&self) -> &[Vec<String>] {
        &self.groups
    }

    /// The number of operator sequences: the product of the group sizes, at most
    /// the limit the expression was parsed under.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    /// The operator sequences one at a time, left group first and the last group
    /// varying fastest: `(1,2)(3,4)` gives `[1,3] [1,4] [2,3] [2,4]`.
    pub fn sequences(&self) -> impl Iterator<Item = Vec<&str>> + '_ {
        let lens: Vec<usize> = self.groups.iter().map(Vec::len).collect();
        let mut idx = alloc::vec![0usize; lens.len()];
        let mut more = self.count > 0;
        core::iter::from_fn(move || {
            if !more {
                return None;
            }
            let seq = self
                .groups
                .iter()
                .zip(&idx)
                .filter_map(|(g, &i)| g.get(i).map(String::as_str))
                .collect();
            more = advance(&mut idx, &lens).is_some();
            Some(seq)
        })
    }
}

/// Step `idx` to the next tuple of the Cartesian product of `lens`, the last
/// position fastest. Returns the leftmost position that changed, or `None` after
/// the last tuple (leaving `idx` all zero).
fn advance(idx: &mut [usize], lens: &[usize]) -> Option<usize> {
    for (j, (i, &len)) in idx.iter_mut().zip(lens).enumerate().rev() {
        let next = i.saturating_add(1);
        if next < len {
            *i = next;
            return Some(j);
        }
        *i = 0;
    }
    None
}

/// The product of `sizes`, or [`ModelError::AssemblyTooLarge`] past
/// `max_oper_sequences`.
fn sequence_count(
    mut sizes: impl Iterator<Item = usize>,
    max_oper_sequences: usize,
) -> Result<usize> {
    sizes.try_fold(1usize, |count, len| {
        count
            .checked_mul(len)
            .filter(|&c| c <= max_oper_sequences)
            .ok_or(ModelError::AssemblyTooLarge {
                count: max_oper_sequences.saturating_add(1),
                cap: max_oper_sequences,
                limit: "max_oper_sequences",
            })
    })
}

/// [`parse_oper_expression_with_limit`] at the default limit, [`MAX_OPER_SEQUENCES`].
///
/// # Errors
/// As [`parse_oper_expression_with_limit`].
pub fn parse_oper_expression(expr: &str) -> Result<OperExpression> {
    parse_oper_expression_with_limit(expr, MAX_OPER_SEQUENCES)
}

/// Parse a `pdbx_struct_assembly_gen.oper_expression` into its groups of operator
/// ids. The operator sequences it denotes are the Cartesian product of the groups,
/// each sequence folded with `M_left · M_right`.
///
/// Grammar (whitespace-insensitive between tokens):
/// - a sequence of one to 16 groups, each `( item , item , … )`;
/// - an *item* is either a single operator id (`5`, `P`) or an inclusive integer
///   range `a-b` (`1-60`), enumerated as decimal ids `a, a+1, …, b`;
/// - adjacent groups multiply: `(1,2)(3,4)` ⇒ `[1,3] [1,4] [2,3] [2,4]`.
/// - a bare un-parenthesised single id (`1`) is accepted as a one-group, one-item
///   expression.
///
/// # Errors
/// [`ModelError::EmptyOperExpression`] for an empty/blank expression,
/// [`ModelError::OperExpressionSyntax`] for unbalanced parens, an empty group, a
/// malformed range or a descending range, [`ModelError::TooManyOperGroups`] for more
/// than 16 groups, and [`ModelError::AssemblyTooLarge`] if the product of the group sizes, or the ids
/// in all groups, exceed `max_oper_sequences`.
pub fn parse_oper_expression_with_limit(
    expr: &str,
    max_oper_sequences: usize,
) -> Result<OperExpression> {
    let groups = parse_groups(expr, max_oper_sequences)?;
    if groups.is_empty() {
        return Err(ModelError::EmptyOperExpression);
    }
    let count = sequence_count(groups.iter().map(Vec::len), max_oper_sequences)?;
    Ok(OperExpression { groups, count })
}

/// Split an `oper_expression` into its groups of operator ids, ranges enumerated.
/// The ids held across all groups are capped at `max_oper_sequences`.
fn parse_groups(expr: &str, max_oper_sequences: usize) -> Result<Vec<Vec<String>>> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(ModelError::EmptyOperExpression);
    }
    let mut materialized: usize = 0;
    // A bare single token with no parentheses is a one-group expression.
    if !trimmed.contains('(') {
        if trimmed.contains(')') {
            return Err(ModelError::OperExpressionSyntax);
        }
        return Ok(alloc::vec![parse_group_body(
            trimmed,
            &mut materialized,
            max_oper_sequences
        )?]);
    }
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        // Each remaining token must open a group.
        let after_open = rest
            .strip_prefix('(')
            .ok_or(ModelError::OperExpressionSyntax)?;
        let (body, tail) = after_open
            .split_once(')')
            .ok_or(ModelError::OperExpressionSyntax)?;
        if groups.len() >= MAX_OPER_GROUPS {
            return Err(ModelError::TooManyOperGroups {
                max: MAX_OPER_GROUPS,
            });
        }
        groups.push(parse_group_body(
            body,
            &mut materialized,
            max_oper_sequences,
        )?);
        rest = tail;
    }
    Ok(groups)
}

/// Parse one group body (the text between a `(` and its `)`, or a bare token):
/// comma-separated items, each a single id or an inclusive integer range.
///
/// `materialized` is the running count of ids produced across every group so
/// far; each id (single or range element) is charged against `max_oper_sequences`
/// *before* it is allocated, so neither a giant range nor a long run of groups can
/// outrun the cap.
fn parse_group_body(
    body: &str,
    materialized: &mut usize,
    max_oper_sequences: usize,
) -> Result<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for raw in body.split(',') {
        let item = raw.trim();
        if item.is_empty() {
            return Err(ModelError::OperExpressionSyntax);
        }
        if let Some((lo, hi)) = item.split_once('-') {
            let lo: u32 = lo
                .trim()
                .parse()
                .map_err(|_not_u32| ModelError::OperExpressionSyntax)?;
            let hi: u32 = hi
                .trim()
                .parse()
                .map_err(|_not_u32| ModelError::OperExpressionSyntax)?;
            // `checked_sub` is `None` exactly when `hi < lo` (a descending,
            // malformed range). Charge the cross-group running total *before*
            // the loop so a giant range can't allocate before the cap fires.
            let span = hi.checked_sub(lo).ok_or(ModelError::OperExpressionSyntax)?;
            let count = usize::try_from(span)
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            *materialized = charge(*materialized, count, max_oper_sequences)?;
            for n in lo..=hi {
                let mut s = String::new();
                write_u32(&mut s, n);
                ids.push(s);
            }
        } else {
            *materialized = charge(*materialized, 1, max_oper_sequences)?;
            ids.push(String::from(item));
        }
    }
    if ids.is_empty() {
        return Err(ModelError::OperExpressionSyntax);
    }
    Ok(ids)
}

/// Add `count` ids to the cross-group running total, rejecting past
/// `max_oper_sequences`. Reports the (lower-bounded) cumulative count that
/// tripped the guard. `pub(crate)` so the boundary test pins the exact threshold
/// (a security control) rather than only exercising it far from the cap.
pub(crate) fn charge(
    materialized: usize,
    count: usize,
    max_oper_sequences: usize,
) -> Result<usize> {
    let total = materialized.saturating_add(count);
    if total > max_oper_sequences {
        return Err(ModelError::AssemblyTooLarge {
            count: total,
            cap: max_oper_sequences,
            limit: "max_oper_sequences",
        });
    }
    Ok(total)
}

/// Append the decimal form of `n` to `s` without `format!` (keeps the parser
/// `alloc`-only and the dependency surface zero).
fn write_u32(s: &mut String, n: u32) {
    use core::fmt::Write as _;
    let _infallible: core::fmt::Result = write!(s, "{n}");
}

/// Append the decimal form of `n` to `s` (the `usize` copy index in a new chain id).
fn write_usize(s: &mut String, n: usize) {
    use core::fmt::Write as _;
    let _infallible: core::fmt::Result = write!(s, "{n}");
}

/// One generation row of a biological assembly: the operator [`Transform`]s of each
/// `oper_expression` group, and the `label_asym_id` values (`asym_id_list`) it
/// replicates. Each copy is one operator sequence of the groups' Cartesian product,
/// folded `M_left · M_right`; the copies are composed during expansion, not stored.
#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyGen {
    operators: Vec<Vec<Transform>>,
    asym_ids: Vec<String>,
    copies: usize,
}

impl AssemblyGen {
    /// [`AssemblyGen::with_limit`] at the default limit, [`MAX_OPER_SEQUENCES`].
    ///
    /// # Errors
    /// As [`AssemblyGen::with_limit`].
    pub fn new(operators: Vec<Vec<Transform>>, asym_ids: Vec<String>) -> Result<Self> {
        Self::with_limit(operators, asym_ids, MAX_OPER_SEQUENCES)
    }

    /// A generation row from its operator groups (an expression's
    /// [`OperExpression::groups`] with each id looked up) and its asym ids.
    ///
    /// # Errors
    /// [`ModelError::EmptyOperExpression`] if `operators` or one of its groups is
    /// empty, [`ModelError::TooManyOperGroups`] for more than 16 groups, and
    /// [`ModelError::AssemblyTooLarge`] if the copies exceed `max_oper_sequences`.
    pub fn with_limit(
        operators: Vec<Vec<Transform>>,
        asym_ids: Vec<String>,
        max_oper_sequences: usize,
    ) -> Result<Self> {
        if operators.is_empty() || operators.iter().any(Vec::is_empty) {
            return Err(ModelError::EmptyOperExpression);
        }
        if operators.len() > MAX_OPER_GROUPS {
            return Err(ModelError::TooManyOperGroups {
                max: MAX_OPER_GROUPS,
            });
        }
        let copies = sequence_count(operators.iter().map(Vec::len), max_oper_sequences)?;
        Ok(Self {
            operators,
            asym_ids,
            copies,
        })
    }

    /// The operator transforms of each group.
    #[must_use]
    pub fn operators(&self) -> &[Vec<Transform>] {
        &self.operators
    }

    /// The `label_asym_id` values this generation replicates.
    #[must_use]
    pub fn asym_ids(&self) -> &[String] {
        &self.asym_ids
    }

    /// The number of copies: the product of the group sizes.
    #[must_use]
    pub fn copies(&self) -> usize {
        self.copies
    }

    /// Call `f` with each copy's composed transform, in Cartesian order (the last
    /// group fastest). Each is `IDENTITY · M_0 · M_1 · …` folded left to right, and
    /// a prefix shared with the copy before is not composed again. Stops at the first
    /// error `f` returns.
    fn try_for_each_copy(&self, mut f: impl FnMut(&Transform) -> Result<()>) -> Result<()> {
        let lens: Vec<usize> = self.operators.iter().map(Vec::len).collect();
        let mut idx = alloc::vec![0usize; lens.len()];
        let mut prefix: Vec<Transform> = Vec::with_capacity(lens.len());
        let mut changed = Some(0);
        while let Some(from) = changed {
            // Recompose from the first group whose operator changed.
            prefix.truncate(from);
            let mut acc = prefix.last().copied().unwrap_or(Transform::IDENTITY);
            for (group, &i) in self.operators.iter().zip(&idx).skip(from) {
                if let Some(op) = group.get(i) {
                    acc = acc.compose(op);
                }
                prefix.push(acc);
            }
            f(&acc)?;
            changed = advance(&mut idx, &lens);
        }
        Ok(())
    }
}

/// Expand an asymmetric unit into a biological assembly: for each generation, for
/// each copy, replicate every atom whose `chain_id` (`label_asym_id`) is in its
/// asym ids, transform its coordinates, and give the copy unique
/// `chain_id`/`auth_asym_id` values (`{orig}-{copy}`). The copy index is global
/// across generations, so chain ids never collide.
///
/// Generation is **bounded**: the total output atom count is computed (with
/// `checked_mul`/`checked_add`) and rejected past `max_atoms` before any copy is
/// composed or allocated.
///
/// The output's string columns share `asym`'s dictionaries, so a generated atom
/// holds about 100 bytes; the generated chain ids add one string per chain per copy
/// to each of the two chain columns.
///
/// # Errors
/// [`ModelError::AssemblyTooLarge`] if the generated atom count exceeds
/// `max_atoms` or overflows `usize`; [`ModelError::StringColumnTooLarge`] before
/// a generation whose chain ids would take a chain column past 4 GiB; a builder
/// [`ModelError`] cannot occur (every column is pushed in lockstep) but is
/// propagated rather than panicked.
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "the frame holds column headers, not columns, once per call; under the \
                  threshold on the 32-bit no_std target"
    )
)]
pub fn build_assembly(
    asym: &AtomArray,
    gens: &[AssemblyGen],
    max_atoms: usize,
) -> Result<AtomArray> {
    let by_chain = chain_rows(asym);
    let total = assembly_size(&by_chain, gens, max_atoms)?;

    let mut out = Acc::with_capacity(total);
    let mut copy: usize = 0;
    for agen in gens {
        copy = expand(&mut out, asym, &by_chain, agen, copy)?;
    }
    out.into_builder(asym, total)?.build()
}

/// The bytes of chain ids [`build_assembly`] makes room for, for `gens` over `asym`:
/// in each generation, for each copy, an `{id}-{copy}` string for every distinct
/// dictionary entry of `chain_id` and of `auth_asym_id` among the rows it places.
/// The atom limit does not bound them: one atom with a long id makes a copy of the id
/// for each copy of the atom. A caller with a byte budget checks this first.
///
/// # Errors
/// [`ModelError::AssemblyTooLarge`] as [`build_assembly`] returns it, checked first,
/// so the count costs no more than the expansion it precedes;
/// [`ModelError::StringColumnTooLarge`] for more distinct entries than a column holds.
pub fn assembly_chain_id_bytes(
    asym: &AtomArray,
    gens: &[AssemblyGen],
    max_atoms: usize,
) -> Result<usize> {
    let by_chain = chain_rows(asym);
    assembly_size(&by_chain, gens, max_atoms)?;
    let mut bytes: usize = 0;
    let mut copy: usize = 0;
    for agen in gens {
        let last = copy.saturating_add(agen.copies);
        let idxs = placed_rows(&by_chain, agen);
        if !idxs.is_empty() {
            for column in [asym.chain_id(), asym.auth_asym_id()] {
                let per_copy = Entries::of(column, &idxs)?.copy_bytes(column, last);
                bytes = bytes.saturating_add(per_copy.saturating_mul(agen.copies));
            }
        }
        copy = last;
    }
    Ok(bytes)
}

/// Atom indices per chain, built once so a generation visits only the chains it names.
/// A chain id is compared once for each dictionary entry that holds it, not once per
/// atom: an atom is put with its chain by number.
fn chain_rows(asym: &AtomArray) -> BTreeMap<&str, Vec<usize>> {
    let (chain_of, ids) = asym.chain_id().classes();
    let mut rows: Vec<Vec<usize>> = alloc::vec![Vec::new(); ids.len()];
    for (idx, &chain) in chain_of.iter().enumerate() {
        if let Some(of_chain) = usize::try_from(chain).ok().and_then(|c| rows.get_mut(c)) {
            of_chain.push(idx);
        }
    }
    ids.into_iter().zip(rows).collect()
}

/// The source rows `agen` replicates, in atom order.
fn placed_rows(by_chain: &BTreeMap<&str, Vec<usize>>, agen: &AssemblyGen) -> Vec<usize> {
    let set: BTreeSet<&str> = agen.asym_ids.iter().map(String::as_str).collect();
    let mut idxs: Vec<usize> = set
        .iter()
        .filter_map(|c| by_chain.get(c))
        .flatten()
        .copied()
        .collect();
    idxs.sort_unstable();
    idxs
}

/// Append the copies of `agen`, numbered from `copy + 1`, to `out`, and return the
/// last copy's number.
///
/// # Errors
/// [`ModelError::StringColumnTooLarge`] for chain ids past a column's offsets.
fn expand(
    out: &mut Acc,
    asym: &AtomArray,
    by_chain: &BTreeMap<&str, Vec<usize>>,
    agen: &AssemblyGen,
    mut copy: usize,
) -> Result<usize> {
    // Every index comes from `enumerate`, so the `.get`s of `push_copy` are in bounds.
    let idxs = placed_rows(by_chain, agen);
    if idxs.is_empty() {
        // Nothing to place; the copies still take their numbers.
        return Ok(copy.saturating_add(agen.copies));
    }
    let chains = Entries::of(asym.chain_id(), &idxs)?;
    let auths = Entries::of(asym.auth_asym_id(), &idxs)?;
    let last = copy.saturating_add(agen.copies);
    out.chain_id
        .reserve(&chains, asym.chain_id(), agen.copies, last)?;
    out.auth_asym_id
        .reserve(&auths, asym.auth_asym_id(), agen.copies, last)?;
    agen.try_for_each_copy(|xf| {
        copy = copy.saturating_add(1);
        out.chain_id.push_copy(&chains, asym.chain_id(), copy)?;
        out.auth_asym_id
            .push_copy(&auths, asym.auth_asym_id(), copy)?;
        for &idx in &idxs {
            push_copy(out, asym, idx, xf);
        }
        Ok(())
    })?;
    Ok(copy)
}

/// The atom count `gens` expand to over the chains in `by_chain`, computed before any
/// allocation.
///
/// # Errors
/// [`ModelError::AssemblyTooLarge`] past `max_atoms` or on overflow.
fn assembly_size(
    by_chain: &BTreeMap<&str, Vec<usize>>,
    gens: &[AssemblyGen],
    max_atoms: usize,
) -> Result<usize> {
    let too_large = || ModelError::AssemblyTooLarge {
        count: max_atoms.saturating_add(1),
        cap: max_atoms,
        limit: "max_atoms",
    };
    let mut total: usize = 0;
    for agen in gens {
        let set: BTreeSet<&str> = agen.asym_ids.iter().map(String::as_str).collect();
        let matching = set
            .iter()
            .filter_map(|c| by_chain.get(c))
            .fold(0usize, |n, v| n.saturating_add(v.len()));
        let sub = agen.copies.checked_mul(matching).ok_or_else(too_large)?;
        total = total
            .checked_add(sub)
            .filter(|&t| t <= max_atoms)
            .ok_or_else(too_large)?;
    }
    Ok(total)
}

/// The distinct dictionary entries of a source chain column over one generation's
/// rows, in first-seen order, and each row's position among them.
struct Entries {
    distinct: Vec<u32>,
    pos: Vec<u32>,
}

impl Entries {
    fn of(column: &StringColumn, rows: &[usize]) -> Result<Self> {
        let mut seen: BTreeMap<u32, u32> = BTreeMap::new();
        let mut distinct = Vec::new();
        let mut pos = Vec::with_capacity(rows.len());
        for &row in rows {
            let k = column.entry(row).unwrap_or(0);
            let p = if let Some(&p) = seen.get(&k) {
                p
            } else {
                let p = offset(distinct.len())?;
                distinct.push(k);
                seen.insert(k, p);
                p
            };
            pos.push(p);
        }
        Ok(Self { distinct, pos })
    }

    /// The bytes one copy's ids take, numbered at most `last`: each distinct entry
    /// of `source`, a `-` and the digits of `last`.
    fn copy_bytes(&self, source: &StringColumn, last: usize) -> usize {
        let suffix = decimal_digits(last).saturating_add(1);
        self.distinct.iter().fold(0usize, |n, &k| {
            n.saturating_add(source.entry_str(k).map_or(0, str::len))
                .saturating_add(suffix)
        })
    }
}

/// A generated chain-id column: per copy, one `{id}-{copy}` string for each distinct
/// source id, and the rows pointing at them. Built as [`StringColumn`] parts.
struct CopyIds {
    data: String,
    bounds: Vec<u32>,
    idx: Vec<u32>,
}

impl CopyIds {
    fn with_capacity(rows: usize) -> Self {
        Self {
            data: String::new(),
            bounds: alloc::vec![0, 0],
            idx: Vec::with_capacity(rows),
        }
    }

    /// Make room for `copies` copies of `ids`, numbered at most `last`.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of ids, before allocating.
    fn reserve(
        &mut self,
        ids: &Entries,
        source: &StringColumn,
        copies: usize,
        last: usize,
    ) -> Result<()> {
        let bytes = ids
            .copy_bytes(source, last)
            .checked_mul(copies)
            .filter(|&b| {
                self.data
                    .len()
                    .checked_add(b)
                    .is_some_and(|t| u32::try_from(t).is_ok())
            })
            .ok_or(ModelError::StringColumnTooLarge)?;
        self.data.reserve(bytes);
        self.bounds
            .reserve(ids.distinct.len().saturating_mul(copies));
        Ok(())
    }

    /// Append copy `copy` of `ids`: its strings, then a row for each source row.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past `u32` offsets or entries.
    fn push_copy(&mut self, ids: &Entries, source: &StringColumn, copy: usize) -> Result<()> {
        let base = offset(self.bounds.len().saturating_sub(1))?;
        for &k in &ids.distinct {
            self.data.push_str(source.entry_str(k).unwrap_or(""));
            self.data.push('-');
            write_usize(&mut self.data, copy);
            self.bounds.push(offset(self.data.len())?);
        }
        for &p in &ids.pos {
            self.idx.push(
                base.checked_add(p)
                    .ok_or(ModelError::StringColumnTooLarge)?,
            );
        }
        Ok(())
    }

    fn into_column(self) -> Result<StringColumn> {
        StringColumn::from_parts(self.data, self.bounds, self.idx)
    }
}

/// `n` as a `u32` offset or entry, or [`ModelError::StringColumnTooLarge`].
fn offset(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_too_wide| ModelError::StringColumnTooLarge)
}

/// The number of decimal digits of `n`.
fn decimal_digits(n: usize) -> usize {
    n.checked_ilog10()
        .and_then(|d| usize::try_from(d).ok())
        .map_or(1, |d| d.saturating_add(1))
}

/// A local column accumulator for assembly expansion. The string columns other than
/// the two chain ids hold dictionary entries of the source's columns, whose
/// dictionaries the output shares; the chain ids are generated per copy.
struct Acc {
    chain_id: CopyIds,
    auth_asym_id: CopyIds,
    res_id: Vec<i32>,
    res_id_present: Vec<bool>,
    res_name: Vec<u32>,
    atom_name: Vec<u32>,
    element: Vec<u32>,
    hetero: Vec<bool>,
    coord_x: Vec<f64>,
    coord_y: Vec<f64>,
    coord_z: Vec<f64>,
    b_factor: Vec<f64>,
    occupancy: Vec<f64>,
    charge: Vec<f64>,
    label_entity_id: Vec<u32>,
    auth_seq_id: Vec<u32>,
    atom_id: Vec<u32>,
    ins_code: Vec<u32>,
    alt_id: Vec<u32>,
}

impl Acc {
    /// An all-empty accumulator sized for `cap` output atoms.
    fn with_capacity(cap: usize) -> Self {
        Self {
            chain_id: CopyIds::with_capacity(cap),
            auth_asym_id: CopyIds::with_capacity(cap),
            res_id: Vec::with_capacity(cap),
            res_id_present: Vec::with_capacity(cap),
            res_name: Vec::with_capacity(cap),
            atom_name: Vec::with_capacity(cap),
            element: Vec::with_capacity(cap),
            hetero: Vec::with_capacity(cap),
            coord_x: Vec::with_capacity(cap),
            coord_y: Vec::with_capacity(cap),
            coord_z: Vec::with_capacity(cap),
            b_factor: Vec::with_capacity(cap),
            occupancy: Vec::with_capacity(cap),
            charge: Vec::with_capacity(cap),
            label_entity_id: Vec::with_capacity(cap),
            auth_seq_id: Vec::with_capacity(cap),
            atom_id: Vec::with_capacity(cap),
            ins_code: Vec::with_capacity(cap),
            alt_id: Vec::with_capacity(cap),
        }
    }

    /// Seal into a length-`n` builder whose shared string columns use `src`'s
    /// dictionaries.
    #[cfg_attr(
        target_pointer_width = "64",
        expect(
            clippy::large_stack_frames,
            reason = "the frame holds column headers, not columns, once per call; under the \
                      threshold on the 32-bit no_std target"
        )
    )]
    fn into_builder(self, src: &AtomArray, n: usize) -> Result<AtomArrayBuilder> {
        Ok(AtomArrayBuilder {
            n,
            chain_id: self.chain_id.into_column()?,
            res_id: self.res_id,
            res_id_present: self.res_id_present,
            res_name: src.res_name().with_entries(self.res_name)?,
            atom_name: src.atom_name().with_entries(self.atom_name)?,
            element: src.element().with_entries(self.element)?,
            hetero: self.hetero,
            coord_x: self.coord_x,
            coord_y: self.coord_y,
            coord_z: self.coord_z,
            b_factor: self.b_factor,
            occupancy: self.occupancy,
            charge: self.charge,
            label_entity_id: src.label_entity_id().with_entries(self.label_entity_id)?,
            auth_seq_id: src.auth_seq_id().with_entries(self.auth_seq_id)?,
            atom_id: src.atom_id().with_entries(self.atom_id)?,
            ins_code: src.ins_code().with_entries(self.ins_code)?,
            alt_id: src.alt_id().with_entries(self.alt_id)?,
            auth_asym_id: self.auth_asym_id.into_column()?,
            hierarchy: Hierarchy::default(),
        })
    }
}

/// Push one transformed copy of source atom `idx` into the accumulator, all but its
/// chain ids. Indices come from `enumerate` so every `.get(idx)` is `Some`; the
/// `unwrap_or*` fallbacks are unreachable but keep the function panic-free (the lint
/// floor forbids indexing and `unwrap`). `res_id`/`res_id_present` are copied
/// together, preserving the sentinel invariant the builder validates.
fn push_copy(out: &mut Acc, src: &AtomArray, idx: usize, xf: &Transform) {
    let sx = src.coord_x().get(idx).copied().unwrap_or(0.0);
    let sy = src.coord_y().get(idx).copied().unwrap_or(0.0);
    let sz = src.coord_z().get(idx).copied().unwrap_or(0.0);
    // Coordinates are already f64; the transform is f64, and the result stays f64 in
    // the model.
    let (nx, ny, nz) = xf.apply(sx, sy, sz);
    out.coord_x.push(nx);
    out.coord_y.push(ny);
    out.coord_z.push(nz);

    out.res_id
        .push(src.res_id().get(idx).copied().unwrap_or(RES_ID_NULL));
    out.res_id_present
        .push(src.res_id_present().get(idx).copied().unwrap_or(false));
    out.res_name.push(src.res_name().entry(idx).unwrap_or(0));
    out.atom_name.push(src.atom_name().entry(idx).unwrap_or(0));
    out.element.push(src.element().entry(idx).unwrap_or(0));
    out.hetero
        .push(src.hetero().get(idx).copied().unwrap_or(false));
    out.b_factor
        .push(src.b_factor().get(idx).copied().unwrap_or(0.0));
    out.occupancy
        .push(src.occupancy().get(idx).copied().unwrap_or(1.0));
    out.charge
        .push(src.charge().get(idx).copied().unwrap_or(0.0));
    out.label_entity_id
        .push(src.label_entity_id().entry(idx).unwrap_or(0));
    out.auth_seq_id
        .push(src.auth_seq_id().entry(idx).unwrap_or(0));
    out.atom_id.push(src.atom_id().entry(idx).unwrap_or(0));
    out.ins_code.push(src.ins_code().entry(idx).unwrap_or(0));
    out.alt_id.push(src.alt_id().entry(idx).unwrap_or(0));
}
