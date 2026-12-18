#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Smoke test for multi-model support: pdbx_PDB_model_num + AtomArrayStack.

The synthetic mmCIF + PDB portions are self-contained; the BinaryCIF portion uses the
1l2y NMR ensemble fixture (38 models) when the corpus is present, else is skipped.
"""

import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(__file__))
import numpy as np

import foldparse as fp

from _harness import skip

for fn in ("split_models", "to_biotite_stack", "read_bcif_stack", "read_pdb_stack"):
    assert hasattr(fp, fn), f"missing {fn}"


def _raises(cause, call, *args, **kwargs):
    """``call(*args, **kwargs)`` raises ``ValueError`` whose text holds ``cause``."""
    try:
        call(*args, **kwargs)
    except ValueError as e:
        assert cause in str(e), (cause, str(e))
    else:
        raise AssertionError(f"did not raise: {cause}")


# --- mmCIF: two models via pdbx_PDB_model_num --------------------------------------
CIF = """data_x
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
_atom_site.auth_asym_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.pdbx_PDB_model_num
ATOM 1 N N . ALA A 1 1 A 1.0 2.0 3.0 1
ATOM 2 N N . ALA A 1 1 A 1.5 2.5 3.5 2
"""
cif_cols = fp.parse_mmcif(CIF.encode())
assert "model_num" in cif_cols and cif_cols["model_num"].dtype == np.int32
assert list(cif_cols["model_num"]) == [1, 2]
parts = fp.split_models(cif_cols)
assert len(parts) == 2 and parts[0][0] == 1 and parts[1][0] == 2
assert parts[0][1]["n"] == 1
cif_stack = fp.to_biotite_stack(cif_cols)
assert cif_stack.stack_depth() == 2 and cif_stack.array_length() == 1
assert abs(cif_stack.coord[1][0][0] - 1.5) < 1e-6

# --- legacy PDB: two MODEL records (read per model; serials kept as model_num) -----
PDB = (
    "MODEL        1\n"
    "ATOM      1  N   ALA A   1       1.000   2.000   3.000  1.00  0.00           N\n"
    "ENDMDL\n"
    "MODEL        2\n"
    "ATOM      1  N   ALA A   1       1.500   2.500   3.500  1.00  0.00           N\n"
    "ENDMDL\nEND\n"
)
pdb_cols = fp.parse_pdb(PDB.encode())
assert list(pdb_cols["model_num"]) == [1, 2]
assert fp.to_biotite_stack(pdb_cols).stack_depth() == 2


# Serials kept as written (10000 is wider than columns 11-14, where the old scan read
# 1000), and every column carried model by model.
def _atom(serial, name, alt, res, chain, seq, icode, x):
    return (
        f"ATOM  {serial:5d} {name:<4}{alt:1}{res:>3} {chain:1}{seq:4d}{icode:1}   "
        f"{x:8.3f}{0.0:8.3f}{0.0:8.3f}{1.00:6.2f}{0.00:6.2f}          {'N':>2}\n"
    )


ENSEMBLE = (
    "MODEL        5\n"
    + _atom(1, "N", "A", "ALA", "A", 1, "", 1.0)
    + _atom(2, "CA", "", "GLY", "A", 2, "B", 2.0)
    + "ENDMDL\nMODEL     10000\n"
    + _atom(3, "N", "", "SER", "B", 7, "", 3.0)
    + "ENDMDL\nEND\n"
)
ens = fp.parse_pdb(ENSEMBLE.encode())
assert list(ens["model_num"]) == [5, 5, 10000], list(ens["model_num"])
assert list(ens["res_name"]) == ["ALA", "GLY", "SER"]
assert list(ens["atom_name"]) == ["N", "CA", "N"]
assert list(ens["chain_id"]) == ["A", "A", "B"]
assert list(ens["res_id"]) == [1, 2, 7]
assert list(ens["alt_id"]) == ["A", "", ""]
assert list(ens["ins_code"]) == ["", "B", ""]
assert list(ens["atom_id"]) == ["1", "2", "3"]
assert list(ens["coord_x"]) == [1.0, 2.0, 3.0]
parts = fp.split_models(ens)
assert [p[0] for p in parts] == [5, 10000] and [p[1]["n"] for p in parts] == [2, 1]

# An atom outside every MODEL span, and a serial that is not an integer, raise.
for bad in (
    _atom(9, "N", "", "ALA", "A", 1, "", 0.0) + ENSEMBLE,
    ENSEMBLE.replace("MODEL        5", "MODEL        x"),
):
    try:
        fp.parse_pdb(bad.encode())
    except ValueError:
        pass
    else:
        raise AssertionError("a malformed PDB ensemble must raise")

# --- single model: model_num defaults to all 1, depth-1 stack ----------------------
single = fp.parse_pdb(
    b"ATOM      1  N   ALA A   1       1.000   2.000   3.000  1.00  0.00           N\nEND\n"
)
assert list(single["model_num"]) == [1]
assert fp.to_biotite_stack(single).stack_depth() == 1


# --- BinaryCIF model_num given twice: an error, never one merged model -------------
# A hand-built BinaryCIF (MessagePack): every column an i32 ByteArray, two rows.
def _mp_str(s):
    b = s.encode()
    return bytes([0xA0 | len(b)]) + b


def _mp_map(pairs):
    return bytes([0x80 | len(pairs)]) + b"".join(_mp_str(k) + v for k, v in pairs)


def _mp_arr(items):
    return bytes([0x90 | len(items)]) + b"".join(items)


def _i32_col(name, values):
    data = b"".join(v.to_bytes(4, "little", signed=True) for v in values)
    enc = _mp_arr([_mp_map([("kind", _mp_str("ByteArray")), ("type", bytes([3]))])])
    payload = _mp_map([("encoding", enc), ("data", bytes([0xC4, len(data)]) + data)])
    return _mp_map([("name", _mp_str(name)), ("data", payload)])


def _bcif(model_cols, rows=2):
    """A BinaryCIF `_atom_site` of ``rows`` rows (under 128), row i holding i + 1 in every
    column, with ``model_cols`` added."""
    names = (
        "id",
        "type_symbol",
        "label_atom_id",
        "label_alt_id",
        "label_comp_id",
        "label_asym_id",
        "label_entity_id",
        "label_seq_id",
        "auth_asym_id",
        "Cartn_x",
        "Cartn_y",
        "Cartn_z",
    )
    cols = [_i32_col(n, list(range(1, rows + 1))) for n in names] + model_cols
    cat = _mp_map(
        [
            ("name", _mp_str("_atom_site")),
            ("rowCount", bytes([rows])),
            ("columns", _mp_arr(cols)),
        ]
    )
    block = _mp_map([("header", _mp_str("T")), ("categories", _mp_arr([cat]))])
    return _mp_map(
        [
            ("version", _mp_str("0.3.0")),
            ("encoder", _mp_str("test")),
            ("dataBlocks", _mp_arr([block])),
        ]
    )


one = fp.parse_atom_array(_bcif([_i32_col("pdbx_PDB_model_num", [1, 2])]))
assert list(one["model_num"]) == [1, 2], one["model_num"]
try:
    fp.parse_atom_array(
        _bcif([_i32_col("pdbx_PDB_model_num", [1, 2]), _i32_col("PDBX_PDB_MODEL_NUM", [1, 2])])
    )
except ValueError:
    pass
else:
    raise AssertionError("a duplicated pdbx_PDB_model_num must raise, not read as model 1")

# BinaryCIF models numbered 30 then 1: model=1 is model 30, model_num=1 the second row.
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "thirty.bcif")
    with open(path, "wb") as handle:
        handle.write(_bcif([_i32_col("pdbx_PDB_model_num", [30, 1])]))
    first = fp.read_bcif(path, model=1)
    assert (first.coord_f64[0, 0], list(first.pdbx_PDB_model_num)) == (1.0, [30])
    second = fp.read_bcif(path, model_num=1)
    assert (second.coord_f64[0, 0], list(second.pdbx_PDB_model_num)) == (2.0, [1])
    assert [num for num, _ in fp.split_models(fp.read_bcif_columns(path))] == [30, 1]
    _raises(
        "no model numbered 2; the file's models, in file order: 30, 1",
        fp.read_bcif,
        path,
        model_num=2,
    )
# A BinaryCIF number that comes back: the column dict reads it; every grouping refuses it,
# the Rust routes (assembly, atom37) naming the Python raw reader as the others do.
back = _bcif([_i32_col("pdbx_PDB_model_num", [1, 2, 1])], rows=3)
assert fp.parse_atom_array(back)["model_num"].tolist() == [1, 2, 1]
comes_back = "model 1 comes back at row 2 after another model's rows, so its rows are not one model"
for call in (
    lambda: fp.parse_assembly(back, model=1),
    lambda: fp.atom37(back),
    lambda: fp.split_models(fp.parse_atom_array(back)),
):
    _raises(comes_back, call)
_raises("read_bcif_columns reads every row with its model_num", fp.parse_assembly, back)
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "back.bcif")
    with open(path, "wb") as handle:
        handle.write(back)
    for call in (
        lambda: fp.read_bcif(path, model=1),
        lambda: fp.read_bcif_stack(path),
        lambda: fp.read_bcif_assembly(path, model_num=2),
    ):
        _raises(comes_back, call)

# Keywords a reader does not take are refused before the file is read: a missing path
# raises TypeError, not FileNotFoundError.
missing = os.path.join(tempfile.gettempdir(), "foldparse-no-such-file.cif")
for call, cause in (
    (lambda: fp.read_mmcif_columns(missing, max_models=3), "groups no models"),
    (lambda: fp.read_bcif_columns(missing, model=1), "groups no models"),
    (lambda: fp.read_pdb_columns(missing, model_num=1), "groups no models"),
    (lambda: fp.read_mmcif_stack(missing, model=1), "it reads every model"),
    (lambda: fp.read_pdb_stack(missing, model_num=1), "it reads every model"),
    (lambda: fp.read_mmcif(missing, model=1, model_num=1), "not both"),
):
    try:
        call()
    except TypeError as e:
        assert cause in str(e), (cause, e)
    else:
        raise AssertionError(f"expected TypeError: {cause}")

# A dict's model_num must be one integer per row.
for bad, cause in (
    ({"n": 3, "model_num": np.array([1, 2], dtype=np.int32)}, "2 numbers for 3 rows"),
    ({"n": 2, "model_num": np.array([1.0, 2.0])}, "not integers"),
):
    _raises(cause, fp.split_models, bad)
# One model is a model, numbered or not: max_models=0 refuses it.
_raises("over max_models (0)", fp.split_models, {"n": 2}, max_models=0)
_raises("over max_models (0)", fp.split_models, one, max_models=0)

# --- a bad model number raises -----------------------------------------------------
for bad in (".", "?", "abc", "1.5", "2147483648"):
    try:
        fp.parse_mmcif(CIF.replace("3.5 2\n", f"3.5 {bad}\n").encode())
    except ValueError:
        pass
    else:
        raise AssertionError(f"pdbx_PDB_model_num {bad!r} must raise")

# A model number that comes back after another model's rows: the column dict holds every
# row as read, in file order, and every reader that groups rows into models refuses it.
interleaved = (
    CIF + "ATOM 3 N N . ALA A 1 1 A 2.0 3.0 4.0 1\n" + "ATOM 4 N N . ALA A 1 1 A 2.5 3.5 4.5 2\n"
)
cols = fp.parse_mmcif(interleaved.encode())
assert list(cols["model_num"]) == [1, 2, 1, 2], cols["model_num"]
assert list(cols["coord_x"]) == [1.0, 1.5, 2.0, 2.5]
comes_back = "model 1 comes back at row 2 after another model's rows"
for group in (fp.split_models, fp.to_biotite_stack, fp.to_biotite):
    _raises(comes_back, group, cols)
_raises("the dict itself holds every row as read", fp.split_models, cols)
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "interleaved.cif")
    with open(path, "w") as handle:
        handle.write(interleaved)
    assert fp.read_mmcif_columns(path)["n"] == 4
    for selected in ({}, {"model": 1}, {"model": -1}, {"model_num": 1}, {"model_num": 2}):
        _raises(comes_back, fp.read_mmcif, path, **selected)
    _raises("read_mmcif_columns reads every row", fp.read_mmcif_stack, path)

# Two MODEL records with one serial, adjacent or not: the column dict reads every atom
# with its serial, and the PDB model readers refuse the file.
dup = PDB.replace("MODEL        2", "MODEL        1")
apart = (
    PDB.replace("ENDMDL\nEND\n", "ENDMDL\n")
    + "MODEL        1\n"
    + "ATOM      1  N   ALA A   1       1.700   2.000   3.000  1.00  0.00           N\n"
    + "ENDMDL\nEND\n"
)
with tempfile.TemporaryDirectory() as tmp:
    for text, serial, nums in ((dup, 1, [1, 1]), (apart, 1, [1, 2, 1])):
        path = os.path.join(tmp, "dup.pdb")
        with open(path, "w") as handle:
            handle.write(text)
        assert list(fp.parse_pdb(text.encode())["model_num"]) == nums
        assert list(fp.read_pdb_columns(path)["model_num"]) == nums
        cause = f"two MODEL records carry serial {serial}, so its atoms are not one model"
        _raises(cause, fp.read_pdb_stack, path)
        _raises("read_pdb_columns reads every atom", fp.read_pdb_stack, path)
        for selected in ({}, {"model": 1}, {"model_num": serial}):
            _raises(cause, fp.read_pdb, path, **selected)
    # An empty MODEL span is a model to the PDB readers: model=1 is empty, model=2 the
    # atom; the dict has one atom and both spans.
    empty = "MODEL        7\nENDMDL\n" + PDB.replace("MODEL        1", "MODEL        8")
    path = os.path.join(tmp, "empty.pdb")
    with open(path, "w") as handle:
        handle.write(empty)
    empty_model = fp.read_pdb(path, model=1)
    assert empty_model.array_length() == 0
    # An empty model's string annotations are strings, as a full model's are.
    for name in ("chain_id", "atom_name", "label_alt_id", "auth_asym_id", "atom_id"):
        assert empty_model.get_annotation(name).dtype.kind == "U", name
    assert fp.read_pdb(path, model_num=7).array_length() == 0
    assert fp.read_pdb(path, model=2).coord_f64[0, 0] == 1.0
    assert list(fp.read_pdb(path, model=2).pdbx_PDB_model_num) == [8]
    assert list(fp.read_pdb_columns(path)["model_num"]) == [8, 2]
    assert fp.read_pdb_columns(path)["model_spans"].tolist() == [[7, 0], [8, 1], [2, 1]]
    _raises("model 8 (position 2) has 1 atoms and model 7 (position 1) 0", fp.read_pdb_stack, path)


# --- a PDB dict's MODEL spans: every layer splits on them ---------------------------
def _spans_text(*spans):
    """PDB text of a MODEL span per ``(serial, xs)``, an atom at each x."""
    return "".join(
        f"MODEL     {serial:4d}\n"
        + "".join(_atom(1, "N", "", "ALA", "A", 1, "", x) for x in xs)
        + "ENDMDL\n"
        for serial, xs in spans
    )


def _xs(columns):
    return columns["coord_x"].tolist()


with tempfile.TemporaryDirectory() as tmp:
    cases = {
        # Two adjacent MODEL records with one serial: two models, never one.
        "adjacent": ((4, [1.0]), (4, [2.0])),
        # An empty span, first and between: each is a model with no atom.
        "empty": ((7, []), (8, [1.0]), (9, []), (2, [3.0])),
        # MD frames that repeat their serials: one model per frame, in file order.
        "frames": ((1, [1.0]), (2, [2.0]), (1, [3.0]), (2, [4.0])),
    }
    for name, spans in cases.items():
        text = _spans_text(*spans)
        path = os.path.join(tmp, f"{name}.pdb")
        with open(path, "w") as handle:
            handle.write(text)
        cols = fp.read_pdb_columns(path)
        want = [[serial, len(xs)] for serial, xs in spans]
        assert cols["model_spans"].tolist() == want, (name, cols["model_spans"])
        assert cols["model_spans"].dtype == np.int64 and cols["number_assumed"] is False
        assert fp.parse_pdb(text.encode())["model_spans"].tolist() == want, name
        # split_models: one dict per span, its serial, its atoms, its own span.
        parts = fp.split_models(cols)
        assert [(num, _xs(sub)) for num, sub in parts] == [(s, xs) for s, xs in spans], name
        for (serial, xs), (_, sub) in zip(spans, parts):
            assert sub["model_spans"].tolist() == [[serial, len(xs)]], name
            assert sub["number_assumed"] is False, name
            assert fp.split_models(sub)[0][0] == serial, name
            assert fp.to_biotite(sub).array_length() == len(xs), name
            # One span is one model, so the writers take it.
            assert fp.parse_pdb(fp.write_pdb(sub))["n"] == len(xs), name
            assert fp.parse_mmcif(fp.write_mmcif(sub))["n"] == len(xs), name
        over = f"reached {len(spans)} models, over max_models ({len(spans) - 1})"
        _raises(over, fp.split_models, cols, max_models=len(spans) - 1)
        assert len(fp.split_models(cols, max_models=len(spans))) == len(spans)
        # One array holds one model: the spans make this an ensemble.
        _raises(f"{len(spans)} models, an ensemble", fp.to_biotite, cols)
        _raises("more than one MODEL span", fp.write_pdb, cols)
        _raises("more than one MODEL span", fp.write_mmcif, cols)
        # The file readers group as Rust's model readers do.
        if name != "empty":
            _raises("so its atoms are not one model", fp.read_pdb_stack, path)
            _raises("so its atoms are not one model", fp.read_pdb, path, model=1)
    # A stack of the frames: a layer per span, the serials as model_nums.
    frames = fp.read_pdb_columns(os.path.join(tmp, "frames.pdb"))
    stack = fp.to_biotite_stack(frames)
    assert stack.stack_depth() == 4 and stack.model_nums.tolist() == [1, 2, 1, 2]
    assert stack.coord[:, 0, 0].tolist() == [1.0, 2.0, 3.0, 4.0]
    adjacent = fp.to_biotite_stack(fp.read_pdb_columns(os.path.join(tmp, "adjacent.pdb")))
    assert adjacent.stack_depth() == 2 and adjacent.model_nums.tolist() == [4, 4]
    # Empty spans do not stack with full ones; read_pdb counts them as the dict does.
    empty_cols = fp.read_pdb_columns(os.path.join(tmp, "empty.pdb"))
    _raises(
        "model 8 (position 2) has 1 atoms and model 7 (position 1) 0",
        fp.to_biotite_stack,
        empty_cols,
    )
    # Frames that repeat a serial are told apart by position.
    gap = fp.parse_pdb(_spans_text((1, [1.0]), (1, [])).encode())
    _raises("model 1 (position 2) has 0 atoms and model 1 (position 1) 1", fp.to_biotite_stack, gap)
    for k, x in ((1, []), (2, [1.0]), (3, []), (4, [3.0]), (-3, [1.0])):
        one = fp.read_pdb(os.path.join(tmp, "empty.pdb"), model=k)
        assert one.coord_f64[:, 0].tolist() == x, k
    # The altloc filter cuts each span to the rows it keeps.
    alt = (
        "MODEL        3\n"
        + _atom(1, "N", "A", "ALA", "A", 1, "", 1.0)
        + _atom(2, "N", "B", "ALA", "A", 1, "", 9.0)
        + "ENDMDL\n"
        + _spans_text((3, [2.0]))
    )
    assert fp.parse_pdb(alt.encode())["model_spans"].tolist() == [[3, 2], [3, 1]]
    first = fp._select(fp.parse_pdb(alt.encode()), "first", True)
    assert first["model_spans"].tolist() == [[3, 1], [3, 1]] and first["n"] == 2
    # A dict whose rows are no longer the spans' says so; without the key it splits by
    # model_num.
    cut = fp._subset_columns(frames, [0, 1])
    assert cut["model_spans"].tolist() == [[1, 1], [2, 1], [1, 0], [2, 0]]
    # Empty spans first and between keep their place in the recount.
    gaps = dict(fp.parse_pdb(_spans_text((7, []), (8, [1.0, 2.0]), (9, []), (2, [3.0])).encode()))
    cut = fp._subset_columns(gaps, [1, 2])
    assert cut["model_spans"].tolist() == [[7, 0], [8, 1], [9, 0], [2, 1]]
    stale = dict(frames, n=3, coord_x=frames["coord_x"][:3], model_num=frames["model_num"][:3])
    _raises("model_spans holds 4 atoms and the dict 3 rows", fp.split_models, stale)
    del stale["model_spans"]
    _raises("model 1 comes back at row 2", fp.split_models, stale)
    renumbered = dict(frames, model_num=np.array([1, 2, 5, 2], dtype=np.int32))
    _raises("model_num 5 at row 2 is not its MODEL span's serial", fp.split_models, renumbered)
    for bad, cause in (
        (np.array([[1, -1], [2, 5]]), "fewer than 0 atoms"),
        (np.array([1.0, 4.0]), "not (serial, atoms) rows of integers"),
        (np.zeros((0, 3), dtype=np.int64), "not (serial, atoms) rows of integers"),
        (np.array([[2**40, 4]]), "a serial outside int32"),
        (np.array([[2**63, 4]], dtype=np.uint64), "a serial outside int32"),
        # Counts that wrap an int64 sum round to the rows are refused one by one.
        (np.array([[1, 2**62]] * 4 + [[1, 4]]), "more atoms than the dict's 4 rows"),
    ):
        _raises(cause, fp.split_models, dict(frames, model_spans=bad))
    # No MODEL record: no span, the number assumed; one model, as without the key.
    bare = fp.parse_pdb(_atom(1, "N", "", "ALA", "A", 1, "", 1.0).encode())
    assert bare["model_spans"].shape == (0, 2) and bare["number_assumed"] is True
    assert [num for num, _ in fp.split_models(bare)] == [1]

# --- number_assumed: whether the file gave the model number ------------------------
with tempfile.TemporaryDirectory() as tmp:
    lone_cif = CIF.split("ATOM 2")[0]
    unnumbered = lone_cif.replace("_atom_site.pdbx_PDB_model_num\n", "").replace(
        " 3.0 1\n", " 3.0\n"
    )
    assert unnumbered.count("\n") == lone_cif.count("\n") - 1
    files = {
        "numbered.cif": (lone_cif, False),
        "unnumbered.cif": (unnumbered, True),
        "numbered.bcif": (_bcif([_i32_col("pdbx_PDB_model_num", [6, 6])]), False),
        "unnumbered.bcif": (_bcif([]), True),
        "numbered.pdb": (_spans_text((5, [1.0])), False),
        "unnumbered.pdb": (_atom(1, "N", "", "ALA", "A", 1, "", 1.0), True),
    }
    for name, (content, assumed) in files.items():
        path = os.path.join(tmp, name)
        with open(path, "wb") as handle:
            handle.write(content.encode() if isinstance(content, str) else content)
        fmt = {"cif": "mmcif", "bcif": "bcif", "pdb": "pdb"}[name.split(".")[1]]
        cols = getattr(fp, f"read_{fmt}_columns")(path)
        assert cols["number_assumed"] is assumed, name
        assert all(sub["number_assumed"] is assumed for _, sub in fp.split_models(cols)), name
        for one in (getattr(fp, f"read_{fmt}")(path), fp.to_biotite(cols)):
            assert one.number_assumed.tolist() == [assumed] * one.array_length(), name
            assert one.number_assumed.dtype == bool, name
            # An annotation: it follows the atoms through a copy and a slice.
            assert one.copy()[:1].number_assumed.tolist() == [assumed], name
        stack = getattr(fp, f"read_{fmt}_stack")(path)
        assert stack.number_assumed is assumed, name
        assert fp.to_biotite_stack(cols).number_assumed is assumed, name
        assert not hasattr(stack.copy(), "number_assumed"), name
    # An empty _atom_site: its one model's number is assumed, as in Rust.
    empty = fp.parse_atom_array(_bcif([_i32_col("pdbx_PDB_model_num", [])], rows=0))
    assert empty["number_assumed"] is True and fp.split_models(empty)[0][0] == 1
    # A MODEL record with no atom gives the number.
    lone = fp.parse_pdb(b"MODEL        5\nENDMDL\n")
    assert lone["number_assumed"] is False and fp.split_models(lone)[0][0] == 5
    # A dict with no number_assumed: the Rust rule, from its spans, else its model_num and
    # rows.
    no_span = np.zeros((0, 2), dtype=np.int64)
    for cols, assumed in (
        ({"n": 2}, True),
        ({"n": 0, "model_num": np.array([], dtype=np.int32)}, True),
        ({"n": 1, "model_num": np.array([3], dtype=np.int32)}, False),
        ({"n": 1, "model_num": np.array([1], dtype=np.int32), "model_spans": no_span}, True),
        ({"n": 2, "model_spans": np.array([[3, 1], [4, 1]])}, False),
        ({"n": 0, "model_num": np.array([], dtype=np.int32), "model_spans": [[5, 0]]}, False),
    ):
        assert fp._assumed(cols) is assumed, cols

# --- single-array readers: an ensemble raises, model=k reads one --------------------
with tempfile.TemporaryDirectory() as tmp:
    cif_path = os.path.join(tmp, "two.cif")
    pdb_path = os.path.join(tmp, "two.pdb")
    with open(cif_path, "w") as handle:
        handle.write(CIF)
    with open(pdb_path, "w") as handle:
        handle.write(PDB)
    for path, fmt, read in ((cif_path, "mmcif", fp.read_mmcif), (pdb_path, "pdb", fp.read_pdb)):
        ensemble = (
            f"2 models, an ensemble: read one with model=k (a position) or model_num=n "
            f"(a number), or every one with read_{fmt}_stack or "
            f"split_models(read_{fmt}_columns(...))"
        )
        _raises(ensemble, read, path)
        _raises(ensemble, fp.read_structure, path)
        for k, x in ((1, 1.0), (2, 1.5), (-1, 1.5), (-2, 1.0), (np.int64(2), 1.5)):
            one = read(path, model=k)
            assert one.coord_f64[0, 0] == x, (fmt, k)
            assert list(one.pdbx_PDB_model_num) == [1 if x == 1.0 else 2], (fmt, k)
            assert fp.read_structure(path, model=k).coord_f64[0, 0] == x, (fmt, k)
        for n, x in ((1, 1.0), (2, 1.5), (np.int32(2), 1.5)):
            assert read(path, model_num=n).coord_f64[0, 0] == x, (fmt, n)
            assert fp.read_structure(path, model_num=n).coord_f64[0, 0] == x, (fmt, n)
        # model=-1 is the last model; model_num=-1 is the model numbered -1.
        _raises(
            "no model numbered -1; the file's models, in file order: 1..2", read, path, model_num=-1
        )
        for k, shown in ((3, "at position 3"), (-3, "at position 3 from the last")):
            _raises(
                f"no model {shown}; the file's models, in file order: 1..2", read, path, model=k
            )
        _raises("model=0 names no model", read, path, model=0)
        _raises("no model numbered 3", read, path, model_num=3)
        _raises("no model numbered 2147483648", read, path, model_num=2**31)
        for bad in (
            {"model": 1, "model_num": 1},
            {"model": True},
            {"model_num": False},
            {"model": 1.0},
            {"model_num": "1"},
        ):
            try:
                read(path, **bad)
            except TypeError:
                pass
            else:
                raise AssertionError(f"{bad} must raise TypeError")
        _raises("altloc must be 'all', 'first' or 'occupancy'", read, path, altloc="A")
    # Both selectors are refused before the file is read.
    try:
        fp.read_mmcif(os.path.join(tmp, "absent.cif"), model=1, model_num=1)
    except TypeError:
        pass
    else:
        raise AssertionError("both selectors must raise TypeError before the read")
    # The column readers keep every row; to_biotite refuses the merge.
    assert fp.read_mmcif_columns(cif_path)["n"] == 2
    _raises("2 models, an ensemble: convert each of split_models", fp.to_biotite, cif_cols)
    second = fp.to_biotite(fp.split_models(cif_cols)[1][1])
    assert second.coord[0, 0] == 1.5 and list(second.pdbx_PDB_model_num) == [2]

# --- the model number on an array, and on a stack ----------------------------------
with tempfile.TemporaryDirectory() as tmp:
    # Model 30 listed first, then model 1: a position and a number differ.
    thirty = CIF.replace("3.0 1\n", "3.0 30\n").replace("3.5 2\n", "3.5 1\n")
    path = os.path.join(tmp, "thirty.cif")
    with open(path, "w") as handle:
        handle.write(thirty)
    first = fp.read_mmcif(path, model=1)
    assert first.coord_f64[0, 0] == 1.0 and list(first.pdbx_PDB_model_num) == [30]
    one = fp.read_mmcif(path, model_num=1)
    assert one.coord_f64[0, 0] == 1.5 and list(one.pdbx_PDB_model_num) == [1]
    assert fp.read_mmcif(path, model=-1).coord_f64[0, 0] == 1.5
    assert fp.read_mmcif(path, model_num=30).coord_f64[0, 0] == 1.0
    _raises(
        "no model numbered 2; the file's models, in file order: 30, 1",
        fp.read_mmcif,
        path,
        model_num=2,
    )
    # The annotation survives a mask, a copy and a pickle.
    import pickle

    assert first[first.coord[:, 0] > 0].pdbx_PDB_model_num.tolist() == [30]
    assert first.copy().pdbx_PDB_model_num.tolist() == [30]
    # The pickle is this test's own, made one line above.
    assert pickle.loads(pickle.dumps(first)).pdbx_PDB_model_num.tolist() == [30]  # noqa: S301
    # A stack's layers share their annotations: the numbers are model_nums, in file
    # order, and a slice or copy of the stack does not keep them.
    stack = fp.read_mmcif_stack(path)
    assert "pdbx_PDB_model_num" not in stack.get_annotation_categories()
    assert stack.model_nums.tolist() == [30, 1] and stack.model_nums.dtype == np.int32
    assert not hasattr(stack[:1], "model_nums")
    assert not hasattr(stack.copy(), "model_nums")
    # A file of one model is read by model_num=1 when that is its number.
    path = os.path.join(tmp, "lone.cif")
    with open(path, "w") as handle:
        handle.write(CIF.split("ATOM 2")[0])
    assert list(fp.read_mmcif(path, model_num=1).pdbx_PDB_model_num) == [1]
    _raises(
        "no model numbered 2; the file's models, in file order: 1", fp.read_mmcif, path, model_num=2
    )

# --- split_models: file order, max_models -------------------------------------------
three = {
    "n": 3,
    "model_num": np.array([5, 5, 10000], dtype=np.int32),
    "coord_x": np.array([1.0, 2.0, 3.0]),
    "atom_name": ["N", "CA", "N"],
}
parts = fp.split_models(three)
assert [(m, p["n"]) for m, p in parts] == [(5, 2), (10000, 1)]
assert parts[1][1]["atom_name"] == ["N"] and parts[1][1]["coord_x"].tolist() == [3.0]
parts[0][1]["coord_x"][0] = 9.0  # a split is a copy
assert three["coord_x"][0] == 1.0
_raises("reached 2 models, over max_models (1)", fp.split_models, three, max_models=1)
assert len(fp.split_models(three, max_models=2)) == 2
# [1, 2, 1] under a limit of 1: the second run is over it before the repeat.
again = {"n": 3, "model_num": np.array([1, 2, 1], dtype=np.int32)}
_raises("reached 2 models, over max_models (1)", fp.split_models, again, max_models=1)
_raises("model 1 comes back at row 2", fp.split_models, again, max_models=2)
assert fp.split_models({"n": 2}) == [(1, {"n": 2})]

# --- stacks: every model holds the same atoms, row for row -------------------------
MODEL_2 = "ATOM 2 N N . ALA A 1 1 A"
for edit, cause in (
    ("ATOM 2 N CA . ALA A 1 1 A", "atom_name 'CA', not 'N'"),
    ("ATOM 2 N N . GLY A 1 1 A", "res_name 'GLY', not 'ALA'"),
    ("ATOM 2 N N B ALA A 1 1 A", "alt_id 'B', not ''"),
    ("ATOM 2 N N . ALA B 1 1 A", "chain_id 'B', not 'A'"),
    ("ATOM 2 N N . ALA A 1 2 A", "res_id 2, not 1"),
    ("ATOM 2 C N . ALA A 1 1 A", "element 'C', not 'N'"),
    ("HETATM 2 N N . ALA A 1 1 A", "hetero True, not False"),
    ("ATOM 2 N N . ALA A 2 1 A", "label_entity_id '2', not '1'"),
    ("ATOM 2 N N . ALA A 1 1 B", "auth_asym_id 'B', not 'A'"),
):
    bad = CIF.replace(MODEL_2, edit)
    assert bad != CIF, edit
    cause = f"model 2 (position 2) differs from model 1 (position 1) at row 0: {cause}"
    _raises(cause, fp.to_biotite_stack, fp.parse_mmcif(bad.encode()))
# The same, with the author residue number and insertion code given.
IDS = CIF.replace(
    "_atom_site.auth_asym_id\n",
    "_atom_site.auth_asym_id\n_atom_site.auth_seq_id\n_atom_site.pdbx_PDB_ins_code\n",
).replace(" 1 1 A 1.", " 1 1 A 7 ? 1.")
assert fp.to_biotite_stack(fp.parse_mmcif(IDS.encode())).stack_depth() == 2
for edit, cause in (("A 8 ?", "auth_seq_id '8', not '7'"), ("A 7 X", "ins_code 'X', not ''")):
    bad = IDS.replace(MODEL_2 + " 7 ?", MODEL_2[:-1] + edit)
    assert bad != IDS, edit
    cause = f"model 2 (position 2) differs from model 1 (position 1) at row 0: {cause}"
    _raises(cause, fp.to_biotite_stack, fp.parse_mmcif(bad.encode()))
ragged = CIF.replace(MODEL_2, "ATOM 3 C CA . ALA A 1 1 A 1.0 2.0 3.0 1\n" + MODEL_2)
_raises(
    "model 2 (position 2) has 1 atoms and model 1 (position 1) 2: models of differing atom counts",
    fp.to_biotite_stack,
    fp.parse_mmcif(ragged.encode()),
)

# --- altloc: one conformer per residue site, blank-altloc atoms always kept -------
# 1EJG's position 22 in miniature: N with no id, Pro under A (0.57), Ser under B (0.21)
# and C (0.22), in two models; then a water with only a B.
ALT_ROWS = (
    ("N", "", "PRO", 22, "1.00"),
    ("CA", "A", "PRO", 22, "0.57"),
    ("CB", "A", "PRO", 22, "0.57"),
    ("CA", "B", "SER", 22, "0.21"),
    ("CA", "C", "SER", 22, "0.22"),
    ("CB", "B", "SER", 22, "0.21"),
    ("CB", "C", "SER", 22, "0.22"),
)
ALT_HEAD = """data_alt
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
_atom_site.auth_seq_id
_atom_site.auth_asym_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.occupancy
_atom_site.pdbx_PDB_model_num
"""
alt_cif = ALT_HEAD + "".join(
    "".join(
        f"ATOM {m * 10 + i} C {name} {alt or '.'} {res} A 1 {seq} {seq} A "
        f"{i}.0 {m}.0 0.0 {occ} {m}\n"
        for i, (name, alt, res, seq, occ) in enumerate(ALT_ROWS)
    )
    + f"HETATM {m * 10 + 9} O O B HOH W 2 . 101 A 9.0 {m}.0 0.0 0.50 {m}\n"
    for m in (1, 2)
)
with tempfile.TemporaryDirectory() as tmp:
    path = os.path.join(tmp, "alt.cif")
    with open(path, "w") as handle:
        handle.write(alt_cif)
    want = {
        "all": [
            ("N", ""),
            ("CA", "A"),
            ("CB", "A"),
            ("CA", "B"),
            ("CA", "C"),
            ("CB", "B"),
            ("CB", "C"),
            ("O", "B"),
        ],
        "first": [("N", ""), ("CA", "A"), ("CB", "A"), ("O", "B")],
        "occupancy": [("N", ""), ("CA", "A"), ("CB", "A"), ("O", "B")],
    }
    for alt, rows in want.items():
        one = fp.read_mmcif(path, model=2, altloc=alt)
        assert list(zip(one.atom_name, one.label_alt_id)) == rows, (alt, one.atom_name)
        assert (one.coord[:, 1] == 2.0).all(), alt
        stack = fp.read_mmcif_stack(path, altloc=alt)
        assert (stack.stack_depth(), stack.array_length()) == (2, len(rows)), alt
        assert list(zip(stack.atom_name, stack.label_alt_id)) == rows, alt
    _raises("altloc must be", fp.read_mmcif_stack, path, altloc="last")
    # With serine the more occupied, "occupancy" keeps its best conformer (C), whole.
    swapped = alt_cif.replace(" 0.57 ", " 0.10 ")
    with open(path, "w") as handle:
        handle.write(swapped)
    one = fp.read_mmcif(path, model=1, altloc="occupancy")
    assert list(one.res_name) == ["PRO", "SER", "SER", "HOH"], list(one.res_name)
    assert list(one.label_alt_id) == ["", "C", "C", "B"], list(one.label_alt_id)
    # The same position as PDB text, in two models.
    alt_pdb = "".join(
        f"MODEL     {m:4d}\n"
        + _atom(1, "N", "", "PRO", "A", 22, "", float(m))
        + _atom(2, "CA", "A", "PRO", "A", 22, "", float(m))
        + _atom(3, "CA", "B", "SER", "A", 22, "", float(m))
        + "ENDMDL\n"
        for m in (1, 2)
    )
    path = os.path.join(tmp, "alt.pdb")
    with open(path, "w") as handle:
        handle.write(alt_pdb)
    one = fp.read_pdb(path, model=-1, altloc="first")
    assert list(zip(one.res_name, one.label_alt_id)) == [("PRO", ""), ("PRO", "A")]
    assert (one.coord[:, 0] == 2.0).all()
    stack = fp.read_pdb_stack(path, altloc="first")
    assert (stack.stack_depth(), stack.array_length()) == (2, 2)
    assert fp.read_pdb_stack(path).array_length() == 3

# --- 1EJG: two residue types at positions 22 (Pro A; Ser B, C) and 25 (Leu A; Ile B,
# C), and Thr 39, whose B conformer alone carries hydrogens ------------------------
ejg = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif", "1ejg.bcif")
if os.path.exists(ejg):
    counts = {alt: fp.read_bcif(ejg, altloc=alt).array_length() for alt in fp._ALTLOCS}
    assert counts == {"all": 843, "first": 637, "occupancy": 637}, counts
    for alt in ("first", "occupancy"):
        a = fp.read_bcif(ejg, altloc=alt)
        assert set(a.res_name[a.res_id == 22]) == {"PRO"}, alt
        assert set(a.res_name[a.res_id == 25]) == {"LEU"}, alt
        # Conformer A of Thr 39 (0.57) whole, so none of B's hydrogens (0.43).
        assert "HB" not in set(a.atom_name[a.res_id == 39]), alt
        # One id per residue position, with every atom of no id.
        ids = {}
        for key, alt_id in zip(zip(a.chain_id, a.res_id, a.auth_seq_id), a.label_alt_id):
            if alt_id:
                assert ids.setdefault(key, alt_id) == alt_id, (alt, key)
        assert set(a.label_alt_id) == ({"", "A"} if alt == "first" else {"", "A", "B"})
        sites = list(zip(a.chain_id, a.res_id, a.auth_seq_id, a.ins_code, a.atom_name))
        assert len(sites) == len(set(sites)), f"{alt}: an atom kept twice"
        stack = fp.read_bcif_stack(ejg, altloc=alt)
        assert (stack.stack_depth(), stack.array_length()) == (1, 637), alt
    print("smoke_stack: 1EJG altloc all/first/occupancy 843/637/637 OK")
else:
    print("SKIP: smoke_stack 1EJG altloc check — no 1ejg.bcif in the corpus")

# --- BinaryCIF NMR ensemble (fixture) ----------------------------------------------
nmr = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "data", "bcif", "1l2y.bcif")
if os.path.exists(nmr):
    cols = fp.read_bcif_columns(nmr)
    n_models = len(set(np.asarray(cols["model_num"]).tolist()))
    assert n_models > 1, "1l2y should be a multi-model NMR ensemble"
    stack = fp.read_bcif_stack(nmr)
    assert stack.stack_depth() == n_models
    # Each layer equals that model's raw f64 columns narrowed to float32.
    m2 = fp.split_models(cols)[1][1]
    exact2 = np.stack([m2["coord_x"], m2["coord_y"], m2["coord_z"]], axis=1).astype(np.float32)
    assert np.array_equal(stack.coord[1], exact2)
    # A stack carries no coord_f64 (the README says so); the exact values come per model.
    assert not hasattr(stack, "coord_f64") and not fp.has_bit_exact_coords(stack)
    assert m2["coord_x"].dtype == np.float64
    # parse_assembly expands the model named (k-th, or from the last) under a limit.
    with open(nmr, "rb") as fh:
        raw = fh.read()
    models = fp.split_models(cols)
    for model, (num, want) in ((1, models[0]), (2, models[1]), (-1, models[-1])):
        asm = fp.parse_assembly(raw, model=model)
        assert asm["n"] == len(want["coord_x"]) == 304, (model, asm["n"])
        assert set(asm["model_num"].tolist()) == {num}, (model, num)
        assert np.array_equal(asm["coord_x"], want["coord_x"]), model
    assert fp.parse_assembly(raw, model=1, max_atoms=304)["n"] == 304
    assert fp.read_bcif_assembly(nmr, model=2).array_length() == 304
    refusals = (
        (lambda: fp.parse_assembly(raw), "38 models, an ensemble: give model=k"),
        (lambda: fp.read_bcif_assembly(nmr), "38 models, an ensemble: give model=k"),
        (
            lambda: fp.parse_assembly(raw, model=1, max_atoms=303),
            "at least 304, over max_atoms (303)",
        ),
        (lambda: fp.parse_assembly(raw, model=99), "no model at position 99; its models"),
        (lambda: fp.parse_assembly(raw, model=0), "model=0 names no model"),
        (lambda: fp.parse_assembly(raw, model=-39), "no model at position 39 from the last"),
        (lambda: fp.parse_assembly(raw, model=2**40), "no model at position 1099511627776"),
        (
            lambda: fp.parse_assembly(raw, model=2**70),
            "no model at position 1180591620717411303424",
        ),
        (
            lambda: fp.parse_assembly(raw, model_num=39),
            "no model numbered 39; its models, in file order: 1..38",
        ),
        (lambda: fp.parse_assembly(raw, model_num=2**31), "no model numbered 2147483648"),
        (
            lambda: fp.read_bcif_assembly(nmr, model=-(2**40)),
            "no model at position 1099511627776 from the last",
        ),
        (
            lambda: fp.parse_assembly(raw, model=1, max_oper_sequences=0),
            "at least 1, over max_oper_sequences (0)",
        ),
        (
            lambda: fp.read_bcif_assembly(nmr, model=1, max_oper_sequences=0),
            "at least 1, over max_oper_sequences (0)",
        ),
        (
            lambda: fp.read_bcif_assembly(nmr, model=1, max_atoms=303),
            "at least 304, over max_atoms (303)",
        ),
        (lambda: fp.read_bcif_assembly(nmr, model=99), "no model at position 99"),
        (lambda: fp.parse_assembly(raw, model=1, max_models=37), "over max_models (37)"),
        # The single-array readers and the projections read one model.
        (lambda: fp.read_bcif(nmr), "38 models, an ensemble: read one with model=k"),
        (lambda: fp.read_structure(nmr), "read_bcif_stack or split_models(read_bcif_columns"),
        (lambda: fp.read_bcif(nmr, model=39), "no model at position 39; the file's models"),
        (lambda: fp.read_bcif(nmr, model=1, max_models=37), "over max_models (37)"),
        (lambda: fp.read_bcif_stack(nmr, max_models=37), "over max_models (37)"),
        (lambda: fp.atom37(raw), "38 models, an ensemble"),
        (lambda: fp.to_biotite(cols), "convert each of split_models"),
    )
    for i, (call, cause) in enumerate(refusals):
        try:
            call()
        except ValueError as e:
            assert cause in str(e), (i, e)
        else:
            raise AssertionError(f"assembly refusal {i} ({cause}) did not raise")
    for both in (
        lambda: fp.parse_assembly(raw, model=1, model_num=1),
        lambda: fp.read_bcif_assembly(nmr, model=1, model_num=1),
        lambda: fp.parse_assembly(raw, model=True),
    ):
        try:
            both()
        except TypeError:
            pass
        else:
            raise AssertionError("both selectors, or a bool, must raise TypeError")
    # model_num names the model by number: 1l2y is numbered 1..38 in order.
    for n in (1, 2, 38):
        asm = fp.parse_assembly(raw, model_num=n)
        assert set(asm["model_num"].tolist()) == {n}
        assert np.array_equal(asm["coord_x"], models[n - 1][1]["coord_x"]), n
        assert list(set(fp.read_bcif_assembly(nmr, model_num=n).pdbx_PDB_model_num)) == [n]
    # The column dict's model_num is unchanged: every row with its number, in file order.
    assert cols["model_num"].tolist() == [m for m in range(1, 39) for _ in range(304)]
    # model=k is the stack's layer k-1, bit-exact; -1 is the last; model_num=n is the
    # layer numbered n.
    assert stack.model_nums.tolist() == list(range(1, 39)) and stack.number_assumed is False
    assert fp.parse_assembly(raw, model=2)["number_assumed"] is False
    for k in (1, 2, -1, -38):
        one = fp.read_bcif(nmr, model=k)
        layer = k - 1 if k > 0 else n_models + k
        assert np.array_equal(one.coord, stack.coord[layer]), k
        want = models[layer][1]
        assert np.array_equal(one.coord_f64[:, 0], want["coord_x"]), k
        assert set(one.pdbx_PDB_model_num.tolist()) == {stack.model_nums[layer]}, k
        by_number = fp.read_bcif(nmr, model_num=int(stack.model_nums[layer]))
        assert np.array_equal(by_number.coord_f64, one.coord_f64), k
    assert fp.read_structure(nmr, model=3).array_length() == 304
    assert fp.read_structure(nmr, model_num=3).array_length() == 304
    # A single-model file yields a depth-1 stack.
    crn = os.path.join(os.path.dirname(nmr), "1crn.bcif")
    if os.path.exists(crn):
        assert fp.read_bcif_stack(crn).stack_depth() == 1
        whole = fp.read_bcif(crn)
        for k in (1, -1):
            assert np.array_equal(fp.read_bcif(crn, model=k).coord, whole.coord), k
        assert np.array_equal(fp.read_bcif(crn, model_num=1).coord, whole.coord)
        _raises(
            "no model at position 2; the file's models, in file order: 1",
            fp.read_bcif,
            crn,
            model=2,
        )
        _raises(
            "no model numbered 2; the file's models, in file order: 1",
            fp.read_bcif,
            crn,
            model_num=2,
        )
    print(f"smoke_stack: mmCIF + PDB + BinaryCIF multi-model OK (1l2y {n_models} models)")
else:
    skip("smoke_stack", "mmCIF + PDB multi-model OK (no 1l2y.bcif for the NMR check)")
