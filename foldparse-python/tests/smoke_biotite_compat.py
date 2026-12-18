#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""biotite compatibility + Strategy-A drop-in (issues #14 and #15).

Runs under whatever biotite is importable; `scripts/test-biotite.sh` runs it under the
floor of the `biotite` extra and `make python` under the newest. Two guarantees:

  #15  the biotite type contract foldParse's `to_biotite` targets is pinned — the six
       default annotation dtypes, coord float32 + coord_f64 float64, and the BondType
       enum values — the same in every biotite the extra allows.
  #14  `to_biotite_block` yields a real biotite CIFBlock that `get_structure(block,
       model=None)` consumes into an AtomArrayStack — the Strategy-A path. Under a
       biotite that can also read the bcif directly, the two are byte-equal; where
       it does not read the file itself, the shim still works.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import numpy as np

import foldparse as fp

from _harness import skip

data = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif")
sample = os.path.join(data, "4hhb.bcif")
if not os.path.exists(sample):
    skip("smoke_biotite_compat", "import OK (no sample .bcif)")

import biotite
from biotite.structure import BondType

# --- #15: the biotite type contract (the same in every biotite the extra allows) -----
arr = fp.read_bcif(sample)
EXPECTED = {
    "chain_id": "<U4",
    "res_id": "int64",
    "ins_code": "<U1",
    "res_name": "<U5",
    "atom_name": "<U6",
    "element": "<U2",
}
for annotation, dtype in EXPECTED.items():
    got = arr.get_annotation(annotation).dtype
    assert got == np.dtype(dtype), f"{annotation}: {got} != {dtype} (biotite {biotite.__version__})"
assert arr.coord.dtype == np.float32, "biotite .coord must be float32"
assert arr.coord_f64.dtype == np.float64, "coord_f64 must be float64 (bit-exact path)"
# BondType enum values foldParse/AtomWorks rely on.
assert (int(BondType.ANY), int(BondType.SINGLE), int(BondType.DOUBLE), int(BondType.AROMATIC)) == (
    0,
    1,
    2,
    9,
)

# --- #14: Strategy-A — get_structure on foldParse's real CIFBlock -------------------
from biotite.structure.io import pdbx

nmr = os.path.join(data, "1l2y.bcif")
poc = nmr if os.path.exists(nmr) else sample
block = fp.read_bcif_biotite_block(poc)
assert isinstance(block, pdbx.CIFBlock), "to_biotite_block must yield a real biotite CIFBlock"
stack = pdbx.get_structure(block, model=None, use_author_fields=False)
n_models_expected = len(set(np.asarray(fp.read_bcif_columns(poc)["model_num"]).tolist()))
assert stack.stack_depth() == n_models_expected, "get_structure(fp_block) model count"

# When biotite can also read the bcif directly, the
# Strategy-A result must be byte-equal to biotite reading the file itself.
direct_ok = True
try:
    direct = pdbx.get_structure(pdbx.BinaryCIFFile.read(poc), model=None, use_author_fields=False)
except Exception:  # noqa: BLE001
    direct_ok = False  # no direct read to compare with; the shim does not need one
if direct_ok:
    assert np.array_equal(direct.coord, stack.coord), "coords must match biotite-direct"
    for cat in direct.get_annotation_categories():
        assert np.array_equal(direct.get_annotation(cat), stack.get_annotation(cat)), (
            f"{cat} mismatch"
        )

# #17: to_biotite_block always emits pdbx_PDB_ins_code, all-masked when the source has
# none, and get_structure fills "".
with open(sample, "rb") as f:
    raw = fp.bcif_categories(f.read())
raw_no_ins = {
    name: {
        "row_count": cat["row_count"],
        "columns": {
            col: data
            for col, data in cat["columns"].items()
            if not (name == "atom_site" and col == "pdbx_PDB_ins_code")
        },
    }
    for name, cat in raw.items()
}
assert "pdbx_PDB_ins_code" not in raw_no_ins["atom_site"]["columns"]
block_no_ins = fp.to_biotite_block(raw_no_ins)
assert "pdbx_PDB_ins_code" in block_no_ins["atom_site"], "must inject ins_code column"
patched = pdbx.get_structure(block_no_ins, model=None, use_author_fields=False)
assert (patched.get_annotation("ins_code") == "").all(), "injected ins_code fills ''"

# --- model=k: the k-th model in file order, as biotite counts ----------------------
# On a file whose models are contiguous, model=k gives biotite's atoms for 1 <= |k| <= n,
# whatever the numbers (here 30, 1, 2), and raises everywhere else. biotite raises for 0,
# k > n and -(n+1); from -(n+2) down its mmCIF reader wraps around (-(n+2) is the last).
import tempfile

from biotite.structure.io import pdb as biotite_pdb

CIF_HEAD = "data_x\nloop_\n" + "".join(
    f"_atom_site.{item}\n"
    for item in [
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
        "auth_asym_id",
        "pdbx_PDB_ins_code",
        "Cartn_x",
        "Cartn_y",
        "Cartn_z",
        "pdbx_PDB_model_num",
    ]
)
NUMBERS = (30, 1, 2)
models_cif = CIF_HEAD + "".join(
    f"ATOM {i + 1} N N . ALA A 1 1 1 A ? {i + 1}.0 0.0 0.0 {num}\n" for i, num in enumerate(NUMBERS)
)
models_pdb = "".join(
    f"MODEL     {num:4d}\n"
    f"ATOM      1  N   ALA A   1    {i + 1:8.3f}   0.000   0.000  1.00  0.00           N\n"
    "ENDMDL\n"
    for i, num in enumerate(NUMBERS)
)


def _xs(read, k):
    """The x coordinates ``read(k)`` gives, or ``None`` where it raises ``ValueError``."""
    try:
        return [float(x) for x in read(k).coord[:, 0]]
    except ValueError:
        return None


compared = 0
with tempfile.TemporaryDirectory() as tmp:
    cif_path = os.path.join(tmp, "models.cif")
    pdb_path = os.path.join(tmp, "models.pdb")
    with open(cif_path, "w") as handle:
        handle.write(models_cif)
    with open(pdb_path, "w") as handle:
        handle.write(models_pdb)
    cif_file = pdbx.CIFFile.read(cif_path)
    pdb_file = biotite_pdb.PDBFile.read(pdb_path)
    files = [
        (
            "mmCIF",
            lambda k: pdbx.get_structure(cif_file, model=k, use_author_fields=False),
            lambda k: fp.read_mmcif(cif_path, model=k),
            len(NUMBERS),
        ),
        (
            "PDB",
            lambda k: pdb_file.get_structure(model=k),
            lambda k: fp.read_pdb(pdb_path, model=k),
            len(NUMBERS),
        ),
    ]
    nmr = os.path.join(data, "..", "mmcif", "1l2y.cif")
    if not os.path.exists(nmr) and os.environ.get("FOLDPARSE_REQUIRE_CORPUS") == "1":
        skip("smoke_biotite_compat", "no 1l2y.cif for the model=k comparison")
    if os.path.exists(nmr):
        nmr_file = pdbx.CIFFile.read(nmr)
        files.append(
            (
                "1l2y",
                lambda k: pdbx.get_structure(nmr_file, model=k, use_author_fields=False),
                lambda k: fp.read_mmcif(nmr, model=k),
                38,
            )
        )
    for name, theirs, ours, n in files:
        for k in range(-(n + 2), n + 2):
            want, got = _xs(theirs, k), _xs(ours, k)
            if 1 <= abs(k) <= n:
                assert want is not None and got == want, (name, k, got, want)
                compared += 1
            else:
                assert got is None, (name, k, got)
        if name != "PDB":
            # biotite's mmCIF reader below -n: it raises at -(n+1), then wraps to the last.
            assert _xs(theirs, -(n + 1)) is None, name
            assert _xs(theirs, -(n + 2)) == _xs(theirs, n), name
    # model_num=n is the model numbered n: position 2 holds model 1.
    assert _xs(lambda n: fp.read_mmcif(cif_path, model_num=n), 1) == [2.0]
    assert list(fp.read_mmcif(cif_path, model=1).pdbx_PDB_model_num) == [30]
    # A MODEL serial given twice: biotite reads two models; foldParse refuses the file.
    twice = models_pdb.replace(f"MODEL     {1:4d}", f"MODEL     {30:4d}")
    assert twice != models_pdb
    with open(pdb_path, "w") as handle:
        handle.write(twice)
    assert biotite_pdb.PDBFile.read(pdb_path).get_model_count() == len(NUMBERS)
    try:
        fp.read_pdb_stack(pdb_path)
    except ValueError as e:
        assert "two MODEL records carry serial 30" in str(e), e
    else:
        raise AssertionError("a MODEL serial given twice must raise")
assert compared >= 4 * len(NUMBERS), compared

detail = "byte-equal to biotite-direct" if direct_ok else "no direct read to compare with"
print(
    f"smoke_biotite_compat: biotite {biotite.__version__} — dtype contract pinned; "
    f"get_structure(fp_block) depth={stack.stack_depth()} ({detail}); model=k as biotite "
    f"on {compared} cases"
)
sys.exit(0)
