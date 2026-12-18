# foldparse-binarycif

A reader for [BinaryCIF](https://doi.org/10.1371/journal.pcbi.1008247) (`.bcif`), the compact
binary form of PDBx/mmCIF served by the RCSB PDB and AlphaFold DB. It exposes a file as data
blocks, categories and columns, decodes a column only when asked, and turns `_atom_site`, the
per-atom table, into the `AtomArray` of `foldparse-model`, with `f64` coordinates and the
`label_*` and `auth_*` identifiers kept apart. Built on `foldparse-msgpack` and
`foldparse-codecs`; `no_std` with `alloc`, no dependencies outside foldParse. Part of
[foldParse](https://github.com/demiurgebio/foldparse).

## Example

```rust,no_run
use foldparse_binarycif::{File, atom_array};

fn main() -> Result<(), Box<dyn core::error::Error>> {
    let bytes = std::fs::read("structure.bcif")?; // uncompressed: decompress a .bcif.gz first
    let file = File::from_bytes(&bytes)?;
    let site = file.first_data_block()?.category_by_name("_atom_site")?;
    let cartn_x = site.column_by_name("Cartn_x")?.decode()?;
    println!("{} rows; Cartn_x = {cartn_x:?}", site.row_count().get());

    let atoms = atom_array(site)?;
    println!("{} atoms", atoms.len());
    Ok(())
}
```

A column may carry a mask that marks each cell present, `.` (does not apply) or `?` (not
known); `decode_cells` returns the column as `CifValue`s with the three kept apart.

## Atoms

- A model is a run of `_atom_site` rows sharing one `pdbx_PDB_model_num`. `atom_array` reads
  a file of one model and refuses an ensemble; `atom_array_models` returns every model, in
  file order, as a `Model` (its number and atoms); `atom_array_model` returns the one a
  `ModelSelector` names: `Number(n)`, the model numbered n, or `Nth(k)` / `NthFromLast(k)`,
  the k-th in file order. A file can list model 30 before model 1, so the two differ. A
  number that comes back after another model's rows is refused, and a model that is not
  there is an error that lists the numbers that are. `atom_array_rows` and `model_column`
  read every row and its number, refusing no numbering. All keep the `label_*` and `auth_*`
  schemes, as described in `foldparse-model`.
- It applies the same checks and defaults to `_atom_site` as `foldparse-mmcif`, except that a
  duplicate category or column name is reported only when the reader looks that name up.
- `assembly` expands a biological assembly (`pdbx_struct_assembly_gen`, Cartesian products
  included) from the model a `ModelSelector` names, and `assembly_from` from the model given.
  `foldparse-mmcif` and `foldparse-pdb` return the asymmetric unit.
- `File::with_limits` sets the `Limits` every read of the file applies: the decode budget, rows
  per input byte, models, assembly atoms and operator sequences. The `MAX_*` constants are the
  defaults.

It is tested against a reference decoder and fuzzed; no formal proof covers this crate. Its
lints deny `unwrap`, `expect`, indexing and unchecked arithmetic; a lint is not a proof.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
