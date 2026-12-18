#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""The wheel's limits, met from Python with hand-encoded input (no corpus needed).

Each limit keyword moves its limit: an input refused at the default is read once the
limit is raised, and one read at the default is refused once it is lowered. A refusal
names the keyword and the value in force.
"""

import os
import struct
import tempfile

import foldparse as fp


def pack(v) -> bytes:
    """The MessagePack subset this file needs: map, array, str, bin, uint, nil."""
    if v is None:
        return b"\xc0"
    if isinstance(v, int):
        return b"\xce" + struct.pack(">I", v)
    if isinstance(v, str):
        b = v.encode()
        return b"\xdb" + struct.pack(">I", len(b)) + b
    if isinstance(v, bytes):
        return b"\xc6" + struct.pack(">I", len(v)) + v
    if isinstance(v, list):
        return b"\xdd" + struct.pack(">I", len(v)) + b"".join(pack(x) for x in v)
    if isinstance(v, dict):
        out = b"\xdf" + struct.pack(">I", len(v))
        return out + b"".join(pack(k) + pack(x) for k, x in v.items())
    raise TypeError(type(v))


def i32(*xs: int) -> bytes:
    return struct.pack(f"<{len(xs)}i", *xs)


def run_length(n: int) -> dict:
    return {"kind": "RunLength", "srcType": 3, "srcSize": n}


BYTE_ARRAY = {"kind": "ByteArray", "type": 3}


def repeated_int(value: int, n: int) -> dict:
    return {"encoding": [run_length(n), BYTE_ARRAY], "data": i32(value, n)}


def counting(n: int) -> dict:
    """1, 2, 3, ... n: Delta over a run of ones."""
    return {
        "encoding": [{"kind": "Delta", "origin": 1, "srcType": 3}, run_length(n), BYTE_ARRAY],
        "data": i32(0, 1, 1, n - 1),
    }


def float64(*xs: float) -> dict:
    float64_array = {"kind": "ByteArray", "type": 33}
    return {"encoding": [float64_array], "data": struct.pack(f"<{len(xs)}d", *xs)}


def repeated_string(text: str, n: int) -> dict:
    string_array = {
        "kind": "StringArray",
        "stringData": text,
        "offsets": i32(0, len(text)),
        "offsetEncoding": [BYTE_ARRAY],
        "dataEncoding": [run_length(n), BYTE_ARRAY],
    }
    return {"encoding": [string_array], "data": i32(0, n)}


ITEMS = (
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


def category(name: str, rows: int, columns: dict) -> dict:
    return {
        "name": name,
        "rowCount": rows,
        "columns": [{"name": item, "data": d, "mask": None} for item, d in columns.items()],
    }


def atom_site(
    rows: int, encoder: str = "smoke_limits", categories: tuple = (), **columns: dict
) -> bytes:
    """A BinaryCIF `_atom_site` of `rows` rows, about a kilobyte: every item is the
    integer 1 on every row, but for the `columns` given. `categories` follow it."""
    data = {**{name: repeated_int(1, rows) for name in ITEMS}, **columns}
    return pack(
        {
            "version": "0.3.0",
            "encoder": encoder,
            "dataBlocks": [
                {"header": "x", "categories": [category("_atom_site", rows, data), *categories]}
            ],
        }
    )


def refused(call, cause: str, error=ValueError) -> None:
    try:
        call()
    except error as e:
        assert cause in str(e), e
    else:
        raise AssertionError(f"expected {error.__name__}: {cause}")


# ── max_decoded_bytes: the strings a column dict copies, and the category reader ──
# A `label_atom_id` that is one 1 MiB string shared by 520 rows: about 1 MB of input,
# 520 MiB once copied per row.
ROWS = 520
data = atom_site(ROWS, label_atom_id=repeated_string("x" * (1 << 20), ROWS))
refused(lambda: fp.parse_atom_array(data), "decoded size too large")
refused(lambda: fp.parse_atom_array(data), f"the {512 << 20}-byte budget (max_decoded_bytes)")
cols = fp.parse_atom_array(data, max_decoded_bytes=1 << 30)
assert cols["n"] == ROWS and len(cols["atom_name"][ROWS - 1]) == 1 << 20
# The rows name one entry of the file's dictionary and are one Python string: 520
# references to a megabyte, not 520 megabytes. The budget still counts every row.
assert len({id(name) for name in cols["atom_name"]}) == 1
del cols
# The category reader's budget grows with the input past 8 MiB of it. This input is
# under that, so the floor holds: its 520 MiB of stringified cells are refused.
refused(lambda: fp.bcif_categories(data), "per-file budget (max_decoded_bytes)")
cells = fp.bcif_categories(data, max_decoded_bytes=1 << 30)["atom_site"]["columns"]
assert len(cells["label_atom_id"]["values"][ROWS - 1]) == 1 << 20
assert len({id(cell) for cell in cells["label_atom_id"]["values"]}) == 1
assert cells["id"]["values"] == ["1"] * ROWS
del cells
print(f"smoke_limits: {len(data)} input bytes refused before the copy, read at 1 GiB")

three = atom_site(3)
assert fp.parse_atom_array(three)["n"] == 3
assert fp.parse_atom_array(three, max_decoded_bytes=None)["n"] == 3
refused(
    lambda: fp.parse_atom_array(three, max_decoded_bytes=5),
    "the 5-byte budget (max_decoded_bytes)",
)
# The rows' bytes are read at the budget and refused one byte under it.
strings = sum(len(s) for v in fp.parse_atom_array(three).values() if isinstance(v, list) for s in v)
assert fp.parse_atom_array(three, max_decoded_bytes=strings)["n"] == 3
refused(
    lambda: fp.parse_atom_array(three, max_decoded_bytes=strings - 1),
    f"{strings} bytes of strings exceed the {strings - 1}-byte budget (max_decoded_bytes)",
)
# The reader's own budget is the floor or the input's length times the bytes one input
# byte may cost, whichever is more.
refused(
    lambda: fp.parse_atom_array(three, max_decoded_bytes=100, max_decoded_bytes_per_input_byte=0),
    "over the 100-byte decode budget (max_decoded_bytes)",
)
hundred = atom_site(100)
budget = {"max_decoded_bytes": 0, "max_decoded_bytes_per_input_byte": 1}
refused(
    lambda: fp.reencode_bcif(hundred, **budget),
    f"over the {len(hundred)}-byte decode budget (max_decoded_bytes_per_input_byte per input",
)
# A stringified cell is charged as it is made, 26 bytes for a "1": the first column
# stops at the cell that passes the budget.
assert 2500 <= len(hundred) < 2600, len(hundred)
refused(
    lambda: fp.bcif_categories(hundred, **budget),
    f"{26 * (len(hundred) // 26 + 1)} bytes across all categories exceeds the {len(hundred)}-byte "
    "per-file budget (max_decoded_bytes_per_input_byte per input byte)",
)
budget["max_decoded_bytes_per_input_byte"] = 8
assert fp.parse_atom_array(fp.reencode_bcif(hundred, **budget))["n"] == 100
assert fp.bcif_categories(three)["atom_site"]["row_count"] == 3
refused(
    lambda: fp.bcif_categories(three, max_decoded_bytes=100, max_decoded_bytes_per_input_byte=0),
    "exceeds the 100-byte per-file budget (max_decoded_bytes)",
)

# A float prints to as many as some 330 bytes whatever its row cost the file: 1e300 is
# 301 digits. The category reader stops at the cell that passes the budget, the fourth
# of ten here, after the twelve integer columns' 3120 bytes.
floats = atom_site(10, B_iso_or_equiv=float64(*[1e300] * 10))
refused(
    lambda: fp.bcif_categories(floats, max_decoded_bytes=4120, max_decoded_bytes_per_input_byte=0),
    f"{3120 + 4 * 326} bytes across all categories exceeds the 4120-byte per-file budget",
)
cats = fp.bcif_categories(floats, max_decoded_bytes=6380, max_decoded_bytes_per_input_byte=0)
assert len(cats["atom_site"]["columns"]["B_iso_or_equiv"]["values"][9]) == 301
assert len({id(cell) for cell in cats["atom_site"]["columns"]["B_iso_or_equiv"]["values"]}) == 1

# The atom37 projections return a name per residue: a `label_comp_id` that is one 1 MiB
# string on 520 residues is 520 MiB of names.
ROWS = 520
data = atom_site(
    ROWS, label_comp_id=repeated_string("x" * (1 << 20), ROWS), label_seq_id=counting(ROWS)
)
for project in (fp.atom37, fp.na_atom37, fp.unified_atom37):
    refused(
        lambda project=project: project(data),
        f"{ROWS << 20} bytes of strings exceed the {512 << 20}-byte budget (max_decoded_bytes)",
    )
names = fp.atom37(data, max_decoded_bytes=1 << 30)["res_names"]
assert len(names) == ROWS and len(names[ROWS - 1]) == 1 << 20
assert len({id(name) for name in names}) == 1
del names
small = atom_site(3, label_comp_id=repeated_string("ALA", 3), label_seq_id=counting(3))
assert fp.atom37(small, max_decoded_bytes=9)["res_names"] == ["ALA"] * 3
refused(
    lambda: fp.atom37(small, max_decoded_bytes=8),
    "9 bytes of strings exceed the 8-byte budget (max_decoded_bytes)",
)

# Each model holds its own copy of the strings its rows use, in the Rust model readers
# (their tests pin that refusal). The column dict holds every row and copies no model: a
# 1 MiB `label_asym_id` on 600 one-atom models is 600 MiB of row strings, over the budget.
ROWS = 600
data = atom_site(
    ROWS,
    label_asym_id=repeated_string("x" * (1 << 20), ROWS),
    pdbx_PDB_model_num=counting(ROWS),
)
refused(
    lambda: fp.parse_atom_array(data),
    f"bytes of strings exceed the {512 << 20}-byte budget (max_decoded_bytes)",
)
print("smoke_limits: float cells, atom37 names and per-model strings charged before they are made")

# ── max_rows_per_input_byte ──
ROWS = 200_000
dense = atom_site(ROWS)
assert 64 * len(dense) < ROWS < 100 * len(dense), len(dense)
for read in (fp.parse_atom_array, fp.reencode_bcif, fp.bcif_categories, fp.atom37):
    refused(lambda read=read: read(dense), "over max_rows_per_input_byte (64 rows per byte)")
assert fp.atom37(dense, max_rows_per_input_byte=100)["n_res"] == 1
assert len(fp.reencode_bcif(dense, max_rows_per_input_byte=100)) > ROWS
refused(
    lambda: fp.reencode_bcif(three, max_rows_per_input_byte=0),
    "over max_rows_per_input_byte (0 rows per byte)",
)
print(f"smoke_limits: {ROWS} rows in {len(dense)} bytes refused, read at 100 rows a byte")

# ── max_residues ──
# The atom37 projections return at most 2^19 rows: 2^19 + 1 one-atom residues, their
# label_seq_id 1, 2, 3, ..., raise ValueError from each.
ROWS = (1 << 19) + 1
# The reader allows 64 rows per input byte, so the file is padded.
data = atom_site(ROWS, encoder="x" * (ROWS // 64 + 1), label_seq_id=counting(ROWS))
for project in (fp.atom37, fp.na_atom37, fp.unified_atom37):
    refused(
        lambda project=project: project(data),
        "reached 524289 residues, over max_residues (524288); not counted further",
    )
    residues = atom_site(3, label_seq_id=counting(3))
    assert project(residues)["n_res"] == 3
    assert project(residues, max_residues=3)["n_res"] == 3
    refused(
        lambda project=project, residues=residues: project(residues, max_residues=2),
        "reached 3 residues, over max_residues (2); not counted further",
    )
assert fp.atom37(data, max_residues=ROWS)["n_res"] == ROWS
print(f"smoke_limits: {ROWS} residues refused by the three atom37 projections, read once raised")

# ── max_models, in the three formats ──
# The column dicts group nothing, so they take no max_models; every reader that groups
# rows into models does.
MODELS = 10_000


def bcif_models(n: int) -> bytes:
    return atom_site(n, pdbx_PDB_model_num=counting(n))


def mmcif_models(n: int, block: str = "x", extra: str = "") -> bytes:
    items = (*ITEMS, "pdbx_PDB_model_num")
    head = f"data_{block}\n{extra}loop_\n" + "".join(f"_atom_site.{item}\n" for item in items)
    rows = "".join(f"1 C CA . ALA A 1 1 A 0.0 0.0 0.0 {i}\n" for i in range(1, n + 1))
    return (head + rows).encode()


def pdb_models(n: int) -> bytes:
    atom = "ATOM      1  CA  ALA A   1       0.000   0.000   0.000  1.00  0.00           C\n"
    return "".join(f"MODEL {i}\n{atom}ENDMDL\n" for i in range(1, n + 1)).encode()


for parse, models in (
    (fp.parse_atom_array, bcif_models),
    (fp.parse_mmcif, mmcif_models),
    (fp.parse_pdb, pdb_models),
):
    cols = parse(models(MODELS + 1))
    assert cols["model_num"].tolist() == list(range(1, MODELS + 2)), parse.__name__
    refused(lambda cols=cols: fp.split_models(cols), f"{MODELS + 1} models, over max_models")
    assert len(fp.split_models(cols, max_models=MODELS + 1)) == MODELS + 1
    small = parse(models(3))
    assert small["n"] == 3
    assert len(fp.split_models(small, max_models=3)) == 3
    refused(
        lambda small=small: fp.split_models(small, max_models=2), "3 models, over max_models (2)"
    )
    refused(
        lambda small=small: fp.to_biotite_stack(small, max_models=2),
        "3 models, over max_models (2)",
    )
    refused(
        lambda parse=parse, models=models: parse(models(3), max_decoded_bytes=5),
        "the 5-byte budget (max_decoded_bytes)",
    )
refused(lambda: fp.split_models(small, max_models=-1), "negative int", OverflowError)
refused(lambda: fp.split_models(small, max_models="2"), "'str' object", TypeError)
print(f"smoke_limits: {MODELS + 1} models read raw in three formats, grouped under max_models")

# ── max_line_len, max_name_len, max_code_len (mmCIF text) ──
text = mmcif_models(3)
long_line = mmcif_models(3, extra="#" + "x" * (1 << 20) + "\n")
long_name = mmcif_models(3, extra="_c." + "n" * 200 + " v\n")
long_code = mmcif_models(3, block="c" * 200)
for parse, rows in (
    (fp.parse_mmcif, lambda cols: cols["n"]),
    (fp.mmcif_categories, lambda cats: cats["atom_site"]["row_count"]),
):
    for over, keyword, default, raised in (
        (long_line, "max_line_len", f"{1 << 20} bytes", 2 << 20),
        (long_name, "max_name_len", "128", 203),
        (long_code, "max_code_len", "128", 200),
    ):
        refused(
            lambda parse=parse, over=over: parse(over),
            f"{keyword} ({default})",
        )
        assert rows(parse(over, **{keyword: raised})) == 3
    refused(lambda parse=parse: parse(text, max_line_len=10), "max_line_len (10 bytes)")
    refused(lambda parse=parse: parse(text, max_name_len=5), "over max_name_len (5)")
    refused(lambda parse=parse: parse(text, max_code_len=0), "over max_code_len (0)")
print("smoke_limits: mmCIF line, name and code limits raised and lowered")

# ── a keyword a reader does not have, and a value that is no limit ──
unknown = (
    (lambda: fp.parse_atom_array(three, max_line_len=1), "max_line_len"),
    (lambda: fp.parse_assembly(three, max_residues=1), "max_residues"),
    (lambda: fp.parse_mmcif(text, max_rows_per_input_byte=1), "max_rows_per_input_byte"),
    (lambda: fp.parse_pdb(b"", max_code_len=1), "max_code_len"),
    (lambda: fp.reencode_bcif(three, max_models=1), "max_models"),
    (lambda: fp.mmcif_categories(text, max_models=1), "max_models"),
    (lambda: fp.bcif_categories(three, max_models=1), "max_models"),
    (lambda: fp.atom37(three, max_models=1), "max_models"),
    (lambda: fp.parse_atom_array(three, max_models=1), "max_models"),
    (lambda: fp.parse_mmcif(text, max_models=1), "max_models"),
    (lambda: fp.parse_pdb(b"", max_models=1), "max_models"),
    (lambda: fp.na_atom37(three, limit=1), "limit"),
    (lambda: fp.unified_atom37(three, max_atoms=1), "max_atoms"),
    (lambda: fp.parse_atom_array(three, max_oper_sequences=1), "max_oper_sequences"),
    (lambda: fp.parse_mmcif(text, max_atoms=1), "max_atoms"),
    (lambda: fp.parse_pdb(b"", max_rows_per_input_byte=1), "max_rows_per_input_byte"),
    (lambda: fp.mmcif_categories(text, max_decoded_bytes=1), "max_decoded_bytes"),
)
for call, keyword in unknown:
    refused(call, f"got an unexpected keyword argument '{keyword}'; its limits are ", TypeError)
# The refusal lists the keywords the function does take.
decode = "max_decoded_bytes, max_decoded_bytes_per_input_byte, max_rows_per_input_byte"
text_limits = "max_line_len, max_name_len, max_code_len"
for call, limits in (
    (lambda: fp.reencode_bcif(three, x=1), decode),
    (lambda: fp.bcif_categories(three, x=1), decode),
    (lambda: fp.parse_atom_array(three, x=1), decode),
    (lambda: fp.parse_assembly(three, x=1), f"{decode}, max_models, max_oper_sequences"),
    (lambda: fp.mmcif_categories(text, x=1), text_limits),
    (lambda: fp.parse_mmcif(text, x=1), f"{text_limits}, max_decoded_bytes"),
    (lambda: fp.parse_pdb(b"", x=1), "max_decoded_bytes"),
    (lambda: fp.atom37(three, x=1), f"max_residues, {decode}"),
):
    try:
        call()
    except TypeError as e:
        assert str(e).endswith(f"'x'; its limits are {limits}"), e
    else:
        raise AssertionError(f"expected TypeError listing {limits}")

# ── the read_* functions pass their keywords on ──
with tempfile.TemporaryDirectory() as tmp:
    paths = {}
    for name, content in (
        ("three.bcif", bcif_models(3)),
        ("three.cif", mmcif_models(3)),
        ("three.pdb", pdb_models(3)),
    ):
        paths[name] = os.path.join(tmp, name)
        with open(paths[name], "wb") as handle:
            handle.write(content)
    readers = (
        (fp.read_bcif_columns, fp.read_bcif, fp.read_bcif_stack, "three.bcif"),
        (fp.read_mmcif_columns, fp.read_mmcif, fp.read_mmcif_stack, "three.cif"),
        (fp.read_pdb_columns, fp.read_pdb, fp.read_pdb_stack, "three.pdb"),
    )
    for columns, array, stack, name in readers:
        path = paths[name]
        assert columns(path)["n"] == 3
        refused(
            lambda columns=columns, path=path: columns(path, max_models=3),
            "unexpected keyword argument 'max_models'",
            TypeError,
        )
        assert stack(path, max_models=3).stack_depth() == 3
        assert array(path, model=3, max_models=3).array_length() == 1
        for read in (array, stack, fp.read_structure):
            refused(lambda read=read, path=path: read(path, max_models=2), "over max_models (2)")
        refused(
            lambda array=array, path=path: array(path, model_num=1, max_models=2),
            "over max_models (2)",
        )
    refused(lambda: fp.read_bcif_assembly(paths["three.bcif"], max_models=0), "over max_models (0)")
    for read in (fp.read_bcif_block, fp.read_bcif_biotite_block):
        refused(
            lambda read=read: read(paths["three.bcif"], max_rows_per_input_byte=0),
            "over max_rows_per_input_byte (0 rows per byte)",
        )
    for read in (fp.read_cif_block, fp.read_mmcif_biotite_block):
        refused(lambda read=read: read(paths["three.cif"], max_name_len=5), "over max_name_len (5)")
print("smoke_limits: unknown keywords refused; read_* functions pass limits on")

# ── the biotite conversions: one long string widens its column ──
# A numpy `<U` array holds every row as wide as its longest string, 4 bytes a
# character. Each conversion charges its arrays before it makes any: they may hold
# max_decoded_bytes, or 64 bytes per character of their strings where that is more.


def first_long(text: str, n: int) -> dict:
    """`text` on the first row and `N` on the other `n - 1`."""
    string_array = {
        "kind": "StringArray",
        "stringData": text + "N",
        "offsets": i32(0, len(text), len(text) + 1),
        "offsetEncoding": [BYTE_ARRAY],
        "dataEncoding": [run_length(n), BYTE_ARRAY],
    }
    return {"encoding": [string_array], "data": i32(0, 1, 1, n - 1)}


def runs(*pairs: int) -> dict:
    """Integers by run: value, count, value, count, ..."""
    return {"encoding": [run_length(sum(pairs[1::2])), BYTE_ARRAY], "data": i32(*pairs)}


def strings(*values: str) -> dict:
    """One row for each of `values`."""
    offsets = [0]
    for value in values:
        offsets.append(offsets[-1] + len(value))
    string_array = {
        "kind": "StringArray",
        "stringData": "".join(values),
        "offsets": i32(*offsets),
        "offsetEncoding": [BYTE_ARRAY],
        "dataEncoding": [BYTE_ARRAY],
    }
    return {"encoding": [string_array], "data": i32(*range(len(values)))}


def assembly(expression: str = "1", operators: int = 1) -> tuple:
    """Assembly 1 of chain 1 by `expression`, over `operators` identity operators."""
    k = operators
    matrix = {
        f"matrix[{i}][{j}]": float64(*[float(i == j)] * k) for i in (1, 2, 3) for j in (1, 2, 3)
    }
    vector = {f"vector[{i}]": float64(*[0.0] * k) for i in (1, 2, 3)}
    return (
        category(
            "_pdbx_struct_assembly_gen",
            1,
            {
                "assembly_id": strings("1"),
                "oper_expression": strings(expression),
                "asym_id_list": strings("1"),
            },
        ),
        category(
            "_pdbx_struct_oper_list",
            k,
            {"id": strings(*map(str, range(1, k + 1))), **matrix, **vector},
        ),
    )


def bcif_wide(rows: int, text: str, categories: tuple = assembly()) -> bytes:
    return atom_site(rows, categories=categories, label_atom_id=first_long(text, rows))


def mmcif_wide(rows: int, text: str, others: str = "N") -> bytes:
    head = "data_x\nloop_\n" + "".join(f"_atom_site.{item}\n" for item in ITEMS)
    body = "".join(
        f"1 C {text if i == 0 else others} . ALA A 1 1 A 0.0 0.0 0.0\n" for i in range(rows)
    )
    return (head + body).encode()


def wide_bytes(arrays) -> int:
    """The bytes of the `<U` arrays among `arrays`."""
    return sum(a.nbytes for a in arrays if a.dtype.kind == "U")


def atom_strings(arr) -> int:
    return wide_bytes(arr.get_annotation(name) for name in arr.get_annotation_categories())


def block_strings(block) -> int:
    return wide_bytes(block[c][k].data.array for c in block for k in block[c])


def shim_strings(block) -> int:
    return wide_bytes(block[c][k].as_array() for c in block for k in block[c])


def write(tmp: str, name: str, content: bytes) -> str:
    path = os.path.join(tmp, name)
    with open(path, "wb") as handle:
        handle.write(content)
    return path


BIG = 1 << 40
with tempfile.TemporaryDirectory() as tmp:
    # At the defaults: 1,400 characters on one row of 100,000 make a 560 MB atom_name,
    # from 2.6 kB of BinaryCIF and 3.6 MB of mmCIF. Refused before any array is made.
    ROWS, LONG = 100_000, 1400
    bcif = write(tmp, "wide.bcif", bcif_wide(ROWS, "C" * LONG))
    cif = write(tmp, "wide.cif", mmcif_wide(ROWS, "C" * LONG))
    over = f"over the {512 << 20}-byte budget (max_decoded_bytes)"
    atoms = f"{over}: atom_name is {ROWS} rows as wide as its {LONG}-character string"
    for call in (
        lambda: fp.to_biotite(fp.read_bcif_columns(bcif)),
        lambda: fp.read_bcif(bcif),
        lambda: fp.read_bcif_stack(bcif),
        lambda: fp.read_bcif_assembly(bcif),
        lambda: fp.to_biotite(fp.read_mmcif_columns(cif)),
        lambda: fp.read_mmcif(cif),
        lambda: fp.read_mmcif_stack(cif),
        lambda: fp.read_structure(cif),
    ):
        refused(call, atoms)
    block = f"{over}: atom_site.label_atom_id is {ROWS} rows as wide"
    with open(bcif, "rb") as handle:
        bcif_bytes = handle.read()
    for call in (
        lambda: fp.to_biotite_block(fp.bcif_categories(bcif_bytes)),
        lambda: fp.read_bcif_biotite_block(bcif),
        lambda: fp.read_mmcif_biotite_block(cif),
        lambda: fp.read_bcif_block(bcif),
        lambda: fp.read_cif_block(cif),
    ):
        refused(call, block)
    print(f"smoke_limits: a {LONG}-character string on {ROWS} rows refused by every conversion")

    # Each conversion is read at the bytes its arrays hold and refused one byte under.
    ROWS, LONG = 1000, 1000
    bcif = write(tmp, "small.bcif", bcif_wide(ROWS, "C" * LONG))
    cif = write(tmp, "small.cif", mmcif_wide(ROWS, "C" * LONG))
    for read, path, size_of in (
        (fp.read_bcif, bcif, atom_strings),
        (fp.read_bcif_assembly, bcif, atom_strings),
        (fp.read_mmcif, cif, atom_strings),
        (fp.read_structure, cif, atom_strings),
        (fp.read_bcif_biotite_block, bcif, block_strings),
        (fp.read_mmcif_biotite_block, cif, block_strings),
        (fp.read_bcif_block, bcif, shim_strings),
        (fp.read_cif_block, cif, shim_strings),
    ):
        size = size_of(read(path, max_decoded_bytes=BIG))
        assert size > ROWS * LONG * 4, (read.__name__, size)
        assert size_of(read(path, max_decoded_bytes=size)) == size, read.__name__
        refused(
            lambda read=read, path=path, size=size: read(path, max_decoded_bytes=size - 1),
            f"fixed-width string arrays of ~{size} bytes, over the {size - 1}-byte budget",
        )
    arr = fp.read_bcif(bcif)
    assert arr.atom_name.dtype == f"<U{LONG}" and arr.atom_name.nbytes == ROWS * LONG * 4
    del arr
    # The stack holds every model at once: two models, each under the budget alone. Both
    # hold the same atoms (a stack refuses other models): the long name on each first row.
    long_name = first_long("C" * LONG, ROWS)
    long_name["data"] = i32(0, 1, 1, ROWS // 2 - 1, 0, 1, 1, ROWS // 2 - 1)
    two = fp.parse_atom_array(
        atom_site(
            ROWS,
            label_atom_id=long_name,
            pdbx_PDB_model_num=runs(1, ROWS // 2, 2, ROWS // 2),
        )
    )
    # The strings of both models in one array, which to_biotite refuses to build.
    size = atom_strings(fp._atom_array(two))
    for _, model in fp.split_models(two):
        assert fp.to_biotite(model, max_decoded_bytes=size - 1).array_length() == ROWS // 2
    refused(lambda: fp.to_biotite_stack(two, max_decoded_bytes=size - 1), f"of ~{size} bytes")
    assert fp.to_biotite_stack(two, max_decoded_bytes=size).stack_depth() == 2
    for read, path in ((fp.read_bcif_stack, bcif), (fp.read_mmcif_stack, cif)):
        size = atom_strings(read(path, max_decoded_bytes=BIG))
        refused(
            lambda read=read, path=path, size=size: read(path, max_decoded_bytes=size - 1),
            f"~{size}",
        )
        assert atom_strings(read(path, max_decoded_bytes=size)) == size

    # A read's budget grows with its file where that is more than max_decoded_bytes:
    # max_decoded_bytes_per_input_byte per input byte, or 64 where the reader has no
    # such keyword. 20 kB is over the rows' string bytes the reader charges itself.
    length = os.path.getsize(bcif)
    for read, size_of in (
        (fp.read_bcif, atom_strings),
        (fp.read_bcif_stack, atom_strings),
        (fp.read_bcif_assembly, atom_strings),
        (fp.read_bcif_biotite_block, block_strings),
        (fp.read_bcif_block, shim_strings),
    ):
        size = size_of(read(bcif, max_decoded_bytes=BIG))
        per = (size - 1) // length
        refused(
            lambda read=read, per=per: read(
                bcif, max_decoded_bytes=20_000, max_decoded_bytes_per_input_byte=per
            ),
            f"over the {per * length}-byte budget (max_decoded_bytes_per_input_byte per input",
        )
        limits = {"max_decoded_bytes": 20_000, "max_decoded_bytes_per_input_byte": per + 1}
        assert size_of(read(bcif, **limits)) == size, read.__name__
    # The text readers take no such keyword: theirs is 64.
    length = os.path.getsize(cif)
    for read in (
        fp.read_mmcif,
        fp.read_mmcif_stack,
        fp.read_mmcif_biotite_block,
        fp.read_cif_block,
    ):
        refused(
            lambda read=read: read(cif, max_decoded_bytes=40_000),
            f"over the {64 * length}-byte budget (64 bytes per input byte)",
        )
    # Every row long: the arrays are 4 bytes a character, under 64 per byte of the file.
    uniform = write(tmp, "uniform.cif", mmcif_wide(ROWS, "C" * LONG, others="C" * LONG))
    half = ROWS * LONG * 2
    assert fp.read_mmcif(uniform, max_decoded_bytes=half).atom_name.nbytes == ROWS * LONG * 4
    refused(
        lambda: fp.to_biotite(fp.read_mmcif_columns(uniform), max_decoded_bytes=half),
        f"over the {half}-byte budget (max_decoded_bytes)",
    )
    # An assembly grows with its copies, not its file: its arrays may also hold 16 bytes
    # per character of its strings. 2^10 copies of ten atoms by two operators:
    copies = assembly("(1,2)" * 10, operators=2)
    many = write(
        tmp, "many.bcif", atom_site(10, categories=copies, label_atom_id=strings(*["C" * 100] * 10))
    )
    arr = fp.read_bcif_assembly(many, max_decoded_bytes=2_000_000)
    assert arr.array_length() == 10 << 10 and atom_strings(arr) > 2_000_000 * 2
    # The file numbers no model: the assembly's model number 1 is assumed.
    assert arr.number_assumed.all() and set(arr.pdbx_PDB_model_num.tolist()) == {1}
    del arr
    numbered = atom_site(10, categories=copies, pdbx_PDB_model_num=repeated_int(4, 10))
    expanded = fp.parse_assembly(numbered)
    assert expanded["number_assumed"] is False and set(expanded["model_num"].tolist()) == {4}
    del expanded
    # ... while one long string copied is refused by that same budget.
    two_copies = write(tmp, "two.bcif", bcif_wide(ROWS, "C" * LONG, assembly("(1,2)", 2)))
    with open(two_copies, "rb") as handle:
        expanded = fp.parse_assembly(handle.read())
    names = ("chain_id", "res_name", "atom_name", "element", "label_entity_id")
    names += ("auth_seq_id", "atom_id", "ins_code", "alt_id", "auth_asym_id")
    characters = sum(len(s) for name in names for s in expanded[name])
    del expanded
    refused(
        lambda: fp.read_bcif_assembly(
            two_copies, max_decoded_bytes=300_000, max_decoded_bytes_per_input_byte=1
        ),
        f"over the {16 * characters}-byte budget (16 bytes per character of an assembly's "
        "strings): atom_name is 2000 rows",
    )
    # A limit is a non-negative int, as the readers take it.
    columns = fp.read_bcif_columns(bcif)
    refused(lambda: fp.to_biotite(columns, max_decoded_bytes=-1), "a negative int", OverflowError)
    refused(lambda: fp.to_biotite(columns, max_decoded_bytes=1.5), "'float' object", TypeError)
    refused(lambda: fp.read_cif_block(cif, max_decoded_bytes="5"), "'str' object", TypeError)
print("smoke_limits: each conversion read at its arrays' bytes, refused one byte under")
