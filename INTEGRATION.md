# foldParse integration contract

The drop-in path for using foldParse as a structure reader in a Python ML pipeline
(AtomWorks, biotite-based, or your own). This document states what interface
foldParse implements, its API surface, the exact AtomArray annotations and dtypes, and how
the bit-exact `float64` value proposition survives biotite's `float32` `.coord` contract.

**Claim boundary:** foldparse-python produces a valid bare AtomArray with the standard annotation
columns; the full AtomWorks annotation contract (BondList, molecule_id, CCD intra-residue bonds,
struct_conn inter-residue bonds) requires additional pipeline steps foldParse does not implement and
is not a drop-in replacement. **foldParse makes no parse-speed or DataLoader-throughput claim.** The
tree holds no measurement of parse time in a training step, and a pipeline that caches its features
past parse does not parse on the hot path at all. The case for foldParse is the BinaryCIF format,
the dual identifiers and the bit-exact `f64` coordinates, not Rust-vs-Python speed.

> Status: the Python surface below is built and smoke-tested (`make python`).

## Install

```bash
pip install 'foldparse[biotite]'
```

To build from a checkout, with Python ≥ 3.12 and the pinned build and test tools:

```bash
pip install -r scripts/python-requirements.txt
cd foldparse-python && maturin develop        # or: maturin build --release
```

The distribution is named **`foldparse`**; the import package is **`foldparse`**:

```python
import foldparse as fp
```

`numpy` is required at runtime. `biotite` (`>=1.5,<3`, the `biotite` extra) is required only for
`read_bcif` / `to_biotite` (the AtomArray path); the raw-column and sequence APIs do not need it.

## The drop-in entry point

```python
import foldparse as fp

atoms = fp.read_bcif("1abc.bcif")     # -> biotite.structure.AtomArray
```

`read_bcif(path)` returns a **biotite `AtomArray`** — the same type biotite's own readers
return — so it substitutes anywhere a pipeline builds an `AtomArray` from a structure file
(e.g. in place of `biotite.structure.io.pdbx.get_structure(...)`). That is what "drop-in"
means here.

> **Two behavioural differences to check before substituting.** The readers take
> biotite's `model` and `altloc` keywords, but the defaults differ:
>
> - **Multiple models.** A single-array reader (`read_bcif`, `read_mmcif`, `read_pdb`,
>   `read_structure`, `read_bcif_assembly`) raises `ValueError` on a file of more than one
>   model, where biotite with no `model` returns a stack. A model is a maximal run of
>   `_atom_site` rows sharing one `pdbx_PDB_model_num`, or a PDB `MODEL` … `ENDMDL` span.
>   `model=k` reads the k-th model in file order, from 1, and from the last for a negative
>   k, as biotite counts them; `model_num=n` reads the model numbered n. They differ where
>   a file's models are not numbered 1, 2, 3, … in order: 8UYE lists model 30 first, so
>   `model=1` is model 30 and `model=2` model 1, and 1CRR is numbered 21 to 40, so it has
>   no `model_num=1`. Each array carries its model's number as the `pdbx_PDB_model_num`
>   annotation, so biotite's `stack` of arrays of different models refuses them (delete
>   the annotation, or use a `read_*_stack`); a stack carries the numbers as
>   `stack.model_nums`, which a slice, a filter or `copy()` drops. Beside each,
>   `number_assumed` is true where the file gives no number. biotite and foldParse
>   give the same atoms for `model=k` with 1 ≤ |k| ≤ n on a file whose models are
>   contiguous (checked against biotite 1.5.0 and 2.0.0). Every other `k` raises, where
>   biotite does not always: from -(n+2) down, biotite 1.5.0's and 2.0.0's mmCIF reader
>   wraps around to another model. foldParse also raises on a model number that comes
>   back after another model's rows, whose rows biotite slices by first appearance, and on
>   a PDB `MODEL` serial given twice, which biotite reads as two models.
>   `read_bcif_stack`, `read_mmcif_stack` and `read_pdb_stack` read every model, and
>   refuse models that do not hold the same atoms, row for row; the `*_columns` readers
>   return every row in file order with its `model_num`, refusing no numbering, and
>   `split_models` divides them by runs of `model_num`, and a PDB dict by its
>   `model_spans`, so there spans with one serial are two models and an empty span is one.
>   The Strategy-A and Strategy-B routes below leave model selection to biotite's
>   `get_structure`, so none of these rules apply there.
> - **Alternate conformations.** foldParse keeps **every** altloc by default
>   (`altloc="all"`); biotite's default is `"first"`. With `"all"` a residue with alternate
>   conformations appears once per conformer, labelled in `label_alt_id`. `"first"` and
>   `"occupancy"` keep one conformer at each residue position, defined below.
>
> **The altloc rule** (`foldparse_model::Altloc`, the same in Rust and Python). An atom's
> altloc id is its `label_alt_id`; empty (`.`, `?`, absent, a blank PDB field) is no id, and
> any other string is an id as written, a digit included. A residue position is the atoms
> sharing chain, `label_seq_id`, `auth_seq_id` and insertion code, wherever they are in the
> file: not the residue name, so two residue types at one position (1EJG's Pro/Ser 22, Leu/Ile
> 25) are one position, and not `label_seq_id` alone, so each water is its own. An atom with no
> id is always kept. At each position with ids, `"first"` keeps the id of the first atom that has
> one, and `"occupancy"` the id whose atoms reach the highest occupancy (an id's occupancy is
> the largest of its atoms' there; a tie goes to the id met first). So a position keeps one
> conformer whole, and an atom it lacks is not taken from another. Against biotite 1.7.1 on
> 1EJG (843 atoms): both give 637 with `"first"`; with `"occupancy"` biotite gives 641,
> because it sums an id's occupancies, so at Thr 39 it keeps B (seven atoms at 0.43) over A
> (three atoms at 0.57) and foldParse keeps A.

## API surface

| Function | Signature | Returns |
|---|---|---|
| `read_bcif` | `read_bcif(path, *, model=None, model_num=None, altloc="all")` | biotite `AtomArray` of one model (the drop-in) |
| `read_bcif_stack` | `read_bcif_stack(path, *, altloc="all")` | biotite `AtomArrayStack`, one layer per model |
| `read_bcif_columns` | `read_bcif_columns(path)` | `dict` of raw columns, every row in file order (all floats `float64`) |
| `read_bcif_assembly` | `read_bcif_assembly(path, assembly_id="1", *, model=None, model_num=None, altloc="all")` | biotite `AtomArray` of the full biological assembly |
| `parse_atom_array` | `parse_atom_array(data: bytes)` | same `dict`, from in-memory bytes |
| `parse_assembly` | `parse_assembly(data: bytes, assembly_id="1", *, max_atoms=None, model=None, model_num=None, **limits)` | assembly-expanded column `dict` of one model |
| `split_models` | `split_models(columns: dict, *, max_models=None)` | `[(model_num, dict)]`, one per model, in file order |
| `to_biotite` | `to_biotite(columns: dict, *, max_decoded_bytes=None)` | biotite `AtomArray` from a column dict of one model |
| `atom37` / `na_atom37` / `unified_atom37` | `(data: bytes)` | AF2 / NA / unified atom37 tensor dict of one model (`float64` coords + `bool` mask); unified is the slot map only, with no token class index (the `foldparse-model` README lists what is not implemented) |

Every reader above also takes its input limits as keyword arguments (`max_decoded_bytes`,
`max_models`, ...; each docstring lists its own), defaulting to the Rust readers'. The
column readers (`read_*_columns`, `parse_atom_array`, `parse_mmcif`, `parse_pdb`) group
nothing, so they take no `max_models`; `split_models` and the model readers do.

Sequence/MSA helpers in `foldparse`: `parse_fasta` / `parse_a3m` / `parse_stockholm` /
`encode_sequence` / `encode_msa`.

## AtomArray annotations and dtypes

`read_bcif` / `to_biotite` populate the following on the returned `AtomArray` (n = atom
count). Identity strings come from BinaryCIF as Python `str`, materialised by biotite as
NumPy `<U…` (unicode) arrays.

| Annotation | dtype | Source column | Notes |
|---|---|---|---|
| `coord` | `float32` `(n, 3)` | `Cartn_{x,y,z}` | biotite's fixed contract (see below) |
| `coord_f64` | **`float64` `(n, 3)`** | `Cartn_{x,y,z}` | **bit-exact** — the reproducible coordinates |
| `chain_id` | `<U` | `label_asym_id` | **label** scheme (see the label/auth note) |
| `res_id` | `int64` | `label_seq_id` | **label** scheme; where the value is `.`/`?`, biotite's residue count (below) |
| `res_id_present` | `bool` | `label_seq_id` | false where the value is `.`/`?` |
| `res_name` | `<U` | `label_comp_id` | upper-cased |
| `atom_name` | `<U` | `label_atom_id` | |
| `element` | `<U` | `type_symbol` | upper-cased |
| `hetero` | `bool` | `group_PDB == HETATM` | |
| `ins_code` | `<U` | `pdbx_PDB_ins_code` | |
| `label_alt_id` | `<U` | `label_alt_id` | altloc; `""` when the atom has no alternate |
| `b_factor` | `float64` | `B_iso_or_equiv` | |
| `occupancy` | `float64` | `occupancy` | |
| `charge` | `float64` | `pdbx_formal_charge` | |
| `label_entity_id` | `<U` | `label_entity_id` | |
| `auth_seq_id` | `<U` | `auth_seq_id` | **auth** scheme, kept distinct |
| `auth_asym_id` | `<U` | `auth_asym_id` | **auth** scheme, kept distinct |
| `atom_id` | `<U` | `id` | atom serial |
| `pdbx_PDB_model_num` | `int32` | `pdbx_PDB_model_num` | the model's number, 1 where the file gives none; from PDB, the `MODEL` serial. A stack has `stack.model_nums` instead. `from_biotite` ignores it: the writers write model 1 |
| `number_assumed` | `bool` | — | true where the file gives no number and 1 is assumed. A stack has `stack.number_assumed` instead |
| `bonds` | `BondList(n)` | — | empty; bond inference is deferred (see below) |

**The `res_id` of a water or ligand.** In an `AtomArray`, `res_id` is what biotite 1.5 and later
give from `get_structure(..., use_author_fields=False)`. A row with no `label_seq_id` takes a
count of residues from 1 in its chain, where a residue starts when the label chain,
`auth_seq_id` or insertion code changes, and a chain when the label chain changes or
`auth_seq_id` falls. The count runs over every row of the model, before an altloc selection.
With no `auth_seq_id` in the file, the value is biotite's -1, and a column that is `.` or `?`
on every row of every model counts as none, where biotite counts; an `auth_seq_id` that is not an
integer, which biotite refuses, counts as text that never falls. `from_biotite` reads
`res_id_present`, so a written file has `.` where the read one did.

`read_bcif_columns(path)` / `parse_atom_array(bytes)` return the same fields as a plain
`dict`, with the float columns (`coord_x/y/z`, `b_factor`, `occupancy`, `charge`) as
`float64` numpy arrays, `res_id` `int32` (`RES_ID_NULL`, `-2147483648`, where
`res_id_present` is false), `res_id_present` / `hetero` `bool`, `model_num` `int32`, and the
identity columns as Python `str` lists. Beside them, `number_assumed` is a `bool`, and a PDB
dict's `model_spans` is an `int64` array of each `MODEL` record's serial and atom count.

The BinaryCIF and mmCIF readers read `_atom_site` strictly, and alike. A file is rejected
when `_atom_site` lacks a column the PDBx/mmCIF dictionary marks mandatory (`id`,
`type_symbol`, `label_atom_id`, `label_alt_id`, `label_comp_id`, `label_asym_id`,
`label_entity_id`, `label_seq_id`, `auth_asym_id`) or a coordinate column. It is also
rejected when a `label_seq_id` value is neither `.`/`?` nor a 32-bit integer. The mmCIF
reader rejects any data block, data name or category given twice; the BinaryCIF reader
rejects a category or column it reads that is given twice. A mandatory column may still
hold `.`/`?`: such a row reads `RES_ID_NULL` in `res_id` and the empty string in a text
column.

A coordinate, occupancy or B-factor that is not a finite number is an error in all three
readers, and so is a null coordinate; a null occupancy or B (`.`/`?`, a blank field in PDB)
reads 1.0 or 0. There are two
exceptions. A B of `nan` reads as NaN on any atom. AtomWorks' unresolved atom, all three
coordinates `nan` and occupancy 0, reads with NaN coordinates. `write_mmcif` writes both back
as `nan`, and `write_pdb` refuses them. PDB has no form for NaN: where an mmCIF file gives B as
`nan` (PDB-REDO, for a TLS group whose refinement diverged), its PDB twin can print `0.00`,
which reads as 0. Prefer the mmCIF.

### label vs auth (the integration caveat)

foldParse follows the AtomWorks contract (§3.7): the default `chain_id` / `res_id` carry the
**label** scheme (`label_asym_id` / `label_seq_id`), and the **auth** scheme is preserved
separately as `auth_asym_id` / `auth_seq_id`. biotite's own `get_structure` does the same from
2.0; before 2.0 its default, `use_author_fields=True`, puts *auth* in `chain_id` / `res_id`.
If your pipeline expects author numbering in the default fields, read `auth_asym_id` /
`auth_seq_id`. Keeping the two distinct is deliberate — collapsing them is the "deepest
correctness trap" the contract calls out.

## The `float64` / `float32` resolution

The value proposition is bit-exact, fully reproducible `float64` coordinates. A `float32`
narrowing changes every coordinate on the file's 0.001 Å grid that is not a multiple of
0.125 Å, over the whole range the PDB format can hold (a property, checked by the
`f32_narrowing_keeps_only_the_eighth_angstrom_grid` test in `foldparse-model`), and that breaks
bit-reproducibility from reading through to scoring. But biotite's `AtomArray.coord` is
`float32` by contract. A single object cannot be both, so foldParse carries **both**:

- **`.coord` is `float32`**: anything expecting a biotite AtomArray works unchanged.
- **`.coord_f64` is `float64` `(n, 3)`, bit-exact** — use it for hashing, caching, dedup,
  and metric scoring, where the lost precision matters. It describes the object only until
  `.coord` is edited: `bit_exact_coords` and `from_biotite` then use the edited coordinates, and
  `has_bit_exact_coords` returns `False`.
- The raw `float64` columns are also available directly from `read_bcif_columns(path)` /
  `parse_atom_array(bytes)` if you want the coordinates without the biotite object at all.

```python
atoms = fp.read_bcif("1abc.bcif")
atoms.coord.dtype        # float32  — biotite contract, drop-in compatible
atoms.coord_f64.dtype    # float64  — bit-exact, reproducible
# .coord is exactly the float32 view of .coord_f64:
#   (atoms.coord == atoms.coord_f64.astype("float32")).all()  -> True
```

### Reproducibility

Hash / cache keys must use the `float64` path (`coord_f64` or the raw columns), never the
`float32` `.coord`. The Rust core provides a canonical, architecture-independent content
fingerprint over the `float64` columns (`foldparse_model::fingerprint`); the same structure
yields the same key on any machine (`make repro` verifies this against the committed golden
ledger `tests/data/repro-golden.tsv`).

## AtomWorks drop-in strategies (A vs B)

There are two ways to run foldParse under `atomworks.io.parse()`; they trade off *where*
foldParse is injected against *whether the `float64` survives the pipeline*.

**Strategy A — swap `read_any` (f32, byte-identical to biotite).** foldParse decodes the file into a
real biotite `CIFBlock` (`fp.read_bcif_biotite_block(path)`), and biotite's own `get_structure` +
AtomWorks' category reads run on it unchanged. Its coordinates and annotations equal biotite's own
read of the same file (`foldparse-python/tests/smoke_biotite_compat.py` checks them with
`array_equal`), and it does not depend on the installed biotite reading BinaryCIF itself — but
biotite re-derives coords as **`float32`** from the block, so the asym unit that flows through
`parse()` is f32. Use it when you want a maximally faithful biotite drop-in and don't need
bit-reproducibility downstream.

```python
# read_any -> a real biotite CIFBlock foldParse decoded; get_structure runs unchanged.
block = fp.read_bcif_biotite_block("1abc.bcif")
stack = biotite.structure.io.pdbx.get_structure(block, model=None)   # f32 .coord
```

**Strategy B — swap `get_structure` (preserves `float64`).** `foldparse.atomworks.
get_structure` has biotite's `pdbx.get_structure` signature and delegates to it for the
entire structure (so its annotations, altloc filtering, model split and bonds are Strategy A's
own: the same call builds them), then overlays foldParse's exact **`float64`** coordinates as
`coord_f64`. The bit-exact f64 then survives end-to-end into the asym unit / featurization.
Use it when reproducibility (hashing / caching / scoring) matters through `parse()`.

```python
import foldparse.atomworks as fpa
block = fp.read_bcif_biotite_block("1abc.bcif")
stack = fpa.get_structure(block, model=None, use_author_fields=False)
fp.has_bit_exact_coords(stack)     # True
fp.bit_exact_coords(stack)         # (depth, n, 3) float64, aligned to stack.coord
# stack.coord itself is still float32 (biotite forces it); the f64 rides as coord_f64:
#   a (n, 3) annotation for a single model, a (depth, n, 3) attribute for a stack.
```

Wire Strategy B in by pointing the `get_structure` AtomWorks imports at `fpa.get_structure`.
The f64 overlay works on any block that carries full-precision coordinates — a foldParse
block (`read_bcif_biotite_block` / `read_mmcif_biotite_block`), whose Cartn columns are
foldParse's f64; on a biotite-native block (coords already f32) it degrades to f32-precision.

## Bonds

`read_bcif` sets an empty `BondList(n)` (BinaryCIF `_atom_site` carries no bonds), which
matches the "no inferred bonds" expectation of AtomWorks' `parse_atom_array`.

## Support matrix

| Input format | Reader | Notes |
|---|---|---|
| BinaryCIF (`.bcif`) | `read_bcif` | the primary path |
| mmCIF text (`.cif`) | `read_mmcif` | same AtomArray; ASU only (no assembly expansion) |
| legacy PDB (`.pdb`) | `read_pdb` | same AtomArray; ATOM/HETATM records only |
| any of the above | `read_structure` | dispatches on file extension |

All three front ends produce the **same** `AtomArray` for the asymmetric unit, as far as the
cross-reader differentials check it. `make mmcif-differential` compares the mmCIF reader with the
BinaryCIF reader on every column; `make pdb-differential` compares the PDB reader on atom and
residue names, element, the author chain and residue ids, coordinates and the hetero flag (not the
serial, which the PDB format counts differently). Identifiers are compared exactly. Floats are
compared bit for bit between mmCIF and BinaryCIF, and within `1e-3 + 1e-4·|x|` for PDB. An
entry's two files can themselves differ: its BinaryCIF may keep fewer decimals than its text,
and no sign on a zero. (Assembly expansion is reachable from the BinaryCIF path only;
mmCIF and PDB return the ASU.) All three are wrapped for Python — see the reader table above.

### Prefer BinaryCIF — feed `.bcif`, not `.cif`/`.pdb`

Because all three readers emit the same `AtomArray` (as compared above), the format
choice is a performance decision. The mmCIF reader tokenizes a text grammar and holds the whole
document in memory, where the BinaryCIF reader decodes typed columns directly, so expect text to
cost more CPU and memory per file. foldParse publishes no figure for the gap; measure it on your
own data with `foldparse-mmcif/examples/profile_read` (`profile_read <bcif|mmcif|pdb> <dir>`,
the same structures through each front end, under `perf` or `heaptrack`).

**Guidance:**

- The full wwPDB archive is published as BinaryCIF (RCSB ModelServer / the `*.bcif` mirror).
  Feed those `.bcif` files directly; do **not** convert to mmCIF text first.
- Reserve the mmCIF / legacy-PDB readers for inputs that are *only* available as text (a
  local prediction dump, a legacy deposit).
