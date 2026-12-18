#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Smoke test for the mmCIF / PDB writers + BinaryCIF re-encode.

Without the corpus: each writer error raises `ValueError` on a one-atom column dict,
biotite's `get_structure` reads the mmCIF text written from it, and an unresolved atom
(NaN coordinates, occupancy 0) is written `nan` and read back as NaN, by biotite too. A
NaN B on a resolved atom is written `nan` and read back; `write_pdb` refuses both. The
rest needs a sample `.bcif` and is skipped when the gitignored corpus is absent.
Round-trips a real structure columns -> text -> columns and asserts:
  * mmCIF write -> read is **bit-exact** (mmCIF carries the declared float64), and
    biotite reads the same text atom for atom;
  * PDB write -> read agrees to fixed-column 3-decimal precision;
  * `from_biotite` uses the bit-exact `coord_f64` annotation (the inverse of
    `to_biotite`), so a `read_bcif -> from_biotite -> write_mmcif` round-trip is
    bit-exact;
  * `reencode_bcif` (bytes -> bytes) decodes back equal.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import numpy as np

import foldparse as fp

from _harness import skip

for fn in ("write_mmcif", "write_pdb", "reencode_bcif", "from_biotite"):
    assert hasattr(fp, fn), f"missing {fn}"

# Each writer error is a ValueError naming its cause.
one = fp.parse_pdb(
    b"ATOM      1  CA  ALA A   1      11.104  13.207   2.100  1.00 20.00           C\n"
)
fp.write_pdb(one)
fp.write_mmcif(one)
refusals = [
    (fp.write_pdb, {"coord_x": np.array([np.inf])}, "`x` is not finite or does not fit"),
    (fp.write_pdb, {"coord_x": np.array([1e9])}, "`x` is not finite or does not fit"),
    (fp.write_pdb, {"res_name": ["ALé"]}, "`resName` has a character its column cannot"),
    (fp.write_pdb, {"atom_name": ["C\nA"]}, "`name` has a character its column cannot"),
    (fp.write_pdb, {"ins_code": ["1"]}, "`iCode` has a character its column cannot"),
    (fp.write_pdb, {"res_name": ["ALAA"]}, "`resName` is wider than its column"),
    (fp.write_pdb, {"auth_asym_id": ["ABC"]}, "`chainID` is wider than its column"),
    (fp.write_mmcif, {"coord_x": np.array([np.inf])}, "_atom_site.Cartn_x, row 0"),
    (fp.write_mmcif, {"atom_name": ["C\nA"]}, "_atom_site.label_atom_id, row 0"),
    (fp.write_mmcif, {"res_name": ["ALé"]}, "_atom_site.label_comp_id, row 0"),
]
for write in (fp.write_pdb, fp.write_mmcif):
    refusals.append(
        (write, {"model_num": np.array([1, 2], dtype=np.int32)}, "more than one model_num")
    )
for write, change, cause in refusals:
    try:
        write(dict(one, **change))
    except ValueError as e:
        assert cause in str(e), (write.__name__, change, e)
    else:
        raise AssertionError(f"{write.__name__} wrote {change}")
for block in ("", "a b"):
    try:
        fp.write_mmcif(one, block)
    except ValueError as e:
        assert "block name" in str(e), e
    else:
        raise AssertionError(f"write_mmcif took block name {block!r}")


def biotite_reads(cif, columns):
    """biotite's own reader takes `cif`, the `write_mmcif` text of `columns`, as it is:
    one model, and every atom as the columns have it."""
    import io
    import warnings

    from biotite.structure.io import pdbx

    f = pdbx.CIFFile.read(io.StringIO(cif.decode("ascii")))
    with warnings.catch_warnings():
        # write_mmcif writes no auth_comp_id or auth_atom_id, and biotite says that it
        # reads the label items in their place.
        warnings.filterwarnings(
            "ignore", message=r"Attribute 'auth_(comp|atom)_id' not found", category=UserWarning
        )
        assert pdbx.get_structure(f).stack_depth() == 1
        auth = pdbx.get_structure(f, model=1, altloc="all")
        label = pdbx.get_structure(f, model=1, altloc="all", use_author_fields=False)
    assert pdbx.get_model_count(f) == 1
    coord = np.stack([columns[axis] for axis in ("coord_x", "coord_y", "coord_z")], axis=1)
    for atoms in (auth, label):
        assert atoms.array_length() == columns["n"]
        assert np.array_equal(atoms.coord, coord.astype(np.float32))
        for annotation in ("atom_name", "res_name", "element"):
            assert atoms.get_annotation(annotation).tolist() == columns[annotation], annotation
        assert atoms.hetero.tolist() == np.asarray(columns["hetero"]).tolist()
    assert auth.chain_id.tolist() == columns["auth_asym_id"]
    assert auth.res_id.tolist() == [int(s) for s in columns["auth_seq_id"]]
    assert label.chain_id.tolist() == columns["chain_id"]
    present = np.asarray(columns["res_id_present"])
    assert label.res_id[present].tolist() == np.asarray(columns["res_id"])[present].tolist()


# biotite refuses (KeyError) an _atom_site with no pdbx_PDB_model_num.
biotite_reads(fp.write_mmcif(one), one)

# An unresolved atom, as AtomWorks marks one (NaN coordinates, occupancy 0), is written
# `nan`, read back as NaN, and read by biotite as NaN; write_pdb refuses it.
nan = np.array([np.nan])
gone = dict(one, coord_x=nan, coord_y=nan, coord_z=nan, b_factor=nan, occupancy=np.zeros(1))
cif = fp.write_mmcif(gone)
back = fp.parse_mmcif(cif)
for name in ("coord_x", "coord_y", "coord_z", "b_factor"):
    assert np.isnan(back[name]).all(), name
assert back["occupancy"].tolist() == [0.0]
assert fp.write_mmcif(back) == cif
try:
    fp.write_pdb(gone)
except ValueError as e:
    assert "`x` is not finite" in str(e), e
else:
    raise AssertionError("write_pdb wrote an unresolved atom")


def biotite_reads_unresolved(cif):
    """biotite reads the one atom of `cif` with NaN coordinates and occupancy 0."""
    import io
    import warnings

    from biotite.structure.io import pdbx

    f = pdbx.CIFFile.read(io.StringIO(cif.decode("ascii")))
    with warnings.catch_warnings():
        warnings.filterwarnings(
            "ignore", message=r"Attribute 'auth_(comp|atom)_id' not found", category=UserWarning
        )
        atoms = pdbx.get_structure(f, model=1, extra_fields=["occupancy"])
    assert np.isnan(atoms.coord).all() and atoms.occupancy.tolist() == [0.0], atoms


biotite_reads_unresolved(cif)

# A NaN B on a resolved atom (PDB-REDO, a diverged TLS group) round-trips as `nan`, bit for
# bit, and write_pdb refuses it rather than write 0.00.
nan_b = dict(one, b_factor=nan)
cif = fp.write_mmcif(nan_b)
back = fp.parse_mmcif(cif)
assert np.isnan(back["b_factor"]).all()
assert back["b_factor"].view(np.uint64).tolist() == np.array([np.nan]).view(np.uint64).tolist()
assert np.isfinite(back["coord_x"]).all() and back["occupancy"].tolist() == [1.0]
assert fp.write_mmcif(back) == cif
try:
    fp.write_pdb(nan_b)
except ValueError as e:
    assert "`B` is not finite" in str(e), e
else:
    raise AssertionError("write_pdb wrote a NaN B")

sample = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif", "1crn.bcif")
if not os.path.exists(sample):
    skip("smoke_writers", "import OK (no sample .bcif for the round-trip check)")

with open(sample, "rb") as fh:
    raw = fh.read()
cols = fp.parse_atom_array(raw)
n = cols["n"]

# columns -> mmCIF text -> columns is bit-exact on coordinates and identity.
cif = fp.write_mmcif(cols, "sample")
assert isinstance(cif, (bytes, bytearray))
rt = fp.parse_mmcif(cif)
assert rt["n"] == n
for axis in ("coord_x", "coord_y", "coord_z"):
    assert np.array_equal(rt[axis], cols[axis]), f"mmCIF round-trip not bit-exact on {axis}"
assert rt["atom_name"] == cols["atom_name"] and rt["res_name"] == cols["res_name"]
biotite_reads(cif, cols)

# columns -> PDB text -> columns agrees to the fixed-column 3-decimal precision.
pdb = fp.write_pdb(cols)
rp = fp.parse_pdb(pdb)
assert rp["n"] == n
assert np.allclose(rp["coord_x"], cols["coord_x"], atol=1e-3), "PDB round-trip off > 1e-3"

# from_biotite is the inverse of to_biotite and preserves the bit-exact coordinates
# via the coord_f64 annotation.
arr = fp.read_bcif(sample)
cols2 = fp.from_biotite(arr)
assert np.array_equal(cols2["coord_x"], cols["coord_x"]), "from_biotite must use coord_f64"
rt2 = fp.parse_mmcif(fp.write_mmcif(cols2, "sample"))
assert np.array_equal(rt2["coord_x"], cols["coord_x"])
assert fp.has_bit_exact_coords(arr)

# An edit to `.coord` leaves coord_f64 stale; the two must never disagree. After the edit
# the exact values no longer describe the object, so the edited coordinates are what is
# read and written, and has_bit_exact_coords says the exact path is gone.
moved = arr.copy()
moved.coord = moved.coord + np.float32(1.5)
assert not fp.has_bit_exact_coords(moved), "a stale coord_f64 must not read as bit-exact"
assert np.array_equal(fp.bit_exact_coords(moved), moved.coord.astype(np.float64))
assert np.array_equal(fp.from_biotite(moved)["coord_x"], moved.coord[:, 0].astype(np.float64))
# An edit that touches one atom is caught too, and an unedited array is untouched.
one = arr.copy()
c = one.coord.copy()
c[0, 0] += np.float32(1.0)
one.coord = c
assert not fp.has_bit_exact_coords(one)
assert fp.has_bit_exact_coords(arr) and np.array_equal(fp.bit_exact_coords(arr), arr.coord_f64)

# The writers write one model: columns with two model numbers are refused, one is not.
two = dict(cols, model_num=np.array([1] * (n - 1) + [2], dtype=np.int32))
for write in (fp.write_mmcif, fp.write_pdb):
    try:
        write(two)
    except ValueError:
        pass
    else:
        raise AssertionError(f"{write.__name__} wrote two models as one")
    write(dict(cols, model_num=np.ones(n, dtype=np.int32)))

# reencode_bcif is a bytes->bytes canonicalization that decodes back equal.
cols3 = fp.parse_atom_array(fp.reencode_bcif(raw))
assert cols3["n"] == n and np.array_equal(cols3["coord_x"], cols["coord_x"])

print(
    f"smoke_writers: {n} atoms; write_mmcif bit-exact, write_pdb 3dp, "
    "from_biotite coord_f64-exact, reencode_bcif decode-equal"
)
sys.exit(0)
