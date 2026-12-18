// SPDX-License-Identifier: BSD-3-Clause
//! The `_atom_site` → [`AtomArray`] bridge: the text analogue of
//! `foldparse-binarycif/src/atom_site.rs`. Given a parsed `_atom_site`
//! [`Category`], produce the *same* [`foldparse_model::AtomArray`] the binary path
//! does — the 16 AtomWorks-mandatory columns, dual `label_*`/`auth_*` ids, and the
//! AtomWorks-contract defaults for `.`/`?` values and for absent optional columns.
//!
//! Where binarycif decodes typed columns, mmCIF values are raw text, so the string
//! columns take the value text (`.`/`?` → the default) and the numeric columns parse
//! it: `.`/`?` → the default (for a coordinate, an error), and a coordinate, occupancy
//! or B that is not a finite number is an error, but for the NaNs below. String
//! fields are built as the dictionary-backed [`StringColumn`], exactly as on the binary
//! path.
//!
//! **NaN.** The token `nan` (any case) reads as [`f64::NAN`] in B on any atom, and in
//! `Cartn_x`, `_y` and `_z` on an unresolved atom, AtomWorks' mark for one it has no
//! position for: all three `nan` and an occupancy of 0. A `nan` occupancy, a `nan`
//! coordinate anywhere else, a signed `nan` and `inf` are errors ([`misplaced_nan`]).
//!
//! **Strictness, shared with the binary path.** An item the PDBx/mmCIF dictionary
//! marks mandatory (`MANDATORY_ITEMS`) must be present as a column; its rows may
//! still be `.`/`?`. A `label_seq_id` row that is neither an integer nor `.`/`?` is an
//! error, not an absent id.
//!
//! **Case.** `type_symbol` and `label_comp_id` are upper-cased (ASCII); every other
//! identity string is kept as written. `label_comp_id` is a `ucode` in the
//! dictionary, a case-insensitive code (CCD identifiers are written upper case), and
//! the element is upper-case by the AtomWorks contract; upper-casing both gives each
//! one spelling for every value that names the same thing.

use crate::dom::Category;
use crate::error::{MmcifError, Result};
use crate::lexer::Value;
use crate::limits::Limits;
use alloc::vec;
use alloc::vec::Vec;
use foldparse_model::{
    AtomArray, AtomArrayBuilder, Hierarchy, Model, ModelError, ModelSelector, RES_ID_NULL, Range,
    StringColumn, misplaced_nan, model_runs, select_model,
};

/// The `_atom_site` items the PDBx/mmCIF dictionary (`mmcif_pdbx_v50.dic`) marks
/// `_item.mandatory_code yes` and that the reader reads. Each must be present as a
/// column, or [`atom_array`] fails with [`MmcifError::MissingColumn`]. The
/// coordinates are `no` in the dictionary (fractional coordinates are the
/// alternative) but are required here as well.
const MANDATORY_ITEMS: [&str; 9] = [
    "id",
    "type_symbol",
    "label_atom_id",
    "label_alt_id",
    "label_comp_id",
    "label_asym_id",
    "label_entity_id",
    "label_seq_id",
    "auth_asym_id",
];

/// Read a parsed `_atom_site` [`Category`] of one model into a flat [`AtomArray`] (the
/// asymmetric unit; no assembly expansion).
///
/// **Ensembles are refused, not merged.** A category of more than one model is
/// [`MmcifError::MultipleModels`]: read one model with [`atom_array_model`], every model
/// with [`atom_array_models`], or every row with [`atom_array_rows`] and
/// [`model_column`]. With the column absent, or one number in it, the category is read
/// whole. This is [`atom_array_model`] with [`ModelSelector::Only`], without the number.
///
/// Required columns: the items the PDBx/mmCIF dictionary marks mandatory — `id`,
/// `type_symbol`, `label_atom_id`, `label_alt_id`, `label_comp_id`, `label_asym_id`,
/// `label_entity_id`, `label_seq_id`, `auth_asym_id`, whose rows may be `.`/`?` — and
/// `Cartn_x`/`_y`/`_z`. Every other column defaults when absent, per the AtomWorks
/// contract. `type_symbol` and `label_comp_id` are upper-cased. A `.`/`?` `occupancy` or
/// `B_iso_or_equiv` reads as its default (1.0, 0.0). A coordinate, occupancy or B must
/// be a finite number, which may carry a standard uncertainty (`1.5(2)` reads 1.5), with
/// two exceptions: a `nan` B reads as NaN on any atom, and an unresolved atom, all three
/// coordinates `nan` and an occupancy of 0, reads with NaN coordinates. A quoted `'.'` is
/// text, not a null. Range is not checked: an occupancy of 2 or a negative B reads as
/// written.
///
/// # Errors
/// [`MmcifError::MultipleModels`] for an ensemble, and the errors of
/// [`atom_array_model`].
pub fn atom_array(atoms: &Category<'_>) -> Result<AtomArray> {
    atom_array_model(atoms, ModelSelector::Only).map(|model| model.atoms)
}

/// Read every row of a parsed `_atom_site` [`Category`] into one [`AtomArray`], every
/// model's rows in file order: the raw layer, which neither groups rows into models nor
/// refuses a file for how its models are numbered, for a caller that wants the whole
/// table (a fingerprint of the file, a row-by-row comparison). `pdbx_PDB_model_num` is
/// not read here; [`model_column`] reads it, one number per row, and
/// [`atom_array_models`] splits by it.
///
/// # Errors
/// [`MmcifError::MissingColumn`] for an absent mandatory item or coordinate column;
/// [`MmcifError::InvalidValue`] for a `label_seq_id` row that is not `.`, `?` or an
/// `i32` other than [`RES_ID_NULL`], for a `Cartn_x`/`_y`/`_z` row that is `.` or `?`,
/// for a coordinate, `occupancy` or `B_iso_or_equiv` row that is not a finite number or
/// `nan`, and for a `nan` in occupancy or in a coordinate of an atom that is not
/// unresolved ([`misplaced_nan`]); [`MmcifError::Model`] if a built column is invalid.
#[expect(
    clippy::large_stack_frames,
    reason = "builds an AtomArray from about twenty columns: the unoptimised frame holds each \
              column's header and Result once per call, no column data"
)]
pub fn atom_array_rows(atoms: &Category<'_>) -> Result<AtomArray> {
    if let Some(&column) = MANDATORY_ITEMS
        .iter()
        .find(|&&item| atoms.column_by_name(item).is_none())
    {
        return Err(MmcifError::MissingColumn { column });
    }
    let n = atoms.row_count();
    let (res_id, res_id_present) = res_id_columns(atoms, n)?;
    let [coord_x, coord_y, coord_z, occupancy, b_factor] = [
        numbers(atoms, "Cartn_x", n, None)?,
        numbers(atoms, "Cartn_y", n, None)?,
        numbers(atoms, "Cartn_z", n, None)?,
        numbers(atoms, "occupancy", n, Some(1.0))?,
        numbers(atoms, "B_iso_or_equiv", n, Some(0.0))?,
    ];
    if let Some((column, row)) = first_misplaced_nan([&coord_x, &coord_y, &coord_z], &occupancy) {
        return Err(MmcifError::InvalidValue { column, row });
    }
    let builder = AtomArrayBuilder {
        n,
        chain_id: strings(atoms, "label_asym_id", n, "")?,
        res_id,
        res_id_present,
        res_name: uppercased(&strings(atoms, "label_comp_id", n, "")?)?,
        atom_name: strings(atoms, "label_atom_id", n, "")?,
        element: uppercased(&strings(atoms, "type_symbol", n, "")?)?,
        hetero: hetero_flags(atoms, n),
        coord_x,
        coord_y,
        coord_z,
        b_factor,
        occupancy,
        charge: charges(atoms, n),
        label_entity_id: strings(atoms, "label_entity_id", n, "")?,
        auth_seq_id: strings(atoms, "auth_seq_id", n, "")?,
        atom_id: strings(atoms, "id", n, "")?,
        ins_code: strings(atoms, "pdbx_PDB_ins_code", n, "")?,
        alt_id: strings(atoms, "label_alt_id", n, "")?,
        auth_asym_id: strings(atoms, "auth_asym_id", n, "")?,
        hierarchy: Hierarchy::default(),
    };
    builder.build().map_err(MmcifError::Model)
}

/// The most models [`atom_array_models`] returns, by default.
pub const MAX_MODELS: usize = 10_000;

const MODEL_NUM: &str = "pdbx_PDB_model_num";

/// [`atom_array_models_with_limits`] with the default [`Limits`].
///
/// # Errors
/// As [`atom_array_models_with_limits`].
pub fn atom_array_models(atoms: &Category<'_>) -> Result<Vec<Model>> {
    atom_array_models_with_limits(atoms, Limits::default())
}

/// Read a parsed `_atom_site` [`Category`] into its models, in file order, each with its
/// number and its rows in file order.
///
/// A model is a maximal run of rows that share one `pdbx_PDB_model_num`. A number that
/// comes back after another model's rows is refused
/// ([`ModelError::NonContiguousModel`]), since the file does not say whether those rows
/// are one model or two; [`atom_array_rows`] and [`model_column`] still read every row.
/// With the column absent, or no rows, the result is one model numbered 1, with
/// [`Model::number_assumed`] set. One model is returned as [`atom_array_rows`] built it,
/// without a copy.
///
/// # Errors
/// The errors of [`atom_array_rows`] and [`model_column`]; [`MmcifError::Model`] with
/// [`ModelError::NonContiguousModel`] for a number that comes back;
/// [`MmcifError::TooManyModels`] for more than `limits.max_models` models.
#[expect(
    clippy::large_stack_frames,
    reason = "moves AtomArray values, about 1 KB of column headers each, no column data"
)]
pub fn atom_array_models_with_limits(atoms: &Category<'_>, limits: Limits) -> Result<Vec<Model>> {
    let Runs { runs, assumed } = runs(atoms, limits)?;
    let flat = atom_array_rows(atoms)?;
    if let [(number, _)] = runs.as_slice() {
        return Ok(vec![Model::new(*number, assumed, flat)]);
    }
    runs.iter()
        .map(|&(number, rows)| {
            let atoms = flat.select_range(rows).map_err(MmcifError::Model)?;
            Ok(Model::new(number, false, atoms))
        })
        .collect()
}

/// [`atom_array_model_with_limits`] with the default [`Limits`].
///
/// # Errors
/// As [`atom_array_model_with_limits`].
pub fn atom_array_model(atoms: &Category<'_>, selector: ModelSelector) -> Result<Model> {
    atom_array_model_with_limits(atoms, selector, Limits::default())
}

/// Read one model of a parsed `_atom_site` [`Category`], as [`atom_array_models`] would
/// return it, with its number. The other models are never built, so the peak is the
/// whole array and this model, not every model at once.
///
/// The file's models are grouped as [`atom_array_models`] groups them, reading every
/// row's number whatever `selector` names, so a numbering that one refuses, this refuses
/// for every selector. A selector that names no model is [`MmcifError::ModelNotFound`]
/// before any other row is read; otherwise every row is read, as [`atom_array_rows`]
/// reads it. [`ModelSelector::Only`] refuses an ensemble ([`MmcifError::MultipleModels`]);
/// [`ModelSelector::Number`] is checked against the file's numbers even when it holds one
/// model.
///
/// # Errors
/// [`MmcifError::MultipleModels`] for an ensemble read with [`ModelSelector::Only`];
/// [`MmcifError::ModelNotFound`] if no model is the one `selector` names; and the errors
/// of [`atom_array_models_with_limits`].
#[expect(
    clippy::large_stack_frames,
    reason = "holds the whole array, the model selected from it and their Results: column \
              headers only, no column data"
)]
pub fn atom_array_model_with_limits(
    atoms: &Category<'_>,
    selector: ModelSelector,
    limits: Limits,
) -> Result<Model> {
    let Runs { runs, assumed } = runs(atoms, limits)?;
    let numbers = || runs.iter().map(|&(number, _)| number);
    if selector == ModelSelector::Only && runs.len() > 1 {
        return Err(MmcifError::MultipleModels { models: runs.len() });
    }
    let Some(&(number, rows)) = select_model(numbers(), selector).and_then(|i| runs.get(i)) else {
        return Err(MmcifError::ModelNotFound {
            selector,
            present: numbers().collect(),
        });
    };
    let flat = atom_array_rows(atoms)?;
    let atoms = if runs.len() == 1 {
        flat
    } else {
        flat.select_range(rows).map_err(MmcifError::Model)?
    };
    Ok(Model::new(number, assumed, atoms))
}

/// A category's models: each number and its rows, and whether the number is assumed.
struct Runs {
    runs: Vec<(i32, Range)>,
    assumed: bool,
}

/// The models of `atoms` by [`model_runs`]: one model numbered 1, assumed, with the
/// column absent or no rows. That one model counts against `max_models` too.
fn runs(atoms: &Category<'_>, limits: Limits) -> Result<Runs> {
    let n = atoms.row_count();
    let column = model_column(atoms)?;
    if let Some(nums) = column.as_ref().filter(|nums| nums.len() != n) {
        return Err(MmcifError::Model(ModelError::column_length_mismatch(
            MODEL_NUM,
            n,
            nums.len(),
        )));
    }
    let nums = match column {
        Some(nums) if n > 0 => nums,
        _ if limits.max_models == 0 => return Err(MmcifError::TooManyModels { max: 0 }),
        _ => {
            return Ok(Runs {
                runs: vec![(1, Range { start: 0, len: n })],
                assumed: true,
            });
        }
    };
    let runs = model_runs(&nums, limits.max_models).map_err(|e| match e {
        ModelError::TooManyModels { max, .. } => MmcifError::TooManyModels { max },
        e => MmcifError::Model(e),
    })?;
    Ok(Runs {
        runs,
        assumed: false,
    })
}

/// The `pdbx_PDB_model_num` of each row of a parsed `_atom_site` [`Category`], in file
/// order, or `None` with the column absent: the raw layer's model numbers, beside
/// [`atom_array_rows`]. Nothing is grouped and no order of the numbers is refused, so a
/// file [`atom_array_models`] refuses for a number that comes back is read here.
///
/// # Errors
/// [`MmcifError::InvalidValue`] for a row that is `.`, `?` or not an `i32`.
pub fn model_column(atoms: &Category<'_>) -> Result<Option<Vec<i32>>> {
    let Some(column) = atoms.column_by_name(MODEL_NUM) else {
        return Ok(None);
    };
    column
        .values()
        .iter()
        .enumerate()
        .map(|(row, &value)| {
            text(value)
                .and_then(|s| s.trim_ascii().parse::<i32>().ok())
                .ok_or(MmcifError::InvalidValue {
                    column: MODEL_NUM,
                    row,
                })
        })
        .collect::<Result<Vec<i32>>>()
        .map(Some)
}

/// A value's text, or `None` for `.` (inapplicable) / `?` (unknown).
fn text(value: Value<'_>) -> Option<&str> {
    match value {
        Value::Bare(s) | Value::Quoted(s) | Value::Text(s) => Some(s),
        Value::Inapplicable | Value::Unknown => None,
    }
}

/// A string identity column: present values take their text; `.`/`?`/absent take
/// `default`. Built as the dictionary-backed [`StringColumn`].
fn strings(atoms: &Category<'_>, item: &str, n: usize, default: &str) -> Result<StringColumn> {
    match atoms.column_by_name(item) {
        Some(column) => {
            StringColumn::from_str_iter(column.values().iter().map(|&v| text(v).unwrap_or(default)))
        }
        None => StringColumn::from_str_iter(core::iter::repeat_n(default, n)),
    }
    .map_err(MmcifError::Model)
}

/// A coordinate, occupancy or B column parsed to `f64`. A `.`/`?` cell, or every row of
/// an absent column, is `default`; with no default, a coordinate's, it is an error. A
/// present cell is a finite number, or the token `nan`, stored as [`f64::NAN`]; anything
/// else is an error. [`first_misplaced_nan`] then checks where each NaN is.
fn numbers(
    atoms: &Category<'_>,
    column: &'static str,
    n: usize,
    default: Option<f64>,
) -> Result<Vec<f64>> {
    let Some(cells) = atoms.column_by_name(column) else {
        return default
            .map(|d| vec![d; n])
            .ok_or(MmcifError::MissingColumn { column });
    };
    cells
        .values()
        .iter()
        .enumerate()
        .map(|(row, &value)| {
            let read = match text(value) {
                None => default,
                Some(s) => match number(s) {
                    Number::Finite(v) => Some(v),
                    Number::Nan => Some(f64::NAN),
                    Number::Invalid => None,
                },
            };
            read.ok_or(MmcifError::InvalidValue { column, row })
        })
        .collect()
}

/// What a present numeric cell holds.
enum Number {
    /// A finite number.
    Finite(f64),
    /// The token `nan`, any case.
    Nan,
    /// Anything else, including `inf` and a signed `nan`.
    Invalid,
}

/// Read a present numeric cell. A CIF 1.1 number may carry a standard uncertainty,
/// `1.234(5)`: the value is read and the uncertainty dropped. The BinaryCIF reader
/// reads a number written as a string by the same rule.
fn number(s: &str) -> Number {
    let s = s.trim_ascii();
    if s.eq_ignore_ascii_case("nan") {
        return Number::Nan;
    }
    // `f64::from_str` also takes `inf`, `infinity` and a signed `nan`; none is finite.
    match without_uncertainty(s).parse::<f64>() {
        Ok(v) if v.is_finite() => Number::Finite(v),
        _ => Number::Invalid,
    }
}

/// `s` without a trailing standard uncertainty: one or more digits in parentheses.
fn without_uncertainty(s: &str) -> &str {
    match s.strip_suffix(')').and_then(|rest| rest.rsplit_once('(')) {
        Some((value, su)) if !su.is_empty() && su.bytes().all(|b| b.is_ascii_digit()) => value,
        _ => s,
    }
}

/// The first NaN [`misplaced_nan`] does not allow, as `(column, row)`: one in occupancy,
/// or in a coordinate of an atom that is not unresolved. A NaN B is allowed on any atom.
fn first_misplaced_nan(coords: [&[f64]; 3], occupancy: &[f64]) -> Option<(&'static str, usize)> {
    const COLUMNS: [&str; 4] = ["Cartn_x", "Cartn_y", "Cartn_z", "occupancy"];
    let [x, y, z] = coords;
    let rows = x.iter().zip(y).zip(z).zip(occupancy);
    rows.enumerate().find_map(|(row, (((&x, &y), &z), &occ))| {
        misplaced_nan([x, y, z], occ).and_then(|field| COLUMNS.get(field).map(|&c| (c, row)))
    })
}

/// `pdbx_formal_charge`: a `.`/`?` cell, a cell that is not a finite number, or an
/// absent column reads 0.
fn charges(atoms: &Category<'_>, n: usize) -> Vec<f64> {
    match atoms.column_by_name("pdbx_formal_charge") {
        Some(column) => column
            .values()
            .iter()
            .map(|&v| match text(v).map(number) {
                Some(Number::Finite(c)) => c,
                _ => 0.0,
            })
            .collect(),
        None => vec![0.0; n],
    }
}

/// `label_seq_id` → (`res_id`, `res_id_present`): `.`/`?` become
/// `(RES_ID_NULL, false)`; any other value must parse as an `i32` other than
/// [`RES_ID_NULL`] (which the model reserves for absence).
///
/// # Errors
/// [`MmcifError::MissingColumn`] if the column is absent (the caller checks first);
/// [`MmcifError::InvalidValue`] at the first row that is neither `.`/`?` nor such an
/// integer.
fn res_id_columns(atoms: &Category<'_>, n: usize) -> Result<(Vec<i32>, Vec<bool>)> {
    let column = atoms
        .column_by_name("label_seq_id")
        .ok_or(MmcifError::MissingColumn {
            column: "label_seq_id",
        })?;
    let mut ids = Vec::with_capacity(n);
    let mut present = Vec::with_capacity(n);
    for (row, &value) in column.values().iter().enumerate() {
        let Some(s) = text(value) else {
            ids.push(RES_ID_NULL);
            present.push(false);
            continue;
        };
        match s.trim_ascii().parse::<i32>() {
            Ok(id) if id != RES_ID_NULL => {
                ids.push(id);
                present.push(true);
            }
            _ => {
                return Err(MmcifError::InvalidValue {
                    column: "label_seq_id",
                    row,
                });
            }
        }
    }
    Ok((ids, present))
}

/// `group_PDB` → the `HETATM` flag; absent (default `ATOM`) is all-false.
fn hetero_flags(atoms: &Category<'_>, n: usize) -> Vec<bool> {
    match atoms.column_by_name("group_PDB") {
        Some(column) => column
            .values()
            .iter()
            .map(|&v| text(v) == Some("HETATM"))
            .collect(),
        None => vec![false; n],
    }
}

/// Upper-case a column (ASCII, so `make_ascii_uppercase` is correct and locale-free).
/// Re-dedups after upper-casing. Used for `type_symbol` and `label_comp_id`.
fn uppercased(symbols: &StringColumn) -> Result<StringColumn> {
    StringColumn::from_str_iter_ascii_uppercase(symbols.iter()).map_err(MmcifError::Model)
}
