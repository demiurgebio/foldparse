# foldParse

foldParse reads BinaryCIF, PDBx/mmCIF and legacy PDB structure files into numpy columns or
biotite AtomArrays, and writes mmCIF and PDB. It is meant for pipelines that prepare training and
inference inputs for structure-prediction models. Coordinates are returned as `float64`, exactly
as decoded from the file, next to biotite's `float32` `.coord`; `float32` cannot hold most
coordinates given to 0.001 Å exactly. The parsing is done in Rust by
[foldParse](https://github.com/demiurgebio/foldparse); this package is its Python interface.

```sh
pip install foldparse              # numpy columns
pip install 'foldparse[biotite]'   # biotite AtomArrays as well
```

The package needs Python 3.8 or later; the biotite extra (biotite 1.5 to 2.x) needs Python 3.11
or later, as biotite 1.5 does.

```python
import foldparse

atoms = foldparse.read_bcif("1abc.bcif")   # a biotite AtomArray (needs foldparse[biotite])
atoms.coord          # float32, as biotite stores it
atoms.coord_f64      # float64, as decoded from the file
columns = foldparse.read_bcif_columns("1abc.bcif")   # plain numpy columns, no biotite
```

Files come from the RCSB PDB or AlphaFold DB. `read_mmcif`, `read_pdb` and `read_structure`
(which picks the reader by file extension) work the same way. `write_mmcif` and `write_pdb` take
the dict `*_columns` returns and return the file's bytes; they write one model, and a dict with
several, or a value the format cannot hold, raises `ValueError`.

What comes back:

- `*_columns` returns a dict: numeric columns as numpy arrays (`coord_x`, `coord_y`, `coord_z`
  in `float64`, with `b_factor`, `occupancy`, `charge`, `res_id`, `model_num`), identifier
  columns (`chain_id`, `res_name`, `atom_name`, `element`, ...) as lists of `str`.
- `chain_id` and `res_id` hold the wwPDB's `label_*` numbering; the depositor's `auth_*`
  identifiers are kept as separate annotations. Waters and ligands have no `label_seq_id`: in a
  dict their `res_id` is -2147483648 and `res_id_present` is false; an AtomArray gives each the
  `res_id` biotite's own reader gives it, and keeps `res_id_present`. A PDB file has author
  numbering only, so there the two schemes are the same.
- A `.` or `?` (in PDB, a blank field) in occupancy, B-factor, charge or a text column reads as
  that column's default (1.0, 0, 0, an empty string). A coordinate, occupancy or B-factor that
  is not a finite number raises `ValueError`, with two exceptions. A `nan` B-factor reads as NaN
  on any atom (`np.isnan(b_factor)` finds them). An unresolved atom as AtomWorks writes one, all
  three coordinates `nan` and occupancy 0, reads with NaN coordinates. `write_mmcif` writes both
  back as `nan`; `write_pdb` refuses them.
- Every alternate location is kept by default, each its own atom labelled in `label_alt_id`
  (`alt_id` in a dict); `altloc="first"` or `"occupancy"` keeps one conformer at each
  residue position, as `INTEGRATION.md` defines.
- `read_bcif`, `read_mmcif`, `read_pdb` and `read_structure` read one model: an ensemble
  raises `ValueError` unless `model=k` picks the k-th in file order (from 1, or from -1 for
  the last), as biotite counts, or `model_num=n` the one numbered n. A file can list model 30
  first, or have no model 1, so the two differ. The array's `pdbx_PDB_model_num` annotation
  says which model it is, and `number_assumed` whether the file gave that number. A model
  number that comes back after another model's rows, or a PDB `MODEL` serial given twice,
  raises `ValueError`: the file does not say which rows are one model, and `*_columns`
  still reads every row with its `model_num`.
  `read_bcif_stack`, `read_mmcif_stack` and `read_pdb_stack` return one layer per model, its
  number in `stack.model_nums` beside `stack.number_assumed`, and need every model to hold
  the same atoms. A stack holds
  `float32` coordinates only; `split_models` divides a `*_columns` dict by model and keeps
  `float64`, a PDB dict by its `MODEL` spans (`model_spans`).
- The asymmetric unit is returned. `read_bcif_assembly(path, assembly_id="1")` expands a
  biological assembly from one model of a BinaryCIF file and gives each copy's chains new
  names (`{chain}-{copy}`); the mmCIF and PDB readers do not expand.
- The AtomArray's bond list is empty; foldParse does not infer bonds.
- Gzipped files (`.gz`) are not decompressed; decompress them first.

If you change `.coord`, `coord_f64` no longer matches it; `bit_exact_coords` then returns the
edited values and `has_bit_exact_coords` says which case you have.

Other categories (`entity`, `entity_poly`, `struct_conn`, the assembly operators) are read with
`read_cif_block` and `read_bcif_block`, as strings; foldParse does not interpret them.
`atom37`, `na_atom37` and `unified_atom37` take the bytes of a BinaryCIF file and return atom37
coordinates with a presence mask, of a file of one model. `parse_fasta`, `parse_a3m` and
`parse_stockholm` take the text of a multiple sequence alignment and return (header, sequence)
pairs.

Each reader refuses input past its limits (models, decoded bytes, line length, ...) and takes
them as keyword arguments, such as `read_bcif(path, max_models=50_000)`: raise one to read a
file that is over a default, lower any for input you do not trust. `help()` on a function
lists its own.

The Rust crates underneath carry the proofs listed in the repository's README, which cover parts
of the BinaryCIF codecs and hybrid-36 numbering; this Python layer is tested, not proved.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
