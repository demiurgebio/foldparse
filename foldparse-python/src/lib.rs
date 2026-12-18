// SPDX-License-Identifier: BSD-3-Clause
//! # foldparse-python
//!
//! The Python binding: a PyO3 extension module exposing foldParse's readers and
//! writers to Python. All three front ends are wrapped — BinaryCIF, mmCIF text, and
//! legacy PDB — returning biotite `AtomArray`s, along with the columnar and
//! multi-model (`_stack`) variants, the mmCIF/PDB writers, the atom37 projection,
//! and sequence readers.
//!
//! The integration pattern is GIL-release decode, then each numeric column written once
//! into a `bytearray` the package views with `numpy.frombuffer`. Coordinates cross the
//! boundary as **bit-exact float64** (`coord_f64`) alongside biotite's float32
//! `.coord`, which is the point — a cached score computed here reproduces exactly.
//!
//! Published to PyPI as a wheel built with maturin, not to crates.io.
//!
//! Do NOT pre-compute `pn_unit_id`, `molecule_id`, or entity hashes in the Rust
//! layer (defer to AtomWorks' `ta.add_id_and_entity_annotations()` in Python after
//! the bond graph is built).
//!
//! ## Boundary-crate discipline
//! This parser binding is outside the core floor: `std`, an FFI surface, and a
//! dependency tree (PyO3). It is workspace-EXCLUDED so none of that
//! reaches the core's `no_std` / zero-dep / `cargo-deny` / SBOM guarantees.
//! **Tested, never proved** (FFI + floats + heap).

use core::num::NonZeroUsize;
use foldparse_binarycif::{
    AtomArray, BinarycifError, DataColumn, File, Mask, ModelError, ModelSelector, Presence,
    assembly_from, atom_array, atom_array_model, atom_array_rows, model_column,
};
use foldparse_model::StringColumn;

/// What one stringified cell is charged before its contents: 24 bytes and its presence
/// flag. Used to bound a category's projected allocation from its declared `rowCount`.
const STRINGIFIED_BYTES_PER_ROW: usize = 25;

/// The most rows an atom37 projection returns, unless the caller sets `max_residues`.
const ATOM37_MAX_RESIDUES: usize = 1 << 19;

/// The limits one call reads under: each reader's own, and the wheel's row limit for an
/// atom37 projection. The default is every reader's default.
#[derive(Debug, Clone, Copy)]
struct Limits {
    bcif: foldparse_binarycif::Limits,
    mmcif: foldparse_mmcif::Limits,
    pdb: foldparse_pdb::Limits,
    max_residues: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bcif: foldparse_binarycif::Limits::default(),
            mmcif: foldparse_mmcif::Limits::default(),
            pdb: foldparse_pdb::Limits::default(),
            max_residues: ATOM37_MAX_RESIDUES,
        }
    }
}

impl Limits {
    /// Set the limit the keyword `name` names, in every reader that has one of that
    /// name. `false` if no limit has it.
    fn set(&mut self, name: &str, value: usize) -> bool {
        match name {
            "max_decoded_bytes" => self.bcif.max_decoded_bytes = value,
            "max_decoded_bytes_per_input_byte" => {
                self.bcif.max_decoded_bytes_per_input_byte = value;
            }
            "max_rows_per_input_byte" => self.bcif.max_rows_per_input_byte = value,
            "max_oper_sequences" => self.bcif.max_oper_sequences = value,
            "max_models" => {
                self.bcif.max_models = value;
                self.mmcif.max_models = value;
                self.pdb.max_models = value;
            }
            "max_line_len" => self.mmcif.max_line_len = value,
            "max_name_len" => self.mmcif.max_name_len = value,
            "max_code_len" => self.mmcif.max_code_len = value,
            "max_residues" => self.max_residues = value,
            _ => return false,
        }
        true
    }
}

/// Decode BinaryCIF bytes of one model into the asymmetric-unit [`AtomArray`]; an
/// ensemble is refused ([`atom_array`]). Pure Rust, no Python — runs with the GIL
/// released, so the whole foldParse decode path applies unchanged.
fn decode(bytes: &[u8], limits: &Limits) -> Result<AtomArray, String> {
    let file = File::from_bytes(bytes)
        .map_err(|e| e.to_string())?
        .with_limits(limits.bcif);
    let block = file.first_data_block().map_err(|e| e.to_string())?;
    let atoms = block
        .category_by_name("_atom_site")
        .map_err(|e| e.to_string())?;
    atom_array(atoms).map_err(|e| {
        python_error(
            e,
            "the atom37 projections read a file of one model and take no model argument",
        )
    })
}

/// A reader error as the Python caller reads it: an ensemble's names what to do in
/// Python (`hint`), and a number that comes back names the Python raw reader, not the
/// Rust functions.
fn python_error(e: BinarycifError, hint: &str) -> String {
    match e {
        BinarycifError::MultipleModels { models, .. } => {
            format!("{models} models, an ensemble: {hint}")
        }
        BinarycifError::Model(ModelError::NonContiguousModel { number, row, .. }) => format!(
            "model {number} comes back at row {row} after another model's rows, so its rows \
             are not one model; read_bcif_columns reads every row with its model_num"
        ),
        e => e.to_string(),
    }
}

/// The model a Python call names: `model=k`, the `k`-th in file order (from 1, or from
/// -1 for the last), or `model_num=n`, the model numbered `n`; with neither,
/// [`ModelSelector::Only`]. Giving both, and `model=0`, are errors.
fn selector(model: Option<i64>, model_num: Option<i32>) -> Result<ModelSelector, String> {
    // A position past usize names no model, as one past the file's last does.
    let position = |k: i64| {
        NonZeroUsize::new(usize::try_from(k.unsigned_abs()).unwrap_or(usize::MAX)).ok_or_else(
            || {
                "model=0 names no model: positions count from 1, or from -1 for the last"
                    .to_string()
            },
        )
    };
    match (model, model_num) {
        (Some(_), Some(_)) => {
            Err("give model=k (a position) or model_num=n (a number), not both".to_string())
        }
        (None, Some(n)) => Ok(ModelSelector::Number(n)),
        (Some(k), None) if k > 0 => position(k).map(ModelSelector::Nth),
        (Some(k), None) => position(k).map(ModelSelector::NthFromLast),
        (None, None) => Ok(ModelSelector::Only),
    }
}

/// Decode BinaryCIF bytes and expand biological assembly `assembly_id`
/// (`_pdbx_struct_assembly_gen` × `_pdbx_struct_oper_list`) from the model `model`
/// names ([`atom_array_model`]) into an [`AtomArray`] of at most the limits'
/// `max_assembly_atoms` atoms, returned as [`Rows`] with that model's number on every
/// row. Unsafe-free pure Rust; runs with the GIL released, same as [`decode`].
fn decode_assembly(
    bytes: &[u8],
    assembly_id: &str,
    model: ModelSelector,
    limits: &Limits,
) -> Result<Rows, String> {
    let file = File::from_bytes(bytes)
        .map_err(|e| e.to_string())?
        .with_limits(limits.bcif);
    let block = file.first_data_block().map_err(|e| e.to_string())?;
    let cat = block
        .category_by_name("_atom_site")
        .map_err(|e| e.to_string())?;
    let asym = atom_array_model(cat, model).map_err(|e| {
        python_error(
            e,
            "give model=k, the k-th model in file order (-1 the last), or model_num=n, the \
             model numbered n",
        )
    })?;
    let atoms = assembly_from(block, &asym.atoms, assembly_id).map_err(|e| {
        match e {
            // The reader names its field; the keyword here is `max_atoms`.
            BinarycifError::Model(ModelError::AssemblyTooLarge {
                count,
                cap,
                limit: "max_assembly_atoms",
                ..
            }) => BinarycifError::Model(ModelError::assembly_too_large(count, cap, "max_atoms"))
                .to_string(),
            e => e.to_string(),
        }
    })?;
    Ok(Rows {
        numbers: vec![asym.number; atoms.len()],
        atoms,
        assumed: asym.number_assumed,
        spans: None,
    })
}

/// A file's rows as a column dict carries them: the raw layer, which groups nothing.
struct Rows {
    /// Every row, in file order.
    atoms: AtomArray,
    /// Each row's model number.
    numbers: Vec<i32>,
    /// Whether the number is assumed, by [`foldparse_model::Model::number_assumed`]'s
    /// rule: no `pdbx_PDB_model_num` column or no rows (CIF), no `MODEL` record (PDB).
    assumed: bool,
    /// A PDB file's `MODEL` spans ([`foldparse_pdb::Rows::spans`]); `None` for CIF.
    spans: Option<Vec<(i32, usize)>>,
}

/// Decode BinaryCIF into every row of `_atom_site` ([`atom_array_rows`]) beside each
/// row's `pdbx_PDB_model_num` ([`model_column`]; 1 on every row with the column absent):
/// the raw layer, which groups nothing and refuses no order of the numbers.
fn decode_bcif_rows(bytes: &[u8], limits: &Limits) -> Result<Rows, String> {
    let file = File::from_bytes(bytes)
        .map_err(|e| e.to_string())?
        .with_limits(limits.bcif);
    let block = file.first_data_block().map_err(|e| e.to_string())?;
    let cat = block
        .category_by_name("_atom_site")
        .map_err(|e| e.to_string())?;
    let atoms = atom_array_rows(cat).map_err(|e| e.to_string())?;
    let numbers = model_column(cat).map_err(|e| e.to_string())?;
    Ok(with_numbers(atoms, numbers))
}

/// Decode mmCIF **text** into its rows and their model numbers — the text-format sibling
/// of [`decode_bcif_rows`]. Reads the `_atom_site` category of the first data block.
fn decode_mmcif_rows(text: &str, limits: &Limits) -> Result<Rows, String> {
    let doc = foldparse_mmcif::parse_with_limits(text, limits.mmcif).map_err(|e| format!("{e}"))?;
    let block = doc
        .first_data_block()
        .ok_or_else(|| "mmCIF has no data block".to_string())?;
    let cat = block
        .category_by_name("atom_site")
        .ok_or_else(|| "mmCIF has no _atom_site category".to_string())?;
    let atoms = foldparse_mmcif::atom_array_rows(cat).map_err(|e| format!("{e}"))?;
    let numbers = foldparse_mmcif::model_column(cat).map_err(|e| format!("{e}"))?;
    Ok(with_numbers(atoms, numbers))
}

/// A CIF `_atom_site`'s rows beside their model numbers: `numbers`, or 1 on every row
/// without them, the number then assumed, as it is with no rows.
fn with_numbers(atoms: AtomArray, numbers: Option<Vec<i32>>) -> Rows {
    let assumed = numbers.is_none() || atoms.is_empty();
    let numbers = numbers.unwrap_or_else(|| vec![1; atoms.len()]);
    Rows {
        atoms,
        numbers,
        assumed,
        spans: None,
    }
}

/// Decode legacy fixed-column PDB **text** into every atom, its `MODEL` serial and the
/// spans ([`foldparse_pdb::parse_rows`]) — the PDB-format sibling of
/// [`decode_bcif_rows`].
fn decode_pdb_rows(text: &str) -> Result<Rows, String> {
    let rows = foldparse_pdb::parse_rows(text).map_err(|e| format!("{e}"))?;
    Ok(Rows {
        assumed: rows.spans.is_empty(),
        atoms: rows.atoms,
        numbers: rows.serials,
        spans: Some(rows.spans),
    })
}

/// Group PDB **text** as the PDB model readers do ([`foldparse_pdb::model_spans`]),
/// under its refusals, with no atom built, so a file they refuse costs no parse. The
/// spans the package splits by are the column dict's, from the same grouping
/// ([`decode_pdb_rows`]).
fn check_pdb_models(text: &str, limits: &Limits) -> Result<(), String> {
    match foldparse_pdb::model_spans(text, limits.pdb) {
        Ok(_) => Ok(()),
        // The Rust raw reader's name is not the Python one.
        Err(foldparse_pdb::PdbError::DuplicateModelSerial { serial, .. }) => Err(format!(
            "two MODEL records carry serial {serial}, so its atoms are not one model; \
             read_pdb_columns reads every atom with its serial, and split_models of it \
             gives one model per MODEL record"
        )),
        Err(e) => Err(e.to_string()),
    }
}

/// Re-encode BinaryCIF bytes to BinaryCIF bytes — the decode → encode round-trip
/// (`foldparse-binarycif` has no AtomArray → bcif encoder; the serializer works on a
/// decoded `OwnedFile`, so this is a bytes-in/bytes-out canonicalization, not a writer
/// from an [`AtomArray`]). Pure Rust; GIL-releasable.
fn reencode_bcif(bytes: &[u8], limits: &Limits) -> Result<Vec<u8>, String> {
    let file = File::from_bytes(bytes)
        .map_err(|e| e.to_string())?
        .with_limits(limits.bcif);
    file.reencode().map_err(|e| e.to_string())
}

/// The texts of a column's cells.
enum CellTexts {
    /// A string per cell: mmCIF text, where a cell's text is its own bytes in the file.
    Cells(Vec<String>),
    /// Each distinct string once, and the cells naming it: BinaryCIF, where a file holds
    /// a string once however many rows name it.
    Column(StringColumn),
}

/// One category column, stringified for the biotite-`CIFBlock`-shaped accessor
///: `values[i]` is the cell's text (`""` where masked), `present[i]`
/// false where the source cell was `.` (inapplicable) or `?` (unknown). CIF is a
/// text model and biotite's `CIFColumn.as_array()` defaults to `str`, so a
/// string-plus-mask column is the faithful shared representation for both mmCIF
/// (native text) and BinaryCIF (typed cells rendered with a round-trippable
/// `Display` — Rust's default `f64` formatting is shortest-round-trip).
struct CifColumnData {
    name: String,
    values: CellTexts,
    present: Vec<bool>,
}

/// A block's categories: `(category_name, row_count, columns)`.
type CifCategories = Vec<(String, usize, Vec<CifColumnData>)>;

/// `true` if `name` is wanted — no filter means every category.
fn wanted(name: &str, filter: Option<&[String]>) -> bool {
    filter.is_none_or(|f| f.iter().any(|s| s == name))
}

/// Extract the categories of an mmCIF document's first data block as stringified
/// columns ([`CifColumnData`]). `filter` restricts to named categories (without the
/// leading underscore, e.g. `"entity"`); `None` returns all.
fn extract_mmcif_categories(
    text: &str,
    filter: Option<&[String]>,
    limits: &Limits,
) -> Result<CifCategories, String> {
    use foldparse_mmcif::Value;
    let doc = foldparse_mmcif::parse_with_limits(text, limits.mmcif).map_err(|e| format!("{e}"))?;
    let block = doc
        .first_data_block()
        .ok_or_else(|| "mmCIF has no data block".to_string())?;
    let mut out = CifCategories::new();
    for cat in block.categories() {
        if !wanted(cat.name(), filter) {
            continue;
        }
        let mut columns = Vec::with_capacity(cat.columns().len());
        for col in cat.columns() {
            let mut values = Vec::with_capacity(col.values().len());
            let mut present = Vec::with_capacity(col.values().len());
            for &value in col.values() {
                match value {
                    Value::Bare(s) | Value::Quoted(s) | Value::Text(s) => {
                        values.push(s.to_string());
                        present.push(true);
                    }
                    Value::Inapplicable | Value::Unknown => {
                        values.push(String::new());
                        present.push(false);
                    }
                }
            }
            columns.push(CifColumnData {
                name: col.item().to_string(),
                values: CellTexts::Cells(values),
                present,
            });
        }
        out.push((cat.name().to_string(), cat.row_count(), columns));
    }
    Ok(out)
}

/// Why a BinaryCIF column was not stringified.
enum Unread {
    /// Its cells' cost would pass the room left: the cost reached.
    Over(usize),
    /// The column itself cannot be read: the reader's text.
    Column(String),
}

/// A stringified column: its cells' texts, which are present, and their cost.
type Stringified = (StringColumn, Vec<bool>, usize);

/// Stringify one decoded BinaryCIF column under its mask into `(values, present, cost)`:
/// a masked cell (`.`/`?`) is `("", false)`, a present cell its `Display` text. The
/// texts are a [`StringColumn`], so no `String` is made for a cell: a string column
/// keeps the dictionary the file gave, and a number is printed once for each run of
/// cells that print alike.
///
/// `cost` is what the cells are charged, as when each was a `String`: each cell's text
/// and [`STRINGIFIED_BYTES_PER_ROW`]. A column of strings is charged whole before it is
/// taken; a number is charged as it is printed, so a column whose cost would pass `room`
/// stops within one cell of it: a float prints to as many as some 330 bytes, whatever
/// its row cost the file.
fn column_to_strings(data: DataColumn, mask: &Mask, room: usize) -> Result<Stringified, Unread> {
    fn printed<T: core::fmt::Display>(
        values: &[T],
        mask: &Mask,
        room: usize,
    ) -> Result<Stringified, Unread> {
        use std::fmt::Write as _;
        // An offset past a column's `u32`s.
        let fit = |at: usize| {
            u32::try_from(at)
                .map_err(|_past| Unread::Column(ModelError::StringColumnTooLarge.to_string()))
        };
        let n = values.len();
        // The cells alone, before they are reserved.
        let headers = n.saturating_mul(STRINGIFIED_BYTES_PER_ROW);
        if headers > room {
            return Err(Unread::Over(headers));
        }
        let mut text = String::new();
        let mut bounds: Vec<u32> = vec![0, 0];
        let mut idx: Vec<u32> = Vec::with_capacity(n);
        let mut present = Vec::with_capacity(n);
        let mut cost: usize = 0;
        let mut scratch = String::new();
        // The entry the last present cell printed to, and where its text starts.
        let (mut last, mut last_start) = (0u32, 0usize);
        for (value, &code) in values.iter().zip(mask.codes()) {
            let shown = code == Presence::Present;
            scratch.clear();
            if shown {
                // A String never refuses a write.
                let _infallible = write!(scratch, "{value}");
            }
            cost = cost
                .saturating_add(scratch.len())
                .saturating_add(STRINGIFIED_BYTES_PER_ROW);
            if cost > room {
                return Err(Unread::Over(cost));
            }
            present.push(shown);
            if scratch.is_empty() {
                idx.push(0);
            } else if last != 0 && text.get(last_start..) == Some(scratch.as_str()) {
                idx.push(last);
            } else {
                last_start = text.len();
                text.push_str(&scratch);
                bounds.push(fit(text.len())?);
                last = fit(bounds.len().saturating_sub(2))?;
                idx.push(last);
            }
        }
        let values = StringColumn::from_parts(text, bounds, idx)
            .map_err(|e| Unread::Column(e.to_string()))?;
        Ok((values, present, cost))
    }
    match data {
        DataColumn::Strings(column) => {
            let cost = column
                .iter()
                .zip(mask.codes())
                .fold(0usize, |acc, (text, &code)| {
                    let shown = if code == Presence::Present {
                        text.len()
                    } else {
                        0
                    };
                    acc.saturating_add(shown)
                        .saturating_add(STRINGIFIED_BYTES_PER_ROW)
                });
            if cost > room {
                return Err(Unread::Over(cost));
            }
            let present = mask.iter().map(|&code| code == Presence::Present).collect();
            Ok((column.mask_to_empty(mask.codes()), present, cost))
        }
        DataColumn::I8(v) => printed(&v, mask, room),
        DataColumn::I16(v) => printed(&v, mask, room),
        DataColumn::I32(v) => printed(&v, mask, room),
        DataColumn::U8(v) => printed(&v, mask, room),
        DataColumn::U16(v) => printed(&v, mask, room),
        DataColumn::U32(v) => printed(&v, mask, room),
        DataColumn::F32(v) => printed(&v, mask, room),
        DataColumn::F64(v) => printed(&v, mask, room),
        // DataColumn is #[non_exhaustive]: a future variant is refused, not guessed at.
        _ => Err(Unread::Column(
            BinarycifError::UnsupportedColumnType.to_string(),
        )),
    }
}

/// Extract the categories of a BinaryCIF file's first data block as stringified columns —
/// the bcif sibling of [`extract_mmcif_categories`], decoding each column's cells.
fn extract_bcif_categories(
    bytes: &[u8],
    filter: Option<&[String]>,
    limits: &Limits,
) -> Result<CifCategories, String> {
    let limits = &limits.bcif;
    let file = File::from_bytes(bytes)
        .map_err(|e| e.to_string())?
        .with_limits(*limits);
    let block = file.first_data_block().map_err(|e| e.to_string())?;
    let mut out = CifCategories::new();
    // Per-FILE accounting. Every other budget in the stack is per-decode or
    // per-category, and this loop decodes every column of every category into one
    // accumulator — so per-call constants never sum, and category count is bounded
    // only by msgpack `array32`. The budget grows with the input: stringified, a cell
    // can cost twenty times its encoded size, and a fixed figure refused 60 entries of
    // the PDB's archive.
    let budget = limits.decode_budget(Some(bytes.len()));
    let limit = limits.decode_budget_limit(Some(bytes.len()));
    let mut budget_used: usize = 0;
    for cat in block.categories() {
        // BinaryCIF stores the category name with its leading underscore
        // (`_entity`); the mmCIF DOM strips it. Normalize to the underscore-less
        // biotite convention (`entity`) so both readers — and the `categories`
        // filter — key identically.
        let raw = cat.name().unwrap_or("");
        let name = raw.strip_prefix('_').unwrap_or(raw);
        if !wanted(name, filter) {
            continue;
        }
        let row_count = cat.row_count().checked().map_err(|e| e.to_string())?;
        limits
            .budget_check(row_count, cat.input_len(), STRINGIFIED_BYTES_PER_ROW)
            .map_err(|e| e.to_string())?;
        let mut columns = Vec::new();
        for col in cat.columns() {
            let item = col.name().unwrap_or("").to_string();
            let over = |used: usize| {
                format!(
                    "decoded size too large: {used} bytes across all categories \
                     exceeds the {budget}-byte per-file budget ({limit})"
                )
            };
            let data = col.decode().map_err(|e| e.to_string())?;
            let mask = col.decode_mask().map_err(|e| e.to_string())?;
            // Every cell is charged, its text included: a long string for each row
            // that names it, a number as it prints.
            let room = budget.saturating_sub(budget_used);
            let (values, present, cost) =
                column_to_strings(data, &mask, room).map_err(|unread| match unread {
                    Unread::Over(reached) => over(budget_used.saturating_add(reached)),
                    Unread::Column(e) => e,
                })?;
            budget_used = budget_used.saturating_add(cost);
            columns.push(CifColumnData {
                name: item,
                values: CellTexts::Column(values),
                present,
            });
        }
        out.push((name.to_string(), row_count, columns));
    }
    Ok(out)
}

/// An atom37 projection's error as text. The model's own text cannot name the
/// wheel's limit, so a residue-limit refusal is worded here.
fn atom37_error(e: &ModelError) -> String {
    match e {
        ModelError::TooManyResidues { cap, .. } => format!(
            "reached {} residues, over max_residues ({cap}); not counted further",
            cap.saturating_add(1)
        ),
        other => format!("{other}"),
    }
}

/// Decode BinaryCIF bytes and project into the AF2 atom37 tensor. Unsafe-free pure
/// Rust; runs with the GIL released, same as [`decode`].
fn decode_atom37(bytes: &[u8], limits: &Limits) -> Result<foldparse_model::Atom37, String> {
    foldparse_model::atom37(&decode(bytes, limits)?, limits.max_residues)
        .map_err(|e| atom37_error(&e))
}

/// Decode + project into the nucleic-acid atom37 tensor. Unsafe-free; GIL-releasable.
fn decode_na_atom37(bytes: &[u8], limits: &Limits) -> Result<foldparse_model::Atom37, String> {
    foldparse_model::na_atom37(&decode(bytes, limits)?, limits.max_residues)
        .map_err(|e| atom37_error(&e))
}

/// Decode + project into the unified (protein + nucleic-acid) atom37 tensor.
fn decode_unified_atom37(bytes: &[u8], limits: &Limits) -> Result<foldparse_model::Atom37, String> {
    foldparse_model::unified_atom37(&decode(bytes, limits)?, limits.max_residues)
        .map_err(|e| atom37_error(&e))
}

/// The parser's PyO3 FFI boundary. All real logic lives in [`decode`] above; this
/// module marshals its result into Python.
mod py {
    use super::{AtomArray, CellTexts, Limits, Rows, StringColumn};
    use super::{
        check_pdb_models, decode_assembly, decode_atom37, decode_bcif_rows, decode_mmcif_rows,
        decode_na_atom37, decode_pdb_rows, decode_unified_atom37, selector,
    };
    use foldparse_model::AtomArrayBuilder;
    use pyo3::exceptions::{PyTypeError, PyValueError};
    use pyo3::prelude::*;
    use pyo3::types::{PyByteArray, PyBytes, PyDict, PyList, PyString, PyTuple};

    /// A number type of a numeric column: its numpy dtype and its bytes in native order.
    trait Cell: Copy {
        /// The numpy dtype name of the column.
        const DTYPE: &'static str;
        /// The value's bytes.
        type Bytes: IntoIterator<Item = u8>;
        /// The value's bytes in native order, `size_of::<Self>()` of them.
        fn ne_bytes(self) -> Self::Bytes;
    }

    macro_rules! cell {
        ($($t:ty => $dtype:literal),*) => {$(
            impl Cell for $t {
                const DTYPE: &'static str = $dtype;
                type Bytes = [u8; size_of::<$t>()];
                fn ne_bytes(self) -> Self::Bytes {
                    self.to_ne_bytes()
                }
            }
        )*};
    }
    cell!(f64 => "float64", i32 => "int32", i64 => "int64", u8 => "uint8");

    impl Cell for bool {
        const DTYPE: &'static str = "bool";
        type Bytes = [u8; 1];
        fn ne_bytes(self) -> Self::Bytes {
            [u8::from(self)]
        }
    }

    /// A numeric column as `(dtype, shape, bytearray)`, which the package makes a numpy
    /// array of with `numpy.frombuffer`: the array shares the bytearray's memory, so it is
    /// writable, and the values are copied once, into the bytearray. `shape` holds as many
    /// cells as `values`, or this raises `ValueError`.
    fn packed<'py, T: Cell>(
        py: Python<'py>,
        shape: &[usize],
        values: &[T],
    ) -> PyResult<Bound<'py, PyTuple>> {
        let width = size_of::<T>();
        let cells = shape.iter().try_fold(1usize, |n, d| n.checked_mul(*d));
        let len = values.len().checked_mul(width);
        let (Some(len), true) = (len, cells == Some(values.len())) else {
            return Err(PyValueError::new_err(format!(
                "{} values do not fill an array of shape {shape:?}",
                values.len()
            )));
        };
        let buffer = PyByteArray::new_with(py, len, |buf| {
            for (cell, value) in buf.chunks_exact_mut(width).zip(values) {
                for (byte, b) in cell.iter_mut().zip(value.ne_bytes()) {
                    *byte = b;
                }
            }
            Ok(())
        })?;
        (T::DTYPE, PyTuple::new(py, shape)?, buffer).into_pyobject(py)
    }

    /// [`packed`] for a one-dimensional column.
    fn column<'py, T: Cell>(py: Python<'py>, values: &[T]) -> PyResult<Bound<'py, PyTuple>> {
        packed(py, &[values.len()], values)
    }

    /// The limit keywords of [`reencode_bcif`] and [`bcif_categories`]: the decode budget.
    const BCIF_LIMITS: &[&str] = &[
        "max_decoded_bytes",
        "max_decoded_bytes_per_input_byte",
        "max_rows_per_input_byte",
    ];
    /// The limit keywords of [`parse_atom_array`]: the decode budget. It groups no models,
    /// so it has no `max_models`.
    const ATOM_ARRAY_LIMITS: &[&str] = BCIF_LIMITS;
    /// The limit keywords of [`parse_assembly`], beside its `max_atoms`.
    const ASSEMBLY_LIMITS: &[&str] = &[
        "max_decoded_bytes",
        "max_decoded_bytes_per_input_byte",
        "max_rows_per_input_byte",
        "max_models",
        "max_oper_sequences",
    ];
    /// The limit keywords of [`mmcif_categories`].
    const MMCIF_CATEGORY_LIMITS: &[&str] = &["max_line_len", "max_name_len", "max_code_len"];
    /// The limit keywords of [`parse_mmcif`].
    const MMCIF_LIMITS: &[&str] = &[
        "max_line_len",
        "max_name_len",
        "max_code_len",
        "max_decoded_bytes",
    ];
    /// The limit keywords of [`parse_pdb`].
    const PDB_LIMITS: &[&str] = &["max_decoded_bytes"];
    /// The limit keywords of the three atom37 projections.
    const ATOM37_LIMITS: &[&str] = &[
        "max_residues",
        "max_decoded_bytes",
        "max_decoded_bytes_per_input_byte",
        "max_rows_per_input_byte",
    ];

    /// The limits `function` reads under: the defaults, moved by its `keywords`.
    /// `accepted` names the limits it has; any other keyword is a `TypeError` that lists
    /// them. A limit is a non-negative `int`, and `None` leaves it at its default.
    fn limits_from(
        function: &str,
        keywords: Option<&Bound<'_, PyDict>>,
        accepted: &[&str],
    ) -> PyResult<Limits> {
        let mut limits = Limits::default();
        let Some(keywords) = keywords else {
            return Ok(limits);
        };
        for (name, value) in keywords.iter() {
            let name: String = name.extract()?;
            let set = accepted.contains(&name.as_str())
                && (value.is_none() || limits.set(&name, value.extract()?));
            if !set {
                return Err(PyTypeError::new_err(format!(
                    "{function}() got an unexpected keyword argument '{name}'; its limits \
                     are {}",
                    accepted.join(", ")
                )));
            }
        }
        Ok(limits)
    }

    /// Parse BinaryCIF bytes into a dict of the full AtomWorks atom-site column
    /// surface: floats (`coord_x/y/z`, `b_factor`, `occupancy`, `charge`) as numpy
    /// `float64` (bit-exact); `res_id` (int32), `res_id_present`/`hetero`
    /// (bool) as numpy arrays; the string identity columns — both `label_*` and
    /// `auth_*` — as Python `str` lists. The Rust decode runs with the GIL released
    /// (`detach`); only the result marshalling touches Python. The atom37 tensor is
    /// [`atom37`]; the biotite `AtomArray` reconstruction is Python-side.
    ///
    /// Every row of `_atom_site` in file order, with `model_num` its
    /// `pdbx_PDB_model_num` (1 on every row with the column absent): the raw layer, which
    /// groups nothing and refuses no order of the numbers. `number_assumed` is true where
    /// that 1 is assumed: the column absent, or no rows.
    ///
    /// Limit keywords, each defaulting to the reader's: `max_decoded_bytes`,
    /// `max_decoded_bytes_per_input_byte`, `max_rows_per_input_byte`.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn parse_atom_array(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("parse_atom_array", limits, ATOM_ARRAY_LIMITS)?;
        // The byte copy (`Vec<u8>`) is owned, so the decode can cross the
        // GIL-release boundary; the borrowed Python buffer never does. `detach`
        // is PyO3 0.26+'s name for the old `allow_threads` (releases the GIL).
        let rows = py
            .detach(move || decode_bcif_rows(&data, &limits))
            .map_err(PyValueError::new_err)?;
        atom_array_dict(py, &rows, limits.bcif.max_decoded_bytes)
    }

    /// Expand biological assembly `assembly_id` (default `"1"`) from BinaryCIF bytes and
    /// return the same column dict as [`parse_atom_array`] — the full assembly of one
    /// model, not the asymmetric unit. `model=k` is the `k`-th model in file order,
    /// counted from 1, a negative `k` from the last; `model_num=n` is the model numbered
    /// `n`; with neither, the only model, and an ensemble raises. Every atom's `model_num`
    /// is that model's `pdbx_PDB_model_num`, and `number_assumed` says whether it is
    /// assumed, as in [`parse_atom_array`]. Expansion runs GIL-released and is capped at
    /// `max_atoms` atoms (default 2^26); raises `TypeError` when both selectors are given,
    /// and `ValueError` for an ensemble with neither, `model=0`, a model the file does not
    /// hold, a model number that comes back after another model's rows, an unknown
    /// assembly id, a missing operator, or an assembly larger than the cap.
    ///
    /// Limit keywords: those of [`parse_atom_array`], `max_models` and
    /// `max_oper_sequences`.
    #[pyfunction]
    #[pyo3(signature = (
        data, assembly_id = "1".to_string(), *, max_atoms = None, model = None, model_num = None,
        **limits
    ))]
    fn parse_assembly(
        py: Python<'_>,
        data: Vec<u8>,
        assembly_id: String,
        max_atoms: Option<usize>,
        model: Option<i64>,
        model_num: Option<i32>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        if model.is_some() && model_num.is_some() {
            return Err(PyTypeError::new_err(
                "give model=k (a position) or model_num=n (a number), not both",
            ));
        }
        let model = selector(model, model_num).map_err(PyValueError::new_err)?;
        let mut limits = limits_from("parse_assembly", limits, ASSEMBLY_LIMITS)?;
        if let Some(max_atoms) = max_atoms {
            limits.bcif.max_assembly_atoms = max_atoms;
        }
        let rows = py
            .detach(move || decode_assembly(&data, &assembly_id, model, &limits))
            .map_err(PyValueError::new_err)?;
        atom_array_dict(py, &rows, limits.bcif.max_decoded_bytes)
    }

    /// Decode UTF-8 text-format bytes for a GIL-released text reader, mapping an
    /// invalid-UTF-8 input to the same `String` error channel as a parse failure.
    /// mmCIF and legacy PDB are text formats; the reader takes `&str`, so a caller's
    /// file bytes are validated as UTF-8 here (deposited wwPDB text is ASCII/UTF-8).
    fn decode_text<T>(
        data: &[u8],
        reader: impl FnOnce(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        let text =
            core::str::from_utf8(data).map_err(|e| format!("input is not valid UTF-8: {e}"))?;
        reader(text)
    }

    /// Parse mmCIF **text** bytes into the same atom-site column dict as
    /// [`parse_atom_array`], every row with its `model_num` — the text-format entry point
    /// for the AtomWorks drop-in (`atomworks.io.parse()` ingests mmCIF text, not only
    /// BinaryCIF). The decode runs GIL-released; raises `ValueError` on invalid UTF-8, an
    /// `_atom_site` lacking a dictionary-mandatory item or a coordinate, a `label_seq_id`
    /// that is not `.`/`?` or an integer, a `pdbx_PDB_model_num` that is not an integer,
    /// a data block, data name or category given twice, a missing `_atom_site` category,
    /// or a malformed document.
    ///
    /// Limit keywords, each defaulting to the reader's: `max_line_len`, `max_name_len`,
    /// `max_code_len`, and `max_decoded_bytes` for the bytes of strings the dict copies.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn parse_mmcif(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("parse_mmcif", limits, MMCIF_LIMITS)?;
        let rows = py
            .detach(move || decode_text(&data, |text| decode_mmcif_rows(text, &limits)))
            .map_err(PyValueError::new_err)?;
        atom_array_dict(py, &rows, limits.bcif.max_decoded_bytes)
    }

    /// Parse legacy fixed-column PDB **text** bytes into the same atom-site column dict
    /// as [`parse_atom_array`]: every atom in file order, its `model_num` its `MODEL`
    /// record's serial (1 with no `MODEL` record, `number_assumed` then true). A serial
    /// given twice is read. `model_spans` is each `MODEL` record's serial and the number
    /// of atoms in its span, in file order, an empty span included, as an `int64` array
    /// of shape `(spans, 2)`; it has no row for a file with no `MODEL` record. The decode
    /// runs GIL-released; raises `ValueError` on invalid UTF-8, a malformed record, a
    /// `MODEL` serial that is not an integer, or an atom outside every `MODEL` span in a
    /// file that has them.
    ///
    /// Limit keywords: `max_decoded_bytes`, for the bytes of strings the dict copies.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn parse_pdb(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("parse_pdb", limits, PDB_LIMITS)?;
        let rows = py
            .detach(move || decode_text(&data, decode_pdb_rows))
            .map_err(PyValueError::new_err)?;
        atom_array_dict(py, &rows, limits.bcif.max_decoded_bytes)
    }

    /// Group PDB text bytes as the PDB model readers do ([`check_pdb_models`]), with
    /// `max_models` the limit, building no atom. Raises `ValueError` for a serial given
    /// twice, more than `max_models` spans, an atom outside every span, and a `MODEL`
    /// serial or residue-name alias that does not read.
    #[pyfunction]
    #[pyo3(name = "_check_pdb_models", signature = (data, *, max_models))]
    fn check_pdb_models_py(py: Python<'_>, data: Vec<u8>, max_models: usize) -> PyResult<()> {
        let mut limits = Limits::default();
        limits.pdb.max_models = max_models;
        py.detach(move || decode_text(&data, |text| check_pdb_models(text, &limits)))
            .map_err(PyValueError::new_err)
    }

    /// `column`'s rows as a Python list of `str`. The rows of one dictionary entry are
    /// one `str` object, made once: a string the column holds once is not made again
    /// for each row that names it.
    fn str_list<'py>(py: Python<'py>, column: &StringColumn) -> PyResult<Bound<'py, PyList>> {
        PyList::new(py, column.map_entries(|s| PyString::new(py, s)))
    }

    /// Marshal an [`AtomArray`] into the full AtomWorks atom-site column dict: floats
    /// (`coord_x/y/z`, `b_factor`, `occupancy`, `charge`) as numpy `float64` (bit-exact —
    /// bit-exact); `res_id` (int32), `res_id_present` / `hetero` (bool) as numpy arrays; the
    /// string identity columns — both `label_*` and `auth_*`, plus `ins_code` / `alt_id` — as
    /// Python `str` lists ([`str_list`]), their rows' bytes at most `max_decoded_bytes`.
    /// Beside them, `model_num` per row, `number_assumed`, and a PDB file's `model_spans`.
    fn atom_array_dict(
        py: Python<'_>,
        rows: &Rows,
        max_decoded_bytes: usize,
    ) -> PyResult<Py<PyDict>> {
        let Rows {
            atoms,
            numbers: model_num,
            assumed,
            spans,
        } = rows;
        let dict = PyDict::new(py);
        let n = atoms.len();
        if model_num.len() != n {
            return Err(PyValueError::new_err(format!(
                "{} model numbers for {n} atoms",
                model_num.len()
            )));
        }
        let strings = [
            atoms.chain_id(),
            atoms.res_name(),
            atoms.atom_name(),
            atoms.element(),
            atoms.label_entity_id(),
            atoms.auth_seq_id(),
            atoms.atom_id(),
            atoms.ins_code(),
            atoms.alt_id(),
            atoms.auth_asym_id(),
        ];
        // A column stores each distinct string once and so do the lists below, but what
        // reads a list into an array or writes it out copies every row: the rows' bytes
        // are charged, as when each row was its own `str`.
        let bytes = strings
            .iter()
            .flat_map(|c| c.iter())
            .fold(0usize, |acc, s| acc.saturating_add(s.len()));
        if bytes > max_decoded_bytes {
            return Err(PyValueError::new_err(format!(
                "decoded size too large: {bytes} bytes of strings exceed the \
                 {max_decoded_bytes}-byte budget (max_decoded_bytes)"
            )));
        }
        dict.set_item("n", n)?;
        dict.set_item("model_num", column(py, model_num)?)?;
        dict.set_item("number_assumed", *assumed)?;
        if let Some(spans) = spans {
            // Each span's serial and atom count.
            let cells = spans
                .iter()
                .map(|&(serial, atoms)| {
                    i64::try_from(atoms)
                        .map(|atoms| [i64::from(serial), atoms])
                        .map_err(|e| PyValueError::new_err(e.to_string()))
                })
                .collect::<PyResult<Vec<[i64; 2]>>>()?;
            let cells = cells.as_flattened();
            dict.set_item("model_spans", packed(py, &[spans.len(), 2], cells)?)?;
        }
        // Coordinate + scalar float columns (numpy float64, bit-exact).
        dict.set_item("coord_x", column(py, atoms.coord_x())?)?;
        dict.set_item("coord_y", column(py, atoms.coord_y())?)?;
        dict.set_item("coord_z", column(py, atoms.coord_z())?)?;
        dict.set_item("b_factor", column(py, atoms.b_factor())?)?;
        dict.set_item("occupancy", column(py, atoms.occupancy())?)?;
        dict.set_item("charge", column(py, atoms.charge())?)?;
        // Residue index + presence + hetero flag (numpy int32 / bool).
        dict.set_item("res_id", column(py, atoms.res_id())?)?;
        dict.set_item("res_id_present", column(py, atoms.res_id_present())?)?;
        dict.set_item("hetero", column(py, atoms.hetero())?)?;
        // String identity columns (Python str lists), both label_* and auth_*.
        dict.set_item("chain_id", str_list(py, atoms.chain_id())?)?;
        dict.set_item("res_name", str_list(py, atoms.res_name())?)?;
        dict.set_item("atom_name", str_list(py, atoms.atom_name())?)?;
        dict.set_item("element", str_list(py, atoms.element())?)?;
        dict.set_item("label_entity_id", str_list(py, atoms.label_entity_id())?)?;
        dict.set_item("auth_seq_id", str_list(py, atoms.auth_seq_id())?)?;
        dict.set_item("atom_id", str_list(py, atoms.atom_id())?)?;
        dict.set_item("ins_code", str_list(py, atoms.ins_code())?)?;
        dict.set_item("alt_id", str_list(py, atoms.alt_id())?)?;
        dict.set_item("auth_asym_id", str_list(py, atoms.auth_asym_id())?)?;
        Ok(dict.into())
    }

    /// Reconstruct an [`AtomArray`] from a [`parse_atom_array`]-shaped column dict — the
    /// inverse of [`atom_array_dict`], feeding the writers. Each column is extracted
    /// leniently (a numpy array or a Python list both work); a missing column, a wrong
    /// length, or the model builder's own validation raises `ValueError`. Runs with the
    /// GIL held (it reads Python objects); the caller detaches for the formatting.
    fn atom_array_from_dict(dict: &Bound<'_, PyDict>) -> PyResult<AtomArray> {
        let get = |key: &str| -> PyResult<Bound<'_, PyAny>> {
            dict.get_item(key)?
                .ok_or_else(|| PyValueError::new_err(format!("missing column '{key}'")))
        };
        let floats = |key: &str| -> PyResult<Vec<f64>> { get(key)?.extract() };
        let strings = |key: &str| -> PyResult<StringColumn> {
            StringColumn::try_from(get(key)?.extract::<Vec<String>>()?)
                .map_err(|e| PyValueError::new_err(format!("{e}")))
        };
        let builder = AtomArrayBuilder {
            n: get("n")?.extract()?,
            chain_id: strings("chain_id")?,
            res_id: get("res_id")?.extract()?,
            res_id_present: get("res_id_present")?.extract()?,
            res_name: strings("res_name")?,
            atom_name: strings("atom_name")?,
            element: strings("element")?,
            hetero: get("hetero")?.extract()?,
            coord_x: floats("coord_x")?,
            coord_y: floats("coord_y")?,
            coord_z: floats("coord_z")?,
            b_factor: floats("b_factor")?,
            occupancy: floats("occupancy")?,
            charge: floats("charge")?,
            label_entity_id: strings("label_entity_id")?,
            auth_seq_id: strings("auth_seq_id")?,
            atom_id: strings("atom_id")?,
            ins_code: strings("ins_code")?,
            alt_id: strings("alt_id")?,
            auth_asym_id: strings("auth_asym_id")?,
            hierarchy: foldparse_model::Hierarchy::default(),
        };
        builder
            .build()
            .map_err(|e| PyValueError::new_err(format!("{e}")))
    }

    /// `ValueError` when the dict holds more than one model, by its `MODEL` spans or by its
    /// `model_num` column: the writers write one model.
    fn one_model(dict: &Bound<'_, PyDict>) -> PyResult<()> {
        if let Some(spans) = dict.get_item("model_spans")?
            && spans.len()? > 1
        {
            return Err(PyValueError::new_err(
                "more than one MODEL span; write each of split_models",
            ));
        }
        let Some(column) = dict.get_item("model_num")? else {
            return Ok(());
        };
        let nums: Vec<i32> = column.extract()?;
        match nums.split_first() {
            Some((first, rest)) if rest.iter().any(|m| m != first) => Err(PyValueError::new_err(
                "more than one model_num; write each of split_models",
            )),
            _ => Ok(()),
        }
    }

    /// The rows `altloc` (`"all"`, `"first"` or `"occupancy"`) keeps of a
    /// [`parse_atom_array`]-shaped column dict, in row order, as numpy `int64`: the rule
    /// of `foldparse_model::Altloc`, for the package's readers. Raises `ValueError` for
    /// another `altloc` or a malformed dict.
    #[pyfunction]
    #[pyo3(name = "_altloc_rows")]
    fn altloc_rows<'py>(
        py: Python<'py>,
        columns: &Bound<'py, PyDict>,
        altloc: &str,
    ) -> PyResult<Bound<'py, PyTuple>> {
        let policy = foldparse_model::Altloc::from_name(altloc).ok_or_else(|| {
            PyValueError::new_err(format!(
                "altloc must be 'all', 'first' or 'occupancy', not {altloc:?}"
            ))
        })?;
        let atoms = atom_array_from_dict(columns)?;
        let rows = atoms
            .altloc_rows(policy)
            .into_iter()
            .map(|row| i64::try_from(row).map_err(|e| PyValueError::new_err(e.to_string())))
            .collect::<PyResult<Vec<i64>>>()?;
        column(py, &rows)
    }

    /// Serialize a [`parse_atom_array`]-shaped column dict to **mmCIF text** bytes via the
    /// Rust `foldparse-mmcif` writer. `block` names the `data_` block (default
    /// `"structure"`). Column reconstruction + validation runs with the GIL held; the
    /// formatting runs GIL-released. Raises `ValueError` on a malformed column dict, more
    /// than one model, an invalid block name, or a value mmCIF text cannot carry (a
    /// newline, a number that is not finite, other than a NaN B or an unresolved atom's NaN
    /// coordinates, which are written `nan`).
    #[pyfunction]
    #[pyo3(signature = (columns, block = "structure".to_string()))]
    fn write_mmcif(
        py: Python<'_>,
        columns: &Bound<'_, PyDict>,
        block: String,
    ) -> PyResult<Py<PyBytes>> {
        one_model(columns)?;
        let arr = atom_array_from_dict(columns)?;
        let text = py
            .detach(move || foldparse_mmcif::to_mmcif(&arr, &block))
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(PyBytes::new(py, text.as_bytes()).into())
    }

    /// Serialize a column dict to **legacy fixed-column PDB text** bytes via `foldparse-pdb`.
    /// Same discipline as [`write_mmcif`]. (PDB's 80-column records cannot carry every
    /// mmCIF field, e.g. `label_entity_id`, so a PDB round-trip is lossy.) A two-character
    /// chain ID takes columns 21-22, an extension: wwPDB v3.30 gives the chain column 22
    /// alone, so a strict reader (biotite) keeps its second character. Raises
    /// `ValueError` for more than one model, a number that is not finite (a NaN B too: PDB
    /// cannot write one, and it is never written as 0), a value that does not fit its
    /// column, text that is not printable ASCII, or a digit as insertion code.
    #[pyfunction]
    fn write_pdb(py: Python<'_>, columns: &Bound<'_, PyDict>) -> PyResult<Py<PyBytes>> {
        one_model(columns)?;
        let arr = atom_array_from_dict(columns)?;
        let text = py
            .detach(move || foldparse_pdb::to_pdb(&arr))
            .map_err(|e| PyValueError::new_err(format!("{e}")))?;
        Ok(PyBytes::new(py, text.as_bytes()).into())
    }

    /// Re-encode BinaryCIF bytes to canonical BinaryCIF bytes (decode → encode). Named
    /// for what it is: `foldparse-binarycif` serializes a decoded `OwnedFile`, so this is
    /// a bytes-in/bytes-out canonicalization.
    /// GIL-released; raises `ValueError` on malformed input. Limit keywords:
    /// `max_decoded_bytes`, `max_decoded_bytes_per_input_byte`, `max_rows_per_input_byte`.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn reencode_bcif(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyBytes>> {
        let limits = limits_from("reencode_bcif", limits, BCIF_LIMITS)?;
        let out = py
            .detach(move || super::reencode_bcif(&data, &limits))
            .map_err(PyValueError::new_err)?;
        Ok(PyBytes::new(py, &out).into())
    }

    /// Marshal extracted [`CifCategories`](super::CifCategories) into the nested dict the
    /// Python `CifBlock` shim wraps: `{category: {"row_count": n, "columns": {item:
    /// {"values": [str], "mask": [bool]}}}}`. `mask[i]` is true where the source cell was
    /// present (not `.`/`?`). The cells of a BinaryCIF column that name one string are
    /// one `str` object ([`str_list`]).
    fn categories_to_dict(py: Python<'_>, cats: super::CifCategories) -> PyResult<Py<PyDict>> {
        let root = PyDict::new(py);
        for (name, row_count, columns) in cats {
            let category = PyDict::new(py);
            category.set_item("row_count", row_count)?;
            let cols = PyDict::new(py);
            for column in columns {
                let col = PyDict::new(py);
                match column.values {
                    CellTexts::Cells(values) => col.set_item("values", values)?,
                    CellTexts::Column(values) => col.set_item("values", str_list(py, &values)?)?,
                }
                col.set_item("mask", column.present)?;
                cols.set_item(column.name, col)?;
            }
            category.set_item("columns", cols)?;
            root.set_item(name, category)?;
        }
        Ok(root.into())
    }

    /// Extract the mmCIF **text** categories of the first data block as the nested
    /// dict backing the `CifBlock` shim — `entity`, `entity_poly`,
    /// `struct_conn`, `pdbx_struct_assembly_gen`, `pdbx_struct_oper_list`, `entry`, and
    /// every other category AtomWorks reads directly. `categories` restricts to named
    /// categories (no leading underscore); `None` returns all. GIL-released. Limit
    /// keywords: `max_line_len`, `max_name_len`, `max_code_len`.
    #[pyfunction]
    #[pyo3(signature = (data, categories = None, **limits))]
    fn mmcif_categories(
        py: Python<'_>,
        data: Vec<u8>,
        categories: Option<Vec<String>>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("mmcif_categories", limits, MMCIF_CATEGORY_LIMITS)?;
        let cats = py
            .detach(move || {
                decode_text(&data, |text| {
                    super::extract_mmcif_categories(text, categories.as_deref(), &limits)
                })
            })
            .map_err(PyValueError::new_err)?;
        categories_to_dict(py, cats)
    }

    /// Extract the BinaryCIF categories of the first data block as the same nested dict —
    /// the bcif sibling of [`mmcif_categories`], decoding each column's cells to strings.
    /// Limit keywords: `max_decoded_bytes`, `max_decoded_bytes_per_input_byte`,
    /// `max_rows_per_input_byte`.
    #[pyfunction]
    #[pyo3(signature = (data, categories = None, **limits))]
    fn bcif_categories(
        py: Python<'_>,
        data: Vec<u8>,
        categories: Option<Vec<String>>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("bcif_categories", limits, BCIF_LIMITS)?;
        let cats = py
            .detach(move || super::extract_bcif_categories(&data, categories.as_deref(), &limits))
            .map_err(PyValueError::new_err)?;
        categories_to_dict(py, cats)
    }

    /// Build the atom37 result dict from a projection: `n_res`, `coords` (numpy
    /// `float64`, flat `n_res*37*3` — reshape to `(n_res, 37, 3)`; `NaN` where a slot
    /// is empty), `mask` (numpy `bool`, `n_res*37`; `False` for an empty slot and for an
    /// unresolved atom, occupancy not positive or a non-finite coordinate), and
    /// `res_names` (list, [`str_list`]), its residues' bytes at most `max_decoded_bytes`.
    fn atom37_dict(
        py: Python<'_>,
        proj: &foldparse_model::Atom37,
        max_decoded_bytes: usize,
    ) -> PyResult<Py<PyDict>> {
        let res_names = proj.res_names();
        // The projection holds each name once and so does the list below, but what
        // reads the list into an array copies every residue's: the residues' bytes
        // are charged, as when each was its own `str`.
        let bytes = res_names
            .iter()
            .fold(0usize, |acc, s| acc.saturating_add(s.len()));
        if bytes > max_decoded_bytes {
            return Err(PyValueError::new_err(format!(
                "decoded size too large: {bytes} bytes of strings exceed the \
                 {max_decoded_bytes}-byte budget (max_decoded_bytes)"
            )));
        }
        let dict = PyDict::new(py);
        dict.set_item("n_res", proj.n_res())?;
        dict.set_item("coords", column(py, proj.coords())?)?;
        dict.set_item("mask", column(py, proj.mask())?)?;
        dict.set_item("res_names", str_list(py, res_names)?)?;
        Ok(dict.into())
    }

    /// Project BinaryCIF bytes of one model into the **AF2 protein** atom37 tensor, `MSE`
    /// projected as `MET` ([`atom37_dict`] for the returned shape). Runs GIL-released.
    /// An ensemble, in this and the other two projections, is a `ValueError`, as is more
    /// than `max_residues` rows (default 524,288). The other limit keywords of the three are
    /// `max_decoded_bytes`, `max_decoded_bytes_per_input_byte`, `max_rows_per_input_byte`.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn atom37(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("atom37", limits, ATOM37_LIMITS)?;
        let proj = py
            .detach(move || decode_atom37(&data, &limits))
            .map_err(PyValueError::new_err)?;
        atom37_dict(py, &proj, limits.bcif.max_decoded_bytes)
    }

    /// Project BinaryCIF bytes of one model into the **nucleic-acid** atom37 tensor.
    /// GIL-released.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn na_atom37(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("na_atom37", limits, ATOM37_LIMITS)?;
        let proj = py
            .detach(move || decode_na_atom37(&data, &limits))
            .map_err(PyValueError::new_err)?;
        atom37_dict(py, &proj, limits.bcif.max_decoded_bytes)
    }

    /// Project BinaryCIF bytes of one model into the **unified** (protein + nucleic-acid)
    /// atom37 tensor: the slot map only, with no token class index and no `<M>`, `UNK` or
    /// `<A>` classes (`foldparse_model::unified_atom37`). GIL-released.
    #[pyfunction]
    #[pyo3(signature = (data, **limits))]
    fn unified_atom37(
        py: Python<'_>,
        data: Vec<u8>,
        limits: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyDict>> {
        let limits = limits_from("unified_atom37", limits, ATOM37_LIMITS)?;
        let proj = py
            .detach(move || decode_unified_atom37(&data, &limits))
            .map_err(PyValueError::new_err)?;
        atom37_dict(py, &proj, limits.bcif.max_decoded_bytes)
    }

    /// Convert borrowed FASTA/MSA records into owned `(header, sequence)` tuples so the
    /// result can leave the GIL-released closure.
    fn owned_records(records: Vec<foldparse_msa::Record<'_>>) -> Vec<(String, String)> {
        records
            .into_iter()
            .map(|r| {
                (
                    r.header.to_string(),
                    String::from_utf8_lossy(&r.sequence).into_owned(),
                )
            })
            .collect()
    }

    /// Parse FASTA text into a list of `(header, sequence)` tuples, GIL-released.
    /// Malformed input (residue data before the first `>`, or no records) raises
    /// `ValueError`.
    #[pyfunction]
    fn parse_fasta(py: Python<'_>, text: String) -> PyResult<Vec<(String, String)>> {
        py.detach(move || foldparse_msa::parse_fasta(&text).map(owned_records))
            .map_err(|e| PyValueError::new_err(format!("{e}")))
    }

    /// Parse an a3m MSA into a list of `(header, aligned_sequence)` tuples: lowercase
    /// insertion columns are dropped so the rows are rectangular. GIL-released; malformed
    /// input raises `ValueError`.
    #[pyfunction]
    fn parse_a3m(py: Python<'_>, text: String) -> PyResult<Vec<(String, String)>> {
        py.detach(move || foldparse_msa::parse_a3m(&text).map(owned_records))
            .map_err(|e| PyValueError::new_err(format!("{e}")))
    }

    /// Parse one Stockholm alignment into a list of `(name, aligned_sequence)` tuples
    /// (multi-block concatenated, `#`-markup skipped, `//`-terminated). GIL-released;
    /// malformed input, and a multi-family file (a second alignment after `//`), raise
    /// `ValueError`.
    #[pyfunction]
    fn parse_stockholm(py: Python<'_>, text: String) -> PyResult<Vec<(String, String)>> {
        py.detach(move || foldparse_msa::parse_stockholm(&text).map(owned_records))
            .map_err(|e| PyValueError::new_err(format!("{e}")))
    }

    /// Encode a residue sequence to token indices as a numpy `uint8` array: each residue
    /// maps to its 0-based position in `alphabet`, or to `unknown` if the alphabet does
    /// not contain it (gaps, `X`, non-standard residues).
    #[pyfunction]
    fn encode_sequence<'py>(
        py: Python<'py>,
        sequence: &str,
        alphabet: &str,
        unknown: u8,
    ) -> PyResult<Bound<'py, PyTuple>> {
        let tokens = foldparse_msa::encode(sequence.as_bytes(), alphabet.as_bytes(), unknown);
        column(py, &tokens)
    }

    /// Encode an aligned MSA (a list of equal-width sequences) into a 2-D numpy `uint8`
    /// token matrix of shape `(n_sequences, n_columns)`. Each residue maps to its 0-based
    /// position in `alphabet`, else `unknown`. Raises `ValueError` on an empty or ragged
    /// alignment. The per-row encoding runs with the GIL released.
    #[pyfunction]
    fn encode_msa(
        py: Python<'_>,
        sequences: Vec<String>,
        alphabet: String,
        unknown: u8,
    ) -> PyResult<Bound<'_, PyTuple>> {
        let Some(first) = sequences.first() else {
            return Err(PyValueError::new_err("empty MSA"));
        };
        let width = first.len();
        if sequences.iter().any(|s| s.len() != width) {
            return Err(PyValueError::new_err(
                "ragged alignment: MSA rows differ in width",
            ));
        }
        let n = sequences.len();
        let alphabet = alphabet.into_bytes();
        let flat = py.detach(move || {
            let mut flat: Vec<u8> = Vec::with_capacity(n.saturating_mul(width));
            for sequence in &sequences {
                flat.extend(foldparse_msa::encode(
                    sequence.as_bytes(),
                    &alphabet,
                    unknown,
                ));
            }
            flat
        });
        packed(py, &[n, width], &flat)
    }

    /// The compiled extension, imported as `foldparse._core` (the Python
    /// package re-exports these + adds the biotite reconstruction).
    #[pymodule]
    #[pyo3(name = "_core")]
    fn core_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add(
            "__doc__",
            "foldParse core — structure readers and writers, AtomArray columns, atom37, \
             and sequence readers",
        )?;
        m.add_function(wrap_pyfunction!(parse_atom_array, m)?)?;
        m.add_function(wrap_pyfunction!(parse_assembly, m)?)?;
        m.add_function(wrap_pyfunction!(parse_mmcif, m)?)?;
        m.add_function(wrap_pyfunction!(parse_pdb, m)?)?;
        m.add_function(wrap_pyfunction!(check_pdb_models_py, m)?)?;
        m.add_function(wrap_pyfunction!(write_mmcif, m)?)?;
        m.add_function(wrap_pyfunction!(write_pdb, m)?)?;
        m.add_function(wrap_pyfunction!(reencode_bcif, m)?)?;
        m.add_function(wrap_pyfunction!(mmcif_categories, m)?)?;
        m.add_function(wrap_pyfunction!(bcif_categories, m)?)?;
        m.add_function(wrap_pyfunction!(atom37, m)?)?;
        m.add_function(wrap_pyfunction!(na_atom37, m)?)?;
        m.add_function(wrap_pyfunction!(unified_atom37, m)?)?;
        m.add_function(wrap_pyfunction!(altloc_rows, m)?)?;
        // The decode budget's defaults, which the biotite conversions also charge to.
        m.add("_MAX_DECODED_BYTES", foldparse_binarycif::MAX_DECODED_BYTES)?;
        // The readers' model limit, which the package's grouping of a column dict keeps.
        m.add("_MAX_MODELS", foldparse_binarycif::MAX_MODELS)?;
        m.add(
            "_MAX_DECODED_BYTES_PER_INPUT_BYTE",
            foldparse_binarycif::MAX_DECODED_BYTES_PER_INPUT_BYTE,
        )?;
        // Sequence reader (foldparse-msa).
        m.add(
            "PROTEIN_ALPHABET",
            core::str::from_utf8(foldparse_msa::PROTEIN_ALPHABET).unwrap_or("ACDEFGHIKLMNPQRSTVWY"),
        )?;
        m.add(
            "MSA_ALPHABET",
            core::str::from_utf8(foldparse_msa::MSA_ALPHABET).unwrap_or("ACDEFGHIKLMNPQRSTVWY-"),
        )?;
        m.add_function(wrap_pyfunction!(parse_fasta, m)?)?;
        m.add_function(wrap_pyfunction!(parse_a3m, m)?)?;
        m.add_function(wrap_pyfunction!(parse_stockholm, m)?)?;
        m.add_function(wrap_pyfunction!(encode_sequence, m)?)?;
        m.add_function(wrap_pyfunction!(encode_msa, m)?)?;
        Ok(())
    }
}
