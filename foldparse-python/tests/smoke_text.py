#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Smoke test for the mmCIF + legacy-PDB text readers.

Self-contained (no corpus needed): parses a hand-written mmCIF `_atom_site` loop
and a legacy PDB record through `parse_mmcif` / `parse_pdb`, asserting the same
column-dict shape and bit-exact float64 coordinates as the BinaryCIF path, and
exercises the `read_mmcif` / `read_pdb` / `read_structure` path helpers plus the
biotite reconstruction. The corpus-scale text-vs-binary AtomArray differential is
covered at the Rust level by `make mmcif-differential` / `make pdb-differential`.
"""

import os
import sys
import tempfile

import numpy as np

import foldparse as fp

for fn in ("parse_mmcif", "parse_pdb", "read_mmcif", "read_pdb", "read_structure"):
    assert hasattr(fp, fn), f"missing {fn}"

# Two MET backbone atoms, identical coordinates across the two text formats.
X0, Y0, Z0 = 11.104, 6.134, -6.504
X1, Y1, Z1 = 12.560, 6.204, -6.552

MMCIF = """data_test
loop_
_atom_site.group_PDB
_atom_site.id
_atom_site.type_symbol
_atom_site.label_atom_id
_atom_site.label_alt_id
_atom_site.label_comp_id
_atom_site.label_asym_id
_atom_site.label_entity_id
_atom_site.label_seq_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.occupancy
_atom_site.B_iso_or_equiv
_atom_site.auth_seq_id
_atom_site.auth_asym_id
ATOM 1 N N . MET A 1 1 11.104 6.134 -6.504 1.00 20.0 1 A
ATOM 2 C CA . MET A 1 1 12.560 6.204 -6.552 1.00 21.0 1 A
"""

PDB = (
    "ATOM      1  N   MET A   1      11.104   6.134  -6.504  1.00 20.00           N\n"
    "ATOM      2  CA  MET A   1      12.560   6.204  -6.552  1.00 21.00           C\n"
    "END\n"
)


def check_columns(d, *, coord_atol):
    """Assert the shared atom-site column-dict shape (float64 coords, str ids)."""
    assert d["n"] == 2, f"expected 2 atoms, got {d['n']}"
    assert isinstance(d["coord_x"], np.ndarray) and d["coord_x"].dtype == np.float64
    for key in ("coord_x", "coord_y", "coord_z", "b_factor", "occupancy", "charge"):
        assert d[key].dtype == np.float64, f"{key} should be float64"
    assert d["res_id"].dtype == np.int32
    assert d["res_id_present"].dtype == np.bool_ and d["hetero"].dtype == np.bool_
    for key in ("chain_id", "res_name", "atom_name", "element", "auth_asym_id"):
        assert isinstance(d[key], list) and isinstance(d[key][0], str)
    exact = np.array([[X0, Y0, Z0], [X1, Y1, Z1]])
    got = np.stack([d["coord_x"], d["coord_y"], d["coord_z"]], axis=1)
    assert np.allclose(got, exact, atol=coord_atol), f"coords off: {got}"
    assert d["res_name"][0] == "MET" and d["atom_name"][0] == "N"


# mmCIF text is UTF-8; coordinates are a declared Float64 read, so bit-exact.
cols_cif = fp.parse_mmcif(MMCIF.encode())
check_columns(cols_cif, coord_atol=0.0)
assert cols_cif["coord_x"][0] == X0, "mmCIF float64 coord must be bit-exact"

# Legacy PDB is fixed-column %8.3f, so exact to 3 decimals (not sub-f32).
cols_pdb = fp.parse_pdb(PDB.encode())
check_columns(cols_pdb, coord_atol=1e-9)
assert cols_pdb["element"][0] == "N" and cols_pdb["element"][1] == "C"

# Both reconstruct into a biotite AtomArray (same contract as read_bcif).
for cols in (cols_cif, cols_pdb):
    arr = fp.to_biotite(cols)
    assert arr.array_length() == 2 and arr.coord.dtype == np.float32
    assert "coord_f64" in arr.get_annotation_categories()

# Invalid input raises ValueError (no panic on the product path).
for bad in (b"\xff\xfe not utf8", b"data_x\n_entry.id 1\n"):  # non-UTF8, then no _atom_site
    try:
        fp.parse_mmcif(bad)
        raise AssertionError("expected ValueError")
    except ValueError:
        pass

# A bare value starting with `[` reads; a CIF 2.0 file is refused by name.
assert fp.parse_mmcif((MMCIF + "_x.remove_ccds   []\n").encode())["n"] == 2
try:
    fp.parse_mmcif(("#\\#CIF_2.0\n" + MMCIF).encode())
    raise AssertionError("expected ValueError on a CIF 2.0 file")
except ValueError as e:
    assert "CIF 2.0" in str(e), e

# Path helpers + extension dispatch (read_structure).
with tempfile.TemporaryDirectory() as tmp:
    cif_path = os.path.join(tmp, "t.cif")
    pdb_path = os.path.join(tmp, "t.pdb")
    with open(cif_path, "w") as fh:
        fh.write(MMCIF)
    with open(pdb_path, "w") as fh:
        fh.write(PDB)
    a_cif = fp.read_mmcif(cif_path)
    a_pdb = fp.read_pdb(pdb_path)
    assert a_cif.array_length() == 2 and a_pdb.array_length() == 2
    # read_structure dispatches on extension to the same result.
    assert fp.read_structure(cif_path).array_length() == 2
    assert fp.read_structure(pdb_path).array_length() == 2
    assert np.array_equal(fp.read_mmcif_columns(cif_path)["coord_x"], cols_cif["coord_x"])
    try:
        fp.read_structure(os.path.join(tmp, "t.xyz"))
        raise AssertionError("expected ValueError on unknown extension")
    except ValueError:
        pass

print(
    "smoke_text: mmCIF + PDB readers OK (float64 columns, biotite reconstruction, "
    "path helpers, read_structure dispatch)"
)
sys.exit(0)
