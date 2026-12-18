#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""The ``res_id`` of a null ``label_seq_id`` (waters, ligands, other non-polymers).

Runs under whatever biotite is importable (``scripts/test-biotite.sh`` runs it under
more). Each check holds foldParse's array against biotite's own
``get_structure(..., use_author_fields=False)`` read of the same file, atom by atom.
The synthetic cases are self-contained; 4HHB and 1IGT need the corpus.
"""

import io
import os
import sys
import tempfile
import warnings

sys.path.insert(0, os.path.dirname(__file__))
import biotite
import biotite.structure as struc
import numpy as np
from biotite.structure.io import pdbx

import foldparse as fp

from _harness import skip

COLUMNS = (
    "group_PDB",
    "id",
    "type_symbol",
    "label_atom_id",
    "label_alt_id",
    "label_comp_id",
    "label_asym_id",
    "label_entity_id",
    "label_seq_id",
    "auth_seq_id",
    "pdbx_PDB_ins_code",
    "auth_asym_id",
    "Cartn_x",
    "Cartn_y",
    "Cartn_z",
    "occupancy",
    "pdbx_PDB_model_num",
)


def cif(rows, *, auth=True, models=None):
    """mmCIF text of ``rows``, each ``(group, comp, asym, seq, auth_seq, ins, alt)``;
    ``auth`` false leaves out the ``auth_seq_id`` column, ``models`` numbers each row's
    model (all 1 when ``None``)."""
    names = [c for c in COLUMNS if auth or c != "auth_seq_id"]
    lines = ["data_x", "loop_", *(f"_atom_site.{c}" for c in names)]
    for i, (group, comp, asym, seq, auth_seq, ins, alt) in enumerate(rows, start=1):
        row = {
            "group_PDB": group,
            "id": str(i),
            "type_symbol": "O",
            "label_atom_id": "O",
            "label_alt_id": alt,
            "label_comp_id": comp,
            "label_asym_id": asym,
            "label_entity_id": "1",
            "label_seq_id": seq,
            "auth_seq_id": auth_seq,
            "pdbx_PDB_ins_code": ins,
            "auth_asym_id": "A",
            "Cartn_x": f"{i}.0",
            "Cartn_y": "0.0",
            "Cartn_z": "0.0",
            "occupancy": "1.0",
            "pdbx_PDB_model_num": str(models[i - 1]) if models else "1",
        }
        lines.append(" ".join(row[c] for c in names))
    return "\n".join(lines) + "\n"


def biotite_read(text, altloc="all"):
    """biotite's own array of mmCIF ``text``, with atom ids to match rows by."""
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        return pdbx.get_structure(
            pdbx.CIFFile.read(io.StringIO(text)),
            model=1,
            use_author_fields=False,
            altloc=altloc,
            extra_fields=["atom_id"],
        )


def same_res_ids(ours, theirs, what):
    """Every atom of ``ours`` has the ``res_id`` its atom id has in ``theirs``."""
    by_id = dict(zip(theirs.atom_id.tolist(), theirs.res_id.tolist()))
    got = [int(r) for r in ours.res_id]
    want = [by_id[int(i)] for i in ours.atom_id]
    assert got == want, f"{what}: res_id {got}, biotite {want} (biotite {biotite.__version__})"
    return got


def read(text, **kwargs):
    """foldParse's ``read_mmcif`` of mmCIF ``text``."""
    with tempfile.TemporaryDirectory() as tmp:
        path = os.path.join(tmp, "x.cif")
        with open(path, "w") as f:
            f.write(text)
        return fp.read_mmcif(path, **kwargs)


def check(rows, want, what, *, altloc="all", auth=True, models=None):
    """foldParse's res_ids of ``rows`` (model 1) are ``want`` and biotite's, by atom id."""
    text = cif(rows, auth=auth, models=models)
    ours = read(text, altloc=altloc, model=1 if models else None)
    got = same_res_ids(ours, biotite_read(text, altloc), what)
    assert got == want, f"{what}: {got}, expected {want}"
    kept = [rows[int(i) - 1][3] != "." for i in ours.atom_id]
    assert ours.res_id_present.tolist() == kept, f"{what}: res_id_present"
    return ours


ALA = ("ATOM", "ALA", "A", "1", "1", ".", ".")
GLY = ("ATOM", "GLY", "A", "2", "2", ".", ".")


def het(asym, auth_seq, ins=".", alt=".", comp="HOH"):
    return ("HETATM", comp, asym, ".", auth_seq, ins, alt)


# Waters in their own label chain: one residue each, counted from 1 in the chain.
check([ALA, GLY, het("B", "101"), het("B", "102"), het("B", "103")], [1, 2, 1, 2, 3], "waters")
# A ligand and a water in the polymer's label chain (AtomWorks refuses such a file):
# the count runs on from the polymer's residues.
check(
    [ALA, GLY, het("A", "301", comp="NAG"), het("A", "401")],
    [1, 2, 3, 4],
    "shared label chain",
)
# Insertion codes start residues.
check(
    [het("C", "100"), het("C", "100", "A"), het("C", "100", "B"), het("C", "101")],
    [1, 2, 3, 4],
    "insertion codes",
)
# A falling auth_seq_id starts a chain, so the count restarts.
check([het("D", "50"), het("D", "10"), het("D", "20")], [1, 1, 2], "falling auth_seq_id")
# No auth_seq_id column: biotite gives the null -1.
check([ALA, het("B", "?"), het("B", "?")], [1, -1, -1], "no auth_seq_id", auth=False)
# A model with no auth_seq_id in a file where another model has some: biotite asks the
# file, not the model, so model 1 counts.
two = [het("B", "."), het("B", "."), het("B", "3"), het("B", "3")]
check(two, [1, 1], "auth_seq_id in another model", models=[1, 1, 2, 2])
# A column that is `.` on every row reads as none (biotite counts; the column dicts hold
# an absent column and a masked one alike).
masked = read(cif([het("B", "."), het("B", "."), het("C", ".")]))
assert masked.res_id.tolist() == [-1, -1, -1], f"masked auth_seq_id: {masked.res_id}"
# altloc="first" keeps row 1 of the two at auth 3 and drops row 3; the count is taken
# before the drop, as biotite takes it, so row 4 is 3 and not 2.
first = [het("E", "3", alt="A"), het("E", "1"), het("E", "3", alt="B"), het("E", "4")]
check(first, [1, 1, 2, 3], "altloc all")
check(first, [1, 1, 3], "altloc first", altloc="first")

# An auth_seq_id that is not an integer (biotite refuses the file): equal text is one
# residue, and it never falls.
odd = fp.parse_mmcif(cif([het("F", "X1"), het("F", "X1"), het("F", "X2"), het("F", "1")]).encode())
assert fp.to_biotite(odd).res_id.tolist() == [1, 1, 2, 3]

# The column dict keeps the sentinel; to_biotite and to_biotite_stack fill a copy.
cols = fp.parse_mmcif(cif([ALA, het("B", "101"), het("B", "102")]).encode())
assert cols["res_id"].tolist() == [1, -(2**31), -(2**31)]
arr = fp.to_biotite(cols)
assert arr.res_id.tolist() == [1, 1, 2] and arr.res_id_present.tolist() == [True, False, False]
assert cols["res_id"].tolist() == [1, -(2**31), -(2**31)], "to_biotite changed its input"
stack = fp.to_biotite_stack(cols)
assert stack.res_id.tolist() == [1, 1, 2] and stack.res_id_present.tolist() == [True, False, False]

# from_biotite gives the null back, so a write puts `.` where the file had it.
back = fp.from_biotite(arr)
assert back["res_id"].tolist() == cols["res_id"].tolist(), f"from_biotite: {back['res_id']}"
assert back["res_id_present"].tolist() == [True, False, False], "from_biotite: res_id_present"
again = fp.parse_mmcif(fp.write_mmcif(back))
assert again["res_id"].tolist() == cols["res_id"].tolist(), "write_mmcif: label_seq_id not '.'"

# 4HHB and 1IGT: residue counts and every res_id as biotite reads the same file. Every
# altloc on both sides (altloc="all"), so the rows are the same rows.
data = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data")
pairs = []
for entry in ("4hhb", "1igt"):
    for path, read, open_ in (
        (os.path.join(data, "bcif", f"{entry}.bcif"), fp.read_bcif, pdbx.BinaryCIFFile.read),
        (os.path.join(data, "mmcif", f"{entry}.cif"), fp.read_mmcif, pdbx.CIFFile.read),
    ):
        pairs.append((entry, path, read, open_))
missing = [p for _, p, _, _ in pairs if not os.path.exists(p)]
if missing:
    skip("smoke_res_id", f"synthetic cases OK; no {', '.join(map(os.path.basename, missing))}")
counts = {}
for entry, path, read, open_ in pairs:
    ours = read(path)
    theirs = pdbx.get_structure(open_(path), model=1, use_author_fields=False, altloc="all")
    assert np.array_equal(ours.res_id, theirs.res_id), f"{path}: res_id differs from biotite"
    n = struc.get_residue_count(ours)
    assert n == struc.get_residue_count(theirs), f"{path}: residue count"
    counts.setdefault(entry, set()).add(n)
assert counts == {"4hhb": {801}, "1igt": {1334}}, counts

print(
    f"smoke_res_id: biotite {biotite.__version__}: the synthetic cases; 4HHB 801 and 1IGT "
    "1334 residues, every res_id as biotite reads the same BinaryCIF and mmCIF file"
)
