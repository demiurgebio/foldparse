# The mmCIF oracle runs behind the README's figures

The README and CHANGELOG quote three figures for `foldparse-mmcif`: **0 disagreements across
295,795 atoms in 12 RCSB entries**, **0 across 31,949 atoms in 4 PDB-REDO entries** and **0
across 1,363,474 atoms in the repro ledger's first 200 entries**. This directory is what those
figures ran on.

| | |
|---|---|
| target | `make mmcif-oracle` (`foldparse-mmcif/examples/mmcif_dump.rs`, then `scripts/gemmi-mmcif-oracle.py`), once per corpus |
| id lists | [`ids.txt`](ids.txt), the default list of `scripts/fetch-mmcif-sample.sh`; [`ledger-ids.txt`](ledger-ids.txt), its `--ledger` list, the first 200 ids of [`../repro-golden.tsv`](../repro-golden.tsv) |
| id list sha256 | `ids.txt` `031f4e110f8995b7b4cb430f3c4a7dbdd481bf8710652fe1a5ab6f747af128f1`; `ledger-ids.txt` `323708b5a1cbd4d56eaed28045cfc47e523c35202d4ef68e770ed49034931b39` |
| snapshot | the `.cif` files as served by `https://files.rcsb.org/download/`: the twelve on 2026-12-09, sums in [`files.sha256`](files.sha256); the 200 on 2026-12-10, sums in [`ledger-files.sha256`](ledger-files.sha256) |
| toolchain | `nightly-2025-11-21` (`rust-toolchain.toml`) |
| oracle | gemmi 0.7.5's CIF layer (`gemmi.cif.read`, the first block's `_atom_site` table, `as_string` and `as_number` on each value), run out of process |
| pairing | row by row, in file order: each model is one run of rows (the reader refuses a model number that comes back), which is the order the dump writes them in |
| tolerances | none: coordinates, occupancy, B-factor and formal charge equal as `f64` bits; every other column equal as text |

The oracle is gemmi's table, not its structure model, so it makes no choices of its own: every
value compared is one gemmi tokenized, unquoted and parsed, with the reader's documented
defaults applied (`.`, `?` or an absent column gives "", occupancy 1.0, B and charge 0.0, a
null `label_seq_id`, model 1; element and residue name upper-cased; a `nan` coordinate matches
only a NaN). Compared per row: model number, `id`, `label_asym_id`, `label_seq_id`,
`label_entity_id`, `auth_asym_id`, `auth_seq_id`, insertion code, altloc, `label_comp_id`,
`label_atom_id`, `type_symbol`, the three coordinates, occupancy, B, formal charge and
`group_PDB`.

What it checks: the tokenizer, quoting, number parsing, which value lands in which column, the
defaults, and the grouping of rows into models. What it does not: any category but
`_atom_site`, gemmi's structure-level reading, and text no file here holds. No file written by
a design pipeline is in the corpus (bare `[]` values elsewhere in the file, `nan` coordinates on
unresolved atoms): none at hand had a licence to publish. The reader's own tests pin both rules
(`foldparse-mmcif/src/tests.rs`).

The entries of `ids.txt`, and what each brings that the others do not:

| entry | atoms | what it covers |
|---|---:|---|
| 1ake, 1crn, 1ogz, 1tqn, 4hhb | 13,978 | the legacy-PDB oracle's entries: polymers, ligands, waters (`label_seq_id` `.`) |
| 1l2y | 11,552 | 38 models |
| 1hzh | 10,647 | 252 atoms with an insertion code |
| 3nir | 1,026 | 534 atoms with an altloc |
| 4v6x | 237,685 | a structure with no legacy-PDB file: every auth chain id is more than one character |
| 5cmd, 6vbn | 15,048 | formal charges (100 and 380 atoms) |
| 7h7u | 5,859 | five-character CCD codes (A1AQD, A1AQE) and 184 altloc atoms |

The ledger's 200 are not chosen for what they hold; five of them (1ake, 1crn, 1l2y, 1ogz,
1tqn) are in `ids.txt` too.

The result for `ids.txt`, as `make mmcif-oracle` printed it (abridged: the fetch lines and the
per-structure `OK` lines are left out):

```text
mmcif_dump: 12 structures, 295795 atoms, 0 failed

=== foldParse vs gemmi 0.7.5 (mmCIF table) — 12 structures, 295795 atoms ===
class         disagreeing
row_count               0
model                   0
id                      0
coords                  0
label_asym              0
label_seq               0
entity                  0
auth_asym               0
auth_seq                0
ins_code                0
altloc                  0
resname                 0
atom_name               0
element                 0
occupancy               0
b_factor                0
charge                  0
hetero                  0

gemmi-mmcif-oracle: 0 total disagreements across 295795 atoms
```

## The PDB-REDO entries

The second leg reads the mmCIF files of the legacy-PDB oracle's PDB-REDO entries: the same id
list ([`../pdb-oracle/redo-ids.txt`](../pdb-oracle/redo-ids.txt)) and the same files, whose
sha256 sums are in [`../pdb-oracle/redo-files.sha256`](../pdb-oracle/redo-files.sha256)
(served on 2026-12-07; they still matched on 2026-12-10). Their mmCIF holds the long residue
names in full and numbers the waters past 9999 without a shifted column.

```text
mmcif_dump: 4 structures, 31949 atoms, 0 failed
(every class 0)

gemmi-mmcif-oracle: 0 total disagreements across 31949 atoms
```

## The ledger's first 200 entries

The third leg reads `ledger-ids.txt` from `tests/data/mmcif-ledger/`, its own directory, so the
other tools that read `tests/data/mmcif/` do not.

```text
mmcif_dump: 200 structures, 1363474 atoms, 0 failed
(every class 0)

gemmi-mmcif-oracle: 0 total disagreements across 1363474 atoms
```

## Running it again

```sh
scripts/fetch-mmcif-sample.sh                        # fetches ids.txt into tests/data/mmcif/
scripts/fetch-mmcif-sample.sh --ledger               # fetches ledger-ids.txt into tests/data/mmcif-ledger/
scripts/fetch-pdb-redo-sample.sh                     # fetches redo-ids.txt into tests/data/pdb-redo/
pip install -r scripts/gemmi-requirements.txt        # the recorded oracle version, in a venv
make mmcif-oracle ORACLE_PY=<that venv's python>
```

The tools read every `.cif` in a directory, so a directory holding more than its list compares
more than the figures above. Both sources serve the current version of each entry, so a later
fetch can differ from the recorded files. The target checks every file against the recorded
sums before it compares and stops on a mismatch.
