#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""gemmi-oracle.py — foldParse legacy-PDB reader vs gemmi (an out-of-process differential oracle).

foldParse (`foldparse-pdb/examples/pdb_dump.rs`) parses a directory of `.pdb` files and dumps
its author-view AtomArray columns as JSON. This script reparses the SAME files with gemmi's
independent reader (flattened over all models, TER skipped — matching foldParse's flat atom
list) and counts disagreements by class, printing a table like the conformance sweep's.
gemmi is a behavior oracle; its source is never vendored (reference/MANIFEST.md).

Where `<id>.cif` lies beside `<id>.pdb`, gemmi reads that mmCIF of the same entry instead. The
PDB-REDO files need it: a residue number past 9999 shifts the rest of its line one column,
which gemmi's PDB reader does not follow, and the mmCIF holds a long residue name in full
where the PDB file writes an alias.

A file foldParse did not dump, or gemmi could not read, fails the run. So does an entry of
the id list, when one is given, that was not compared: a fetch that failed is not a pass.

Setup: .venv-oracle with the gemmi pinned in scripts/gemmi-requirements.txt. Out-of-process.

Usage: gemmi-oracle.py <pdb_dir> [dump.json [ids.txt]]   (default /tmp/foldparse-pdb-dump.json)
"""

import json
import sys
from pathlib import Path

import gemmi

# gemmi stores coordinates / occupancy / B as float32, so compare within a physical tolerance.
COORD_TOL = 1e-3
FIELD_TOL = 1e-2


def gemmi_columns(path):
    """gemmi's flat atom columns for a .pdb or .cif (all models, TER skipped)."""
    st = gemmi.read_structure(str(path))
    cols = {
        k: [] for k in ("chain", "seq", "resname", "name", "elem", "x", "y", "z", "occ", "b", "het")
    }
    for model in st:
        for chain in model:
            for res in chain:
                het = 1 if res.het_flag == "H" else 0
                for at in res:
                    cols["chain"].append(chain.name)
                    cols["seq"].append(res.seqid.num)
                    cols["resname"].append(res.name)
                    cols["name"].append(at.name)
                    cols["elem"].append(at.element.name.upper())
                    cols["x"].append(at.pos.x)
                    cols["y"].append(at.pos.y)
                    cols["z"].append(at.pos.z)
                    cols["occ"].append(at.occ)
                    cols["b"].append(at.b_iso)
                    cols["het"].append(het)
    return cols


def _rows(cols, n):
    """Per-atom tuples, sorted by rounded coordinates + name — a reader-order-independent
    alignment (gemmi iterates model→chain→residue, foldParse keeps file order, so a positional
    compare would flag pure permutations). Coordinates are a near-unique physical key; sorting
    by them aligns the SAME atoms so the other fields can be compared honestly."""
    rows = [
        (
            round(cols["x"][i], 3),
            round(cols["y"][i], 3),
            round(cols["z"][i], 3),
            cols["name"][i],
            cols["chain"][i],
            cols["seq"][i],
            cols["resname"][i],
            cols["elem"][i].upper(),
            cols["occ"][i],
            cols["b"][i],
            cols["het"][i],
        )
        for i in range(n)
    ]
    rows.sort(key=lambda r: (r[0], r[1], r[2], r[3]))
    return rows


def compare(fp, gm):
    """Per-class disagreement counts for one structure (atoms aligned by coordinate)."""
    if fp["n"] != len(gm["chain"]):
        return {"atom_count": 1}, fp["n"], len(gm["chain"])
    n = fp["n"]
    a = _rows(fp, n)
    b = _rows(gm, n)
    counts = {}

    def tally(cls, predicate):
        counts[cls] = sum(1 for i in range(n) if predicate(a[i], b[i]))

    # After the coordinate sort, index i is the same physical atom in both.
    tally("coords", lambda x, y: max(abs(x[k] - y[k]) for k in (0, 1, 2)) > COORD_TOL)
    tally("chain", lambda x, y: x[4] != y[4])
    tally("seq", lambda x, y: x[5] != y[5])
    tally("resname", lambda x, y: x[6] != y[6])
    tally("atom_name", lambda x, y: x[3] != y[3])
    tally("element", lambda x, y: x[7] != y[7])
    tally("occupancy", lambda x, y: abs(x[8] - y[8]) > FIELD_TOL)
    tally("b_factor", lambda x, y: abs(x[9] - y[9]) > FIELD_TOL)
    tally("hetero", lambda x, y: x[10] != y[10])
    return counts, n, n


def main():
    pdb_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("tests/data/pdb")
    # pdb_dump.rs's default output; make pdb-oracle passes its own.
    dump = sys.argv[2] if len(sys.argv) > 2 else "/tmp/foldparse-pdb-dump.json"  # noqa: S108
    # The entries that must be compared, when a list is given.
    ids = Path(sys.argv[3]).read_text().split() if len(sys.argv) > 3 else []
    if not pdb_dir.is_dir() and not ids:
        print(f"skipping gemmi-oracle — pdb corpus absent at {pdb_dir}")
        return
    fold = {}
    if pdb_dir.is_dir():
        with open(dump) as f:
            fold = {s["stem"]: s for s in json.load(f)["structures"]}

    classes = [
        "atom_count",
        "coords",
        "chain",
        "seq",
        "resname",
        "atom_name",
        "element",
        "occupancy",
        "b_factor",
        "hetero",
    ]
    totals = dict.fromkeys(classes, 0)
    gemmi_fail = 0
    fold_fail = 0
    compared = set()
    atoms = 0
    for path in sorted(pdb_dir.glob("*.pdb")):
        stem = path.stem
        if stem not in fold:
            fold_fail += 1
            print(f"{stem}: foldParse did not read it")
            continue
        mmcif = path.with_suffix(".cif")
        source = mmcif if mmcif.exists() else path
        try:
            gm = gemmi_columns(source)
        except Exception as e:  # noqa: BLE001  # the oracle could not read it: counted and reported
            gemmi_fail += 1
            print(f"{stem}: oracle could not read it ({type(e).__name__})")
            continue
        counts, nf, ng = compare(fold[stem], gm)
        compared.add(stem)
        atoms += nf
        for c, v in counts.items():
            totals[c] += v
        bad = {c: v for c, v in counts.items() if v}
        print(
            f"{stem}: {nf} atoms"
            + (
                f"  DISAGREE {bad}"
                if bad
                else "  OK" + ("" if nf == ng else f" [count {nf} vs gemmi {ng}]")
            )
            + (f"  (gemmi read {mmcif.name})" if source == mmcif else "")
        )

    print(
        f"\n=== foldParse vs gemmi {gemmi.__version__} — "
        f"{len(compared)} structures, {atoms} atoms ==="
    )
    print(f"{'class':<12} {'disagreeing':>12}")
    for c in classes:
        print(f"{c:<12} {totals[c]:>12}")
    if gemmi_fail:
        print(f"oracle read errors: {gemmi_fail}")
    if fold_fail:
        print(f"files foldParse did not read: {fold_fail}")
    missing = [i for i in ids if i not in compared]
    if missing:
        print(f"listed in {sys.argv[3]} and not compared: {' '.join(missing)}")
    total = sum(totals.values())
    print(f"\ngemmi-oracle: {total} total disagreements across {atoms} atoms")
    # atom_id (serial) is intentionally NOT compared — PDB serial counts TER records and
    # resets per MODEL, a format difference.
    if total or gemmi_fail or fold_fail or missing:
        sys.exit(1)


if __name__ == "__main__":
    main()
