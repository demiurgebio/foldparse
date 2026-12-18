#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Reproducibility / bit-exactness test for the foldParse Python binding.

Three properties, over a sample of the (gitignored) BinaryCIF corpus:

1. **Deterministic** — decoding the same bytes twice yields bit-identical f64
   coordinates.
2. **Bit-exact f64, and the precision is REAL** — a large fraction of coordinates
   differ from their own f32 narrowing, i.e. the reader is genuinely f64 and not
   secretly f32. This is the regression guard for bit-exact coordinates: if the decode→model
   path ever re-narrows to f32, that fraction collapses to ~0 and this test fails.
3. **The biotite bridge narrows to float32** — biotite's container stores float32
   coordinates by design. We quantify how many coordinates that discards, so
   the "biotite AtomArray is not bit-reproducible" claim is measured, not asserted.

Import-only (exit 0) when no corpus `.bcif` is present.
"""

import glob
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import foldparse as fp

from _harness import skip

sample_dir = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif")
samples = sorted(glob.glob(os.path.join(sample_dir, "*.bcif")))[:20]
if not samples:
    skip("reproducibility", "no corpus .bcif present (import OK)")

import numpy as np

total_coords = 0
f64_beyond_f32 = 0  # coords whose f64 value is not exactly representable in f32
biotite_narrowed = 0  # coords biotite's float32 actually changes

for path in samples:
    with open(path, "rb") as f:
        raw = f.read()
    d1 = fp.parse_atom_array(raw)
    d2 = fp.parse_atom_array(raw)
    x1 = np.stack([d1["coord_x"], d1["coord_y"], d1["coord_z"]], axis=1)
    x2 = np.stack([d2["coord_x"], d2["coord_y"], d2["coord_z"]], axis=1)

    # (1) deterministic + (2) genuinely f64.
    assert x1.dtype == np.float64, f"{path}: coords must be float64"
    assert np.array_equal(x1, x2), f"{path}: non-deterministic decode"
    f64_beyond_f32 += int(np.count_nonzero(x1 != x1.astype(np.float32).astype(np.float64)))
    total_coords += x1.size

    # (3) the biotite bridge is float32 and loses that precision. A stack's layers are
    # the dict's models in its order, so its coordinates line up with x1 row for row.
    arr = fp.to_biotite_stack(d1)
    assert arr.coord.dtype == np.float32, f"{path}: biotite stores float32"
    narrowed = arr.coord.reshape(-1, 3).astype(np.float64)
    biotite_narrowed += int(np.count_nonzero(x1 != narrowed))

precision_pct = 100 * f64_beyond_f32 / total_coords
biotite_pct = 100 * biotite_narrowed / total_coords

# Regression guard: if the reader had re-narrowed to f32, the f64 would equal its own
# f32 narrowing and this fraction would be ~0. A healthy f64 decode is well above 50%.
assert precision_pct > 50, (
    f"f64 precision looks lost — only {precision_pct:.1f}% of coords exceed f32; "
    "did the decode→AtomArray path regress to f32 narrowing?"
)

print(
    f"reproducibility: {len(samples)} structures, {total_coords} coordinate values\n"
    f"  foldParse f64: deterministic + bit-exact; "
    f"{precision_pct:.1f}% carry sub-f32 precision\n"
    f"  biotite bridge (float32) discards it on {biotite_pct:.1f}% of coords "
    f"— NOT bit-reproducible (use the f64 columns for hashing/caching)"
)
