// SPDX-License-Identifier: BSD-3-Clause
//! The bytes→model bridge: read a decoded `_atom_site` category into the shared
//! [`AtomArray`]. This lives here (not in `foldparse-model`) because the model
//! sits below the codec/container layer and cannot see [`Category`]/`DataColumn`.
//!
//! Masks are flattened to the AtomWorks-contract defaults at exactly this seam:
//! `ins_code` `.`/`?` → `""`, `charge` absent/`.`/`?` → `0.0`, `B_iso_or_equiv`
//! → `0.0` and `occupancy` → `1.0` likewise; a masked coordinate is an error, and so
//! is a coordinate, occupancy or B that is not a finite number, but for two NaNs, read
//! as [`f64::NAN`]: a B on any atom, and the coordinates of an unresolved atom (all
//! three NaN and an occupancy of 0, as AtomWorks marks one). `label_seq_id` `.`/`?` (non-polymers)
//! becomes `RES_ID_NULL` with `res_id_present = false`. String identity columns
//! that decode as integers on the wire (e.g. `id`) are stringified.
//!
//! The rules shared with the mmCIF text reader: an item the PDBx/mmCIF dictionary
//! marks mandatory must be present as a column; a present `label_seq_id` that is
//! not an `i32` other than `RES_ID_NULL` is an error; and `type_symbol` and
//! `label_comp_id` are upper-cased (ASCII) while every other identity string is
//! kept as written.

use crate::DataColumn;
use crate::budget::printed_len;
use crate::error::{BinarycifError, Result};
use crate::mask::{CifValueColumn, Mask, per_entry};
use crate::view::Category;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Display;
use foldparse_model::{
    AtomArray, AtomArrayBuilder, CifValue, Hierarchy, Model, ModelError, ModelSelector, Presence,
    RES_ID_NULL, Range, StringColumn, misplaced_nan, model_runs, select_model,
};

/// Minimum bytes an `AtomArray` occupies per row: six `f64` columns (48) + `res_id`
/// (4) + two `bool` flags (2) + nine dictionary-encoded string columns whose index is
/// at least 4 bytes each (36). Deliberately a *lower* bound — the real figure is
/// higher once string dictionaries are counted.
const BYTES_PER_ROW: usize = 90;

/// The `_atom_site` items the PDBx/mmCIF dictionary (`mmcif_pdbx_v50.dic`) marks
/// `_item.mandatory_code yes` and that the reader reads; the same list as the
/// mmCIF text reader's.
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

/// Read an already-navigated `_atom_site` [`Category`] of one model into a flat
/// [`AtomArray`] (the asymmetric unit; no assembly expansion).
///
/// **Ensembles are refused, not merged.** A category of more than one model is
/// [`BinarycifError::MultipleModels`]: read one model with [`atom_array_model`], every
/// model with [`atom_array_models`], or every row with [`atom_array_rows`] and
/// [`model_column`]. With the column absent, or one number in it, the category is read
/// whole. This is [`atom_array_model`] with [`ModelSelector::Only`], without the number.
///
/// # Errors
/// [`BinarycifError::MultipleModels`] for an ensemble, and the errors of
/// [`atom_array_model`].
pub fn atom_array(atoms: Category<'_>) -> Result<AtomArray> {
    atom_array_model(atoms, ModelSelector::Only).map(|model| model.atoms)
}

/// Read every row of an already-navigated `_atom_site` [`Category`] into one
/// [`AtomArray`], every model's rows in file order: the raw layer, which neither groups
/// rows into models nor refuses a file for how its models are numbered, for a caller
/// that wants the whole table (a fingerprint of the file, a row-by-row comparison).
/// `pdbx_PDB_model_num` is not read here; [`model_column`] reads it, one number per row,
/// and [`atom_array_models`] splits by it.
///
/// Required columns: the items the PDBx/mmCIF dictionary marks mandatory — `id`,
/// `type_symbol`, `label_atom_id`, `label_alt_id`, `label_comp_id`, `label_asym_id`,
/// `label_entity_id`, `label_seq_id`, `auth_asym_id` — and `Cartn_x`/`_y`/`_z`. The
/// dictionary items' rows may be masked `.`/`?`; a coordinate cell may not. Every other
/// column defaults when absent, per the AtomWorks contract. `type_symbol` and
/// `label_comp_id` are upper-cased. A coordinate, occupancy or B must be a finite number,
/// with two exceptions: a NaN B reads as [`f64::NAN`] on any atom, and an unresolved atom
/// (all three coordinates NaN, occupancy 0) reads with [`f64::NAN`] coordinates. Range is
/// not checked.
///
/// # Errors
/// [`BinarycifError::MissingColumn`] for a missing mandatory item or coordinate
/// column, [`BinarycifError::DuplicateColumn`] if a column it reads is given twice,
/// [`BinarycifError::InvalidValue`] for a present `label_seq_id` that is not an
/// `i32` other than [`RES_ID_NULL`], for a masked coordinate cell, for a coordinate,
/// occupancy or B cell that is not a finite number or a NaN, and for a NaN in occupancy
/// or in a coordinate of an atom that is not unresolved ([`misplaced_nan`]),
/// [`BinarycifError::Codec`] /
/// [`BinarycifError::RowCountMismatch`] from a column decode,
/// [`BinarycifError::DecodedSizeTooLarge`] or [`BinarycifError::RowsPerByteTooHigh`] if
/// the declared `rowCount` would allocate past the decode budget or is implausible for
/// the input size, under the file's [`Limits`](crate::Limits), or
/// [`BinarycifError::Model`] if a built column is invalid.
#[expect(
    clippy::large_stack_frames,
    reason = "builds an AtomArray from about twenty columns: the unoptimised frame holds each \
              column's header and Result once per call, no column data"
)]
pub fn atom_array_rows(atoms: Category<'_>) -> Result<AtomArray> {
    // Reject before any vec![default; n] for an absent column; `checked` caps the
    // raw wire `rowCount` at `RowCount::MAX`.
    let n = atoms.row_count().checked()?;
    // ...but a row cap is not an allocation cap. Every ABSENT column is still
    // materialized as `vec![default; n]`, so the real cost is n x the per-row width
    // summed over ~19 columns. Bound the projected allocation directly.
    atoms
        .limits()
        .budget_check(n, atoms.input_len(), BYTES_PER_ROW)?;
    for column in MANDATORY_ITEMS {
        require(atoms, column)?;
    }
    let (res_id, res_id_present) = res_id_columns(atoms)?;
    let [coord_x, coord_y, coord_z, occupancy, b_factor] = [
        numbers(atoms, "Cartn_x", n, None)?,
        numbers(atoms, "Cartn_y", n, None)?,
        numbers(atoms, "Cartn_z", n, None)?,
        numbers(atoms, "occupancy", n, Some(1.0))?,
        numbers(atoms, "B_iso_or_equiv", n, Some(0.0))?,
    ];
    if let Some((column, row)) = first_misplaced_nan([&coord_x, &coord_y, &coord_z], &occupancy) {
        return Err(BinarycifError::InvalidValue { column, row });
    }
    // The bytes of float columns printed as strings, charged across the columns.
    let mut printed: usize = 0;
    let builder = AtomArrayBuilder {
        n,
        chain_id: strings(atoms, "label_asym_id", n, &mut printed)?,
        res_id,
        res_id_present,
        res_name: uppercased(&strings(atoms, "label_comp_id", n, &mut printed)?)?,
        atom_name: strings(atoms, "label_atom_id", n, &mut printed)?,
        element: uppercased(&strings(atoms, "type_symbol", n, &mut printed)?)?,
        hetero: hetero_flags(atoms, n, &mut printed)?,
        coord_x,
        coord_y,
        coord_z,
        b_factor,
        occupancy,
        charge: charges(atoms, n)?,
        label_entity_id: strings(atoms, "label_entity_id", n, &mut printed)?,
        auth_seq_id: strings(atoms, "auth_seq_id", n, &mut printed)?,
        atom_id: strings(atoms, "id", n, &mut printed)?,
        ins_code: strings(atoms, "pdbx_PDB_ins_code", n, &mut printed)?,
        alt_id: strings(atoms, "label_alt_id", n, &mut printed)?,
        auth_asym_id: strings(atoms, "auth_asym_id", n, &mut printed)?,
        hierarchy: Hierarchy::default(),
    };
    builder.build().map_err(BinarycifError::from)
}

/// The most models [`atom_array_models`] returns, by default.
pub const MAX_MODELS: usize = 10_000;

const MODEL_NUM: &str = "pdbx_PDB_model_num";

/// Read an already-navigated `_atom_site` [`Category`] into its models, in file order,
/// each with its number and its rows in file order.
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
/// The errors of [`atom_array_rows`] and [`model_column`];
/// [`BinarycifError::RowCountMismatch`] if `pdbx_PDB_model_num` has another length than
/// the category; [`BinarycifError::Model`] with [`ModelError::NonContiguousModel`] for a
/// number that comes back; [`BinarycifError::TooManyModels`] for more than the file's
/// `max_models` ([`Limits`](crate::Limits)); [`BinarycifError::DecodedSizeTooLarge`] if
/// the strings the models copy would pass the decode budget (each model holds its own
/// copy of the strings its rows use, so a long one on many models multiplies).
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "moves AtomArray values, about 1 KB of column headers each, no column data; \
                  under the threshold on the 32-bit no_std target"
    )
)]
pub fn atom_array_models(atoms: Category<'_>) -> Result<Vec<Model>> {
    let Runs { runs, assumed } = runs(atoms)?;
    let flat = atom_array_rows(atoms)?;
    if let [(number, _)] = runs.as_slice() {
        return Ok(vec![Model::new(*number, assumed, flat)]);
    }
    // Each model copies the dictionary entries its rows use, so an entry on many
    // models is copied once for each of them: charge the copies before making one.
    let ranges: Vec<Range> = runs.iter().map(|&(_, rows)| rows).collect();
    let copied = flat.range_string_bytes(&ranges);
    atoms
        .limits()
        .budget_check_projected(flat.len(), copied, atoms.input_len())?;
    runs.iter()
        .map(|&(number, rows)| Ok(Model::new(number, false, flat.select_range(rows)?)))
        .collect()
}

/// Read one model of an already-navigated `_atom_site` [`Category`], as
/// [`atom_array_models`] would return it, with its number. The other models are never
/// built, so the peak is the whole array and this model, not every model at once.
///
/// The file's models are grouped as [`atom_array_models`] groups them, reading every
/// row's number whatever `selector` names, so a numbering that one refuses, this refuses
/// for every selector. A selector that names no model is [`BinarycifError::ModelNotFound`]
/// before any other row is read; otherwise every row is read, as [`atom_array_rows`]
/// reads it. [`ModelSelector::Only`] refuses an ensemble
/// ([`BinarycifError::MultipleModels`]); [`ModelSelector::Number`] is checked against the
/// file's numbers even when it holds one model.
///
/// # Errors
/// [`BinarycifError::MultipleModels`] for an ensemble read with
/// [`ModelSelector::Only`]; [`BinarycifError::ModelNotFound`] if no model is the one
/// `selector` names; and the errors of [`atom_array_models`].
#[expect(
    clippy::large_stack_frames,
    reason = "holds the whole array, the model selected from it and their Results: column \
              headers only, no column data"
)]
pub fn atom_array_model(atoms: Category<'_>, selector: ModelSelector) -> Result<Model> {
    let Runs { runs, assumed } = runs(atoms)?;
    let numbers = || runs.iter().map(|&(number, _)| number);
    if selector == ModelSelector::Only && runs.len() > 1 {
        return Err(BinarycifError::MultipleModels { models: runs.len() });
    }
    let Some(&(number, rows)) = select_model(numbers(), selector).and_then(|i| runs.get(i)) else {
        return Err(BinarycifError::ModelNotFound {
            selector,
            present: numbers().collect(),
        });
    };
    let flat = atom_array_rows(atoms)?;
    let atoms = if runs.len() == 1 {
        flat
    } else {
        flat.select_range(rows)?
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
fn runs(atoms: Category<'_>) -> Result<Runs> {
    let n = atoms.row_count().checked()?;
    let max_models = atoms.limits().max_models;
    let column = model_column(atoms)?;
    if let Some(nums) = column.as_ref().filter(|nums| nums.len() != n) {
        return Err(BinarycifError::RowCountMismatch {
            expected: n,
            actual: nums.len(),
        });
    }
    let nums = match column {
        Some(nums) if n > 0 => nums,
        _ if max_models == 0 => return Err(BinarycifError::TooManyModels { max: 0 }),
        _ => {
            return Ok(Runs {
                runs: vec![(1, Range { start: 0, len: n })],
                assumed: true,
            });
        }
    };
    let runs = model_runs(&nums, max_models).map_err(|e| match e {
        ModelError::TooManyModels { max, .. } => BinarycifError::TooManyModels { max },
        e => BinarycifError::Model(e),
    })?;
    Ok(Runs {
        runs,
        assumed: false,
    })
}

/// The `pdbx_PDB_model_num` of each row of an already-navigated `_atom_site`
/// [`Category`], in file order, or `None` with the column absent: the raw layer's model
/// numbers, beside [`atom_array_rows`]. Nothing is grouped and no order of the numbers is
/// refused, so a file [`atom_array_models`] refuses for a number that comes back is read
/// here.
///
/// # Errors
/// [`BinarycifError::DuplicateColumn`] if the column is given twice;
/// [`BinarycifError::InvalidValue`] for a row that is masked or not an `i32`; and the
/// errors of a column decode ([`Column::decode_cells`](crate::Column::decode_cells)).
pub fn model_column(atoms: Category<'_>) -> Result<Option<Vec<i32>>> {
    match atoms.column_by_name(MODEL_NUM) {
        Ok(column) => model_nums(column.decode_cells()?).map(Some),
        Err(BinarycifError::ColumnNotFound) => Ok(None),
        Err(e) => Err(e),
    }
}

fn model_nums(cells: CifValueColumn) -> Result<Vec<i32>> {
    match cells {
        CifValueColumn::I8(v) => to_model_nums(v, |x| Some(i32::from(x))),
        CifValueColumn::I16(v) => to_model_nums(v, |x| Some(i32::from(x))),
        CifValueColumn::I32(v) => to_model_nums(v, Some),
        CifValueColumn::U8(v) => to_model_nums(v, |x| Some(i32::from(x))),
        CifValueColumn::U16(v) => to_model_nums(v, |x| Some(i32::from(x))),
        CifValueColumn::U32(v) => to_model_nums(v, |x| i32::try_from(x).ok()),
        CifValueColumn::Strings(v) => to_model_nums(v.map_present(parse_i32), |x| x),
        CifValueColumn::F32(v) => to_model_nums(v, |_| None),
        CifValueColumn::F64(v) => to_model_nums(v, |_| None),
    }
}

fn to_model_nums<T, F: Fn(T) -> Option<i32>>(
    cells: impl IntoIterator<Item = CifValue<T>>,
    conv: F,
) -> Result<Vec<i32>> {
    cells
        .into_iter()
        .enumerate()
        .map(|(row, cell)| {
            cell.present()
                .and_then(&conv)
                .ok_or(BinarycifError::InvalidValue {
                    column: MODEL_NUM,
                    row,
                })
        })
        .collect()
}

/// The column `item`, or [`BinarycifError::MissingColumn`] naming it.
fn require<'t>(atoms: Category<'t>, item: &'static str) -> Result<crate::view::Column<'t>> {
    match atoms.column_by_name(item) {
        Err(BinarycifError::ColumnNotFound) => Err(BinarycifError::MissingColumn { column: item }),
        other => other,
    }
}

/// Decode a string column into dictionary-encoded [`StringColumn`] form
/// (stringifying integer/float wire columns); an absent column is all `""` and a
/// masked (`.`/`?`) row is `""`. No row's string is read or copied: a string column
/// keeps the dictionary the file gave, and a number is printed once for each run.
/// `printed` is the running total of [`charge_printed`] over the category's columns.
fn strings(
    atoms: Category<'_>,
    token: &str,
    n: usize,
    printed: &mut usize,
) -> Result<StringColumn> {
    match atoms.column_by_name(token) {
        Ok(col) => {
            let column = col.decode()?;
            let mask = col.decode_mask()?;
            match &column {
                DataColumn::F32(v) => charge_printed(atoms, v, &mask, printed)?,
                DataColumn::F64(v) => charge_printed(atoms, v, &mask, printed)?,
                _ => {}
            }
            build_string_column(column, &mask)
        }
        Err(BinarycifError::ColumnNotFound) => Ok(empty_rows(n)?),
        Err(e) => Err(e),
    }
}

/// `n` rows of the empty string.
fn empty_rows(n: usize) -> core::result::Result<StringColumn, ModelError> {
    StringColumn::from_str_iter(core::iter::repeat_n("", n))
}

/// Flatten a decoded column + mask into a dictionary-encoded string column: present
/// rows take their value (stringified for a numeric wire column), `.`/`?` rows are
/// `""`.
fn build_string_column(column: DataColumn, mask: &Mask) -> Result<StringColumn> {
    let built = match column {
        // Reuse the decoded wire dictionary as-is, sending only the masked rows to
        // the "" sentinel (dict entry 0). No per-row alloc and no re-dedup.
        DataColumn::Strings(sc) => Ok(sc.mask_to_empty(mask.codes())),
        DataColumn::I8(v) => fmt_numeric_column(&v, mask),
        DataColumn::I16(v) => fmt_numeric_column(&v, mask),
        DataColumn::I32(v) => fmt_numeric_column(&v, mask),
        DataColumn::U8(v) => fmt_numeric_column(&v, mask),
        DataColumn::U16(v) => fmt_numeric_column(&v, mask),
        DataColumn::U32(v) => fmt_numeric_column(&v, mask),
        DataColumn::F32(v) => fmt_numeric_column(&v, mask),
        DataColumn::F64(v) => fmt_numeric_column(&v, mask),
        // `Column` is `#[non_exhaustive]`; an unknown future variant is empty rows.
        _ => empty_rows(mask.len()),
    };
    built.map_err(BinarycifError::from)
}

/// Charge a float column read as strings before a row is printed, adding to `printed`,
/// the total over the category's columns: each run of equal present values prints
/// once, as [`StringColumn::from_display_values`] keeps it. An `f64` prints to as many
/// as some 330 bytes and run-length input makes a row cost the file nothing, so the
/// per-row bound of [`atom_array`] does not cover it. An integer prints to at most 11
/// bytes and is left to that bound.
///
/// # Errors
/// [`BinarycifError::DecodedSizeTooLarge`] once the total passes the decode budget.
fn charge_printed<T: Display + PartialEq + Copy>(
    atoms: Category<'_>,
    v: &[T],
    mask: &Mask,
    printed: &mut usize,
) -> Result<()> {
    let mut last: Option<T> = None;
    for (i, &x) in v.iter().enumerate() {
        if mask.get(i) == Some(Presence::Present) && last != Some(x) {
            *printed = printed.saturating_add(printed_len(&x));
            last = Some(x);
        }
    }
    atoms
        .limits()
        .budget_check_projected(v.len(), *printed, atoms.input_len())
}

/// A numeric wire column stringified, a masked row `""`. This routes through
/// [`StringColumn::from_display_values`] — consecutive-run dedup on the *value*
/// (O(1)/row, no map): the profile showed a `BTreeMap<Box<str>>` string dedup burning
/// ~50% of the model path re-deduping the *unique* `_atom_site.id`.
fn fmt_numeric_column<T: Display + PartialEq + Copy>(
    v: &[T],
    mask: &Mask,
) -> core::result::Result<StringColumn, ModelError> {
    StringColumn::from_display_values((0..v.len()).map(|i| match (mask.get(i), v.get(i)) {
        (Some(Presence::Present), Some(&x)) => Some(x),
        _ => None,
    }))
}

/// Decode a coordinate, occupancy or B column to `f64` — **bit-exact, no narrowing**. A
/// masked cell, or every row of an absent column, is `default`; with no default, a
/// coordinate's, it is an error. A present cell must be a finite number, or a NaN,
/// stored as [`f64::NAN`] whatever its sign or payload; anything else is an error.
/// [`first_misplaced_nan`] then checks where each NaN is.
fn numbers(
    atoms: Category<'_>,
    column: &'static str,
    n: usize,
    default: Option<f64>,
) -> Result<Vec<f64>> {
    let col = match atoms.column_by_name(column) {
        Ok(col) => col,
        Err(BinarycifError::ColumnNotFound) => {
            return default
                .map(|d| vec![d; n])
                .ok_or(BinarycifError::MissingColumn { column });
        }
        Err(e) => return Err(e),
    };
    let read = |row: usize, cell: Option<Number>| {
        let value = match cell {
            None => default,
            Some(Number::Finite(v)) => Some(v),
            Some(Number::Nan) => Some(f64::NAN),
            Some(Number::Invalid) => None,
        };
        value.ok_or(BinarycifError::InvalidValue { column, row })
    };
    read_column(col.decode_cells()?, read)
}

/// Each row of a decoded numeric column as `read(row, cell)`, the cell `None` where
/// masked. Every integer width and f32 widen to f64 losslessly (`f64::from`); F64 is
/// the identity. Archive coordinates are declared Float64, as a raw ByteArray (type 33,
/// 8 bytes/atom) or as FixedPoint, so honoring the declared type here carries the
/// decoded f64 to the model bit-for-bit, matching the reference decoder exactly (no
/// `as f32` narrowing). A number written as a string is read once per distinct string,
/// by the mmCIF text reader's rule.
fn read_column(
    cells: CifValueColumn,
    read: impl Fn(usize, Option<Number>) -> Result<f64>,
) -> Result<Vec<f64>> {
    match cells {
        CifValueColumn::I8(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::I16(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::I32(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::U8(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::U16(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::U32(v) => read_cells(v, |x| Number::Finite(f64::from(x)), read),
        CifValueColumn::F32(v) => read_cells(v, |x| float(f64::from(x)), read),
        CifValueColumn::F64(v) => read_cells(v, float, read),
        CifValueColumn::Strings(v) => read_cells(v.map_present(number), |x| x, read),
    }
}

/// Each cell through `f` if present, then `read` with its row.
fn read_cells<T>(
    cells: Vec<CifValue<T>>,
    f: impl Fn(T) -> Number,
    read: impl Fn(usize, Option<Number>) -> Result<f64>,
) -> Result<Vec<f64>> {
    cells
        .into_iter()
        .enumerate()
        .map(|(row, cell)| read(row, cell.present().map(&f)))
        .collect()
}

/// What a present numeric cell holds.
#[derive(Clone, Copy)]
enum Number {
    /// A finite number.
    Finite(f64),
    /// A NaN, or the token `nan` in a string.
    Nan,
    /// Anything else: an infinity, or a string that is not a number.
    Invalid,
}

/// A float cell as a [`Number`].
fn float(x: f64) -> Number {
    if x.is_nan() {
        Number::Nan
    } else if x.is_finite() {
        Number::Finite(x)
    } else {
        Number::Invalid
    }
}

/// A number written as a string, read as the mmCIF text reader reads one: the token
/// `nan` in any case is a NaN, a CIF 1.1 standard uncertainty (`1.234(5)`) is dropped,
/// and `inf`, a signed `nan` or anything else that is not a finite number is invalid.
fn number(s: &str) -> Number {
    let s = s.trim_ascii();
    if s.eq_ignore_ascii_case("nan") {
        return Number::Nan;
    }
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

/// `pdbx_formal_charge`: a masked cell, a cell that is not a finite number, or an absent
/// column reads 0.
fn charges(atoms: Category<'_>, n: usize) -> Result<Vec<f64>> {
    match atoms.column_by_name("pdbx_formal_charge") {
        Ok(col) => read_column(col.decode_cells()?, |_, cell| match cell {
            Some(Number::Finite(v)) => Ok(v),
            _ => Ok(0.0),
        }),
        Err(BinarycifError::ColumnNotFound) => Ok(vec![0.0; n]),
        Err(e) => Err(e),
    }
}

/// A string as a `label_seq_id` or a model number: an `i32`, spaces around it
/// allowed.
fn parse_i32(s: &str) -> Option<i32> {
    s.trim_ascii().parse::<i32>().ok()
}

/// `label_seq_id` → (`res_id`, `res_id_present`): masked `.`/`?` rows
/// (non-polymers) become `(RES_ID_NULL, false)`; a present value must be an `i32`
/// other than [`RES_ID_NULL`], whether the wire column is an integer type or
/// strings.
///
/// # Errors
/// [`BinarycifError::InvalidValue`] at the first present row that is not such an
/// integer (a float column's present rows never are); the column errors of
/// [`require`] and the decode.
fn res_id_columns(atoms: Category<'_>) -> Result<(Vec<i32>, Vec<bool>)> {
    split_seq_ids(require(atoms, "label_seq_id")?.decode_cells()?)
}

fn split_seq_ids(cells: CifValueColumn) -> Result<(Vec<i32>, Vec<bool>)> {
    match cells {
        CifValueColumn::I8(v) => split(v, |x| Some(i32::from(x))),
        CifValueColumn::I16(v) => split(v, |x| Some(i32::from(x))),
        CifValueColumn::I32(v) => split(v, Some),
        CifValueColumn::U8(v) => split(v, |x| Some(i32::from(x))),
        CifValueColumn::U16(v) => split(v, |x| Some(i32::from(x))),
        CifValueColumn::U32(v) => split(v, |x| i32::try_from(x).ok()),
        CifValueColumn::Strings(v) => split(v.map_present(parse_i32), |x| x),
        CifValueColumn::F32(v) => split(v, |_| None),
        CifValueColumn::F64(v) => split(v, |_| None),
    }
}

fn split<T, F: Fn(T) -> Option<i32>>(
    cells: impl IntoIterator<Item = CifValue<T>>,
    conv: F,
) -> Result<(Vec<i32>, Vec<bool>)> {
    let cells = cells.into_iter();
    let (rows, _) = cells.size_hint();
    let mut ids = Vec::with_capacity(rows);
    let mut present = Vec::with_capacity(rows);
    for (row, c) in cells.enumerate() {
        let Some(value) = c.present() else {
            ids.push(RES_ID_NULL);
            present.push(false);
            continue;
        };
        match conv(value) {
            // RES_ID_NULL (i32::MIN) is reserved for absence; a wire value equal to
            // it is an error, like any other value that is not a label_seq_id.
            Some(v) if v != RES_ID_NULL => {
                ids.push(v);
                present.push(true);
            }
            _ => {
                return Err(BinarycifError::InvalidValue {
                    column: "label_seq_id",
                    row,
                });
            }
        }
    }
    Ok((ids, present))
}

/// `group_PDB` as the hetero flag: a row is hetero when it reads `HETATM`. An absent
/// column and a masked row are `ATOM`, which like every other value is not hetero,
/// so they are read here as the empty string.
fn hetero_flags(atoms: Category<'_>, n: usize, printed: &mut usize) -> Result<Vec<bool>> {
    let groups = strings(atoms, "group_PDB", n, printed)?;
    Ok(per_entry(&groups, |s| s == "HETATM"))
}

/// Upper-case a column (ASCII, so `to_ascii_uppercase` is correct and locale-free).
/// Re-dedups after upper-casing (which can merge dictionary entries, e.g. `Fe`/`FE`),
/// upper-casing each dictionary entry the rows use once and not each row.
/// Used for `type_symbol` and `label_comp_id`.
pub(crate) fn uppercased(symbols: &StringColumn) -> Result<StringColumn> {
    Ok(symbols.map_strings(|s| {
        #[cfg(test)]
        crate::mask::visits::count();
        s.to_ascii_uppercase()
    })?)
}
