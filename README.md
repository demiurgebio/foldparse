# foldParse

**BinaryCIF, mmCIF, and legacy-PDB readers for Rust**, over one columnar `AtomArray`
model — with bit-exact `float64` coordinates.

On crates.io: `foldparse-msgpack`, `foldparse-model`, `foldparse-codecs`, the readers
`foldparse-binarycif`, `foldparse-mmcif` and `foldparse-pdb`, and `foldparse`, which re-exports
the model and the three readers in one dependency. On PyPI: the Python wheel `foldparse`.
`foldparse-msa` is in this repository only.

```toml
[dependencies]
foldparse-codecs = "0.1"
```

```rust
use foldparse_codecs::{codecs::integer_packing, Column};

// The canonical IntegerPacking vector: signed, byteCount = 1, sentinel +127.
let packed = Column::I8(vec![1, 0, -3, 42, 127, 1, 27, 127, 4]);
let decoded = integer_packing::decode(&packed, 1, false, 7)?;
assert_eq!(decoded, Column::I32(vec![1, 0, -3, 42, 128, 27, 131]));
# Ok::<(), Box<dyn std::error::Error>>(())
```

The write path is `write_atom_site` (mmCIF) and `write_pdb` in Rust, and `write_mmcif` and
`write_pdb` in the Python bindings; it writes the `_atom_site` loop (mmCIF) and the ATOM/HETATM
records (PDB) only, not a full-fidelity round trip of every category.

**Stability.** Versions follow SemVer. Beyond that, nothing is promised yet: the AtomArray
annotation set and dtypes are described in `INTEGRATION.md` but are not a versioned schema, and
may change in any 0.x release.

## Python

```sh
pip install 'foldparse[biotite]'
```

Python 3.8 or later. Without the `biotite` extra, only the `*_columns` readers work. To build
from a checkout instead, install maturin and a Rust toolchain, then run `maturin develop --release`
in `foldparse-python`.

```python
import foldparse

atoms = foldparse.read_bcif("1abc.bcif")   # also read_mmcif and read_pdb
atoms.coord        # float32, the biotite contract
atoms.coord_f64    # float64, exactly as decoded
columns = foldparse.read_bcif_columns("1abc.bcif")   # numpy columns, no biotite needed
```

The readers return a biotite `AtomArray` and need biotite; the `*_columns` readers need only
numpy. Use `coord_f64` for hashing or caching. Bonds are empty, and chain and residue ids follow
the label numbering, with the author numbering in `auth_asym_id` and `auth_seq_id`; a water or
ligand, which has no label number, gets the residue id biotite's own reader gives it. An
ensemble raises unless `model=k` (the k-th, as biotite counts) or `model_num=n` (the model
numbered n) picks one model (`read_bcif_stack` reads all), and every alternate location is
kept unless `altloc="first"` or `"occupancy"`; [`INTEGRATION.md`](INTEGRATION.md) has the
rest.

---

## What is proved and what is validated

**Proved** = a machine-checked theorem from Kani (bounded model checking on the real compiled Rust)
or Lean 4 via Charon/Aeneas (full-domain, axiom-gated to `{propext, Classical.choice, Quot.sound}`).
The Lean proofs also trust `lean/Foldparse/Builtins.lean`, hand-written models of the
standard-library items Aeneas does not provide. **Tested** = doctests, KATs, differential vs
reference readers, and fuzz — strong, but sampling. A parser touching floats, strings, or the heap
can only be *tested*; the *proved* tier is the pure-integer codec cores:

<!-- BEGIN verification-claims: generated from reference/verification-claims.tsv by `scripts/claims-check.sh --write`; do not edit by hand -->
| Codec | Lean (full-domain, axiom-gated) | Kani (bounded: no-panic + OOB) |
| --- | --- | --- |
| Delta | decode + roundtrip, full-domain | yes |
| RunLength | expansion core (Σcount length), full-domain | yes |
| IntegerPacking | encoder's i32 stream core roundtrip vs the sentinel decode spec, full-domain (public `encode` is tested-tier, decode Kani-tier) | yes |
| FixedPoint | integer overflow guard, full-domain (float decode is tested-tier) | yes |
| IntervalQuantization | — (float; tested-tier only) | yes |
| StringArray | — (string/UTF-8; tested-tier only) | yes |
| ByteArray | — (reinterpret; tested-tier only) | yes |
| hybrid-36 | — (Kani round-trip + no-panic) | yes |
<!-- END verification-claims -->

Most of the correctness surface (the CIF state machine, auth/label resolution, altloc,
assemblies) tops out at differential testing rather than proof. The oracle and the corpus
differ per reader, so they are named individually rather than pooled:

| Reader | External oracle | Corpus | Disagreements |
|---|---|---|---|
| `foldparse-pdb` | independent reader (`make pdb-oracle`) | 8 RCSB structures fetched 2026-12-03 and 4 PDB-REDO entries fetched 2026-12-07, listed with checksums in [`tests/data/pdb-oracle/`](tests/data/pdb-oracle/) | **0** across 40,578 and 31,949 atoms (coordinates within 1e-3 Å) |
| `foldparse-mmcif` | independent reader's CIF table layer (`make mmcif-oracle`) | 12 RCSB entries fetched 2026-12-09, the 4 PDB-REDO entries above, and the repro ledger's first 200 entries fetched 2026-12-10, listed with checksums in [`tests/data/mmcif-oracle/`](tests/data/mmcif-oracle/) | **0** across 295,795, 31,949 and 1,363,474 atoms (numbers bit-equal, text exact) |

**`foldparse-binarycif` decode has a differential but no published count.** `make differential` and
`make m2-sweep` compare it column by column against the mol\* reference decoder. No count is given
here: a published count needs its input list and the archive snapshot date committed beside it, and
no run of the sweep kept them.

No `unsafe` in any crate (`unsafe_code` is denied in each).

---

## Read

- **[`DESIGN.md`](DESIGN.md)** — crate graph, data model, verification matrix.
- **[`reference/MANIFEST.md`](reference/MANIFEST.md)** — the specs and the differential oracles.
- **[`CONTRIBUTING.md`](CONTRIBUTING.md)** — the tested-vs-proved rule and how to send a change.
- **[`SECURITY.md`](SECURITY.md)** — how to report a vulnerability.

## How to cite

Cite foldParse with [`CITATION.cff`](CITATION.cff).

## License

BSD-3-Clause. See [`LICENSE`](LICENSE).

Copyright is held by Demiurge. Everyone taking part follows the
[code of conduct](CODE_OF_CONDUCT.md).
