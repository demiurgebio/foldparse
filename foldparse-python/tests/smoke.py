#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Import + parse smoke test for the foldparse-python skeleton.

Asserts the extension imports and exposes `parse_atom_array`; if a sample
`.bcif` is present (gitignored corpus), also asserts the returned dict shape:
coordinates as numpy float64 arrays, identifiers as Python str lists, all the
same length. Import-only (and exits 0) when no sample is available.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import foldparse as fp

from _harness import skip

assert hasattr(fp, "parse_atom_array"), "missing parse_atom_array"

for name in (
    "rmsd",
    "superpose_rmsd",
    "lddt",
    "lddt_inter_residue",
    "lddt_per_residue",
    "tm_score",
    "tm_score_d0",
    "gdt_ts",
    "gdt_ha",
    "dockq",
    "element_from_symbol",
    "parse_component",
    "ComponentRegistry",
    "infer_bonds",
):
    assert not hasattr(fp, name), f"{name} must be imported from foldaudit"

sample = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif", "2buk.bcif")
if not os.path.exists(sample):
    skip("smoke", "import OK (no sample .bcif for the parse check)")

import numpy as np

with open(sample, "rb") as fh:
    raw = fh.read()
d = fp.parse_atom_array(raw)

assert isinstance(d["coord_x"], np.ndarray), "coord_x should be ndarray"
assert d["coord_x"].dtype == np.float64, "coords should be float64"
assert isinstance(d["chain_id"], list) and isinstance(d["chain_id"][0], str)
n = d["n"]
float_cols = ("coord_x", "coord_y", "coord_z", "b_factor", "occupancy", "charge")
str_cols = (
    "chain_id",
    "res_name",
    "atom_name",
    "element",
    "label_entity_id",
    "auth_seq_id",
    "atom_id",
    "ins_code",
    "alt_id",
    "auth_asym_id",
)
array_cols = (*float_cols, "res_id", "res_id_present", "hetero")
for key in array_cols + str_cols:
    assert len(d[key]) == n, f"{key} length {len(d[key])} != n {n}"
for key in float_cols:
    assert d[key].dtype == np.float64, f"{key} should be float64"
assert d["res_id"].dtype == np.int32, "res_id should be int32"
assert d["res_id_present"].dtype == np.bool_ and d["hetero"].dtype == np.bool_
assert isinstance(d["auth_asym_id"], list) and isinstance(d["auth_asym_id"][0], str)
for key in (*array_cols, "model_num"):
    flags = d[key].flags
    assert flags.writeable and flags.aligned and flags.c_contiguous, f"{key}: {flags}"

# The extension reads without numpy: it hands over bytes, and the package makes the
# arrays (no numpy binding is linked into it).
import subprocess

no_numpy = """
import sys
sys.modules["numpy"] = None
from foldparse import _core
cols = _core.parse_atom_array(open(sys.argv[1], "rb").read())
dtype, shape, buffer = cols["coord_x"]
assert dtype == "float64" and shape == (cols["n"],) and len(buffer) == 8 * cols["n"]
"""
# A fresh interpreter: in this one numpy is already loaded. Its arguments are this
# interpreter, the script above and the sample's path.
subprocess.run([sys.executable, "-c", no_numpy, sample], check=True)  # noqa: S603

# atom37 projection
assert hasattr(fp, "atom37"), "missing atom37"
a = fp.atom37(raw)
n_res = a["n_res"]
assert a["coords"].dtype == np.float64, "atom37 coords should be float64"
assert a["mask"].dtype == np.bool_, "atom37 mask should be bool"
assert len(a["coords"]) == n_res * 37 * 3, "coords flat length"
assert len(a["mask"]) == n_res * 37, "mask flat length"
assert len(a["res_names"]) == n_res, "res_names length"
coords = a["coords"].reshape(n_res, 37, 3)
mask = a["mask"].reshape(n_res, 37)
# every masked-in slot has finite coords; masked-out slots are NaN.
assert np.isfinite(coords[mask]).all(), "present slots must be finite"
assert np.isnan(coords[~mask]).all(), "empty slots must be NaN"

# na_atom37 / unified_atom37 — 2buk is a protein, so na has no slots and
# unified projects identically to af2.
for fn in ("na_atom37", "unified_atom37"):
    assert hasattr(fp, fn), f"missing {fn}"
na = fp.na_atom37(raw)
uni = fp.unified_atom37(raw)
assert na["n_res"] == n_res and uni["n_res"] == n_res, "n_res consistent across encodings"
assert int(np.asarray(na["mask"]).sum()) == 0, "na_atom37 has no slots for a protein"
assert np.array_equal(uni["mask"], a["mask"]), "unified == af2 for a protein-only structure"

# biotite AtomArray reconstruction
assert hasattr(fp, "to_biotite"), "missing to_biotite"
arr = fp.to_biotite(d)
assert arr.array_length() == n, "AtomArray length"
assert arr.coord.shape == (n, 3), "coord shape"
assert arr.bonds is not None, "bonds (BondList) must be set"
cats = set(arr.get_annotation_categories())
required = (
    "chain_id",
    "res_id",
    "res_name",
    "atom_name",
    "element",
    "hetero",
    "ins_code",
    "b_factor",
    "occupancy",
    "charge",
    "label_entity_id",
    "auth_seq_id",
    "auth_asym_id",
    "atom_id",
    "coord_f64",
    "label_alt_id",
)
for req in required:
    assert req in cats, f"missing annotation {req}"

# The integration contract: read_bcif is the drop-in entry point; .coord is
# float32 (biotite contract) while the coord_f64 annotation is bit-exact float64.
assert hasattr(fp, "read_bcif") and hasattr(fp, "read_bcif_columns"), "missing read_bcif"
arr2 = fp.read_bcif(sample)
assert arr2.array_length() == n, "read_bcif length"
assert arr2.coord.dtype == np.float32, "biotite .coord must be float32 (drop-in contract)"
assert arr2.coord_f64.dtype == np.float64 and arr2.coord_f64.shape == (n, 3)
# coord_f64 is bit-exact vs the raw f64 columns; .coord is the float32 narrowing of it.
exact = np.stack([d["coord_x"], d["coord_y"], d["coord_z"]], axis=1)
assert np.array_equal(arr2.coord_f64, exact), "coord_f64 must be bit-exact"
assert np.array_equal(arr2.coord, exact.astype(np.float32)), ".coord is the f32 view"

# Biological assembly expansion: assembly "1" applies the
# _pdbx_struct_assembly_gen operators — for 2buk a 60x expansion of the asym unit.
assert hasattr(fp, "parse_assembly") and hasattr(fp, "read_bcif_assembly")
asm = fp.parse_assembly(raw, "1")
assert asm["n"] > n, f"2buk assembly should expand the {n}-atom asym unit"
assert asm["coord_x"].dtype == np.float64, "assembly coords stay float64"
arr_asm = fp.read_bcif_assembly(sample)
assert arr_asm.array_length() == asm["n"], "read_bcif_assembly length matches"
assert arr_asm.coord.dtype == np.float32 and arr_asm.coord_f64.dtype == np.float64
# An unknown assembly id raises.
try:
    fp.parse_assembly(raw, "no-such-assembly")
    raise AssertionError("expected ValueError on unknown assembly id")
except ValueError:
    pass

print(
    f"assembly: 2buk asym {n} -> assembly-1 {asm['n']} atoms "
    f"({asm['n'] // n}x); read_bcif_assembly biotite AtomArray OK"
)
print(
    f"smoke: parsed {n} atoms; atom37 n_res={n_res} ({int(mask.sum())} slots); "
    f"biotite AtomArray {arr.array_length()} atoms, {len(cats)} annotations, bonds OK; "
    f"read_bcif drop-in + coord_f64 bit-exact"
)
