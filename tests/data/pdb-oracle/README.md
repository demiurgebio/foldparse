# The legacy-PDB oracle runs behind the README's figures

The README and CHANGELOG quote two figures for `foldparse-pdb`: **0 disagreements across 40,578
atoms in 8 RCSB structures** and **0 across 31,949 atoms in 4 PDB-REDO entries**. This directory
is what those figures ran on.

| | |
|---|---|
| target | `make pdb-oracle` (`foldparse-pdb/examples/pdb_dump.rs`, then `scripts/gemmi-oracle.py`), once per corpus |
| id list | [`ids.txt`](ids.txt), the default list of `scripts/fetch-pdb-sample.sh` |
| id list sha256 | `4ac8fd9d82c419d000175b889d56a0aeda8392023e7545e2dea060105dd77be6` |
| snapshot | the eight `.pdb` files as served by `https://files.rcsb.org/download/` on 2026-12-03; their sha256 sums are [`files.sha256`](files.sha256) |
| toolchain | `nightly-2025-11-21` (`rust-toolchain.toml`) |
| oracle | gemmi 0.7.5, run out of process |
| tolerances | coordinates within 1e-3 Å; occupancy and B-factor within 1e-2 (the oracle stores them as `float32`); identifiers, element and hetero flag exact |
| pairing | both sides flatten every model; atoms are paired by sorting on coordinates (rounded to 0.001 Å) and then atom name, so the `coords` row checks that both readers return the same set of positions, and the other rows compare the paired atoms |

The result, as `make pdb-oracle` printed it (abridged: the fetch lines and the per-structure
`OK` lines are left out):

```text
pdb_dump: 8 structures, 40578 atoms
class         disagreeing
atom_count              0
coords                  0
chain                   0
seq                     0
resname                 0
atom_name               0
element                 0
occupancy               0
b_factor                0
hetero                  0

gemmi-oracle: 0 total disagreements across 40578 atoms
```

## The PDB-REDO entries

PDB-REDO's legacy-PDB files hold two forms the archive's do not. Toolchain, oracle version,
tolerances and pairing are as above.

| | |
|---|---|
| id list | [`redo-ids.txt`](redo-ids.txt), the default list of `scripts/fetch-pdb-redo-sample.sh` |
| id list sha256 | `9d8682d4677c3f43bbc450ec9f073b0360cda76ed5f5d269fb970b5fb85e3041` |
| snapshot | each entry's `_final.pdb` and `_final.cif` as PDB-REDO served them on 2026-12-07; their sha256 sums are [`redo-files.sha256`](redo-files.sha256) |
| long residue names | 6q3o writes A1IMX as the alias `~MX`, and 7h7u A1AQD and A1AQE as `~QD` and `~QE`, each named by a `HETNAM` record |
| residue numbers past 9999 | 5t1s and 7t4v number waters from 10001, each on a line shifted one column |
| what the oracle reads | the entry's mmCIF, not its `.pdb`: gemmi's PDB reader does not follow the shifted line, and the mmCIF holds each long name in full |

```text
pdb_dump: 4 structures, 31949 atoms
class         disagreeing
atom_count              0
coords                  0
chain                   0
seq                     0
resname                 0
atom_name               0
element                 0
occupancy               0
b_factor                0
hetero                  0

gemmi-oracle: 0 total disagreements across 31949 atoms
```

## Running it again

```sh
scripts/fetch-pdb-sample.sh                          # fetches ids.txt into tests/data/pdb/
scripts/fetch-pdb-redo-sample.sh                     # fetches redo-ids.txt into tests/data/pdb-redo/
sha256sum -c tests/data/pdb-oracle/files.sha256 tests/data/pdb-oracle/redo-files.sha256   # are these the same inputs?
ls tests/data/pdb/*.pdb tests/data/pdb-redo/*.pdb | wc -l   # must print 12: the tools read the whole directory
pip install --require-hashes -r scripts/gemmi-requirements.txt   # the recorded oracle, in a venv
make pdb-oracle ORACLE_PY=<that venv's python>
```

Both sources serve the current version of each entry, so a later fetch can differ from the
recorded files. The checksum step tells you whether it does. If any file fails it, the run is on
different inputs, and its count is not the figure above.
