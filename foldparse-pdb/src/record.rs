// SPDX-License-Identifier: BSD-3-Clause
//! The legacy PDB `ATOM`/`HETATM` record parser (tested tier): fixed 80-column
//! records → the shared [`AtomArray`], the same model `foldparse-binarycif` and
//! `foldparse-mmcif` produce. Columns (1-based, wwPDB v3.30): serial 7–11, name
//! 13–16, altLoc 17, resName 18–20, chainID 22 (21–22 for two-char), resSeq 23–26,
//! iCode 27, x/y/z 31–54, occupancy 55–60, B 61–66, element 77–78, charge 79–80.
//!
//! PDB is author-numbered — there is no label/auth split — so `label_*` and `auth_*`
//! map to the same field. The serial and resSeq are [`crate::hybrid_36`]-decoded (the
//! one proved sub-step); everything else is column slicing + float parsing, so this
//! is **tested**, never proved.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;

use foldparse_model::{
    AtomArray, AtomArrayBuilder, Hierarchy, Model, ModelError, ModelNumbers, ModelSelector,
    StringColumn, misplaced_nan, select_model,
};

use crate::Hybrid36Error;

/// An error parsing a PDB file. Never panics.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PdbError {
    /// A hybrid-36 serial or resSeq field on record `record` (1-based) was malformed.
    #[non_exhaustive]
    Hybrid36 {
        /// The 1-based record (line) number.
        record: usize,
        /// Which field — `"serial"` or `"resSeq"`.
        field: &'static str,
        /// The underlying codec error.
        source: Hybrid36Error,
    },
    /// A numeric field on record `record` (1-based) is present but unusable.
    #[non_exhaustive]
    InvalidValue {
        /// The 1-based record (line) number.
        record: usize,
        /// Which field, e.g. `"x"` or `"occupancy"`.
        field: &'static str,
    },
    /// The shared model rejected the built columns (e.g. inconsistent length).
    Model(ModelError),
    /// [`parse`] was given an ensemble: more than one `MODEL` record. Read it with
    /// [`parse_models`], which returns each model as its own array.
    #[non_exhaustive]
    MultipleModels {
        /// The number of `MODEL` records.
        models: usize,
    },
    /// In a file with `MODEL` records, an `ATOM`/`HETATM` record lay outside every
    /// `MODEL` … `ENDMDL` span, so it belongs to no model.
    #[non_exhaustive]
    AtomOutsideModel {
        /// The 1-based record (line) number.
        record: usize,
    },
    /// A `MODEL` record whose serial is not a 32-bit integer. The serial is columns
    /// 11–14 in the format; the reader takes the whole rest of the line after `MODEL`,
    /// trimmed, so a wider serial reads and anything else after it is refused.
    #[non_exhaustive]
    InvalidModelSerial {
        /// The 1-based record (line) number.
        record: usize,
    },
    /// Two `MODEL` records carry the same serial, adjacent or not: the file does not say
    /// whether their atoms are one model or two. [`parse_rows`] still reads every atom
    /// with its serial.
    #[non_exhaustive]
    DuplicateModelSerial {
        /// The serial given twice.
        serial: i32,
    },
    /// [`parse`], [`parse_model`] or [`parse_models`] found more than `max` `MODEL`
    /// records.
    #[non_exhaustive]
    TooManyModels {
        /// The limit in force: `max_models` of [`Limits`], by default [`MAX_MODELS`].
        max: usize,
    },
    /// [`parse_model`] was asked for a model the file does not hold.
    #[non_exhaustive]
    ModelNotFound {
        /// The model asked for.
        selector: ModelSelector,
        /// The serials of the file's `MODEL` records in file order, or `[1]` for a file
        /// with none; at most `max_models` of them.
        present: Vec<i32>,
    },
    /// Two `HETNAM` records give one residue-name alias different names, so the file
    /// does not say which residue the alias stands for.
    #[non_exhaustive]
    ConflictingAlias {
        /// The 1-based record (line) number of the second of the two.
        record: usize,
    },
}

/// The most models [`parse_models`] returns, by default.
pub const MAX_MODELS: usize = 10_000;

/// The PDB reader's input limits. Each defaults to the constant it names. Raise one
/// to read a file that is over it; lower it for untrusted input. A refusal names the
/// field and the value in force.
///
/// ```
/// let mut limits = foldparse_pdb::Limits::default();
/// limits.max_models = 1;
/// let refused = foldparse_pdb::parse_models_with_limits("MODEL 1\nMODEL 2\n", limits);
/// assert_eq!(
///     refused.unwrap_err().to_string(),
///     "reached 2 MODEL records, over max_models (1)"
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The most `MODEL` records [`parse_models_with_limits`] reads. Default
    /// [`MAX_MODELS`].
    pub max_models: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_models: MAX_MODELS,
        }
    }
}

impl core::fmt::Display for PdbError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Hybrid36 {
                record,
                field,
                source,
            } => write!(
                f,
                "record {record}: malformed hybrid-36 `{field}` field: {source}"
            ),
            Self::InvalidValue { record, field } => {
                write!(
                    f,
                    "record {record}: `{field}` is missing or not a finite number"
                )?;
                if ["x", "y", "z", "occupancy", "B"].contains(field) {
                    f.write_str(
                        "; nan is read only in B and in the coordinates of an unresolved \
                         atom (all three nan, occupancy 0)",
                    )?;
                }
                Ok(())
            }
            Self::Model(e) => write!(f, "model rejected the built columns: {e}"),
            Self::MultipleModels { models } => write!(
                f,
                "{models} MODEL records: an ensemble, read one with parse_model, every one \
                 with parse_models, or every atom with parse_rows"
            ),
            Self::AtomOutsideModel { record } => {
                write!(f, "record {record}: atom outside every MODEL/ENDMDL span")
            }
            Self::InvalidModelSerial { record } => {
                write!(f, "record {record}: MODEL serial is not a 32-bit integer")
            }
            Self::DuplicateModelSerial { serial } => write!(
                f,
                "two MODEL records carry serial {serial}, so its atoms are not one model; \
                 parse_rows reads every atom with its serial"
            ),
            Self::TooManyModels { max } => write!(
                f,
                "reached {} MODEL records, over max_models ({max})",
                max.saturating_add(1)
            ),
            Self::ModelNotFound { selector, present } => write!(
                f,
                "no model {selector}; the file's models, in file order: {}",
                ModelNumbers(present)
            ),
            Self::ConflictingAlias { record } => write!(
                f,
                "record {record}: HETNAM gives a residue-name alias a second, different name"
            ),
        }
    }
}

impl core::error::Error for PdbError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Hybrid36 { source, .. } => Some(source),
            Self::Model(e) => Some(e),
            Self::InvalidValue { .. }
            | Self::MultipleModels { .. }
            | Self::AtomOutsideModel { .. }
            | Self::InvalidModelSerial { .. }
            | Self::DuplicateModelSerial { .. }
            | Self::TooManyModels { .. }
            | Self::ModelNotFound { .. }
            | Self::ConflictingAlias { .. } => None,
        }
    }
}

/// One model's `ATOM`/`HETATM` records: (1-based record number, line).
type Records<'a> = Vec<(usize, &'a str)>;

/// A file's residue-name aliases: each alias and the name it stands for (see [`alias`]).
type Aliases<'a> = BTreeMap<&'a str, &'a str>;

/// A file's atom records grouped by `MODEL`.
struct Grouped<'a> {
    /// The models in file order: each `MODEL` serial and the atoms in its span.
    models: Vec<(i32, Records<'a>)>,
    /// Atoms outside every `MODEL` … `ENDMDL` span (all of them, in a file with no
    /// `MODEL` record).
    loose: Records<'a>,
    /// The aliases the file's `HETNAM` records define, wherever they are in it.
    aliases: Aliases<'a>,
}

/// Group the `ATOM`/`HETATM` records by `MODEL` and collect the residue-name aliases.
/// A span runs from a `MODEL` record to its `ENDMDL`, or, leniently (the format requires
/// the `ENDMDL`), to the next `MODEL` if the `ENDMDL` is missing.
///
/// With `max_models`, the grouping rule of the model readers: in file order, a serial an
/// earlier `MODEL` record had is [`PdbError::DuplicateModelSerial`] and a `MODEL` record
/// past `max_models` is [`PdbError::TooManyModels`], each found before the model is made.
/// Without it, [`parse_rows`]'s: every `MODEL` record is kept.
///
/// # Errors
/// [`PdbError::InvalidModelSerial`] for a `MODEL` record whose serial is not an `i32`;
/// [`PdbError::ConflictingAlias`] for an alias given two names; and, with `max_models`,
/// the two above.
fn group(input: &str, max_models: Option<usize>) -> Result<Grouped<'_>, PdbError> {
    let mut models: Vec<(i32, Records<'_>)> = Vec::new();
    let mut loose: Records<'_> = Vec::new();
    let mut aliases = Aliases::new();
    let mut seen = BTreeSet::new();
    let mut open = false;
    for (idx, line) in input.lines().enumerate() {
        let record = idx.saturating_add(1);
        match field(line, 0, 6) {
            "MODEL" => {
                // The serial is columns 11–14; reading the whole rest of the line keeps
                // a serial past 9999 (which overflows those columns) intact.
                let serial = line
                    .get(6..)
                    .unwrap_or("")
                    .trim_ascii()
                    .parse::<i32>()
                    .map_err(|_not_an_integer| PdbError::InvalidModelSerial { record })?;
                if let Some(max) = max_models {
                    if !seen.insert(serial) {
                        return Err(PdbError::DuplicateModelSerial { serial });
                    }
                    if models.len() >= max {
                        return Err(PdbError::TooManyModels { max });
                    }
                }
                models.push((serial, Vec::new()));
                open = true;
            }
            "ENDMDL" => open = false,
            "ATOM" | "HETATM" => match models.last_mut() {
                Some((_, atoms)) if open => atoms.push((record, line)),
                _ => loose.push((record, line)),
            },
            "HETNAM" => {
                if let Some((short, name)) = alias(line)
                    && aliases
                        .insert(short, name)
                        .is_some_and(|first| first != name)
                {
                    return Err(PdbError::ConflictingAlias { record });
                }
            }
            _ => {}
        }
    }
    Ok(Grouped {
        models,
        loose,
        aliases,
    })
}

/// The alias a `HETNAM` record defines, as `(alias, name)`. A residue name longer than
/// three characters does not fit columns 18–20 of an atom record, so the tilde-hetnam
/// extension writes a three-character alias starting with `~` there, and the name it
/// stands for in columns 72–79 of the alias's `HETNAM` record (hetID, columns 12–14),
/// after a blank column 71 that sets it off from the record's text. `None` for the
/// `HETNAM` record of any other residue, or with no name there.
fn alias(line: &str) -> Option<(&str, &str)> {
    let short = field(line, 11, 14);
    let name = field(line, 71, 79);
    let set_off = raw_field(line, 70, 71) == " ";
    (short.starts_with('~') && set_off && !name.is_empty()).then_some((short, name))
}

/// Parse the `ATOM`/`HETATM` records of a single-model PDB file into an [`AtomArray`].
/// **Every other record type is skipped**, including `TER`, `CONECT`, `CRYST1`,
/// `SEQRES`, `ANISOU` and the remarks/annotation records, with one exception.
///
/// **Long residue names.** A `HETNAM` record that names what a `~` alias stands for
/// (the tilde-hetnam extension: the name in columns 72–79) is read: a residue written
/// as that alias gets the full name, in every model, wherever the record is in the
/// file. An alias with no such record is kept as written.
///
/// **Ensembles are refused, not merged.** A file with more than one `MODEL` record is
/// [`PdbError::MultipleModels`]: read one model with [`parse_model`], every model with
/// [`parse_models`], or every atom with [`parse_rows`]. A file with one `MODEL` record,
/// or none, is read whole. This is [`parse_model`] with [`ModelSelector::Only`], without
/// the serial.
///
/// **Numbers.** A blank occupancy reads 1.0 and a blank B 0.0. In the fixed columns a blank
/// x, y or z is an error (the wide resSeq form reads them by whitespace and cannot see a
/// blank one), as is a record cut off before x, and so is any of the five that is not a
/// finite number, with two exceptions: a `nan` B reads as NaN on any atom, and an
/// unresolved atom, x, y and z all `nan` and an occupancy of 0 (how AtomWorks marks one),
/// reads with NaN coordinates. Range is not checked: an occupancy of 2 or a negative B
/// reads as written.
///
/// **Connectivity note:** `CONECT` is skipped, so the returned array carries no bonds.
///
/// # Errors
/// [`PdbError::MultipleModels`] for an ensemble; [`PdbError::AtomOutsideModel`] for an
/// atom outside the file's one `MODEL` span; [`PdbError::InvalidModelSerial`] for a
/// malformed `MODEL` record; [`PdbError::ConflictingAlias`] for an alias that two
/// `HETNAM` records give different names; [`PdbError::Hybrid36`] if a serial/resSeq
/// field is not a valid hybrid-36 literal; [`PdbError::InvalidValue`] for a numeric
/// field that is present but unusable; [`PdbError::Model`] if a built column is
/// invalid; and [`PdbError::DuplicateModelSerial`] and [`PdbError::TooManyModels`] as in
/// [`parse_models`].
pub fn parse(input: &str) -> Result<AtomArray, PdbError> {
    parse_model(input, ModelSelector::Only).map(|model| model.atoms)
}

/// [`parse_models_with_limits`] with the default [`Limits`].
///
/// # Errors
/// As [`parse_models_with_limits`].
pub fn parse_models(input: &str) -> Result<Vec<Model>, PdbError> {
    parse_models_with_limits(input, Limits::default())
}

/// Parse every model of a PDB file: one [`Model`] per `MODEL` record, in file order,
/// numbered by the record's serial as written, in any order, each once. A model is the
/// span from a `MODEL` record to its `ENDMDL`, or to the next `MODEL` if the `ENDMDL` is
/// missing; a span with no atoms is an empty model. A file with no `MODEL` record is one
/// model, taken to be numbered 1, with [`Model::number_assumed`] set, and an empty input
/// is one empty model. Records other than `ATOM`/`HETATM` are
/// skipped, as in [`parse`].
///
/// A serial given twice is refused, even on adjacent spans: the file does not say
/// whether their atoms are one model or two. [`parse_rows`] still reads every atom.
///
/// # Errors
/// [`PdbError::AtomOutsideModel`] if, in a file with `MODEL` records, an atom lies
/// outside every `MODEL` … `ENDMDL` span; [`PdbError::InvalidModelSerial`] for a
/// malformed `MODEL` record; in file order, [`PdbError::DuplicateModelSerial`] for a
/// serial given twice and [`PdbError::TooManyModels`] for more than `limits.max_models`
/// `MODEL` records, whichever comes first; [`PdbError::ConflictingAlias`] as in
/// [`parse`]; and the per-record errors of [`parse`].
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "moves AtomArray values, about 1 KB of column headers each, no column data; \
                  under the threshold on the 32-bit no_std target"
    )
)]
pub fn parse_models_with_limits(input: &str, limits: Limits) -> Result<Vec<Model>, PdbError> {
    let Spans {
        models,
        assumed,
        aliases,
    } = spans(input, limits)?;
    models
        .iter()
        .map(|(serial, atoms)| Ok(Model::new(*serial, assumed, build(atoms, &aliases)?)))
        .collect()
}

/// [`parse_model_with_limits`] with the default [`Limits`].
///
/// # Errors
/// As [`parse_model_with_limits`].
pub fn parse_model(input: &str, selector: ModelSelector) -> Result<Model, PdbError> {
    parse_model_with_limits(input, selector, Limits::default())
}

/// Parse one model of a PDB file, as [`parse_models_with_limits`] would return it, with
/// its serial. Every model is built, to check its records, and only this one kept, so
/// the peak is this model and one other, not every model at once.
///
/// Every `MODEL` record is read whatever `selector` names, so a numbering
/// [`parse_models`] refuses, this refuses for every selector. A selector that names no
/// model is [`PdbError::ModelNotFound`] before any atom record is read; otherwise every
/// record is read, as [`parse_models`] reads it. [`ModelSelector::Only`] refuses an
/// ensemble ([`PdbError::MultipleModels`]); [`ModelSelector::Number`] is checked against
/// the file's serials even when it holds one model. A model's position counts every
/// `MODEL` record, an empty span's included.
///
/// # Errors
/// [`PdbError::MultipleModels`] for an ensemble read with [`ModelSelector::Only`];
/// [`PdbError::ModelNotFound`] if no model is the one `selector` names; and the errors of
/// [`parse_models_with_limits`].
#[expect(
    clippy::large_stack_frames,
    reason = "builds each model and keeps one, AtomArray values of about 1 KB of column \
              headers each, no column data"
)]
pub fn parse_model_with_limits(
    input: &str,
    selector: ModelSelector,
    limits: Limits,
) -> Result<Model, PdbError> {
    let Spans {
        models,
        assumed,
        aliases,
    } = spans(input, limits)?;
    let numbers = || models.iter().map(|&(serial, _)| serial);
    if selector == ModelSelector::Only && models.len() > 1 {
        return Err(PdbError::MultipleModels {
            models: models.len(),
        });
    }
    let Some(index) = select_model(numbers(), selector) else {
        return Err(PdbError::ModelNotFound {
            selector,
            present: numbers().collect(),
        });
    };
    let mut selected = None;
    for (i, (serial, atoms)) in models.iter().enumerate() {
        let built = build(atoms, &aliases)?;
        if i == index {
            selected = Some(Model::new(*serial, assumed, built));
        }
    }
    // `index` is a position among `models`, so the loop met it.
    selected.ok_or(PdbError::ModelNotFound {
        selector,
        present: Vec::new(),
    })
}

/// Each model of a PDB file as [`parse_models_with_limits`] groups it: the serial and
/// the number of `ATOM`/`HETATM` records in its span, in file order, an empty span
/// included, without reading any atom record. Its errors are the grouping's; a record
/// that does not read is found by [`parse_rows`] or the model readers. Where the grouping
/// reads a file with `MODEL` records, these are [`Rows::spans`]; a file with none is one
/// span numbered 1 here and none there.
///
/// # Errors
/// [`PdbError::InvalidModelSerial`], [`PdbError::ConflictingAlias`],
/// [`PdbError::DuplicateModelSerial`], [`PdbError::TooManyModels`] and
/// [`PdbError::AtomOutsideModel`], as in [`parse_models_with_limits`].
pub fn model_spans(input: &str, limits: Limits) -> Result<Vec<(i32, usize)>, PdbError> {
    let Spans { models, .. } = spans(input, limits)?;
    Ok(span_list(&models))
}

/// Every atom of a PDB file, as [`parse_rows`] reads it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Rows {
    /// Every `ATOM`/`HETATM` record, in file order.
    pub atoms: AtomArray,
    /// Each atom's model number: its `MODEL` record's serial, or 1 in a file with none.
    pub serials: Vec<i32>,
    /// Each `MODEL` record, in file order: its serial and the number of atoms in its span,
    /// 0 for an empty span. Empty for a file with no `MODEL` record, whose number 1 is
    /// assumed.
    pub spans: Vec<(i32, usize)>,
}

/// Parse every `ATOM`/`HETATM` record of a PDB file into one [`AtomArray`], in file
/// order, beside each atom's serial and the `MODEL` spans they lie in ([`Rows`]). The raw
/// layer: it groups nothing and refuses no repeated serial, so a file [`parse_models`]
/// refuses for a serial given twice is read here, and its spans say where each model ends:
/// two adjacent spans with one serial, an empty span, and frames that repeat a serial stay
/// apart.
///
/// # Errors
/// [`PdbError::AtomOutsideModel`], [`PdbError::InvalidModelSerial`],
/// [`PdbError::ConflictingAlias`] and the per-record errors, as in [`parse_models`].
#[expect(
    clippy::large_stack_frames,
    reason = "builds and moves one AtomArray, about 1 KB of column headers, no column data"
)]
pub fn parse_rows(input: &str) -> Result<Rows, PdbError> {
    let Grouped {
        models,
        loose,
        aliases,
    } = group(input, None)?;
    if models.is_empty() {
        let atoms = build(&loose, &aliases)?;
        let n = atoms.len();
        return Ok(Rows {
            atoms,
            serials: vec![1; n],
            spans: Vec::new(),
        });
    }
    if let Some(&(record, _)) = loose.first() {
        return Err(PdbError::AtomOutsideModel { record });
    }
    let records: Records<'_> = models
        .iter()
        .flat_map(|(_, atoms)| atoms.iter().copied())
        .collect();
    let serials: Vec<i32> = models
        .iter()
        .flat_map(|(serial, atoms)| core::iter::repeat_n(*serial, atoms.len()))
        .collect();
    let atoms = build(&records, &aliases)?;
    if atoms.len() != serials.len() {
        return Err(PdbError::Model(ModelError::column_length_mismatch(
            "model_num",
            atoms.len(),
            serials.len(),
        )));
    }
    Ok(Rows {
        atoms,
        serials,
        spans: span_list(&models),
    })
}

/// Each span's serial and atom count, in file order.
fn span_list(models: &[(i32, Records<'_>)]) -> Vec<(i32, usize)> {
    models
        .iter()
        .map(|(serial, atoms)| (*serial, atoms.len()))
        .collect()
}

/// A file's models for the model readers: each serial and its atom records, whether
/// the serial is assumed, and the file's aliases.
struct Spans<'a> {
    models: Vec<(i32, Records<'a>)>,
    assumed: bool,
    aliases: Aliases<'a>,
}

/// [`group`] under `limits`, then one model numbered 1, assumed, for a file with no
/// `MODEL` record (that one model counts against `max_models` too), or
/// [`PdbError::AtomOutsideModel`] for an atom outside the spans of a file that has them.
fn spans(input: &str, limits: Limits) -> Result<Spans<'_>, PdbError> {
    let Grouped {
        models,
        loose,
        aliases,
    } = group(input, Some(limits.max_models))?;
    if models.is_empty() {
        if limits.max_models == 0 {
            return Err(PdbError::TooManyModels { max: 0 });
        }
        return Ok(Spans {
            models: vec![(1, loose)],
            assumed: true,
            aliases,
        });
    }
    if let Some(&(record, _)) = loose.first() {
        return Err(PdbError::AtomOutsideModel { record });
    }
    Ok(Spans {
        models,
        assumed: false,
        aliases,
    })
}

/// Build one [`AtomArray`] from `ATOM`/`HETATM` records, each residue-name alias in
/// `aliases` read as the name it stands for.
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::large_stack_frames,
        reason = "builds an AtomArray from about twenty columns: the unoptimised frame holds each \
                  column's header and Result once per call, no column data; under the threshold \
                  on the 32-bit no_std target"
    )
)]
fn build<'a>(records: &[(usize, &'a str)], aliases: &Aliases<'a>) -> Result<AtomArray, PdbError> {
    let mut serials: Vec<i32> = Vec::new();
    let mut res_seqs: Vec<i32> = Vec::new();
    let mut hetero: Vec<bool> = Vec::new();
    let mut coord_x: Vec<f64> = Vec::new();
    let mut coord_y: Vec<f64> = Vec::new();
    let mut coord_z: Vec<f64> = Vec::new();
    let mut occupancy: Vec<f64> = Vec::new();
    let mut b_factor: Vec<f64> = Vec::new();
    let mut charge: Vec<f64> = Vec::new();
    let mut chains: Vec<&str> = Vec::new();
    let mut res_names: Vec<&str> = Vec::new();
    let mut atom_names: Vec<&str> = Vec::new();
    let mut elements: Vec<&str> = Vec::new();
    let mut ins_codes: Vec<&str> = Vec::new();
    let mut alt_ids: Vec<&str> = Vec::new();

    for &(record, line) in records {
        let Some(is_het) = record_kind(line) else {
            continue;
        };
        let serial = decode_field(line, 6, 11).map_err(|source| PdbError::Hybrid36 {
            record,
            field: "serial",
            source,
        })?;

        let overflow = is_reseq_overflow(line);
        let (res_seq, cx, cy, cz, occ, bf) = numbers(line, record, overflow)?;

        // Element: fall back to inferring it from the atom-name columns when the element
        // column (77–78) is blank: wwPDB format v3.30 right-justifies the element symbol in
        // columns 13–14 of the atom name, so it can be read from there.
        let element = field(line, 76, 78);
        let element = if element.is_empty() {
            element_from_atom_name(line)
        } else {
            element
        };

        serials.push(serial);
        res_seqs.push(res_seq);
        hetero.push(is_het);
        coord_x.push(cx);
        coord_y.push(cy);
        coord_z.push(cz);
        occupancy.push(occ);
        b_factor.push(bf);
        charge.push(parse_charge(field(line, 78, 80)));
        // 21–22: wwPDB v3.30 puts the chain ID in column 22 and leaves 21 unused; reading
        // both keeps the two-character chain IDs that large structures are written with.
        chains.push(field(line, 20, 22));
        let res_name = field(line, 17, 20);
        res_names.push(aliases.get(res_name).copied().unwrap_or(res_name));
        atom_names.push(field(line, 12, 16));
        elements.push(element);
        // resSeq overflow leaves no room for an insertion code.
        ins_codes.push(if overflow { "" } else { field(line, 26, 27) });
        alt_ids.push(field(line, 16, 17)); // altLoc, col 17 (before the resSeq field)
    }

    let n = serials.len();
    // label_* and auth_* coincide in PDB (author-numbered, no label scheme).
    // resSeq / serial are always present in PDB — wrap each row as `Some`.
    let auth_seq_id = StringColumn::from_display_values(res_seqs.iter().copied().map(Some))
        .map_err(PdbError::Model)?;
    let atom_id = StringColumn::from_display_values(serials.iter().copied().map(Some))
        .map_err(PdbError::Model)?;
    let element = StringColumn::from_str_iter(elements)
        .and_then(|elements| uppercased(&elements))
        .map_err(PdbError::Model)?;
    #[cfg_attr(
        target_pointer_width = "64",
        expect(
            clippy::large_stack_frames,
            reason = "builds the AtomArray: the unoptimised frame holds each column's header and \
                      Result once per call, no column data; under the threshold on the 32-bit \
                      no_std target"
        )
    )]
    let build = || {
        AtomArrayBuilder {
            n,
            chain_id: StringColumn::from_str_iter(chains.iter().copied())?,
            res_id: res_seqs,
            res_id_present: vec![true; n], // PDB resSeq is always present
            res_name: StringColumn::from_str_iter(res_names)?,
            atom_name: StringColumn::from_str_iter(atom_names)?,
            element,
            hetero,
            coord_x,
            coord_y,
            coord_z,
            b_factor,
            occupancy,
            charge,
            label_entity_id: StringColumn::from_str_iter(core::iter::repeat_n("", n))?,
            auth_seq_id,
            atom_id,
            ins_code: StringColumn::from_str_iter(ins_codes)?,
            alt_id: StringColumn::from_str_iter(alt_ids)?,
            auth_asym_id: StringColumn::from_str_iter(chains.iter().copied())?,
            hierarchy: Hierarchy::default(),
        }
        .build()
    };
    build().map_err(PdbError::Model)
}

/// `Some(is_hetatm)` for an `ATOM`/`HETATM` record, `None` for anything else.
fn record_kind(line: &str) -> Option<bool> {
    match field(line, 0, 6) {
        "ATOM" => Some(false),
        "HETATM" => Some(true),
        _ => None,
    }
}

/// A trimmed column field `[start, end)` (byte = column offsets; PDB is ASCII, so
/// `trim_ascii` — a byte scan — is both correct and faster than the char-based `trim`).
fn field(line: &str, start: usize, end: usize) -> &str {
    raw_field(line, start, end).trim_ascii()
}

/// A raw (untrimmed) column field — used for hybrid-36, whose width is the field's.
fn raw_field(line: &str, start: usize, end: usize) -> &str {
    let len = line.len();
    line.get(start.min(len)..end.min(len)).unwrap_or("")
}

/// Decode a hybrid-36 field at columns `[start, end)`.
fn decode_field(line: &str, start: usize, end: usize) -> Result<i32, Hybrid36Error> {
    crate::hybrid_36::decode_hybrid36(raw_field(line, start, end).as_bytes())
}

/// True if column 27 (the insertion-code column) holds a digit — the signal that a decimal
/// resSeq has overflowed its 4-column field (23–26). An insertion code is a letter, never a
/// digit, so this is an unambiguous marker of the PDB-REDO wide-resSeq dialect.
fn is_reseq_overflow(line: &str) -> bool {
    raw_field(line, 26, 27)
        .bytes()
        .next()
        .is_some_and(|b| b.is_ascii_digit())
}

/// The record's `(resSeq, x, y, z, occupancy, B)`: from the fixed columns normally. When a
/// decimal resSeq > 9999 spills past its 4-column field (23–26) into the insertion-code
/// column (`overflow`, a digit in column 27), the whole coordinate block shifts, so they
/// are re-read from the tail ([`overflow_fields`]).
///
/// A blank occupancy reads 1.0 and a blank B 0.0. Otherwise each of the five must be a
/// finite number, with two exceptions: a `nan` B (any case) reads as [`f64::NAN`] on any
/// atom, and an unresolved atom, x, y and z all `nan` and an occupancy of 0, reads with
/// [`f64::NAN`] coordinates ([`misplaced_nan`]). Range is not checked.
fn numbers(
    line: &str,
    record: usize,
    overflow: bool,
) -> Result<(i32, f64, f64, f64, f64, f64), PdbError> {
    let invalid = |field| PdbError::InvalidValue { record, field };
    let (res_seq, fields) = if overflow {
        overflow_fields(line).ok_or_else(|| invalid("resSeq"))?
    } else {
        let res_seq = decode_field(line, 22, 26).map_err(|source| PdbError::Hybrid36 {
            record,
            field: "resSeq",
            source,
        })?;
        let fields = [(30, 38), (38, 46), (46, 54), (54, 60), (60, 66)];
        (
            res_seq,
            fields.map(|(start, end)| number_field(line, start, end)),
        )
    };
    let [text_x, text_y, text_z, occupancy, b_factor] = fields.map(num);
    let coord = |value: Num, name| match value {
        Num::Finite(v) => Ok(v),
        Num::Nan => Ok(f64::NAN),
        Num::Blank | Num::Invalid => Err(invalid(name)),
    };
    let (cx, cy, cz) = (
        coord(text_x, "x")?,
        coord(text_y, "y")?,
        coord(text_z, "z")?,
    );
    let occ = match occupancy {
        Num::Finite(v) => v,
        Num::Blank => 1.0, // AtomWorks default
        Num::Nan => f64::NAN,
        Num::Invalid => return Err(invalid("occupancy")),
    };
    let bf = match b_factor {
        Num::Finite(v) => v,
        Num::Blank => 0.0,
        Num::Nan => f64::NAN,
        Num::Invalid => return Err(invalid("B")),
    };
    // The one NaN rule, shared with the mmCIF and BinaryCIF readers.
    if let Some(field) = misplaced_nan([cx, cy, cz], occ) {
        let fields = ["x", "y", "z", "occupancy"];
        return Err(invalid(fields.get(field).copied().unwrap_or("occupancy")));
    }
    Ok((res_seq, cx, cy, cz, occ, bf))
}

/// For a resSeq-overflow record, the resSeq and the text of `[x, y, z, occupancy, B]`,
/// or `None` if the resSeq is missing or not an integer. Columns 23 onward are shifted
/// out of their fixed places but space-separated: the resSeq, x, y and z are the first
/// four tokens there. Occupancy and B are the two six-column fields after z, as in the
/// fixed layout, so a blank occupancy stays blank and does not take B's value.
fn overflow_fields(line: &str) -> Option<(i32, [&str; 5])> {
    let tail = line.get(22..).unwrap_or("");
    let mut tokens = tail.split_ascii_whitespace().scan(0usize, |from, token| {
        // Each token's end, as a byte offset into `tail`.
        let start = tail
            .get(*from..)
            .and_then(|rest| rest.find(token))
            .map_or(*from, |at| from.saturating_add(at));
        *from = start.saturating_add(token.len());
        Some((token, *from))
    });
    let res_seq = tokens.next()?.0.parse::<i32>().ok()?;
    let mut coord = || tokens.next().unwrap_or(("", tail.len()));
    let ((x, _), (y, _), (z, z_end)) = (coord(), coord(), coord());
    let after_z = |from: usize| {
        let start = z_end.saturating_add(from);
        number_field(tail, start, start.saturating_add(6))
    };
    Some((res_seq, [x, y, z, after_z(0), after_z(6)]))
}

/// A numeric column field `[start, end)` of `s`, trimmed: as [`field`], except that a
/// field whose edge cuts through a multibyte character is not blank but [`CUT`], which
/// no number parses as, so it is refused rather than given a default.
fn number_field(s: &str, start: usize, end: usize) -> &str {
    let len = s.len();
    s.get(start.min(len)..end.min(len))
        .map_or(CUT, str::trim_ascii)
}

/// What [`number_field`] gives for a field cut through a character.
const CUT: &str = "\u{fffd}";

/// Infer the element symbol from the atom-name columns when the element column is blank: the
/// wwPDB convention right-justifies the element in columns 13–14, so its letters (dropping a
/// leading space or digit) are the symbol — e.g. `" O"` → `O`, `"CA"` → `CA` (calcium),
/// `" C"` → `C` (a C-alpha). A four-character name starting with `H` is a hydrogen
/// (`HD21` → `H`). The result is a symbol in [`ELEMENTS`] (any case; uppercased downstream,
/// matching the element column) or empty: columns 13–14 that name no element (`OD1 ` gives
/// `OD`, which is none) give empty, not a guess from the first letter.
fn element_from_atom_name(line: &str) -> &str {
    let name = field(line, 12, 16);
    if name.len() == 4 && name.starts_with('H') {
        return name.get(..1).unwrap_or("H");
    }
    let symbol = raw_field(line, 12, 14).trim_matches(|c: char| !c.is_ascii_alphabetic());
    if ELEMENTS.iter().any(|e| e.eq_ignore_ascii_case(symbol)) {
        symbol
    } else {
        ""
    }
}

/// The element symbols an atom name can infer: the 118 of the periodic table, and `D`
/// (deuterium, which the PDB format writes in the element column).
pub(crate) const ELEMENTS: [&str; 119] = [
    "H", "D", "HE", "LI", "BE", "B", "C", "N", "O", "F", "NE", "NA", "MG", "AL", "SI", "P", "S",
    "CL", "AR", "K", "CA", "SC", "TI", "V", "CR", "MN", "FE", "CO", "NI", "CU", "ZN", "GA", "GE",
    "AS", "SE", "BR", "KR", "RB", "SR", "Y", "ZR", "NB", "MO", "TC", "RU", "RH", "PD", "AG", "CD",
    "IN", "SN", "SB", "TE", "I", "XE", "CS", "BA", "LA", "CE", "PR", "ND", "PM", "SM", "EU", "GD",
    "TB", "DY", "HO", "ER", "TM", "YB", "LU", "HF", "TA", "W", "RE", "OS", "IR", "PT", "AU", "HG",
    "TL", "PB", "BI", "PO", "AT", "RN", "FR", "RA", "AC", "TH", "PA", "U", "NP", "PU", "AM", "CM",
    "BK", "CF", "ES", "FM", "MD", "NO", "LR", "RF", "DB", "SG", "BH", "HS", "MT", "DS", "RG", "CN",
    "NH", "FL", "MC", "LV", "TS", "OG",
];

/// What a trimmed numeric field holds.
enum Num {
    /// Blank.
    Blank,
    /// A finite number.
    Finite(f64),
    /// The token `nan`, any case.
    Nan,
    /// Anything else, including `inf` and a signed `nan`.
    Invalid,
}

/// Read a trimmed numeric field. The `nan` token is matched as text: `f64::from_str`
/// also takes `inf`, `infinity` and a signed `nan`, and none of those is a number here.
fn num(s: &str) -> Num {
    if s.is_empty() {
        Num::Blank
    } else if s.eq_ignore_ascii_case("nan") {
        Num::Nan
    } else {
        match s.parse::<f64>() {
            Ok(v) if v.is_finite() => Num::Finite(v),
            _ => Num::Invalid,
        }
    }
}

/// Parse a PDB charge field (`"2+"`, `"1-"`, `"-2"`, `""`) to a signed magnitude.
fn parse_charge(s: &str) -> f64 {
    let Some((&last, rest)) = s.as_bytes().split_last() else {
        return 0.0; // empty
    };
    if last == b'+' || last == b'-' {
        let mag = core::str::from_utf8(rest)
            .ok()
            .and_then(|m| m.parse::<f64>().ok())
            .unwrap_or(0.0);
        // copysign avoids a `-mag` arithmetic op; `mag >= 0` since `rest` is digits.
        if last == b'-' {
            f64::copysign(mag, -1.0)
        } else {
            mag
        }
    } else {
        s.parse::<f64>().unwrap_or(0.0)
    }
}

/// Uppercase element symbols (AtomWorks contract; ASCII), re-deduping after.
fn uppercased(symbols: &StringColumn) -> Result<StringColumn, ModelError> {
    StringColumn::from_str_iter_ascii_uppercase(symbols.iter())
}
