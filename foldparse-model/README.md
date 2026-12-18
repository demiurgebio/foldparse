# foldparse-model

The atom table that the foldParse readers for BinaryCIF, PDBx/mmCIF and legacy PDB files all
return, so code that works on atoms, such as a structure-prediction data pipeline, does not
depend on the file format. `AtomArray` holds one row per atom with `f64` coordinates and the
`label_*` and `auth_*` identifiers as separate columns; `CifValue` keeps CIF's `.` and `?` apart
from a value. It has no parser of its own; the readers are the `foldparse-binarycif`,
`foldparse-mmcif` and `foldparse-pdb` crates. `no_std` with `alloc`, no dependencies. Part of
[foldParse](https://github.com/demiurgebio/foldparse).

## What it holds

- `AtomArray`: a columnar atom table with the AtomWorks column set. Coordinates and per-atom
  scalars are `f64` (narrowing to `float32` changes every coordinate given to 0.001 Å that is
  not a multiple of 0.125 Å), and the identity columns are a dictionary-backed `StringColumn`.
- `label_*` columns hold the wwPDB's own identifiers; `auth_*` columns hold the depositor's
  chain and residue numbers. Both are kept and neither is converted to the other. Waters and
  ligands have no `label_seq_id`, so use `auth_seq_id` for them.
- `CifValue<T>` and `Presence`: a cell is present, `.` (does not apply) or `?` (not known),
  the three states mmCIF uses for a missing value. `AtomArray` itself keeps the difference
  only for `label_seq_id` (`res_id_present`); the readers fill other missing cells with the
  column's default.
- `fingerprint`: a 64-bit FNV-1a hash of the atom columns (float bits little-endian, fixed
  column order), so it does not depend on the machine. It is a cache or deduplication key, not a
  cryptographic digest.
- atom37: `atom37`, `na_atom37` and `unified_atom37` project the atoms into 37-slot coordinate
  tensors with a presence mask, using the 37-slot protein layout of structure-prediction models
  (the 20 standard amino acids, with `MSE` read as `MET`), a nucleic-acid slot map
  (`DA/DC/DG/DT/DN`, `A/C/G/U/N`) or their union. An unresolved atom (occupancy not positive, or
  a non-finite coordinate) fills no slot, and its coordinates are discarded.
- `select_altloc`: every alternate location (`Altloc::All`), or one conformer at each residue
  position (chain, `res_id`, `auth_seq_id`, insertion code; not the residue name), the first
  altloc id met (`First`) or the one of highest occupancy (`Occupancy`), with every atom that
  has no id.
- Models of an ensemble, the same in every reader. `model_runs` groups a column of model
  numbers into models, each a maximal run of rows sharing one number, and refuses a number that
  comes back after another model's rows. `ModelSelector` names a model by its number
  (`Number`), by position from either end (`Nth`, `NthFromLast`), or as the only one (`Only`):
  a file can list model 30 first, so position and number differ. `Model` is what a reader
  returns: the number, `number_assumed` where the file gives none (it is then 1), and the atoms.
- Biological assembly generation from `pdbx_struct_assembly_gen` operator expressions.

The atom37 projection has limits. It has no token class index, so the union is the slot map of
AtomWorks' `UNIFIED_ATOM37_ENCODING` and not the full encoding: there is no `<M>` mask class and
no atomized `<A>` class (a ligand projects as an empty row), no map has `UNK`, and modified
residues other than `MSE` have no parent mapping. From mmCIF and BinaryCIF, consecutive
non-polymer residues of one chain (waters, typically) share one row, because their
`label_seq_id` is null. Alternate locations are chosen per slot (the first resolved atom), not
per residue, so a row can mix conformers; where two residue names share one position, a row can
mix residue types under the first atom's `res_name`.

## Example

A reader fills an `AtomArrayBuilder` column by column and `build` checks it. Here, by hand,
two atoms of one glycine:

```rust
use foldparse_model::{AtomArrayBuilder, CifValue, Hierarchy, Presence, StringColumn, fingerprint};

fn main() -> Result<(), foldparse_model::ModelError> {
    let col = |rows: [&str; 2]| StringColumn::from_str_iter(rows);
    let atoms = AtomArrayBuilder {
        n: 2,
        chain_id: col(["A", "A"])?,
        res_id: vec![1, 1],
        res_id_present: vec![true, true],
        res_name: col(["GLY", "GLY"])?,
        atom_name: col(["N", "CA"])?,
        element: col(["N", "C"])?,
        hetero: vec![false, false],
        coord_x: vec![11.104, 12.560],
        coord_y: vec![6.134, 6.150],
        coord_z: vec![-6.504, -6.236],
        b_factor: vec![30.0, 29.5],
        occupancy: vec![1.0, 1.0],
        charge: vec![0.0, 0.0],
        label_entity_id: col(["1", "1"])?,
        auth_seq_id: col(["1", "1"])?,
        atom_id: col(["1", "2"])?,
        ins_code: col(["", ""])?,
        alt_id: col(["", ""])?,
        auth_asym_id: col(["A", "A"])?,
        hierarchy: Hierarchy::default(),
    }
    .build()?;

    assert_eq!(atoms.len(), 2);
    assert_eq!(atoms.atom_name().get(1), Some("CA"));
    assert_eq!(atoms.coord_x()[1], 12.560); // f64, as written in the file

    // The fingerprint hashes the columns in a fixed order, so equal columns
    // hash equal, here and on any other machine.
    assert_eq!(fingerprint(&atoms), fingerprint(&atoms.clone()));

    // A CIF `?` stays distinct from `.` and from a value.
    let unknown: CifValue<f64> = CifValue::Unknown;
    assert_eq!(unknown.presence(), Presence::Unknown);
    assert_eq!(unknown.as_present(), None);
    Ok(())
}
```

The builder is a struct literal with every column named, so a column added to the model is a
compile error at every reader rather than a column silently left empty, and `build` checks that
every column has the same length. The crate also builds for a bare-metal target
(`thumbv7em-none-eabi`), and its lints require checked arithmetic and `Result` or `Option` on
fallible paths. It is tested with known-answer tests and doctests; no formal proof covers this
crate.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
