// SPDX-License-Identifier: BSD-3-Clause
//! The bytes→assembly bridge: generate a biological assembly from a data block by
//! reading `_pdbx_struct_oper_list` (the operator matrices), `_pdbx_struct_assembly_gen`
//! (the generation rows), and `_atom_site` (the asymmetric unit),
//! then expanding the atoms under a bounded cap. The pure transform
//! algebra and the operator-expression grammar live in `foldparse-model`; this layer
//! only decodes columns and looks operators up, exactly like the `_atom_site` bridge
//! in [`crate::atom_site`].

use crate::atom_site::atom_array_model;
use crate::budget::printed_len;
use crate::error::{BinarycifError, Result};
use crate::limits::Limits;
use crate::mask::CifValueColumn;
use crate::view::{Category, Column, DataBlock, RowCount};
use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Display, Write as _};
use foldparse_model::{
    AssemblyGen, AtomArray, CifValue, Model, ModelError, ModelSelector, Transform,
    assembly_chain_id_bytes, build_assembly, parse_oper_expression_with_limit,
};

/// The most atoms [`assembly`] generates by default: 2^26, as many as
/// [`RowCount::MAX`]. The model's `build_assembly` enforces the limit before any
/// allocation.
pub const MAX_ASSEMBLY_ATOMS: usize = RowCount::MAX;

/// Minimum bytes a `_pdbx_struct_oper_list` row occupies: nine matrix `f64` + three
/// vector `f64` (96) + an empty `String` for `id` (24). A *lower* bound, as with
/// [`crate::atom_site`]'s — the real figure is higher once string contents count.
const OPER_BYTES_PER_ROW: usize = 120;

/// The bytes a `_pdbx_struct_assembly_gen` row is charged before a column is decoded,
/// as if every row were of the requested assembly: the `String` of its expression, the
/// `Vec` of its ids and one id (24 each).
const GEN_BYTES_PER_ROW: usize = 72;

/// Generate biological assembly `assembly_id` from `block`, up to the file's
/// `max_assembly_atoms` ([`Limits`]; by default [`MAX_ASSEMBLY_ATOMS`]).
///
/// [`assembly_from`] over model `model` of `_atom_site`, from [`atom_array_model`],
/// returned as a [`Model`] with that model's number. [`ModelSelector::Only`] refuses an
/// ensemble.
///
/// # Errors
/// [`BinarycifError::CategoryNotFound`] if `_atom_site` is absent;
/// [`BinarycifError::MultipleModels`] for an ensemble read with
/// [`ModelSelector::Only`]; [`BinarycifError::ModelNotFound`] and the other errors of
/// [`atom_array_model`]; or those of [`assembly_from`].
#[expect(
    clippy::large_stack_frames,
    reason = "moves the selected model, the assembly and their Results: column headers only, \
              no column data"
)]
pub fn assembly(block: DataBlock<'_>, assembly_id: &str, model: ModelSelector) -> Result<Model> {
    let asym = atom_array_model(block.category_by_name("_atom_site")?, model)?;
    let atoms = assembly_from(block, &asym.atoms, assembly_id)?;
    Ok(Model::new(asym.number, asym.number_assumed, atoms))
}

/// Generate biological assembly `assembly_id` of `block` from the asymmetric unit
/// `asym`, refusing more atoms than the file's `max_assembly_atoms` ([`Limits`]).
/// `asym` is usually one model of the block's `_atom_site`, from [`atom_array_model`].
///
/// Reads the operator matrices (`_pdbx_struct_oper_list`) and the generation rows
/// (`_pdbx_struct_assembly_gen`); for every generation matching `assembly_id`,
/// replicates the listed chains of `asym` once per `oper_expression` operator sequence.
///
/// Expansion holds about 100 bytes per generated atom, so the default limit allows
/// about 7 GB. The chain ids it makes (one per chain per copy) and the text it reads
/// from the two categories are charged to the decode budget before they are made.
///
/// # Errors
/// [`BinarycifError::AssemblyNotFound`] if no generation names `assembly_id`;
/// [`BinarycifError::OperNotFound`] if an `oper_expression` names an operator id
/// absent from `_pdbx_struct_oper_list`; for that category, [`BinarycifError::MissingColumn`]
/// (`id` or a matrix/vector column absent), [`BinarycifError::InvalidValue`] (a matrix or
/// vector cell masked, unparseable or not finite) or [`BinarycifError::DuplicateOperator`]; [`BinarycifError::Model`] for a malformed
/// `oper_expression` or an expansion over the limit;
/// [`BinarycifError::DecodedSizeTooLarge`] if the operator ids, the requested
/// generations' text and ids, or the generated chain ids would pass the decode budget;
/// or a column-decode error.
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "moves AtomArray values, about 1 KB of column headers each, no column data; \
                  under the threshold on the 32-bit no_std target"
    )
)]
pub fn assembly_from(
    block: DataBlock<'_>,
    asym: &AtomArray,
    assembly_id: &str,
) -> Result<AtomArray> {
    let limits = block.limits();
    let max_oper_sequences = limits.max_oper_sequences;
    let opers = read_oper_list(block)?;
    let gens = read_assembly_gen(block, assembly_id)?;

    // Parse every generation of the assembly first: the operator ids they hold
    // together are bounded like one expression's.
    let mut exprs = Vec::new();
    let mut held: usize = 0;
    for row in gens {
        let expr = parse_oper_expression_with_limit(&row.oper_expression, max_oper_sequences)?;
        held = held
            .checked_add(expr.groups().iter().map(Vec::len).sum())
            .filter(|&h| h <= max_oper_sequences)
            .ok_or(ModelError::assembly_too_large(
                max_oper_sequences.saturating_add(1),
                max_oper_sequences,
                "max_oper_sequences",
            ))?;
        exprs.push((expr, row.asym_ids));
    }
    if exprs.is_empty() {
        return Err(BinarycifError::AssemblyNotFound);
    }
    let mut out_gens: Vec<AssemblyGen> = Vec::with_capacity(exprs.len());
    for (expr, asym_ids) in exprs {
        let operators = expr
            .groups()
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|id| opers.get(id).copied().ok_or(BinarycifError::OperNotFound))
                    .collect::<Result<Vec<Transform>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        out_gens.push(AssemblyGen::with_limit(
            operators,
            asym_ids,
            max_oper_sequences,
        )?);
    }
    // The model names its argument; the limit in force is the file's field.
    let named = |e: ModelError| match e {
        ModelError::AssemblyTooLarge {
            count,
            cap,
            limit: "max_atoms",
            ..
        } => BinarycifError::Model(ModelError::assembly_too_large(
            count,
            cap,
            "max_assembly_atoms",
        )),
        e => BinarycifError::from(e),
    };
    let within = limits.max_assembly_atoms;
    // The atom limit does not bound the chain ids: one atom with a long id makes a
    // copy of the id for each copy of the atom.
    let ids = assembly_chain_id_bytes(asym, &out_gens, within).map_err(named)?;
    limits.budget_check_projected(asym.len(), ids, block.input_len())?;
    build_assembly(asym, &out_gens, within).map_err(named)
}

/// Read `_pdbx_struct_oper_list` into an `id → Transform` map. An absent category
/// yields an empty map (the caller fails later with [`BinarycifError::OperNotFound`]
/// if an expression actually references an operator).
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "holds the twelve operator columns' headers and their Results once per call, no \
                  column data; under the threshold on the 32-bit no_std target"
    )
)]
fn read_oper_list(block: DataBlock<'_>) -> Result<BTreeMap<String, Transform>> {
    let cat = match block.category_by_name("_pdbx_struct_oper_list") {
        Ok(c) => c,
        Err(BinarycifError::CategoryNotFound) => return Ok(BTreeMap::new()),
        Err(e) => return Err(e),
    };
    // Cap the raw wire `rowCount` and bound the projected bytes, as the `_atom_site`
    // bridge does.
    let n = cat.row_count().checked()?;
    cat.limits()
        .budget_check(n, cat.input_len(), OPER_BYTES_PER_ROW)?;
    let ids = cells_to_strings(require(cat, "id")?.decode_cells()?, cat.limits())?;
    let [m11, m12, m13, m21, m22, m23, m31, m32, m33] = read_matrix(cat)?;
    let [v1, v2, v3] = read_vector(cat)?;
    let mut map = BTreeMap::new();
    for (i, id) in ids.into_iter().enumerate() {
        let xf = Transform {
            rot: [
                [at(&m11, i), at(&m12, i), at(&m13, i)],
                [at(&m21, i), at(&m22, i), at(&m23, i)],
                [at(&m31, i), at(&m32, i), at(&m33, i)],
            ],
            trans: [at(&v1, i), at(&v2, i), at(&v3, i)],
        };
        if map.insert(id, xf).is_some() {
            return Err(BinarycifError::DuplicateOperator);
        }
    }
    Ok(map)
}

/// The nine `matrix[i][j]` columns of `_pdbx_struct_oper_list`, row-major.
fn read_matrix(cat: Category<'_>) -> Result<[Vec<f64>; 9]> {
    Ok([
        read_f64(cat, "matrix[1][1]")?,
        read_f64(cat, "matrix[1][2]")?,
        read_f64(cat, "matrix[1][3]")?,
        read_f64(cat, "matrix[2][1]")?,
        read_f64(cat, "matrix[2][2]")?,
        read_f64(cat, "matrix[2][3]")?,
        read_f64(cat, "matrix[3][1]")?,
        read_f64(cat, "matrix[3][2]")?,
        read_f64(cat, "matrix[3][3]")?,
    ])
}

/// The three `vector[i]` columns of `_pdbx_struct_oper_list`.
fn read_vector(cat: Category<'_>) -> Result<[Vec<f64>; 3]> {
    Ok([
        read_f64(cat, "vector[1]")?,
        read_f64(cat, "vector[2]")?,
        read_f64(cat, "vector[3]")?,
    ])
}

/// One `_pdbx_struct_assembly_gen` row of the requested assembly.
struct GenRow {
    oper_expression: String,
    asym_ids: Vec<String>,
}

/// Read the rows of `_pdbx_struct_assembly_gen` whose `assembly_id` is `assembly_id`
/// (an absent category is an empty list — there is no assembly to build). A row of
/// another assembly is compared and left: nothing of it is copied or split.
///
/// # Errors
/// [`BinarycifError::DecodedSizeTooLarge`] if the requested rows' text and the ids
/// split from it would pass `max_decoded_bytes`: a long list on many rows multiplies,
/// and each id in it costs a `String`.
fn read_assembly_gen(block: DataBlock<'_>, assembly_id: &str) -> Result<Vec<GenRow>> {
    let cat = match block.category_by_name("_pdbx_struct_assembly_gen") {
        Ok(c) => c,
        Err(BinarycifError::CategoryNotFound) => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let n = cat.row_count().checked()?;
    // A row cap alone still permitted ~9.4 GB here; bound the projected bytes too.
    cat.limits()
        .budget_check(n, cat.input_len(), GEN_BYTES_PER_ROW)?;
    let ids = Texts::read(cat, "assembly_id")?;
    let exprs = Texts::read(cat, "oper_expression")?;
    let lists = Texts::read(cat, "asym_id_list")?;
    // Charge the requested rows before one is copied or split: the text read, and a
    // `String` for the expression and for each id.
    let mut wanted: Vec<usize> = Vec::new();
    let mut projected: usize = 0;
    for row in 0..n {
        if ids.get(row) != assembly_id {
            continue;
        }
        let list = lists.get(row);
        let strings = asym_ids(&list).count().saturating_add(1);
        projected = projected
            .saturating_add(exprs.get(row).len())
            .saturating_add(list.len())
            .saturating_add(strings.saturating_mul(size_of::<String>()));
        cat.limits().budget_check_bytes(n, projected)?;
        wanted.push(row);
    }
    Ok(wanted
        .into_iter()
        .map(|row| GenRow {
            oper_expression: exprs.get(row).into_owned(),
            asym_ids: asym_ids(&lists.get(row)).map(String::from).collect(),
        })
        .collect())
}

/// The trimmed, non-empty `label_asym_id`s of an `asym_id_list` (`"A,B,C"`).
fn asym_ids(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(str::trim).filter(|s| !s.is_empty())
}

/// A column read a row at a time as text, with no `String` per row: a string cell
/// lends its dictionary entry, and a number is printed when it is asked for.
enum Texts {
    /// No such column: every row is empty.
    Absent,
    Cells(CifValueColumn),
}

impl Texts {
    fn read(cat: Category<'_>, token: &str) -> Result<Self> {
        match cat.column_by_name(token) {
            Ok(col) => Ok(Self::Cells(col.decode_cells()?)),
            Err(BinarycifError::ColumnNotFound) => Ok(Self::Absent),
            Err(e) => Err(e),
        }
    }

    /// Row `row`'s text; a masked row is empty, as is a row past the column.
    fn get(&self, row: usize) -> Cow<'_, str> {
        let Self::Cells(cells) = self else {
            return Cow::Borrowed("");
        };
        match cells {
            CifValueColumn::Strings(v) => {
                Cow::Borrowed(v.get(row).and_then(CifValue::present).unwrap_or(""))
            }
            CifValueColumn::I8(v) => printed(v.get(row)),
            CifValueColumn::I16(v) => printed(v.get(row)),
            CifValueColumn::I32(v) => printed(v.get(row)),
            CifValueColumn::U8(v) => printed(v.get(row)),
            CifValueColumn::U16(v) => printed(v.get(row)),
            CifValueColumn::U32(v) => printed(v.get(row)),
            CifValueColumn::F32(v) => printed(v.get(row)),
            CifValueColumn::F64(v) => printed(v.get(row)),
        }
    }
}

/// A numeric cell as text; a masked or absent cell is empty.
fn printed<T: Display>(cell: Option<&CifValue<T>>) -> Cow<'static, str> {
    match cell.and_then(CifValue::as_present) {
        Some(x) => {
            let mut s = String::new();
            let _infallible: fmt::Result = write!(s, "{x}");
            Cow::Owned(s)
        }
        None => Cow::Borrowed(""),
    }
}

/// `slice.get(i)` as an `f64`, `0.0` on the unreachable out-of-bounds (indices
/// come from `enumerate` over a length-`n` column). Keeps the lint floor's
/// no-indexing rule without a panic path.
fn at(values: &[f64], i: usize) -> f64 {
    values.get(i).copied().unwrap_or(0.0)
}

/// Decode a required numeric column to `f64` (the operator matrices are full
/// precision). The column must be present and every cell a finite number.
///
/// # Errors
/// [`BinarycifError::MissingColumn`] if absent; [`BinarycifError::InvalidValue`] at the
/// first cell that is masked, unparseable or not finite.
fn read_f64(cat: Category<'_>, token: &'static str) -> Result<Vec<f64>> {
    let col = require(cat, token)?;
    // A masked or unparseable cell becomes NaN and fails the check with the rest.
    let values = cells_to_f64(col.decode_cells()?);
    match values.iter().position(|x| !x.is_finite()) {
        Some(row) => Err(BinarycifError::InvalidValue { column: token, row }),
        None => Ok(values),
    }
}

/// The column `token`, or [`BinarycifError::MissingColumn`] naming it.
fn require<'t>(cat: Category<'t>, token: &'static str) -> Result<Column<'t>> {
    match cat.column_by_name(token) {
        Err(BinarycifError::ColumnNotFound) => Err(BinarycifError::MissingColumn { column: token }),
        other => other,
    }
}

fn widen<T>(v: impl IntoIterator<Item = CifValue<T>>, f: impl Fn(T) -> f64) -> Vec<f64> {
    v.into_iter()
        .map(|c| c.present().map_or(f64::NAN, &f))
        .collect()
}

pub(crate) fn cells_to_f64(cells: CifValueColumn) -> Vec<f64> {
    match cells {
        CifValueColumn::I8(v) => widen(v, f64::from),
        CifValueColumn::I16(v) => widen(v, f64::from),
        CifValueColumn::I32(v) => widen(v, f64::from),
        CifValueColumn::U8(v) => widen(v, f64::from),
        CifValueColumn::U16(v) => widen(v, f64::from),
        CifValueColumn::U32(v) => widen(v, f64::from),
        CifValueColumn::F32(v) => widen(v, f64::from),
        CifValueColumn::F64(v) => widen(v, |x| x),
        CifValueColumn::Strings(v) => widen(
            v.map_present(|s| s.parse::<f64>().unwrap_or(f64::NAN)),
            |x| x,
        ),
    }
}

/// One owned string per cell (a number printed), masked cells empty.
///
/// # Errors
/// [`BinarycifError::DecodedSizeTooLarge`] if the strings would pass
/// `max_decoded_bytes`: a long dictionary entry repeated over many rows multiplies,
/// and a float prints to as many as some 330 bytes.
fn cells_to_strings(cells: CifValueColumn, limits: &Limits) -> Result<Vec<String>> {
    match cells {
        CifValueColumn::Strings(v) => {
            let projected = v.iter().fold(0usize, |acc, c| {
                acc.saturating_add(c.present().map_or(0, str::len))
                    .saturating_add(size_of::<String>())
            });
            limits.budget_check_bytes(v.len(), projected)?;
            Ok(v.iter()
                .map(|c| c.present().map(String::from).unwrap_or_default())
                .collect())
        }
        CifValueColumn::I8(v) => fmt_cells(&v, limits),
        CifValueColumn::I16(v) => fmt_cells(&v, limits),
        CifValueColumn::I32(v) => fmt_cells(&v, limits),
        CifValueColumn::U8(v) => fmt_cells(&v, limits),
        CifValueColumn::U16(v) => fmt_cells(&v, limits),
        CifValueColumn::U32(v) => fmt_cells(&v, limits),
        CifValueColumn::F32(v) => fmt_cells(&v, limits),
        CifValueColumn::F64(v) => fmt_cells(&v, limits),
    }
}

/// Numeric cells printed, charged like string cells before one is made.
fn fmt_cells<T: Display>(v: &[CifValue<T>], limits: &Limits) -> Result<Vec<String>> {
    let projected = v.iter().fold(0usize, |acc, c| {
        acc.saturating_add(c.as_present().map_or(0, printed_len))
            .saturating_add(size_of::<String>())
    });
    limits.budget_check_bytes(v.len(), projected)?;
    Ok(v.iter().map(|c| printed(Some(c)).into_owned()).collect())
}
