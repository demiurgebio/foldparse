#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""gemmi-mmcif-oracle.py — foldParse mmCIF text reader vs gemmi (an out-of-process oracle).

foldParse (`foldparse-mmcif/examples/mmcif_dump.rs`) reads a directory of `.cif` files and dumps
its AtomArray columns as JSON. This script reads the SAME files with gemmi's CIF layer
(`gemmi.cif.read`, the first block's `_atom_site` table, `as_string` / `as_number` on each
token) and counts disagreements by class. gemmi is a behavior oracle; its source is never
vendored (reference/MANIFEST.md).

The oracle is gemmi's table, not its structure model, on purpose: the table makes no choices
of its own (no residue or chain grouping, no auth/label preference, no element inference), so
every value compared is a token gemmi tokenized, unquoted and parsed. What it checks: the
tokenizer, quoting, number parsing, which value lands in which column, the reader's defaults
for `.`, `?` and absent columns, and the grouping of rows into models. What it does not: any
category but `_atom_site`; gemmi's structure-level reading; text no file in the corpus holds.

The reader's rules the oracle applies to gemmi's tokens (`foldparse-mmcif/src/atom_array.rs`):
  a `.` or `?` token, or an absent column, is the default: "" for text, 1.0 for occupancy,
  0.0 for B and formal charge, `null` for `label_seq_id`, 1 for the model number; a quoted
  `'.'` is text; `type_symbol` and `label_comp_id` are upper-cased (ASCII); a formal charge
  that is not a finite number is 0.0; the hetero flag is a `group_PDB` of `HETATM`.
  Rows are grouped by model in the order each number first appears, each model's rows in file
  order. The reader refuses a number that comes back after another model's rows, so on every
  file it reads that is file order, the order the dump writes them in; row k of the dump is
  compared with row k of that order.

What is compared, per row:
  model, id                 pdbx_PDB_model_num, id
  label_asym, label_seq     label_asym_id, label_seq_id (`null` on both, or equal integers)
  entity, auth_asym         label_entity_id, auth_asym_id
  auth_seq, ins_code        auth_seq_id, pdbx_PDB_ins_code (as text)
  altloc                    label_alt_id
  resname, atom_name        label_comp_id, label_atom_id
  element                   type_symbol
  coords                    Cartn_x, _y, _z: equal `f64` bits
  occupancy, b_factor       occupancy, B_iso_or_equiv: equal `f64` bits
  charge                    pdbx_formal_charge: equal `f64` bits
  hetero                    group_PDB
A coordinate, occupancy or B the dump writes as `null` (a NaN, an unresolved atom's) agrees
only with a token gemmi reads as NaN.

A file foldParse did not read, or gemmi could not read, fails the run. So does an entry of the
id list, when one is given, that was not compared: a fetch that failed is not a pass.

Setup: .venv-oracle with the gemmi pinned in scripts/gemmi-requirements.txt. Out-of-process.

Usage: gemmi-mmcif-oracle.py <cif_dir> [dump.json [ids.txt]]
       (default dump /tmp/foldparse-mmcif-dump.json)
"""

import json
import math
import struct
import sys
from pathlib import Path

import gemmi

CLASSES = [
    "row_count",
    "model",
    "id",
    "coords",
    "label_asym",
    "label_seq",
    "entity",
    "auth_asym",
    "auth_seq",
    "ins_code",
    "altloc",
    "resname",
    "atom_name",
    "element",
    "occupancy",
    "b_factor",
    "charge",
    "hetero",
]

# The `_atom_site` items read, by the dump's key; an absent one reads as None. `id` comes first:
# gemmi's `find` needs its first tag present, and the reader refuses a table without `id`.
ITEMS = {
    "id": "id",
    "model": "pdbx_PDB_model_num",
    "label_asym": "label_asym_id",
    "label_seq": "label_seq_id",
    "entity": "label_entity_id",
    "auth_asym": "auth_asym_id",
    "auth_seq": "auth_seq_id",
    "ins": "pdbx_PDB_ins_code",
    "alt": "label_alt_id",
    "resname": "label_comp_id",
    "name": "label_atom_id",
    "elem": "type_symbol",
    "x": "Cartn_x",
    "y": "Cartn_y",
    "z": "Cartn_z",
    "occ": "occupancy",
    "b": "B_iso_or_equiv",
    "charge": "pdbx_formal_charge",
    "het": "group_PDB",
}


def f64_bits(x):
    """The bytes of x as a double, so -0.0 and 0.0 differ."""
    return struct.pack("<d", x)


def ascii_upper(s):
    """s upper-cased in ASCII only, as the reader does."""
    return s.encode().upper().decode()


def is_null(token):
    return token is None or gemmi.cif.is_null(token)


def text(token):
    """A token's text, "" for `.`, `?` or an absent item."""
    return "" if is_null(token) else gemmi.cif.as_string(token)


def number(token, default):
    """A token read by gemmi as a double; `.`, `?` or absent is `default`. A quoted number
    reads as its text does, as in the reader: gemmi's `as_number` takes the unquoted text."""
    return default if is_null(token) else gemmi.cif.as_number(gemmi.cif.as_string(token))


def charge(token):
    """A formal charge: not a finite number (absent, null, `abc`) reads 0.0."""
    v = number(token, 0.0)
    return v if math.isfinite(v) else 0.0


def seq(token):
    return None if is_null(token) else int(gemmi.cif.as_string(token))


def gemmi_columns(path):
    """The first block's `_atom_site` columns, each a list of raw tokens or None if absent."""
    block = gemmi.cif.read(str(path))[0]
    first, *rest = ITEMS.values()
    table = block.find("_atom_site.", [first] + ["?" + item for item in rest])
    rows = len(table)
    cols = {}
    for i, key in enumerate(ITEMS):
        cols[key] = [row[i] for row in table] if table.has_column(i) else [None] * rows
    return rows, cols


def model_order(models):
    """Row indices grouped by model number, in order of first appearance, file order within."""
    groups = {}
    for row, num in enumerate(models):
        groups.setdefault(num, []).append(row)
    return [row for rows in groups.values() for row in rows]


def same_float(fp_value, g_value):
    """foldParse's `null` matches only a NaN; any other value must have the same bits."""
    if fp_value is None:
        return math.isnan(g_value)
    return f64_bits(fp_value) == f64_bits(g_value)


def compare(fp, rows, g):
    """Per-class disagreement counts for one structure."""
    counts = dict.fromkeys(CLASSES, 0)
    if fp["n"] != rows:
        counts["row_count"] = 1
        return counts
    models = [1 if is_null(t) else int(gemmi.cif.as_string(t)) for t in g["model"]]
    plain = {
        "id": ("id", text),
        "label_asym": ("label_asym", text),
        "label_seq": ("label_seq", seq),
        "entity": ("entity", text),
        "auth_asym": ("auth_asym", text),
        "auth_seq": ("auth_seq", text),
        "ins_code": ("ins", text),
        "altloc": ("alt", text),
        "resname": ("resname", lambda t: ascii_upper(text(t))),
        "atom_name": ("name", text),
        "element": ("elem", lambda t: ascii_upper(text(t))),
        "hetero": ("het", lambda t: int(text(t) == "HETATM")),
    }
    for k, row in enumerate(model_order(models)):
        counts["model"] += fp["model"][k] != models[row]
        for cls, (key, read) in plain.items():
            counts[cls] += fp[key][k] != read(g[key][row])
        counts["coords"] += not all(
            same_float(fp[c][k], number(g[c][row], math.nan)) for c in ("x", "y", "z")
        )
        counts["occupancy"] += not same_float(fp["occ"][k], number(g["occ"][row], 1.0))
        counts["b_factor"] += not same_float(fp["b"][k], number(g["b"][row], 0.0))
        counts["charge"] += not same_float(fp["charge"][k], charge(g["charge"][row]))
    return counts


def main():
    cif_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("tests/data/mmcif")
    # mmcif_dump.rs's default output; make mmcif-oracle passes its own.
    dump = sys.argv[2] if len(sys.argv) > 2 else "/tmp/foldparse-mmcif-dump.json"  # noqa: S108
    # The entries that must be compared, when a list is given.
    ids = Path(sys.argv[3]).read_text().split() if len(sys.argv) > 3 else []
    if not cif_dir.is_dir() and not ids:
        print(f"skipping gemmi-mmcif-oracle — mmCIF corpus absent at {cif_dir}")
        return
    fold = {}
    if cif_dir.is_dir():
        with open(dump) as f:
            fold = {s["stem"]: s for s in json.load(f)["structures"]}

    totals = dict.fromkeys(CLASSES, 0)
    gemmi_fail = 0
    fold_fail = 0
    compared = set()
    atoms = 0
    for path in sorted(cif_dir.glob("*.cif")):
        stem = path.stem
        if stem not in fold:
            fold_fail += 1
            print(f"{stem}: foldParse did not read it")
            continue
        try:
            rows, g = gemmi_columns(path)
            counts = compare(fold[stem], rows, g)
        except Exception as e:  # noqa: BLE001  # the oracle could not read it: counted and reported
            gemmi_fail += 1
            print(f"{stem}: oracle could not read it ({type(e).__name__}: {e})")
            continue
        compared.add(stem)
        atoms += fold[stem]["n"]
        for c, v in counts.items():
            totals[c] += v
        bad = {c: v for c, v in counts.items() if v}
        nf = fold[stem]["n"]
        print(
            f"{stem}: {nf} rows"
            + (f"  DISAGREE {bad}" if bad else "  OK")
            + ("" if nf == rows else f" [rows {nf} vs gemmi {rows}]")
        )

    print(
        f"\n=== foldParse vs gemmi {gemmi.__version__} (mmCIF table) — "
        f"{len(compared)} structures, {atoms} atoms ==="
    )
    print(f"{'class':<12} {'disagreeing':>12}")
    for c in CLASSES:
        print(f"{c:<12} {totals[c]:>12}")
    if gemmi_fail:
        print(f"oracle read errors: {gemmi_fail}")
    if fold_fail:
        print(f"files foldParse did not read: {fold_fail}")
    missing = [i for i in ids if i not in compared]
    if missing:
        print(f"listed in {sys.argv[3]} and not compared: {' '.join(missing)}")
    total = sum(totals.values())
    failed = gemmi_fail + fold_fail + len(missing)
    print(
        f"\ngemmi-mmcif-oracle: {total} total disagreements across {atoms} atoms"
        + (f"; FAILED, {failed} files not compared" if failed else "")
    )
    if total or failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
