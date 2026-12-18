# foldparse-pdb

A reader and writer for the coordinate records (`ATOM`, `HETATM`) of the legacy PDB format,
filling the same columnar `AtomArray` as `foldparse-mmcif` and `foldparse-binarycif`.
Multi-model files are read model by model. Hybrid-36 numbering, used once atom serials pass
99,999 or residue numbers pass 9,999, is supported. Connectivity, unit cell and sequence records
are not read. A PDB file has author numbering only, so `label_*` and `auth_*` hold the same
values. `no_std` with `alloc`, no dependencies outside foldParse. Part of
[foldParse](https://github.com/demiurgebio/foldparse).

## Example

```rust
fn main() -> Result<(), Box<dyn core::error::Error>> {
    let text = concat!(
        "ATOM      1  N   GLY A   1      11.104   6.134  -6.504  1.00 30.00           N  \n",
        "END\n",
    );
    let atoms = foldparse_pdb::parse(text)?;
    assert_eq!(atoms.len(), 1);
    assert_eq!(atoms.coord_x()[0], 11.104);
    assert_eq!(foldparse_pdb::to_pdb(&atoms)?, text);
    Ok(())
}
```

## Reading

- `parse_models` returns each `MODEL` … `ENDMDL` span, an empty one included, as a `Model`
  (its serial and atoms), in file order; `parse` reads a single-model file and returns an
  error for a multi-model one (more than one `MODEL` record); `parse_model` returns the one a
  `ModelSelector` names: `Number(n)`, the serial n, or `Nth(k)` / `NthFromLast(k)`, the k-th
  span. A serial given twice is an error, as is an atom outside every model in a file that
  has models. `parse_rows` reads every atom with its serial, refusing no serial, and each
  `MODEL` span's serial and atom count, so repeated serials and empty spans stay apart. The
  `_with_limits` readers take the most models to read (`Limits`), 10,000 by default.
- `TER`, `CONECT`, `CRYST1`, `SEQRES` and `ANISOU` are skipped, so the array has no bonds, unit
  cell, anisotropic B-factors or full sequence.
- Every alternate location is read: each conformer is its own row, with its label in `alt_id`
  and its occupancy unchanged. `foldparse-model`'s `select_altloc` keeps one.
- It reads insertion codes, charge forms (`2+`, `1-`, `-2`) and two-character chain IDs
  (columns 21-22, an extension of the format), and infers an element from the atom name when
  the element column is blank: by position, and only a real element symbol, else empty.
- It reads the PDB-REDO wide residue-number form, where a decimal residue number overflows its
  column and shifts the coordinate block; x, y and z are then read by whitespace.
- A blank occupancy or B-factor reads 1.0 or 0. Any other coordinate, occupancy or B-factor
  that is not a finite number is an error, with two exceptions: a `nan` B-factor reads as NaN,
  and an unresolved atom, x, y and z `nan` and occupancy 0, reads with NaN coordinates.
  `to_pdb` refuses both. A PDB file can print `0.00` for a B its mmCIF twin gives as `nan`;
  prefer the mmCIF.
- A residue name too long for its column, written as a three-character alias starting with
  `~`, reads as the name the alias's `HETNAM` record gives in columns 72-79. An alias with no
  such record is kept as written, and one given two names is an error.

## Writing

`to_pdb` writes coordinates to three decimals and occupancy and B-factor to two, so PDB text is
not a bit-exact path; use mmCIF or BinaryCIF for that. Writing, parsing and writing again gives
the same text where every atom has an element.

Hybrid-36 is read and written. Kani checks, with a loop bound of 37, that every `i32` the
encoder accepts decodes back to itself at both widths and that decoding arbitrary bytes does not
panic. The record parser and the writer are tested, not proved. The crate's lints deny `unwrap`,
`expect`, indexing and unchecked arithmetic; a lint is not a proof.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
