#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Smoke test for CIF block-category access — the biotite CIFBlock-equivalent.

Self-contained mmCIF portion (no corpus); the BinaryCIF portion runs against a sample
`.bcif` when the gitignored corpus is present, else is skipped. Exercises the shim the
way AtomWorks reads `cif_file.block`: `block[category]`, `category in block`,
`block.get(...)`, `dict(block[category])`, and `column.as_array(str/int/float)`.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
import tempfile

import numpy as np

import foldparse as fp

from _harness import skip

for fn in ("mmcif_categories", "bcif_categories", "read_cif_block", "read_bcif_block"):
    assert hasattr(fp, fn), f"missing {fn}"

CIF = """data_1abc
_entry.id 1ABC
loop_
_entity.id
_entity.type
_entity.pdbx_description
1 polymer 'Test protein'
2 water .
loop_
_pdbx_struct_assembly_gen.assembly_id
_pdbx_struct_assembly_gen.oper_expression
_pdbx_struct_assembly_gen.asym_id_list
1 1 A,B
loop_
_pdbx_struct_oper_list.id
_pdbx_struct_oper_list.matrix[1][1]
1 1.0
"""

raw = fp.mmcif_categories(CIF.encode())
# Category names are underscore-less (biotite convention); the leading _ is stripped.
for cat in ("entry", "entity", "pdbx_struct_assembly_gen", "pdbx_struct_oper_list"):
    assert cat in raw, f"missing category {cat}"

with tempfile.TemporaryDirectory() as d:
    path = os.path.join(d, "x.cif")
    with open(path, "w") as fh:
        fh.write(CIF)
    block = fp.read_cif_block(path)

    # Mapping surface AtomWorks uses.
    assert "entity" in block and block.get("does_not_exist") is None
    entity = block["entity"]
    assert entity.row_count == 2 and entity.name == "entity"

    # Default str; the AtomWorks category_to_dict path: dict(block[cat]) -> as_array().
    cols = {k: v.as_array() for k, v in dict(block["entity"]).items()}
    assert set(cols) == {"id", "type", "pdbx_description"}
    assert list(cols["id"]) == ["1", "2"]
    assert list(cols["type"]) == ["polymer", "water"]

    # A masked cell ('.') is absent; as_array() renders it "".
    desc = block["entity"]["pdbx_description"]
    assert desc.mask == [True, False]
    assert desc.as_array()[1] == ""
    assert desc.as_array(masked_value="?")[1] == "?"

    # Typed conversions (AtomWorks calls .as_array(np.int8), .as_array(np.float32), ...).
    ids_int = block["entity"]["id"].as_array(np.int32)
    assert ids_int.dtype == np.int32 and list(ids_int) == [1, 2]
    m11 = block["pdbx_struct_oper_list"]["matrix[1][1]"].as_array(np.float64)
    assert m11[0] == 1.0
    assert block["entry"]["id"].as_item() == "1ABC"

# BinaryCIF portion (needs a sample .bcif; category access must key identically).
sample = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif", "1crn.bcif")
if os.path.exists(sample):
    with open(sample, "rb") as f:
        braw = fp.bcif_categories(f.read())
    assert "atom_site" in braw, "bcif category names must be underscore-less"
    bblock = fp.read_bcif_block(sample, ["entity", "entity_poly"])
    assert "entity" in bblock, "entity category from bcif"
    assert len(list(bblock["entity"]["id"].as_array())) == bblock["entity"].row_count
    print(
        "smoke_categories: mmCIF + BinaryCIF category access OK "
        f"({len(braw)} bcif categories, underscore-less, biotite-CIFBlock shim)"
    )
else:
    skip("smoke_categories", "mmCIF category access OK (no sample .bcif for the bcif check)")
