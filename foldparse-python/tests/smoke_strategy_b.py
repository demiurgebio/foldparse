#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Strategy-B f64-preserving get_structure.

Runs under any importable biotite (`scripts/test-biotite.sh` runs it under more). Asserts
`foldparse.atomworks.get_structure`:
  * matches biotite's own get_structure (Strategy A) atom-for-atom — same annotations,
    same float32 `.coord`, same altloc filtering / model split;
  * overlays bit-exact float64 coords (`coord_f64`), aligned to the filtered atoms
    (downcast to f32 == `.coord`), carrying sub-f32 precision `.coord` lacks;
  * works for a stack (model=None → (depth,n,3)) and a single model (int → (n,3)).
"""

import glob
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import numpy as np

import foldparse as fp

from _harness import skip

data = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif")
if not glob.glob(os.path.join(data, "*.bcif")):
    skip("smoke_strategy_b", "import OK (no sample .bcif)")

import biotite
from biotite.structure.io import pdbx

import foldparse.atomworks as fpa


def check(path, model, altloc="first"):
    block = fp.read_bcif_biotite_block(path)
    strat_a = pdbx.get_structure(block, model=model, use_author_fields=False, altloc=altloc)
    strat_b = fpa.get_structure(block, model=model, use_author_fields=False, altloc=altloc)

    # Atom-for-atom structure identity with Strategy A (only precision differs).
    for cat in strat_a.get_annotation_categories():
        assert np.array_equal(strat_a.get_annotation(cat), strat_b.get_annotation(cat)), (
            f"{os.path.basename(path)} m={model}: annotation {cat} differs from Strategy A"
        )
    assert np.array_equal(np.asarray(strat_a.coord), np.asarray(strat_b.coord)), "f32 coord differs"

    # f64 overlay present, aligned, more precise than f32.
    assert fp.has_bit_exact_coords(strat_b), "Strategy B must carry bit-exact f64"
    f64 = fp.bit_exact_coords(strat_b)
    assert f64.dtype == np.float64
    expect_shape = np.asarray(strat_b.coord).shape
    assert f64.shape == expect_shape, f"f64 shape {f64.shape} != coord {expect_shape}"
    assert np.array_equal(f64.astype(np.float32), np.asarray(strat_b.coord)), (
        "f64 not aligned to atoms"
    )
    assert not np.array_equal(f64, f64.astype(np.float32).astype(np.float64)), (
        "f64 carries no sub-f32 precision"
    )


nmr = os.path.join(data, "1l2y.bcif")
if os.path.exists(nmr):
    check(nmr, None)  # 38-model NMR stack
    check(nmr, 1)  # single model -> AtomArray with (n,3) coord_f64 annotation
    # The (depth, n, 3) attribute of a stack does not survive a copy or a slice (the
    # README says so): the result reads as not bit-exact, never as stale-but-exact.
    stack_b = fpa.get_structure(fp.read_bcif_biotite_block(nmr), model=None)
    assert fp.has_bit_exact_coords(stack_b)
    for derived in (stack_b.copy(), stack_b[1:3], stack_b[0], stack_b[:, :5]):
        assert not hasattr(derived, "coord_f64") and not fp.has_bit_exact_coords(derived)
for name in ("4hhb", "1crn"):
    p = os.path.join(data, name + ".bcif")
    if os.path.exists(p):
        check(p, None)

# Left out, use_author_fields is the installed biotite's own default (it changed in 2.0).
p = min(glob.glob(os.path.join(data, "*.bcif")))
block = fp.read_bcif_biotite_block(p)
default_a = pdbx.get_structure(block, model=1)
default_b = fpa.get_structure(block, model=1)
for cat in ("chain_id", "res_id"):
    assert np.array_equal(default_a.get_annotation(cat), default_b.get_annotation(cat)), (
        f"{os.path.basename(p)}: {cat} differs from biotite's default read"
    )

# A structure whose altloc="first" filtering drops atoms — the index-remap must keep
# the f64 aligned to biotite's post-filter atom set.
for p in sorted(glob.glob(os.path.join(data, "*.bcif"))):
    if set(fp.read_bcif_columns(p)["alt_id"]) - {""}:
        block = fp.read_bcif_biotite_block(p)
        n_all = pdbx.get_structure(
            block, model=1, altloc="all", use_author_fields=False
        ).array_length()
        n_first = pdbx.get_structure(
            block, model=1, altloc="first", use_author_fields=False
        ).array_length()
        if n_first < n_all:
            check(p, 1, altloc="first")
            check(p, 1, altloc="all")
            name = os.path.basename(p)
            print(f"smoke_strategy_b: altloc-filter case {name} ({n_all}->{n_first}) aligned")
            break

print(
    f"smoke_strategy_b: biotite {biotite.__version__} — f64-preserving get_structure "
    "matches Strategy A atom-for-atom + overlays bit-exact coord_f64"
)
sys.exit(0)
