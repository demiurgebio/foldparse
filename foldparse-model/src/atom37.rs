// SPDX-License-Identifier: BSD-3-Clause
//! The **atom37** projection: an [`AtomArray`] into the AlphaFold-2
//! `residue_constants` fixed 37-slot-per-residue coordinate tensor — the standard
//! AtomWorks/AF2 input layout. Each standard amino-acid atom maps to one of 37 named
//! slots (slot 36 = `OXT`); a residue's absent slots hold `NaN` with `mask = false`.
//! An unresolved atom (occupancy not positive, or a non-finite coordinate) fills no
//! slot, so `mask = true` always comes with finite coordinates.
//!
//! # What is implemented, and what is not
//!
//! Three slot maps are implemented: AF2 (the 20 standard amino acids, plus `MSE`
//! projected as `MET`), NA (the ten AtomWorks nucleotide tokens `DA/DC/DG/DT/DN` and
//! `A/C/G/U/N`), and their union. The output carries coordinates, a mask and each row's
//! `res_name`; it carries **no token class index**. Not implemented:
//!
//! - **`UNK`**, and every modified residue other than `MSE` (`SEP`, `TPO`, `PSU`, ...):
//!   no parent mapping, so such a residue projects as a row with no filled slots.
//! - **The `UNIFIED_ATOM37_ENCODING` token classes** beyond the slot map: the class
//!   index itself (so `seq` cannot be recovered from the output), the mask class `<M>`,
//!   `UNK`, and the atomized class `<A>`, which puts a ligand atom in slot 1. A ligand
//!   here yields a row with no filled slots.
//! - **One row per residue for non-polymers.** Rows are runs of consecutive atoms sharing
//!   `(chain_id, res_id, ins_code)`. From mmCIF or BinaryCIF, `res_id` is `label_seq_id`,
//!   which is null for every non-polymer, so consecutive non-polymer residues in one
//!   `label_asym_id` (the waters of a chain, typically) fall into a single row. `n_res`
//!   counts these runs, not residues. The PDB reader fills `res_id` from `resSeq`, so
//!   there residues merge only when `resSeq` and the insertion code repeat.
//! - **One conformer per residue.** Alternate locations are resolved per slot, not per
//!   residue: each slot takes the first resolved atom in file order. Where the first
//!   conformer lacks an atom, or has it unresolved, the slot is filled from a later
//!   conformer, so one row can mix conformers. The usual `altloc="first"` view picks one
//!   alternate location id for the whole residue instead. Where alternate locations
//!   carry different residue names (microheterogeneity, e.g. `SER` at A and `THR` at B),
//!   one row can mix atoms of both, and its `res_name` is that of the row's first atom.
//!   `alt_id` stays on the [`AtomArray`] for a caller that needs to choose.
//!
//! This is *coordinate* featurization — a reshape of the parsed model,
//! strictly below the MSA/pairwise boundary: no MSA→pair embedding, no outer-product-mean,
//! no triangle attention. The
//! 37-slot ordering and per-residue atom sets are the published AF2 constant,
//! clean-roomed as data (an oracle, not vendored source).
//!
//! The pure projection lives here so it is verified in the core (`make check`, the
//! no-panic floor); `foldparse-python` only hands the result to numpy.

use alloc::vec;
use alloc::vec::Vec;

use crate::error::{ModelError, Result};
use crate::{AtomArray, StringColumn};

/// The 37 AF2 atom-type slots, in `residue_constants.atom_types` order (slot 36 = `OXT`).
pub const ATOM_TYPES: [&str; 37] = [
    "N", "CA", "C", "CB", "O", "CG", "CG1", "CG2", "OG", "OG1", "SG", "CD", "CD1", "CD2", "ND1",
    "ND2", "OD1", "OD2", "SD", "CE", "CE1", "CE2", "CE3", "NE", "NE1", "NE2", "OE1", "OE2", "CH2",
    "NH1", "NH2", "OH", "CZ", "CZ2", "CZ3", "NZ", "OXT",
];

/// The number of atom37 slots.
pub const NUM_ATOM37: usize = 37;

/// The AF2 atom37 projection: per-residue `[37, 3]` coordinates (row-major, `NaN`
/// where a slot is empty) plus a `[37]` presence mask, one residue block per row.
#[derive(Debug, Clone, PartialEq)]
pub struct Atom37 {
    n_res: usize,
    coords: Vec<f64>,
    mask: Vec<bool>,
    /// One row per residue, in dictionary form: a name is held once however many
    /// residues carry it.
    res_names: StringColumn,
}

impl Atom37 {
    /// The number of residues (rows).
    #[must_use]
    pub fn n_res(&self) -> usize {
        self.n_res
    }

    /// The flat `n_res * 37 * 3` coordinate tensor (row-major; `NaN` where empty).
    #[must_use]
    pub fn coords(&self) -> &[f64] {
        &self.coords
    }

    /// The flat `n_res * 37` presence mask.
    #[must_use]
    pub fn mask(&self) -> &[bool] {
        &self.mask
    }

    /// The residue name for row `i`.
    #[must_use]
    pub fn res_name(&self, i: usize) -> Option<&str> {
        self.res_names.get(i)
    }

    /// The residue names, one row per residue.
    #[must_use]
    pub fn res_names(&self) -> &StringColumn {
        &self.res_names
    }

    /// The `[37, 3]` coordinate block (111 values) for residue row `i`.
    #[must_use]
    pub fn residue(&self, i: usize) -> Option<&[f64]> {
        let base = i.checked_mul(NUM_ATOM37.checked_mul(3)?)?;
        let end = base.checked_add(NUM_ATOM37.checked_mul(3)?)?;
        self.coords.get(base..end)
    }
}

/// The heavy atoms of each standard amino acid (three-letter code) — the valid
/// `(res_name, atom_name)` domain of the AF2 atom37 table. `OXT` (the C-terminal
/// oxygen, slot 36) is accepted for every one of these residues and handled in
/// [`af2_slot_for`], which also maps `MSE` through `MET`'s entry here.
fn residue_atoms(res_name: &str) -> &'static [&'static str] {
    match res_name {
        "ALA" => &["N", "CA", "C", "O", "CB"],
        "ARG" => &[
            "N", "CA", "C", "O", "CB", "CG", "CD", "NE", "CZ", "NH1", "NH2",
        ],
        "ASN" => &["N", "CA", "C", "O", "CB", "CG", "OD1", "ND2"],
        "ASP" => &["N", "CA", "C", "O", "CB", "CG", "OD1", "OD2"],
        "CYS" => &["N", "CA", "C", "O", "CB", "SG"],
        "GLN" => &["N", "CA", "C", "O", "CB", "CG", "CD", "OE1", "NE2"],
        "GLU" => &["N", "CA", "C", "O", "CB", "CG", "CD", "OE1", "OE2"],
        "GLY" => &["N", "CA", "C", "O"],
        "HIS" => &["N", "CA", "C", "O", "CB", "CG", "ND1", "CD2", "CE1", "NE2"],
        "ILE" => &["N", "CA", "C", "O", "CB", "CG1", "CG2", "CD1"],
        "LEU" => &["N", "CA", "C", "O", "CB", "CG", "CD1", "CD2"],
        "LYS" => &["N", "CA", "C", "O", "CB", "CG", "CD", "CE", "NZ"],
        "MET" => &["N", "CA", "C", "O", "CB", "CG", "SD", "CE"],
        "PHE" => &[
            "N", "CA", "C", "O", "CB", "CG", "CD1", "CD2", "CE1", "CE2", "CZ",
        ],
        "PRO" => &["N", "CA", "C", "O", "CB", "CG", "CD"],
        "SER" => &["N", "CA", "C", "O", "CB", "OG"],
        "THR" => &["N", "CA", "C", "O", "CB", "OG1", "CG2"],
        "TRP" => &[
            "N", "CA", "C", "O", "CB", "CG", "CD1", "CD2", "NE1", "CE2", "CE3", "CZ2", "CZ3", "CH2",
        ],
        "TYR" => &[
            "N", "CA", "C", "O", "CB", "CG", "CD1", "CD2", "CE1", "CE2", "CZ", "OH",
        ],
        "VAL" => &["N", "CA", "C", "O", "CB", "CG1", "CG2"],
        _ => &[],
    }
}

/// The AF2 atom37 slot for `(res_name, atom_name)`, or `None` if the atom is not part
/// of that standard amino acid (so waters, ligands, nucleotides, and stray atoms are
/// excluded — the `atom_to_idx[(res, atom)]` semantics of the AtomWorks contract).
///
/// Selenomethionine (`MSE`) projects as methionine, following AF2's remap of `SE` into
/// `SD`'s slot: the atom table has no selenium slot. An atom named `SD` in an `MSE`
/// residue is not one of its atoms and is dropped, so it cannot displace the selenium.
/// The row's `res_name` stays `MSE`; only the slot map is shared.
fn af2_slot_for(res_name: &str, atom_name: &str) -> Option<usize> {
    if res_name == "MSE" {
        return match atom_name {
            "SE" => af2_slot_for("MET", "SD"),
            "SD" => None,
            _ => af2_slot_for("MET", atom_name),
        };
    }
    let atoms = residue_atoms(res_name);
    // OXT only on an amino acid: a ligand or nucleotide atom that happens to be named
    // OXT is not the C-terminal oxygen of a residue in this table.
    if !atoms.is_empty() && (atom_name == "OXT" || atoms.contains(&atom_name)) {
        ATOM_TYPES.iter().position(|&a| a == atom_name)
    } else {
        None
    }
}

/// The NA atom37 slot for `(res_name, atom_name)`: the index of `atom_name` in the
/// token's per-slot layout ([`na_token_slots`]), or `None` if `res_name` is not a
/// nucleotide token or the atom is not one of its slots.
fn na_slot_for(res_name: &str, atom_name: &str) -> Option<usize> {
    na_token_slots(res_name)?
        .iter()
        .position(|&a| a == atom_name)
}

/// The unified atom37 slot: AF2 slots for amino acids (and `MSE` as `MET`), NA slots for
/// nucleotides. The two domains are disjoint (a residue is one or the other), so the
/// fallback composes them into one slot map. It is the slot map only, not AtomWorks'
/// `UNIFIED_ATOM37_ENCODING`; see [`unified_atom37`].
fn unified_slot_for(res_name: &str, atom_name: &str) -> Option<usize> {
    af2_slot_for(res_name, atom_name).or_else(|| na_slot_for(res_name, atom_name))
}

/// The AtomWorks `NA_ATOM37` per-token slot layout: for each nucleotide token, the
/// atom name at each of the 37 slots (`""` = empty). Backbone (slots 0–11) is shared;
/// slot 3 = `O2'` is filled for RNA (`A/C/G/U/N`) and empty for DNA (`D*`). Base atoms
/// occupy slots 12–36. Transcribed as data from the AtomWorks oracle
/// (`encoding_definitions.py`, BSD-3-Clause; clean-room — the table is a factual map).
fn na_token_slots(token: &str) -> Option<&'static [&'static str; 37]> {
    NA_TOKEN_SLOTS
        .iter()
        .find(|(t, _)| *t == token)
        .map(|(_, slots)| slots)
}

#[rustfmt::skip]
static NA_TOKEN_SLOTS: [(&str, [&str; 37]); 10] = [
    // Backbone slots 0–11: P C1' C2' [O2'] C3' O3' C4' O4' C5' O5' OP1 OP2.
        ("DA", ["P","C1'","C2'","","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","N9","C8","N7","C5","C4","N3","C2","N1","C6","N6","","","","","","","","","","","","","","",""]),
        ("DC", ["P","C1'","C2'","","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","N1","C2","O2","N3","C4","C5","C6","N4","","","","",""]),
        ("DG", ["P","C1'","C2'","","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","N9","C8","N7","C5","C4","N3","C2","N1","C6","","N2","O6","","","","","","","","","","","","",""]),
        ("DT", ["P","C1'","C2'","","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","N1","C2","O2","N3","C4","C5","C6","","O4","C7","","",""]),
        ("DN", ["P","C1'","C2'","","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","","","","","","","","","","","","",""]),
        ("A",  ["P","C1'","C2'","O2'","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","N9","C8","N7","C5","C4","N3","C2","N1","C6","N6","","","","","","","","","","","","","","",""]),
        ("C",  ["P","C1'","C2'","O2'","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","N1","C2","O2","N3","C4","C5","C6","N4","","","","",""]),
        ("G",  ["P","C1'","C2'","O2'","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","N9","C8","N7","C5","C4","N3","C2","N1","C6","","N2","O6","","","","","","","","","","","","",""]),
        ("U",  ["P","C1'","C2'","O2'","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","N1","C2","O2","N3","C4","C5","C6","","O4","","","",""]),
        ("N",  ["P","C1'","C2'","O2'","C3'","O3'","C4'","O4'","C5'","O5'","OP1","OP2","","","","","","","","","","","","","","","","","","","","","","","","",""]),
];

/// What tells one residue from the next: each atom's chain and insertion code as a
/// number per distinct string, beside `res_id`. A string is compared once for each
/// dictionary entry that holds it, so a boundary test reads no string.
struct ResidueKeys<'a> {
    chain: Vec<u32>,
    res_id: &'a [i32],
    ins_code: Vec<u32>,
}

impl<'a> ResidueKeys<'a> {
    fn of(atoms: &'a AtomArray) -> Self {
        Self {
            chain: atoms.chain_id().classes().0,
            res_id: atoms.res_id(),
            ins_code: atoms.ins_code().classes().0,
        }
    }

    /// True if atoms `i` and `j` belong to different residues (chain / seq id / ins code).
    fn differ(&self, i: usize, j: usize) -> bool {
        self.chain.get(i) != self.chain.get(j)
            || self.res_id.get(i) != self.res_id.get(j)
            || self.ins_code.get(i) != self.ins_code.get(j)
    }
}

/// True if atom `i` is resolved: its occupancy is positive and all three coordinates are
/// finite. The AtomWorks contract marks an unresolved atom with `occupancy == 0.0` (and
/// NaN coordinates); a negative or NaN occupancy says nothing usable either. Only a
/// resolved atom may fill a slot, so `mask = true` always comes with finite coordinates.
fn resolved(atoms: &AtomArray, i: usize) -> bool {
    let occupied = atoms.occupancy().get(i).is_some_and(|&o| o > 0.0);
    let finite = |col: &[f64]| col.get(i).is_some_and(|v| v.is_finite());
    occupied && finite(atoms.coord_x()) && finite(atoms.coord_y()) && finite(atoms.coord_z())
}

/// Project an [`AtomArray`] into a 37-slot [`Atom37`] tensor, mapping each atom to its
/// slot via `slot_fn(res_name, atom_name)`. Atoms are grouped into residues by
/// consecutive `(chain_id, res_id, ins_code)`; unmatched atoms, unresolved atoms (see
/// [`resolved`]) and empty slots stay `NaN` / `mask = false`. More than
/// `max_residues` rows is an error, found before the tensor is allocated.
fn project(
    atoms: &AtomArray,
    max_residues: usize,
    slot_fn: impl Fn(&str, &str) -> Option<usize>,
) -> Result<Atom37> {
    let n = atoms.len();
    let (cx, cy, cz) = (atoms.coord_x(), atoms.coord_y(), atoms.coord_z());

    // First pass: a residue index per atom + each residue's first atom, whose name
    // is the residue's.
    let mut res_index: Vec<usize> = Vec::with_capacity(n);
    let mut first_atoms: Vec<usize> = Vec::new();
    let mut cur: usize = 0;
    let keys = ResidueKeys::of(atoms);
    for i in 0..n {
        let boundary = i == 0 || (i > 0 && keys.differ(i, i.saturating_sub(1)));
        if boundary {
            if first_atoms.len() >= max_residues {
                return Err(ModelError::TooManyResidues { cap: max_residues });
            }
            if i != 0 {
                cur = cur.saturating_add(1);
            }
            first_atoms.push(i);
        }
        res_index.push(cur);
    }
    let n_res = first_atoms.len();
    // Each name is copied once, not once per residue: a long name on many residues
    // would multiply.
    let res_names = atoms.res_name().select(&first_atoms)?;

    let stride = NUM_ATOM37.saturating_mul(3);
    let mut coords = vec![f64::NAN; n_res.saturating_mul(stride)];
    let mut mask = vec![false; n_res.saturating_mul(NUM_ATOM37)];

    // Second pass: place each atom into its slot.
    for i in 0..n {
        let Some(&res) = res_index.get(i) else {
            continue;
        };
        let rn = atoms.res_name().get(i).unwrap_or("");
        let an = atoms.atom_name().get(i).unwrap_or("");
        let Some(slot) = slot_fn(rn, an) else {
            continue;
        };
        // An unresolved atom claims no slot, so with alternate locations an occupancy-0
        // conformer leaves the slot to the next conformer that is resolved.
        if !resolved(atoms, i) {
            continue;
        }
        let (Some(row), Some(off)) = (res.checked_mul(stride), slot.checked_mul(3)) else {
            continue;
        };
        let Some(base) = row.checked_add(off) else {
            continue;
        };
        // Altloc policy, per slot: the first resolved atom wins. A residue's alternate
        // conformations share (chain_id, res_id, ins_code), so they land in the same row.
        // The order of checks is slot_fn, then `resolved`, then this guard, so an
        // unresolved atom never claims a slot and a later conformer may fill it. Without
        // the guard the last conformer would overwrite the first. Because the choice is
        // per slot, a row can mix conformers; `altloc="first"` chooses one
        // alt_id per residue (module doc, "One conformer per residue"). `alt_id` stays
        // on the AtomArray for callers that need every conformer.
        let occupied = res
            .checked_mul(NUM_ATOM37)
            .and_then(|r| r.checked_add(slot))
            .and_then(|k| mask.get(k))
            .copied()
            .unwrap_or(false);
        if occupied {
            continue;
        }
        if let Some(c) = coords.get_mut(base) {
            *c = cx.get(i).copied().unwrap_or(f64::NAN);
        }
        if let Some(c) = base.checked_add(1).and_then(|k| coords.get_mut(k)) {
            *c = cy.get(i).copied().unwrap_or(f64::NAN);
        }
        if let Some(c) = base.checked_add(2).and_then(|k| coords.get_mut(k)) {
            *c = cz.get(i).copied().unwrap_or(f64::NAN);
        }
        if let Some(m) = res
            .checked_mul(NUM_ATOM37)
            .and_then(|r| r.checked_add(slot))
            .and_then(|k| mask.get_mut(k))
        {
            *m = true;
        }
    }

    Ok(Atom37 {
        n_res,
        coords,
        mask,
        res_names,
    })
}

/// The **AF2 protein atom37** projection — the 20 standard amino acids + `OXT`
/// ([`ATOM_TYPES`]), with selenomethionine (`MSE`) projected as methionine, `SE` in
/// `SD`'s slot. Non-amino-acid residues (waters, ligands, nucleotides) contribute
/// a row with no filled slots, and an unresolved atom fills no slot.
///
/// A row takes over 900 bytes, and a file can hold one row per atom, so the caller
/// bounds the rows with `max_residues`.
///
/// # Errors
/// [`ModelError::TooManyResidues`] for more than `max_residues` rows.
pub fn atom37(atoms: &AtomArray, max_residues: usize) -> Result<Atom37> {
    project(atoms, max_residues, af2_slot_for)
}

/// The **nucleic-acid atom37** projection (AtomWorks `NA_ATOM37`): DNA `DA/DC/DG/DT/DN`
/// and RNA `A/C/G/U/N`; slot 0 = `P`, slot 1 = `C1'` (the token center), slot 3 = `O2'`
/// (present in RNA, empty in DNA). Slots are per-token — the sugar-phosphate backbone
/// (0–11) is shared; the base atoms (12–36) differ by base. Non-nucleotide residues
/// contribute a row with no filled slots.
///
/// # Errors
/// [`ModelError::TooManyResidues`] for more than `max_residues` rows.
pub fn na_atom37(atoms: &AtomArray, max_residues: usize) -> Result<Atom37> {
    project(atoms, max_residues, na_slot_for)
}

/// The **slot-map half** of AtomWorks `UNIFIED_ATOM37`: one 37-slot layout covering amino
/// acids (AF2 slots) and nucleotides (NA slots) at once, so a mixed protein/nucleic-acid
/// structure projects in a single tensor.
///
/// # This is not the full UNIFIED encoding
/// AtomWorks defines `UNIFIED_ATOM37_ENCODING` as **33 token
/// classes** over 37 slots: class 0 = `<M>` (mask), 1–20 = AA + UNK, 22–26 = RNA, 27–31 =
/// DNA, 32 = `<A>` (atomized, atom in slot 1). This function implements the *slot mapping*
/// for the AA and NA classes and nothing else — [`Atom37`] carries no class index, so a
/// consumer cannot recover `seq` from the output, and `<M>` / `<A>` are absent entirely.
/// Every ligand atom therefore yields an all-empty row rather than an atom in slot 1.
/// `MSE` is filled as `MET`, though the encoding has no `MSE` token.
///
/// # Errors
/// [`ModelError::TooManyResidues`] for more than `max_residues` rows.
pub fn unified_atom37(atoms: &AtomArray, max_residues: usize) -> Result<Atom37> {
    project(atoms, max_residues, unified_slot_for)
}

#[cfg(test)]
mod tests {
    use super::atom37;
    use crate::{AtomArrayBuilder, Hierarchy, StringColumn};
    use alloc::vec;

    /// A residue name is held once however many residues carry it: 4096 one-atom
    /// residues share a 1 MiB name, 4 GiB at a `String` each.
    #[test]
    fn a_residue_name_is_held_once() {
        let (len, n) = (1usize << 20, 4096usize);
        let empties = || StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap();
        let name = StringColumn::from_parts(
            "A".repeat(len),
            vec![0, 0, u32::try_from(len).unwrap()],
            vec![1; n],
        )
        .unwrap();
        let atoms = AtomArrayBuilder {
            n,
            chain_id: empties(),
            res_id: (1..=i32::try_from(n).unwrap()).collect(),
            res_id_present: vec![true; n],
            res_name: name,
            atom_name: empties(),
            element: empties(),
            hetero: vec![false; n],
            coord_x: vec![0.0; n],
            coord_y: vec![0.0; n],
            coord_z: vec![0.0; n],
            b_factor: vec![0.0; n],
            occupancy: vec![1.0; n],
            charge: vec![0.0; n],
            label_entity_id: empties(),
            auth_seq_id: empties(),
            atom_id: empties(),
            ins_code: empties(),
            alt_id: empties(),
            auth_asym_id: empties(),
            hierarchy: Hierarchy::default(),
        }
        .build()
        .unwrap();
        let rows = atom37(&atoms, n).unwrap();
        assert_eq!(rows.n_res(), n);
        assert_eq!(rows.res_name(n.saturating_sub(1)).map(str::len), Some(len));
        assert_eq!(rows.res_name(n), None);
        assert_eq!(rows.res_names.dictionary_bytes(), len);
    }
}
