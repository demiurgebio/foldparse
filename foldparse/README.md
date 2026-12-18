# foldparse

The foldParse readers in one dependency. This crate re-exports `foldparse-model` and, behind
default features, the three readers, each of which fills the same columnar `AtomArray`:

| Feature | Module | Reads and writes |
|---|---|---|
| `binarycif` | `foldparse::binarycif` | BinaryCIF (`.bcif`), the format the RCSB PDB and AlphaFold DB serve |
| `mmcif` | `foldparse::mmcif` | PDBx/mmCIF text |
| `pdb` | `foldparse::pdb` | the legacy PDB format (`ATOM` and `HETATM` records) |

`foldparse::model` is always there. Turn off default features and name the readers you want
to build fewer of them. `no_std` with `alloc`, no dependencies outside foldParse. Each
reader's own README says what it reads and what it does not. Part of
[foldParse](https://github.com/demiurgebio/foldparse).

## Example

```rust
fn main() -> Result<(), Box<dyn core::error::Error>> {
    let pdb = concat!(
        "ATOM      1  N   GLY A   1      11.104   6.134  -6.504  1.00 30.00           N  \n",
        "END\n",
    );
    let atoms = foldparse::pdb::parse(pdb)?;
    let cif = foldparse::mmcif::to_mmcif(&atoms, "example")?;
    let document = foldparse::mmcif::parse(&cif)?;
    let block = document.first_data_block().ok_or("no data block")?;
    let site = block.category_by_name("atom_site").ok_or("no _atom_site")?;
    let again = foldparse::mmcif::atom_array(site)?;
    assert_eq!(again.coord_x(), atoms.coord_x());
    Ok(())
}
```

BSD-3-Clause. Copyright (c) 2026 Demiurge.
