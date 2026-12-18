# foldparse-mmcif

A reader and writer for PDBx/mmCIF text (`.cif`), the format the wwPDB, RCSB PDB and AlphaFold
DB distribute, built to the CIF 1.1 grammar they use. It reads `_atom_site`, the per-atom table,
into the same `AtomArray` as `foldparse-binarycif` and `foldparse-pdb`, with `f64` coordinates,
and writes one back. Chain and residue identifiers keep both the `label_*` and `auth_*` schemes,
as described in `foldparse-model`. `no_std` with `alloc`, no dependencies outside foldParse.
Part of [foldParse](https://github.com/demiurgebio/foldparse).

## Example

```rust,no_run
fn main() -> Result<(), Box<dyn core::error::Error>> {
    let text = std::fs::read_to_string("structure.cif")?;
    let document = foldparse_mmcif::parse(&text)?;
    let block = document.first_data_block().ok_or("no data block")?;
    let site = block.category_by_name("atom_site").ok_or("no _atom_site")?;
    let atoms = foldparse_mmcif::atom_array(site)?;
    println!("{} atoms", atoms.len());
    let cif = foldparse_mmcif::to_mmcif(&atoms, "structure")?;
    assert!(cif.starts_with("data_structure"));
    Ok(())
}
```

## Reading and writing

- The tokenizer reads data blocks, `loop_`, tags and values (bare, quoted, and `;` text fields
  that start in column 1). CIF 2.0 is a different grammar, not a superset: a file that opens
  with its magic code `#\#CIF_2.0` is an error.
- A bare value may start with `[` or `]`, which CIF 1.1 reserves; one that starts with `$` is an
  error. The writer quotes all three.
- It rejects what the format forbids. A duplicate data block, data name or category is an error
  (names compared ignoring case). So is an `_atom_site` that lacks an item the PDBx/mmCIF
  dictionary marks mandatory, or a `label_seq_id` that is neither `.`/`?` nor an integer.
  `type_symbol` and `label_comp_id` are upper-cased; every other value keeps its case.
- In the atom table a `.` or `?` reads as the column's default (1.0 for occupancy, 0 for
  B-factor and charge, an empty string for text); a coordinate has none, so there it is an
  error. Only `label_seq_id` keeps the difference (`res_id_present`).
- A coordinate, occupancy or B-factor that is not a finite number is an error, with two
  exceptions: a `nan` B-factor reads as NaN on any atom, and an unresolved atom as AtomWorks
  writes one, all three coordinates `nan` and occupancy 0, reads with NaN coordinates.
- A model is a run of `_atom_site` rows sharing one `pdbx_PDB_model_num`. `atom_array` reads
  a file of one model and refuses an ensemble; `atom_array_models` returns every model, in
  file order, as a `Model` (its number and atoms); `atom_array_model` returns the one a
  `ModelSelector` names: `Number(n)`, the model numbered n, or `Nth(k)` / `NthFromLast(k)`,
  the k-th in file order. A number that comes back after another model's rows is refused,
  and a model that is not there is an error that lists the numbers that are.
  `atom_array_rows` and `model_column` read every row and its number, refusing no
  numbering. Assemblies are not expanded: the asymmetric unit is returned.
- `parse_with_limits` and the `_with_limits` model readers take a `Limits` (line, name and
  code lengths, models) in place of the `MAX_*` defaults.
- The writer: `to_mmcif` output reads back as an `AtomArray` equal to `a`, for an `a` whose
  `res_name` and `element` are upper case (the reader upper-cases both). A NaN B-factor is
  written `nan`, and an unresolved atom with `nan` coordinates. A value the text cannot carry,
  such as a newline or any other non-finite number, is an error.

It is tested with known-answer tests, fuzzing and a comparison with foldParse's BinaryCIF reader
on the same structures (this checks consistency between two foldParse readers); no formal proof
covers this crate. Its lints deny `unwrap`, `expect`, indexing and unchecked arithmetic; a lint
is not a proof.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
