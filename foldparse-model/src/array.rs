// SPDX-License-Identifier: BSD-3-Clause
//! [`AtomArray`] — the flat owned struct-of-arrays of atom columns, and its only
//! constructor, the length-validated [`AtomArrayBuilder`].

use crate::error::{ModelError, Result};
use crate::hierarchy::{Hierarchy, Range};
use crate::string_column::StringColumn;
use alloc::vec::Vec;

/// Sentinel stored in `res_id` where `label_seq_id` was absent (`.`/`?`) — i.e.
/// for waters / ligands / non-polymers. `res_id_present[i] == false` marks these;
/// the meaningful id lives in `auth_seq_id`. The model keeps the sentinel; the Python
/// package's `to_biotite` gives such a row a residue count in the array it makes.
/// Never use `res_id` alone for a row where `res_id_present` is false.
///
/// **Reserved value**: a present `label_seq_id` may not take it (a real id is
/// `>= 1`). The mmCIF and BinaryCIF readers refuse a present `label_seq_id` equal to
/// it (`InvalidValue`), so the sentinel holds exactly the absent rows.
pub const RES_ID_NULL: i32 = i32::MIN;

/// A decoded structure as a flat, owned, columnar struct-of-arrays — every column
/// is a parallel `Vec` of length `n` (the atom count). Both identifier systems
/// (`label_*` and `auth_*`) are stored; neither is derived from the other.
///
/// Columns follow the AtomWorks contract, with defaults
/// applied by the reader bridge (`ins_code` `""` when absent, `charge` `0.0`).
/// Built only through [`AtomArrayBuilder::build`], which validates every column is
/// length `n`. Fields are private; access via the slice accessors.
///
/// Two arrays are equal when every column is. A float compares by value, except that
/// NaN equals NaN, so an array that holds an unresolved atom equals itself.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct AtomArray {
    chain_id: StringColumn,
    res_id: Vec<i32>,
    res_id_present: Vec<bool>,
    res_name: StringColumn,
    atom_name: StringColumn,
    element: StringColumn,
    hetero: Vec<bool>,
    coord_x: Vec<f64>,
    coord_y: Vec<f64>,
    coord_z: Vec<f64>,
    b_factor: Vec<f64>,
    occupancy: Vec<f64>,
    charge: Vec<f64>,
    label_entity_id: StringColumn,
    auth_seq_id: StringColumn,
    atom_id: StringColumn,
    ins_code: StringColumn,
    alt_id: StringColumn,
    auth_asym_id: StringColumn,
    hierarchy: Hierarchy,
}

impl AtomArray {
    /// The atom count `n` (every column has this length).
    #[must_use]
    pub fn len(&self) -> usize {
        self.coord_x.len()
    }

    /// `true` if there are no atoms.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.coord_x.is_empty()
    }

    /// `label_asym_id` — the label (wwPDB-canonical) chain id of each atom.
    #[must_use]
    pub fn chain_id(&self) -> &StringColumn {
        &self.chain_id
    }

    /// `label_seq_id` widened to `i32`; [`RES_ID_NULL`] where absent (check
    /// [`AtomArray::res_id_present`]).
    #[must_use]
    pub fn res_id(&self) -> &[i32] {
        &self.res_id
    }

    /// `false` where `label_seq_id` was `.`/`?` (waters/ligands/non-polymers).
    #[must_use]
    pub fn res_id_present(&self) -> &[bool] {
        &self.res_id_present
    }

    /// `label_comp_id` — the residue/component name (CCD code).
    #[must_use]
    pub fn res_name(&self) -> &StringColumn {
        &self.res_name
    }

    /// `label_atom_id` — the atom name.
    #[must_use]
    pub fn atom_name(&self) -> &StringColumn {
        &self.atom_name
    }

    /// `type_symbol` — the element symbol (uppercase).
    #[must_use]
    pub fn element(&self) -> &StringColumn {
        &self.element
    }

    /// `true` for `HETATM` rows (derived from `group_PDB`).
    #[must_use]
    pub fn hetero(&self) -> &[bool] {
        &self.hetero
    }

    /// `Cartn_x` — bit-exact `f64` (no narrowing; archive coords are a declared
    /// Float64 `ByteArray`, so a faithful read copies the file's f64 bytes).
    #[must_use]
    pub fn coord_x(&self) -> &[f64] {
        &self.coord_x
    }

    /// `Cartn_y` — bit-exact `f64`.
    #[must_use]
    pub fn coord_y(&self) -> &[f64] {
        &self.coord_y
    }

    /// `Cartn_z` — bit-exact `f64`.
    #[must_use]
    pub fn coord_z(&self) -> &[f64] {
        &self.coord_z
    }

    /// `B_iso_or_equiv`.
    #[must_use]
    pub fn b_factor(&self) -> &[f64] {
        &self.b_factor
    }

    /// `occupancy` (raw `f64`; `0.0` signals an unresolved atom, not "missing").
    #[must_use]
    pub fn occupancy(&self) -> &[f64] {
        &self.occupancy
    }

    /// `pdbx_formal_charge` (empty/absent → `0.0`).
    #[must_use]
    pub fn charge(&self) -> &[f64] {
        &self.charge
    }

    /// `label_entity_id`.
    #[must_use]
    pub fn label_entity_id(&self) -> &StringColumn {
        &self.label_entity_id
    }

    /// `auth_seq_id` — the author residue id as a string/code (never folded into
    /// [`AtomArray::res_id`]; may be non-numeric or negative).
    #[must_use]
    pub fn auth_seq_id(&self) -> &StringColumn {
        &self.auth_seq_id
    }

    /// `_atom_site.id` — the atom serial (for alt-loc disambiguation).
    #[must_use]
    pub fn atom_id(&self) -> &StringColumn {
        &self.atom_id
    }

    /// `pdbx_PDB_ins_code` — the insertion code; `""` when absent (never `"."`).
    #[must_use]
    pub fn ins_code(&self) -> &StringColumn {
        &self.ins_code
    }

    /// `label_alt_id` — the alternate-conformation (altloc) label; `""` when the atom has
    /// no alternate (never `"."`). Distinguishes the members of an altloc group.
    #[must_use]
    pub fn alt_id(&self) -> &StringColumn {
        &self.alt_id
    }

    /// `auth_asym_id` — the author chain id (first-class; `struct_conn`
    /// cross-references key on `auth_*`).
    #[must_use]
    pub fn auth_asym_id(&self) -> &StringColumn {
        &self.auth_asym_id
    }

    /// The CSR hierarchy (empty for a flat array).
    #[must_use]
    pub fn hierarchy(&self) -> &Hierarchy {
        &self.hierarchy
    }

    /// A flat array of the atoms at `rows`, in that order. Each string column keeps
    /// only the dictionary entries its rows use.
    ///
    /// # Errors
    /// [`ModelError::RangeOutOfBounds`] for a row past the array, and
    /// [`ModelError::StringColumnTooLarge`].
    pub fn select_rows(&self, rows: &[usize]) -> Result<Self> {
        if let Some(&start) = rows.iter().find(|&&row| row >= self.len()) {
            return Err(ModelError::RangeOutOfBounds {
                start,
                len: 1,
                parent_len: self.len(),
            });
        }
        self.select_in_range(rows.iter().copied())
    }

    /// A flat array of the atoms in `range`, in order: [`select_rows`](Self::select_rows)
    /// of `range.start .. range.start + range.len`, with no row list. A reader splits
    /// models with it, each model being one run of rows.
    ///
    /// # Errors
    /// [`ModelError::RangeOutOfBounds`] if the range overflows or passes the array, and
    /// [`ModelError::StringColumnTooLarge`].
    pub fn select_range(&self, range: Range) -> Result<Self> {
        let rows = range
            .end()
            .filter(|&end| end <= self.len())
            .map(|end| range.start..end)
            .ok_or(ModelError::RangeOutOfBounds {
                start: range.start,
                len: range.len,
                parent_len: self.len(),
            })?;
        self.select_in_range(rows)
    }

    /// The atoms at `rows`, each of which the caller has checked is in the array.
    #[cfg_attr(
        target_pointer_width = "64",
        expect(
            clippy::large_stack_frames,
            reason = "builds an AtomArray from about twenty columns: the frame holds each \
                      column's header and Result once per call, no column data; under the \
                      threshold on the 32-bit no_std target"
        )
    )]
    fn select_in_range<I: ExactSizeIterator<Item = usize> + Clone>(&self, rows: I) -> Result<Self> {
        AtomArrayBuilder {
            n: rows.len(),
            chain_id: self.chain_id.select_iter(rows.clone())?,
            res_id: take(&self.res_id, rows.clone()),
            res_id_present: take(&self.res_id_present, rows.clone()),
            res_name: self.res_name.select_iter(rows.clone())?,
            atom_name: self.atom_name.select_iter(rows.clone())?,
            element: self.element.select_iter(rows.clone())?,
            hetero: take(&self.hetero, rows.clone()),
            coord_x: take(&self.coord_x, rows.clone()),
            coord_y: take(&self.coord_y, rows.clone()),
            coord_z: take(&self.coord_z, rows.clone()),
            b_factor: take(&self.b_factor, rows.clone()),
            occupancy: take(&self.occupancy, rows.clone()),
            charge: take(&self.charge, rows.clone()),
            label_entity_id: self.label_entity_id.select_iter(rows.clone())?,
            auth_seq_id: self.auth_seq_id.select_iter(rows.clone())?,
            atom_id: self.atom_id.select_iter(rows.clone())?,
            ins_code: self.ins_code.select_iter(rows.clone())?,
            alt_id: self.alt_id.select_iter(rows.clone())?,
            auth_asym_id: self.auth_asym_id.select_iter(rows)?,
            hierarchy: Hierarchy::default(),
        }
        .build()
    }

    /// The bytes of strings [`select_rows`](Self::select_rows) copies when it is
    /// called once for each of `groups`: in each string column, every distinct
    /// dictionary entry a group's rows use, once for that group. A caller that
    /// selects many groups from one array, as a reader does to split models, can
    /// bound the copies before making them. A row past the array counts nothing.
    #[must_use]
    pub fn selected_string_bytes(&self, groups: &[&[usize]]) -> usize {
        self.string_columns().iter().fold(0usize, |bytes, column| {
            bytes.saturating_add(column.selected_bytes(groups))
        })
    }

    /// [`selected_string_bytes`](Self::selected_string_bytes) for groups that are runs
    /// of rows, as [`select_range`](Self::select_range) copies them. A range that
    /// overflows is cut at `usize::MAX`; a row past the array counts nothing.
    #[must_use]
    pub fn range_string_bytes(&self, ranges: &[Range]) -> usize {
        let rows = |r: &Range| r.start..r.end().unwrap_or(usize::MAX).min(self.len());
        self.string_columns().iter().fold(0usize, |bytes, column| {
            bytes.saturating_add(column.selected_bytes_iter(ranges.iter().map(rows)))
        })
    }

    /// The ten string columns.
    fn string_columns(&self) -> [&StringColumn; 10] {
        [
            &self.chain_id,
            &self.res_name,
            &self.atom_name,
            &self.element,
            &self.label_entity_id,
            &self.auth_seq_id,
            &self.atom_id,
            &self.ins_code,
            &self.alt_id,
            &self.auth_asym_id,
        ]
    }
}

impl PartialEq for AtomArray {
    fn eq(&self, other: &Self) -> bool {
        // Destructured, so a column added to the struct is a compile error here.
        let Self {
            chain_id,
            res_id,
            res_id_present,
            res_name,
            atom_name,
            element,
            hetero,
            coord_x,
            coord_y,
            coord_z,
            b_factor,
            occupancy,
            charge,
            label_entity_id,
            auth_seq_id,
            atom_id,
            ins_code,
            alt_id,
            auth_asym_id,
            hierarchy,
        } = self;
        *chain_id == other.chain_id
            && *res_id == other.res_id
            && *res_id_present == other.res_id_present
            && *res_name == other.res_name
            && *atom_name == other.atom_name
            && *element == other.element
            && *hetero == other.hetero
            && floats_eq(coord_x, &other.coord_x)
            && floats_eq(coord_y, &other.coord_y)
            && floats_eq(coord_z, &other.coord_z)
            && floats_eq(b_factor, &other.b_factor)
            && floats_eq(occupancy, &other.occupancy)
            && floats_eq(charge, &other.charge)
            && *label_entity_id == other.label_entity_id
            && *auth_seq_id == other.auth_seq_id
            && *atom_id == other.atom_id
            && *ins_code == other.ins_code
            && *alt_id == other.alt_id
            && *auth_asym_id == other.auth_asym_id
            && *hierarchy == other.hierarchy
    }
}

/// Two float columns are equal: the same length, and each pair equal by value or both NaN.
fn floats_eq(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x == y || (x.is_nan() && y.is_nan()))
}

/// The values at `rows`, in that order; every row is in range.
fn take<T: Copy>(values: &[T], rows: impl Iterator<Item = usize>) -> Vec<T> {
    rows.filter_map(|i| values.get(i).copied()).collect()
}

/// Builder for [`AtomArray`]: fill the columns, then [`AtomArrayBuilder::build`]
/// validates them and seals the array. `build` is the only constructor, so a
/// sealed [`AtomArray`] always has length-consistent columns.
///
/// Deliberately *not* `#[non_exhaustive]`, and its fields are public: a reader,
/// in this workspace or outside it, builds one by struct literal, so a new column
/// is a compile error at every bridge, never a silently skipped column. The cost
/// is semver: adding a column is a breaking change to this crate, and takes a
/// minor-version bump before 1.0 (a major one after). A caller that wants to be
/// spared that can start from `..Default::default()`, but then a new column
/// reaches its bridge as an empty column, caught at run time and only if the
/// column's length check is added to `build` with it, not at compile time.
#[derive(Debug, Clone, Default)]
pub struct AtomArrayBuilder {
    /// The declared atom count; every column must have this length.
    pub n: usize,
    /// `label_asym_id`.
    pub chain_id: StringColumn,
    /// `label_seq_id` widened to `i32` ([`RES_ID_NULL`] where absent).
    pub res_id: Vec<i32>,
    /// `false` where `label_seq_id` was absent.
    pub res_id_present: Vec<bool>,
    /// `label_comp_id`.
    pub res_name: StringColumn,
    /// `label_atom_id`.
    pub atom_name: StringColumn,
    /// `type_symbol`.
    pub element: StringColumn,
    /// `HETATM` flag.
    pub hetero: Vec<bool>,
    /// `Cartn_x`.
    pub coord_x: Vec<f64>,
    /// `Cartn_y`.
    pub coord_y: Vec<f64>,
    /// `Cartn_z`.
    pub coord_z: Vec<f64>,
    /// `B_iso_or_equiv`.
    pub b_factor: Vec<f64>,
    /// `occupancy`.
    pub occupancy: Vec<f64>,
    /// `pdbx_formal_charge`.
    pub charge: Vec<f64>,
    /// `label_entity_id`.
    pub label_entity_id: StringColumn,
    /// `auth_seq_id`.
    pub auth_seq_id: StringColumn,
    /// `_atom_site.id`.
    pub atom_id: StringColumn,
    /// `pdbx_PDB_ins_code`.
    pub ins_code: StringColumn,
    /// `label_alt_id` — the altloc label (`""` when the atom has no alternate).
    pub alt_id: StringColumn,
    /// `auth_asym_id`.
    pub auth_asym_id: StringColumn,
    /// The CSR hierarchy (leave [`Hierarchy::default`] for a flat array).
    pub hierarchy: Hierarchy,
}

impl AtomArrayBuilder {
    /// Validate every column has length `n` and any populated hierarchy level
    /// partitions its parent, then seal into an [`AtomArray`].
    ///
    /// # Errors
    /// [`ModelError::ColumnLengthMismatch`] for any column whose length is not
    /// `n`; the [`Hierarchy::checked_partition`] errors for a populated level.
    #[cfg_attr(
        target_pointer_width = "64",
        expect(
            clippy::large_stack_frames,
            reason = "the frame holds column headers, not columns, once per call; under the \
                      threshold on the 32-bit no_std target"
        )
    )]
    pub fn build(self) -> Result<AtomArray> {
        self.validate()?;
        Ok(AtomArray {
            chain_id: self.chain_id,
            res_id: self.res_id,
            res_id_present: self.res_id_present,
            res_name: self.res_name,
            atom_name: self.atom_name,
            element: self.element,
            hetero: self.hetero,
            coord_x: self.coord_x,
            coord_y: self.coord_y,
            coord_z: self.coord_z,
            b_factor: self.b_factor,
            occupancy: self.occupancy,
            charge: self.charge,
            label_entity_id: self.label_entity_id,
            auth_seq_id: self.auth_seq_id,
            atom_id: self.atom_id,
            ins_code: self.ins_code,
            alt_id: self.alt_id,
            auth_asym_id: self.auth_asym_id,
            hierarchy: self.hierarchy,
        })
    }

    fn validate(&self) -> Result<()> {
        let n = self.n;
        let lengths = [
            ("label_asym_id", self.chain_id.len()),
            ("label_seq_id", self.res_id.len()),
            ("res_id_present", self.res_id_present.len()),
            ("label_comp_id", self.res_name.len()),
            ("label_atom_id", self.atom_name.len()),
            ("type_symbol", self.element.len()),
            ("group_PDB", self.hetero.len()),
            ("Cartn_x", self.coord_x.len()),
            ("Cartn_y", self.coord_y.len()),
            ("Cartn_z", self.coord_z.len()),
            ("B_iso_or_equiv", self.b_factor.len()),
            ("occupancy", self.occupancy.len()),
            ("pdbx_formal_charge", self.charge.len()),
            ("label_entity_id", self.label_entity_id.len()),
            ("auth_seq_id", self.auth_seq_id.len()),
            ("id", self.atom_id.len()),
            ("pdbx_PDB_ins_code", self.ins_code.len()),
            ("label_alt_id", self.alt_id.len()),
            ("auth_asym_id", self.auth_asym_id.len()),
        ];
        if let Some(&(column, actual)) = lengths.iter().find(|&&(_, len)| len != n) {
            return Err(ModelError::ColumnLengthMismatch {
                column,
                expected: n,
                actual,
            });
        }

        // The sentinel invariant: `res_id_present[i]` iff `res_id[i] != RES_ID_NULL`
        // (so the cheap `res_id == RES_ID_NULL` absence check is always sound).
        for (index, (&id, &present)) in self.res_id.iter().zip(&self.res_id_present).enumerate() {
            if present != (id != RES_ID_NULL) {
                return Err(ModelError::ResIdSentinelMismatch { index });
            }
        }

        // Validate the hierarchy: residues partition the n atoms, chains partition
        // residues, models partition chains. A level may be empty only if every
        // DESCENDANT is also empty — validate a parent whenever its CHILD is
        // populated, so a populated child can't dangle under an empty parent. The
        // flat all-empty hierarchy skips all three.
        if !self.hierarchy.residues.is_empty() {
            Hierarchy::checked_partition(&self.hierarchy.residues, n)?;
        }
        if !self.hierarchy.chains.is_empty() || !self.hierarchy.residues.is_empty() {
            Hierarchy::checked_partition(&self.hierarchy.chains, self.hierarchy.residues.len())?;
        }
        if !self.hierarchy.models.is_empty() || !self.hierarchy.chains.is_empty() {
            Hierarchy::checked_partition(&self.hierarchy.models, self.hierarchy.chains.len())?;
        }
        Ok(())
    }
}
