# SPDX-License-Identifier: BSD-3-Clause
"""foldParse Python binding.

The drop-in entry point is `read_bcif(path) -> biotite.structure.AtomArray` (see
`INTEGRATION.md` for the full contract). The compiled Rust core
(`foldparse._core`) decodes BinaryCIF into the full AtomWorks column surface
(`parse_atom_array`) and the AF2 atom37 tensor (`atom37`); this package adds
`to_biotite`, the pure-Python biotite `AtomArray` reconstruction the AtomWorks contract
(§7.2) expects, carrying `.coord` as float32 (biotite contract) plus a `coord_f64`
annotation with the bit-exact coordinates.
"""

import functools
import operator
from collections.abc import Mapping as _Mapping

from foldparse import _core
from foldparse._core import (
    _MAX_DECODED_BYTES,
    _MAX_DECODED_BYTES_PER_INPUT_BYTE,
    _MAX_MODELS,
    MSA_ALPHABET,
    PROTEIN_ALPHABET,
    bcif_categories,
    mmcif_categories,
    parse_a3m,
    parse_fasta,
    parse_stockholm,
    reencode_bcif,
    write_mmcif,
    write_pdb,
)


def _array(packed):
    """The numpy array over a column the core returns as ``(dtype, shape, bytearray)``.

    The array shares the bytearray's memory: writable, and no copy.
    """
    import numpy as np

    dtype, shape, buffer = packed
    if not buffer:
        return np.zeros(shape, dtype=dtype)
    return np.frombuffer(buffer, dtype=dtype).reshape(shape)


def _arrays(core_function):
    """``core_function`` with each column it returns made a numpy array (`_array`)."""

    @functools.wraps(core_function)
    def wrapper(*args, **kwargs):
        result = core_function(*args, **kwargs)
        if isinstance(result, dict):
            return {k: _array(v) if isinstance(v, tuple) else v for k, v in result.items()}
        return _array(result)

    return wrapper


parse_atom_array = _arrays(_core.parse_atom_array)
parse_mmcif = _arrays(_core.parse_mmcif)
parse_pdb = _arrays(_core.parse_pdb)
atom37 = _arrays(_core.atom37)
na_atom37 = _arrays(_core.na_atom37)
unified_atom37 = _arrays(_core.unified_atom37)
encode_sequence = _arrays(_core.encode_sequence)
encode_msa = _arrays(_core.encode_msa)
_altloc_rows = _arrays(_core._altloc_rows)

__all__ = [  # grouped by purpose, not sorted  # noqa: RUF022
    "read_bcif",
    "read_bcif_columns",
    "read_bcif_assembly",
    "read_bcif_stack",
    "read_mmcif",
    "read_mmcif_columns",
    "read_mmcif_stack",
    "read_pdb",
    "read_pdb_columns",
    "read_pdb_stack",
    "read_structure",
    "split_models",
    "to_biotite_stack",
    "parse_assembly",
    "parse_mmcif",
    "parse_pdb",
    "write_mmcif",
    "write_pdb",
    "reencode_bcif",
    "from_biotite",
    # CIF block-category access (biotite CIFBlock-equivalent)
    "mmcif_categories",
    "bcif_categories",
    "read_cif_block",
    "read_bcif_block",
    "CifBlock",
    "CifCategory",
    "CifColumn",
    # Strategy-A drop-in: a real biotite CIFBlock for get_structure
    "to_biotite_block",
    "read_bcif_biotite_block",
    "read_mmcif_biotite_block",
    "atom37",
    "na_atom37",
    "unified_atom37",
    "parse_atom_array",
    "to_biotite",
    "bit_exact_coords",
    "has_bit_exact_coords",
    # sequence + MSA reader
    "parse_fasta",
    "parse_a3m",
    "parse_stockholm",
    "encode_sequence",
    "encode_msa",
    "PROTEIN_ALPHABET",
    "MSA_ALPHABET",
]

# The string columns of a parse_atom_array dict that to_biotite makes numpy arrays of.
_ATOM_STRINGS = (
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

# Bytes an assembly's fixed-width arrays may hold per character of its strings, where
# that is more than the read's budget: an assembly grows with its copies, not its file.
_ASSEMBLY_BYTES_PER_CHAR = 16

# The values of the readers' ``altloc`` keyword.
_ALTLOCS = ("all", "first", "occupancy")

# The columns that say which atom a row is: every model of a stack must hold the same,
# row for row, since an AtomArrayStack keeps one set of them.
_IDENTITY = (
    "chain_id",
    "res_id",
    "res_id_present",
    "ins_code",
    "res_name",
    "atom_name",
    "alt_id",
    "element",
    "hetero",
    "label_entity_id",
    "auth_asym_id",
    "auth_seq_id",
)


def _check_altloc(altloc):
    """``ValueError`` unless ``altloc`` is one of :data:`_ALTLOCS`."""
    if not isinstance(altloc, str) or altloc not in _ALTLOCS:
        raise ValueError(f"altloc must be 'all', 'first' or 'occupancy', not {altloc!r}")


# The most numbers a model message lists before it says how many are left.
_SHOWN_NUMBERS = 10

# What a refusal of a column dict's models says reads the dict anyway.
_DICT_RAW = "the dict itself holds every row as read, with its model_num"


def _selectors(model, model_num):
    """``(model, model_num)`` checked: at most one given, each an ``int`` (not a
    ``bool``), and ``model`` not 0. ``TypeError`` for both, a ``bool`` or a non-integer;
    ``ValueError`` for ``model=0``."""
    if model is not None and model_num is not None:
        raise TypeError("give model=k (a position) or model_num=n (a number), not both")
    checked = []
    for name, value in (("model", model), ("model_num", model_num)):
        if isinstance(value, bool):
            raise TypeError(f"{name} must be an int, not bool")
        checked.append(None if value is None else operator.index(value))
    if checked[0] == 0:
        raise ValueError("model=0 names no model: positions count from 1, or from -1 for the last")
    return tuple(checked)


def _numbers_shown(numbers):
    """Model numbers as a message lists them, the Rust readers' way: consecutive numbers
    as ``first..last``, at most ten items, then how many numbers are left."""
    items = []
    i = 0
    while i < len(numbers):
        if len(items) == _SHOWN_NUMBERS:
            items.append(f"and {len(numbers) - i} more")
            break
        j = i
        while j + 1 < len(numbers) and numbers[j + 1] == numbers[j] + 1:
            j += 1
        items.append(str(numbers[i]) if i == j else f"{numbers[i]}..{numbers[j]}")
        i = j + 1
    return ", ".join(items)


def _selector_shown(model, model_num):
    """A selector as a message names it, the Rust readers' way."""
    if model_num is not None:
        return f"numbered {model_num}"
    if model is not None and model < 0:
        return f"at position {-model} from the last"
    if model is not None:
        return f"at position {model}"
    return "the only model"


# The keys of a column dict that are the file's, not one value per row: a slice or a
# subset of the rows does not cut them.
_PER_DICT = ("n", "number_assumed", "model_spans")


def _spans(columns):
    """A PDB dict's ``model_spans`` as an ``int64`` array of ``(serial, atoms)`` rows, or
    ``None`` where it has none (no key, or a file with no ``MODEL`` record). Spans of
    another shape, not of integers, with a serial outside ``int32`` or a negative count,
    or not holding the dict's rows raise ``ValueError``."""
    import numpy as np

    if "model_spans" not in columns:
        return None
    spans = np.asarray(columns["model_spans"])
    if spans.shape in ((0,), (0, 2)):
        return None
    if spans.ndim != 2 or spans.shape[1] != 2 or spans.dtype.kind not in "iu":
        raise ValueError(
            f"model_spans is a {spans.dtype} array of shape {spans.shape}, not "
            "(serial, atoms) rows of integers"
        )
    if (spans[:, 0] < -(2**31)).any() or (spans[:, 0] > 2**31 - 1).any():
        raise ValueError("model_spans gives a serial outside int32")
    spans = spans.astype(np.int64)
    if (spans[:, 1] < 0).any():
        raise ValueError("model_spans gives a span fewer than 0 atoms")
    # Each count at most the rows, so the sum is exact.
    if (spans[:, 1] > columns["n"]).any():
        raise ValueError(f"model_spans gives a span more atoms than the dict's {columns['n']} rows")
    held = int(spans[:, 1].sum())
    if held != columns["n"]:
        raise ValueError(
            f"model_spans holds {held} atoms and the dict {columns['n']} rows: the rows are "
            "no longer the file's; delete model_spans to split by model_num"
        )
    return spans


def _assumed(columns):
    """Whether a column dict's model number is assumed, by the Rust readers' rule: its
    ``number_assumed``, or with none, for a PDB dict no ``MODEL`` span, and otherwise no
    ``model_num`` or no rows."""
    if "number_assumed" in columns:
        return bool(columns["number_assumed"])
    if "model_spans" in columns:
        return _spans(columns) is None
    return bool("model_num" not in columns or columns["n"] == 0)


def _runs(columns, max_models, raw):
    """The models of a column dict: ``(number, start, stop)`` of each model in file order.
    A PDB dict's models are its ``MODEL`` spans (``model_spans``), an empty one included;
    otherwise each maximal run of rows sharing a ``model_num``, and one model numbered 1
    for a dict with no ``model_num`` or no rows, as the Rust readers number one model.

    In file order, a run whose number an earlier run had raises ``ValueError`` (its rows
    are not one model), and a model past ``max_models`` raises ``ValueError``, whichever
    comes first: the Rust readers' rule. Spans say where each model ends, so a serial
    given twice is not refused there. ``raw`` names what reads the rows anyway. A
    ``model_num`` of another length than the rows, or not of integers, and spans that
    are not the rows' (:func:`_spans`), raise first; one model
    counts against ``max_models`` even when its number is assumed."""
    import numpy as np

    n = columns["n"]
    if "model_num" in columns:
        nums = np.asarray(columns["model_num"])
        if len(nums) != n:
            raise ValueError(f"model_num holds {len(nums)} numbers for {n} rows")
        if n and nums.dtype.kind not in "iu":
            raise ValueError(f"model_num holds {nums.dtype} values, not integers")
    spans = _spans(columns)
    if spans is not None:
        if len(spans) > max_models:
            raise ValueError(
                f"reached {max_models + 1} models, over max_models ({max_models}); not "
                "counted further"
            )
        if "model_num" in columns:
            differ = np.flatnonzero(np.repeat(spans[:, 0], spans[:, 1]) != nums)
            if len(differ):
                raise ValueError(
                    f"model_num {int(nums[differ[0]])} at row {int(differ[0])} is not its "
                    "MODEL span's serial; delete model_spans to split by model_num"
                )
        stops = np.cumsum(spans[:, 1])
        return [
            (int(serial), int(stop - atoms), int(stop))
            for (serial, atoms), stop in zip(spans, stops)
        ]
    if "model_num" not in columns or n == 0:
        if max_models == 0:
            raise ValueError("reached 1 models, over max_models (0); not counted further")
        return [(1, 0, n)]
    # One pass over the rows finds where each run starts; the loop below stops at the
    # first run past the limit, so no model past it is made.
    starts = np.flatnonzero(nums[1:] != nums[:-1]) + 1
    count = len(starts) + 1
    runs = []
    seen = set()
    for i in range(min(count, max_models + 1)):
        start = 0 if i == 0 else int(starts[i - 1])
        stop = int(starts[i]) if i < len(starts) else n
        number = int(nums[start])
        if number in seen:
            raise ValueError(
                f"model {number} comes back at row {start} after another model's rows, so "
                f"its rows are not one model; {raw}"
            )
        if i == max_models:
            raise ValueError(
                f"reached {max_models + 1} models, over max_models ({max_models}); not "
                "counted further"
            )
        seen.add(number)
        runs.append((number, start, stop))
    return runs


def _per_dict(columns, out, spans):
    """``out`` with the per-dict keys of ``columns`` carried over: ``number_assumed`` as
    it is, and ``model_spans`` as ``spans`` where ``columns`` has the key."""
    import numpy as np

    if "number_assumed" in columns:
        out["number_assumed"] = columns["number_assumed"]
    if "model_spans" in columns:
        out["model_spans"] = np.asarray(spans, dtype=np.int64).reshape(-1, 2)
    return out


def _slice_columns(columns, start, stop, number):
    """A new column dict of the rows ``start`` to ``stop``, model ``number``, its arrays
    copies. A PDB dict's slice is that one span."""
    import numpy as np

    out = {"n": stop - start}
    for key, value in columns.items():
        if key in _PER_DICT:
            continue
        out[key] = value[start:stop].copy() if isinstance(value, np.ndarray) else value[start:stop]
    spans = [(number, stop - start)] if np.size(columns.get("model_spans", ())) else []
    return _per_dict(columns, out, spans)


def _one_model(columns, model, model_num, ensemble, raw, max_models=None):
    """The rows of ``columns`` that are one model: with ``model=k``, the k-th in file
    order, counted from 1, and from the last for a negative k; with ``model_num=n``, the
    model numbered n; with neither, the only model, and an ensemble raises ``ValueError``
    ending with ``ensemble``, which names what to use. The selectors are checked
    (:func:`_selectors`); the models are :func:`_runs`'s, ``raw`` as there. A model the
    dict does not hold raises ``ValueError`` listing the numbers it does."""
    model, model_num = _selectors(model, model_num)
    runs = _runs(columns, _size("max_models", max_models, _MAX_MODELS), raw)
    numbers = [number for number, _, _ in runs]
    if model is None and model_num is None:
        if len(runs) > 1:
            raise ValueError(f"{len(runs)} models, an ensemble: {ensemble}")
        return columns
    if model_num is not None:
        index = numbers.index(model_num) if model_num in numbers else None
    else:
        index = model - 1 if model > 0 else len(runs) + model
        index = index if 0 <= index < len(runs) else None
    if index is None:
        raise ValueError(
            f"no model {_selector_shown(model, model_num)}; the file's models, in file "
            f"order: {_numbers_shown(numbers)}"
        )
    if len(runs) == 1:
        return columns
    number, start, stop = runs[index]
    return _slice_columns(columns, start, stop, number)


def _select(columns, altloc, numbered):
    """The rows of one model's ``columns`` that ``altloc`` keeps, ``res_id`` filled
    (:func:`_fill_res_id`, ``numbered`` its) over every row first, as biotite fills before
    it filters. The rows are chosen on the unfilled columns: ``foldparse_model::Altloc``'s
    rule, which ``INTEGRATION.md`` states, reads the null ``res_id``."""
    filled = _fill_res_id(columns, numbered)
    if altloc == "all":
        return filled
    return _subset_columns(filled, _altloc_rows(columns, altloc))


def _numbered(columns):
    """Whether any row of ``columns``, every model of the file they came from, has an
    ``auth_seq_id``. The dicts hold an absent column and a masked value alike, as ``""``."""
    return any(text != "" for text in columns["auth_seq_id"])


def _fill_res_id(columns, numbered):
    """``columns`` with each null ``res_id`` (``res_id_present`` false) given the id
    biotite's ``get_structure(..., use_author_fields=False)`` gives it (1.5 and later):
    residues counted from 1 in each chain, a residue starting where the label chain,
    ``auth_seq_id`` or insertion code changes, and a chain where the label chain changes
    or ``auth_seq_id`` falls. Unless the file is ``numbered`` (:func:`_numbered`), as when
    it has no ``auth_seq_id`` column, the null is biotite's ``-1``. ``res_id_present`` is
    unchanged."""
    import numpy as np

    present = np.asarray(columns["res_id_present"], dtype=bool)
    if present.all():
        return columns
    auth = columns["auth_seq_id"]
    if not numbered:
        fill = np.full(len(present), -1)
    else:
        fill = _continuous_res_ids(columns["chain_id"], auth, columns["ins_code"])
    filled = dict(columns)
    filled["res_id"] = np.where(present, columns["res_id"], fill).astype(np.int32)
    return filled


def _seq_number(text):
    """An ``auth_seq_id`` as biotite compares it: the integer it holds, ``-1`` for none,
    and where it holds no integer the text itself, equal only to itself."""
    if text == "":
        return -1
    try:
        return int(text)
    except ValueError:
        return text


def _continuous_res_ids(chain_id, auth_seq_id, ins_code):
    """biotite's ``create_continuous_res_ids`` over residues found by label chain,
    ``auth_seq_id`` and insertion code (:func:`_fill_res_id`). The arrays hold the rows'
    own strings, so they cost a pointer a row, not a fixed width."""
    import numpy as np

    n = len(chain_id)
    chain = np.array(chain_id, dtype=object)
    ins = np.array(ins_code, dtype=object)
    seq = np.empty(n, dtype=object)
    seq[:] = [_seq_number(text) for text in auth_seq_id]
    whole = np.array([isinstance(s, int) for s in seq], dtype=bool)
    new_chain = chain[1:] != chain[:-1]
    # A falling auth_seq_id starts a chain; text that is not an integer never falls.
    both = np.flatnonzero(whole[1:] & whole[:-1])
    falls = np.zeros(max(n - 1, 0), dtype=bool)
    falls[both] = (seq[1:][both] < seq[:-1][both]).astype(bool)
    residue = np.ones(n, dtype=bool)
    residue[1:] = new_chain | (seq[1:] != seq[:-1]) | (ins[1:] != ins[:-1])
    chain_start = np.ones(n, dtype=bool)
    chain_start[1:] = new_chain | falls
    count = np.cumsum(residue)
    first = count[np.flatnonzero(chain_start)]
    return count - first[np.cumsum(chain_start) - 1] + 1


def _check_same_atoms(models):
    """``ValueError`` unless every ``(num, columns)`` of ``models`` holds the first one's
    atoms, row for row: the same count and the same :data:`_IDENTITY` columns. A model is
    named by its number and position, since MD frames can repeat a number."""
    import numpy as np

    (first_num, first), *rest = models
    for k, (num, sub) in enumerate(rest, start=2):
        if sub["n"] != first["n"]:
            raise ValueError(
                f"model {num} (position {k}) has {sub['n']} atoms and model {first_num} "
                f"(position 1) {first['n']}: "
                "models of differing atom counts cannot form an AtomArrayStack; read one "
                "with model=k (a position) or model_num=n (a number), or each of "
                "split_models"
            )
        for name in _IDENTITY:
            a, b = first[name], sub[name]
            if isinstance(a, np.ndarray) or isinstance(b, np.ndarray):
                differ = np.nonzero(np.asarray(a) != np.asarray(b))[0]
                row = int(differ[0]) if len(differ) else None
            elif a == b:
                row = None
            else:
                row = next(i for i, (x, y) in enumerate(zip(a, b)) if x != y)
            if row is not None:
                raise ValueError(
                    f"model {num} (position {k}) differs from model {first_num} (position 1) "
                    f"at row {row}: {name} "
                    f"{_shown(b[row])}, not {_shown(a[row])}; an AtomArrayStack holds one "
                    "set of atoms, so read one with model=k (a position) or model_num=n "
                    "(a number), or each of split_models"
                )


def _shown(value):
    """``value`` for an error message: a numpy scalar as the Python value it holds, the
    repr cut to 40 characters."""
    text = repr(value.item() if hasattr(value, "item") else value)
    return text if len(text) <= 40 else f"{text[:37]}..."


def _size(name, value, default):
    """A limit keyword's value, as the Rust readers take it: ``None`` is the default,
    anything else a non-negative ``int``."""
    if value is None:
        return default
    value = operator.index(value)
    if value < 0:
        raise OverflowError(f"{name} is {value}, a negative int")
    return value


def _budget(limits, input_len=None, per_byte_keyword=True):
    """``(bytes, limit)``: what the fixed-width arrays of one conversion may hold, and
    the limit that sets it. After a read of ``input_len`` bytes, the read's decode
    budget: ``max_decoded_bytes``, or ``max_decoded_bytes_per_input_byte`` per input
    byte where that is more; a fixed 64 for a reader without that keyword
    (``per_byte_keyword`` false). With no input, ``max_decoded_bytes``."""
    floor = _size("max_decoded_bytes", limits.get("max_decoded_bytes"), _MAX_DECODED_BYTES)
    if input_len is not None:
        per_byte = _MAX_DECODED_BYTES_PER_INPUT_BYTE
        limit = f"{per_byte} bytes per input byte"
        if per_byte_keyword:
            name = "max_decoded_bytes_per_input_byte"
            per_byte = _size(name, limits.get(name), per_byte)
            limit = f"{name} per input byte"
        if per_byte * input_len > floor:
            return per_byte * input_len, limit
    return floor, "max_decoded_bytes"


def _charge_fixed_width(columns, budget, per_char=0):
    """Refuse string columns whose fixed-width numpy arrays would hold more than
    ``budget`` (:func:`_budget`), or ``per_char`` bytes per character of their strings
    where that is more, before any is made. ``columns`` yields ``(name, rows, widest,
    characters)``. A ``<U`` array holds 4 bytes per character of its widest string on
    every row, so one long string costs every row of its column."""
    limit_bytes, limit = budget
    total = characters = 0
    worst = ("", 0, 0, -1)
    for name, rows, widest, chars in columns:
        cost = rows * max(widest, 1) * 4
        total += cost
        characters += chars
        if cost > worst[3]:
            worst = (name, rows, widest, cost)
    if per_char and per_char * characters > limit_bytes:
        limit_bytes = per_char * characters
        limit = f"{per_char} bytes per character of an assembly's strings"
    if total > limit_bytes:
        name, rows, widest, _ = worst
        raise ValueError(
            f"fixed-width string arrays of ~{total} bytes, over the {limit_bytes}-byte "
            f"budget ({limit}): {name} is {rows} rows as wide as its {widest}-character "
            "string"
        )


def _string_column(name, values):
    """``(name, rows, widest, characters)`` of a list of strings."""
    return (name, len(values), max(map(len, values), default=0), sum(map(len, values)))


def _atom_strings(columns):
    """:func:`_string_column` of each string column :func:`to_biotite` makes an
    annotation of, as wide as biotite holds it: an ``AtomArray`` keeps a default
    annotation (``chain_id``, ``res_name``, ...) at its own width when given a narrower
    array."""
    import biotite.structure as struc

    held = struc.AtomArray(0)
    defaults = set(held.get_annotation_categories())
    for name in _ATOM_STRINGS:
        column = _string_column(name, columns[name])
        if name in defaults and held.get_annotation(name).dtype.kind == "U":
            least = held.get_annotation(name).dtype.itemsize // 4
            column = (*column[:2], max(column[2], least), column[3])
        yield column


def to_biotite(columns, *, max_decoded_bytes=None):
    """Reconstruct a biotite ``AtomArray`` from a :func:`parse_atom_array` dict.

    The seven default biotite annotations come from the **label** scheme
    (``chain_id``/``res_id`` are ``label_asym_id``/``label_seq_id``); the
    AtomWorks-extended annotations (``b_factor``/``occupancy``/``charge``,
    ``label_entity_id``, the ``auth_*`` ids, ``atom_id``) are attached separately, so
    label and auth stay **distinct** (contract §3.7, the "deepest correctness trap").
    ``res_id`` is what biotite's ``get_structure(..., use_author_fields=False)`` gives:
    a null ``label_seq_id`` (a water, a ligand) takes a residue count from
    ``auth_seq_id`` instead of the sentinel the dict holds, and the
    ``res_id_present`` annotation keeps which were null (``INTEGRATION.md`` gives the
    rule). An empty ``bonds = BondList(n)`` is set because AtomWorks ``parse_atom_array``
    requires it (parser.py:464); real bond inference is deferred to AtomWorks.

    Note: biotite stores ``coord`` as ``float32``, so the reconstructed AtomArray is
    not bit-exact — the bit-exact ``float64`` coordinates remain available directly
    from :func:`parse_atom_array` (``coord_x/y/z``).

    The string annotations are fixed-width numpy arrays, each row as wide as the
    column's longest string. Raises ``ValueError`` when they would hold more than
    ``max_decoded_bytes`` (default 512 MiB). The ``read_*`` functions charge them to
    the budget their read ran under: ``max_decoded_bytes``, or 64 bytes per byte of
    the file (``max_decoded_bytes_per_input_byte`` where the reader takes it) where
    that is more.

    A dict of more than one model raises ``ValueError``: one array holds one model.
    Convert each of :func:`split_models`, or all of them with :func:`to_biotite_stack`.
    Models are :func:`split_models`'s.
    The array says which model it is: a dict's ``model_num`` becomes the
    ``pdbx_PDB_model_num`` annotation, named for the PDBx item as ``label_entity_id`` and
    ``auth_asym_id`` are (from a PDB file, the ``MODEL`` serial), and the
    ``number_assumed`` annotation is true where the file gave no number and 1 is assumed.
    Arrays of different models then differ in it, so biotite's ``stack`` of them refuses:
    delete the annotation first, or read the models with a ``read_*_stack``.
    """
    _one_model(
        columns,
        None,
        None,
        "convert each of split_models, or all with to_biotite_stack",
        _DICT_RAW,
    )
    _charge_fixed_width(_atom_strings(columns), _budget({"max_decoded_bytes": max_decoded_bytes}))
    return _atom_array(_fill_res_id(columns, _numbered(columns)))


def _atom_array(columns, model_num=True):
    """:func:`to_biotite`'s ``AtomArray``, its strings charged by the caller, with the
    ``pdbx_PDB_model_num`` and ``number_assumed`` annotations where ``columns`` has a
    ``model_num`` and ``model_num`` is true (a stack's layers have none)."""
    import biotite.structure as struc
    import numpy as np

    n = columns["n"]
    arr = struc.AtomArray(n)
    if model_num and "model_num" in columns:
        arr.set_annotation("pdbx_PDB_model_num", np.asarray(columns["model_num"], dtype=np.int32))
        arr.set_annotation("number_assumed", np.full(n, _assumed(columns), dtype=bool))
    arr.coord = np.stack([columns["coord_x"], columns["coord_y"], columns["coord_z"]], axis=1)

    def strs(name):
        # A string column as a `<U` array, an empty one (an empty model) included.
        return np.asarray(columns[name], dtype=str)

    # Default annotations — the label scheme.
    arr.chain_id = strs("chain_id")
    # Filled by the caller (_fill_res_id); res_id_present keeps which were null.
    arr.res_id = columns["res_id"]
    arr.set_annotation("res_id_present", columns["res_id_present"])
    arr.ins_code = strs("ins_code")
    arr.res_name = strs("res_name")
    arr.hetero = columns["hetero"]
    arr.atom_name = strs("atom_name")
    arr.element = strs("element")
    # label_alt_id (altloc) — surfaced so a pipeline can filter alternate conformations.
    arr.set_annotation("label_alt_id", strs("alt_id"))
    # AtomWorks-extended annotations (kept distinct from the label scheme above).
    arr.set_annotation("b_factor", columns["b_factor"])
    arr.set_annotation("occupancy", columns["occupancy"])
    arr.set_annotation("charge", columns["charge"])
    arr.set_annotation("label_entity_id", strs("label_entity_id"))
    arr.set_annotation("auth_seq_id", strs("auth_seq_id"))
    arr.set_annotation("auth_asym_id", strs("auth_asym_id"))
    arr.set_annotation("atom_id", strs("atom_id"))
    # The float32/float64 resolution: biotite's `.coord` is float32 by contract,
    # so a drop-in AtomArray cannot itself be bit-exact. The exact float64 coordinates ride
    # alongside as a `coord_f64` (n, 3) annotation, so one object carries both the
    # biotite-compatible float32 view AND the bit-exact values for hashing / caching /
    # scoring. (The raw float64 columns are also available via `read_bcif_columns`.)
    arr.set_annotation(
        "coord_f64",
        np.stack([columns["coord_x"], columns["coord_y"], columns["coord_z"]], axis=1),
    )
    # AtomWorks parse_atom_array() requires a BondList (parser.py:464); real intra/
    # inter-residue bond inference is deferred to AtomWorks (contract §7.2.5).
    arr.bonds = struc.BondList(n)
    return arr


# The ``res_id`` sentinel for an absent ``label_seq_id`` (waters/ligands/non-polymers)
# — foldParse's ``RES_ID_NULL`` (``i32::MIN``); the builder requires
# ``res_id_present[i]`` iff ``res_id[i] != RES_ID_NULL``.
_RES_ID_NULL = -2147483648


def from_biotite(arr):
    """Build a :func:`parse_atom_array`-shaped column dict from a biotite ``AtomArray``
    — the inverse of :func:`to_biotite`, feeding :func:`write_mmcif` / :func:`write_pdb`.

    Coordinates come from the bit-exact ``coord_f64`` annotation when present and still
    in step with ``.coord`` (so a ``read_* -> from_biotite -> write_*`` round-trip
    preserves the exact float64 values), else from biotite's float32 ``.coord`` (an
    edited ``.coord`` is written, not the stale ``coord_f64``). Annotations that a plain biotite
    AtomArray does not carry (``b_factor``/``occupancy``/``charge``, the ``auth_*`` and
    ``label_entity_id`` ids, ``atom_id``) default when absent, so any AtomArray writes;
    a foldParse-produced one round-trips its full column surface."""
    import numpy as np

    n = arr.array_length()
    cats = set(arr.get_annotation_categories())

    coord = np.ascontiguousarray(bit_exact_coords(arr), dtype=np.float64)

    res_id = np.asarray(arr.res_id, dtype=np.int32)
    if "res_id_present" in cats:  # to_biotite's: a filled res_id is null again
        res_id_present = np.asarray(arr.res_id_present, dtype=bool)
        res_id = np.where(res_id_present, res_id, _RES_ID_NULL).astype(np.int32)
    else:
        res_id_present = res_id != _RES_ID_NULL

    def floats(name, default):
        return np.asarray(arr.get_annotation(name), dtype=np.float64) if name in cats else default

    def strlist(name):
        return [str(x) for x in arr.get_annotation(name)] if name in cats else [""] * n

    return {
        "n": n,
        "coord_x": np.ascontiguousarray(coord[:, 0]),
        "coord_y": np.ascontiguousarray(coord[:, 1]),
        "coord_z": np.ascontiguousarray(coord[:, 2]),
        "b_factor": floats("b_factor", np.zeros(n, dtype=np.float64)),
        "occupancy": floats("occupancy", np.ones(n, dtype=np.float64)),
        "charge": floats("charge", np.zeros(n, dtype=np.float64)),
        "res_id": res_id,
        "res_id_present": res_id_present,
        "hetero": np.asarray(arr.hetero, dtype=bool),
        "chain_id": [str(x) for x in arr.chain_id],
        "res_name": [str(x) for x in arr.res_name],
        "atom_name": [str(x) for x in arr.atom_name],
        "element": [str(x) for x in arr.element],
        "label_entity_id": strlist("label_entity_id"),
        "auth_seq_id": strlist("auth_seq_id"),
        "atom_id": strlist("atom_id"),
        "ins_code": [str(x) for x in arr.ins_code],
        "alt_id": strlist("label_alt_id"),
        "auth_asym_id": strlist("auth_asym_id"),
    }


def _subset_columns(columns, rows):
    """A new column dict holding only the atoms at integer positions ``rows``, in order;
    each ``MODEL`` span holds the rows of it that are kept."""
    import numpy as np

    rows = np.asarray(rows, dtype=np.int64)
    out = {"n": len(rows)}
    for key, value in columns.items():
        if key in _PER_DICT:
            continue
        if isinstance(value, np.ndarray):
            out[key] = value[rows]
        else:  # a Python str list
            out[key] = [value[i] for i in rows]
    spans = _spans(columns)
    if spans is not None:
        # Each span keeps the rows of it that are kept.
        within = np.searchsorted(np.cumsum(spans[:, 1]), rows, side="right")
        kept = np.bincount(within, minlength=len(spans))
        spans = np.column_stack([spans[:, 0], kept])
    return _per_dict(columns, out, [] if spans is None else spans)


def split_models(columns, *, max_models=None):
    """Split a :func:`parse_atom_array`-shaped column dict into one dict per model.

    Returns a list of ``(model_num, columns)`` in file order. A PDB dict's models are its
    ``MODEL`` spans (``model_spans``), each with its serial, an empty span an empty
    model: two adjacent ``MODEL`` records with one serial are two models, as are MD
    frames that repeat their serials. Otherwise a model is a maximal run of rows sharing
    one ``model_num`` (``pdbx_PDB_model_num``). A single-model structure yields one
    entry, numbered 1 when the dict has no ``model_num``, and each dict's
    ``number_assumed`` says whether its number is assumed. The column readers
    (``read_*_columns``, ``parse_*``) return every row in one dict beside its
    ``model_num``; this is how a multi-model file (an NMR ensemble) is separated into its
    models.

    Outside spans, a number that comes back after another model's rows raises
    ``ValueError``: those rows are not one model, and the dict, which holds every row as
    read, is the way to read them. So does a dict of more than ``max_models`` models
    (default 10,000, the readers' limit). :func:`read_pdb` and :func:`read_pdb_stack`
    refuse a serial given twice, as the Rust readers do.

    Each dict is a copy: its arrays are not the input's."""
    max_models = _size("max_models", max_models, _MAX_MODELS)
    runs = _runs(columns, max_models, _DICT_RAW)
    return [(number, _slice_columns(columns, start, stop, number)) for number, start, stop in runs]


def _split(columns, max_models, raw):
    """:func:`split_models` under ``max_models``, ``raw`` as in :func:`_runs`, a single
    model given as ``columns`` itself, not copied."""
    runs = _runs(columns, max_models, raw)
    if len(runs) == 1:
        return [(runs[0][0], columns)]
    return [(number, _slice_columns(columns, start, stop, number)) for number, start, stop in runs]


def to_biotite_stack(columns, *, altloc="all", max_decoded_bytes=None, max_models=None):
    """Reconstruct a biotite ``AtomArrayStack`` from a :func:`parse_atom_array`-shaped
    column dict, one model per stack layer — the shape AtomWorks requires
    (``get_structure(model=None)`` loads all models; the pipeline iterates
    ``stack_depth()``). The models are :func:`split_models`'s, refused as it refuses
    them, ``max_models`` its limit: for a PDB dict, its ``MODEL`` spans.

    Every model must hold the same atoms, row for row: the same count (biotite stacks
    are rectangular) and the same chain, residue, insertion code, residue name, atom
    name, altloc, element, hetero flag, entity and author ids (true for a normal NMR
    ensemble). Otherwise ``ValueError`` names the first model and row that differ. A
    single-model structure yields a depth-1 stack. ``altloc`` is :func:`read_bcif`'s,
    applied to each model before they are compared.

    Following biotite's own ``get_structure``, the per-atom annotations are taken from the
    **first** model (biotite stacks share one annotation set and vary only coordinates);
    only ``.coord`` (float32) varies per layer, so a ``b_factor`` or ``occupancy`` that
    differs between models is the first model's. The bit-exact per-model float64
    coordinates do **not** live on the stack — a biotite stack cannot hold f64
    coordinates any more than an AtomArray can. Get them per model from
    :func:`split_models` (each sub-dict's ``coord_x/y/z`` are float64).

    The layers' model numbers, in file order, are the stack's ``model_nums`` attribute
    (an ``int32`` array), not a per-atom annotation, since every layer shares one set of
    annotations; beside it, ``number_assumed`` is true where the file gave no number and
    the one layer's 1 is assumed. biotite keeps no such attribute: a slice or ``copy()``
    of the stack loses them.

    ``max_decoded_bytes`` is :func:`to_biotite`'s, charged once for all the models."""
    _check_altloc(altloc)
    budget = _budget({"max_decoded_bytes": max_decoded_bytes})
    max_models = _size("max_models", max_models, _MAX_MODELS)
    return _atom_array_stack(columns, budget, altloc, max_models, _DICT_RAW)


def _atom_array_stack(columns, budget, altloc, max_models, raw):
    """:func:`to_biotite_stack` under ``budget`` (:func:`_budget`) and ``max_models``,
    ``raw`` as in :func:`_runs`."""
    import biotite.structure as struc
    import numpy as np

    # Every model's arrays are held at once, and none is wider than the whole column.
    _charge_fixed_width(_atom_strings(columns), budget)
    models = _split(columns, max_models, raw)
    numbered = _numbered(columns)
    models = [(num, _select(sub, altloc, numbered)) for num, sub in models]
    _check_same_atoms(models)
    arrays = [_atom_array(sub, model_num=False) for _, sub in models]

    template = arrays[0]
    stack = struc.AtomArrayStack(len(arrays), template.array_length())
    for category in template.get_annotation_categories():
        # coord_f64 is per-model and cannot be a single shared annotation; drop it from
        # the stack (per-model f64 coords come from split_models).
        if category == "coord_f64":
            continue
        stack.set_annotation(category, template.get_annotation(category))
    stack.coord = np.stack([a.coord for a in arrays], axis=0)
    stack.bonds = template.bonds
    # One number per layer, not per atom: object.__setattr__ passes biotite's
    # annotation-checking __setattr__, as atomworks._attach_f64 does for coord_f64.
    object.__setattr__(stack, "model_nums", np.array([num for num, _ in models], dtype=np.int32))
    object.__setattr__(stack, "number_assumed", _assumed(columns))
    return stack


def has_bit_exact_coords(arr):
    """Whether ``arr`` carries bit-exact ``coord_f64`` — i.e. is a foldParse-produced
    biotite object whose exact float64 coordinates survived. True for an ``AtomArray``
    with the ``coord_f64`` annotation and for an ``AtomArrayStack`` carrying
    the ``coord_f64`` attribute (Strategy-B ``get_structure``). Use it to
    assert the reproducibility guarantee is available before hashing/caching/scoring.

    False once ``.coord`` has been edited after the read: ``coord_f64`` is then stale
    (it no longer narrows to ``.coord``), and :func:`bit_exact_coords` returns the edited
    ``.coord`` instead."""
    return _current_coord_f64(arr) is not None


def _current_coord_f64(arr):
    """The ``coord_f64`` annotation or attribute of ``arr`` while it still agrees with
    ``.coord`` (its float32 narrowing is ``.coord``, NaN for NaN), else ``None``: absent,
    or left stale by an edit to ``.coord``."""
    import numpy as np

    if "coord_f64" in arr.get_annotation_categories():
        f64 = arr.coord_f64
    else:
        f64 = getattr(arr, "coord_f64", None)
    if f64 is None:
        return None
    f64 = np.asarray(f64, dtype=np.float64)
    coord = np.asarray(arr.coord)
    if f64.shape != coord.shape:
        return None
    # A value beyond float32 range narrows to inf, which is what biotite holds too; the
    # overflow warning is expected there and must not become an error under -W error.
    with np.errstate(over="ignore"):
        narrowed = f64.astype(np.float32)
    if not np.array_equal(narrowed, coord.astype(np.float32), equal_nan=True):
        return None
    return f64


def bit_exact_coords(arr):
    """The bit-exact float64 coordinates of a biotite ``AtomArray`` (``(n, 3)``) or
    ``AtomArrayStack`` (``(depth, n, 3)``) — the single handoff point for
    bit-reproducibility through AtomWorks (issues #12, #16).

    biotite's ``.coord`` setter **unconditionally narrows to float32** (verified against
    biotite 1.7.1), so a biotite object can never itself hold f64 coordinates; the exact
    values ride alongside as the ``coord_f64`` annotation (AtomArray) or attribute
    (stack). This returns those when present and still in step with ``.coord`` (the
    reproducibility-critical path — use it wherever exact coordinates matter), and falls
    back to widening the float32 ``.coord`` when absent (a non-foldParse object) or stale
    (``.coord`` was edited after the read, so the exact values no longer describe the
    object) — **not** bit-exact; check :func:`has_bit_exact_coords` first if that
    distinction matters."""
    import numpy as np

    f64 = _current_coord_f64(arr)
    if f64 is not None:
        return f64
    return np.asarray(arr.coord, dtype=np.float64)


def _read(path):
    with open(path, "rb") as handle:
        return handle.read()


def _no_keywords(function, given, names, why):
    """``TypeError`` before any read if ``given`` holds any of ``names``, which
    ``function`` does not take, ``why`` saying so."""
    for name in names:
        if name in given:
            raise TypeError(f"{function}() got an unexpected keyword argument '{name}': {why}")


def _no_columns_keywords(function, given):
    """:func:`_no_keywords` for a column reader, which groups no models."""
    _no_keywords(
        function,
        given,
        ("model", "model_num", "max_models"),
        "a column dict holds every row and groups no models; split_models and the model "
        "readers take it",
    )


def _read_atoms(parse, path, limits, *, model=None, model_num=None, altloc="all", stack=False):
    """Read ``path`` with ``parse`` and convert it, charged to the read's budget: the
    model ``model`` (a position) or ``model_num`` (a number) names, with the altlocs
    ``altloc`` keeps, or with ``stack`` every model. ``limits`` may hold ``max_models``,
    which bounds the grouping here; the rest go to ``parse``. The arguments are checked
    before the file is read."""
    _check_altloc(altloc)
    model, model_num = _selectors(model, model_num)
    fmt = {parse_atom_array: "bcif", parse_mmcif: "mmcif", parse_pdb: "pdb"}[parse]
    if stack:
        _no_keywords(f"read_{fmt}_stack", limits, ("model", "model_num"), "it reads every model")
    limits = dict(limits)
    max_models = _size("max_models", limits.pop("max_models", None), _MAX_MODELS)
    raw = f"read_{fmt}_columns reads every row with its model_num ({path})"
    data = _read(path)
    # A PDB file's models are its MODEL spans, grouped first as the Rust model readers
    # group them, so a serial given twice is refused and a refused file costs no parse
    # of the atoms. The dict's model_spans are the same spans.
    if fmt == "pdb":
        _core._check_pdb_models(data, max_models=max_models)
    columns = parse(data, **limits)
    budget = _budget(limits, len(data), parse is parse_atom_array)
    if stack:
        return _atom_array_stack(columns, budget, altloc, max_models, raw)
    numbered = _numbered(columns)  # over every model, as biotite asks the file
    columns = _one_model(
        columns,
        model,
        model_num,
        f"read one with model=k (a position) or model_num=n (a number), or every one with "
        f"read_{fmt}_stack or split_models(read_{fmt}_columns(...)) ({path})",
        raw,
        max_models,
    )
    columns = _select(columns, altloc, numbered)
    _charge_fixed_width(_atom_strings(columns), budget)
    return _atom_array(columns)


def read_bcif_columns(path, **limits):
    """Read a BinaryCIF file and return the raw AtomArray columns (the
    :func:`parse_atom_array` dict) — every float column (``coord_x/y/z``, ``b_factor``,
    ``occupancy``, ``charge``) is **float64**, bit-exact. Use this when you want the
    coordinates without the biotite float32 handoff.

    Every row in file order, each with its ``model_num``: nothing is grouped, so a file
    the model readers refuse for a model number that comes back after another model's
    rows is read here. ``number_assumed`` is true where the file gives no number (no
    ``pdbx_PDB_model_num`` column, or no rows) and 1 is assumed.

    ``limits`` are the limit keywords of :func:`parse_atom_array`, here and in
    :func:`read_bcif` and :func:`read_bcif_stack`, which also take ``max_models``: raise
    one to read a file that is over a default, lower any for untrusted input."""
    _no_columns_keywords("read_bcif_columns", limits)
    with open(path, "rb") as handle:
        return parse_atom_array(handle.read(), **limits)


def read_bcif(path, *, model=None, model_num=None, altloc="all", **limits):
    """Read a BinaryCIF file into a biotite ``AtomArray`` — the drop-in structure-reader
    entry point (see ``INTEGRATION.md``). Substitute it anywhere a pipeline builds an
    ``AtomArray`` from a structure file.

    ``.coord`` is float32 (the biotite contract, so this is a true drop-in); the exact
    float64 coordinates ride along as the ``coord_f64`` ``(n, 3)`` annotation for
    bit-exact / reproducible use, the model's number as the ``pdbx_PDB_model_num``
    annotation, and as ``number_assumed`` whether that number is assumed (1, for a file
    that gives none).

    ``model``, ``model_num`` and ``altloc`` are the same in every single-array reader. An
    array holds one model, a maximal run of rows sharing one ``pdbx_PDB_model_num``: a
    file of more than one (an NMR ensemble, MD frames) raises ``ValueError`` unless
    ``model`` or ``model_num`` picks one. ``model=k`` is the k-th model in file order,
    counted from 1, and a negative ``k`` counts from the last, as in biotite;
    ``model_num=n`` is the model numbered ``n``. The two differ where a file's models are
    not numbered 1, 2, 3, … in order. Giving both raises ``TypeError``; a model the file
    does not hold raises ``ValueError`` listing the numbers it does. A number that comes
    back after another model's rows raises ``ValueError`` whichever model is asked for:
    :func:`read_bcif_columns` reads such a file. :func:`read_bcif_stack` reads every
    model. ``altloc="all"``, the default, keeps every alternate location, to filter on
    the ``label_alt_id`` annotation; ``"first"`` and ``"occupancy"`` keep, at each
    residue position, the altloc id met first or the one of highest occupancy, and every
    atom with no id (``INTEGRATION.md`` gives the rule)."""
    return _read_atoms(
        parse_atom_array, path, limits, model=model, model_num=model_num, altloc=altloc
    )


def parse_assembly(data, assembly_id="1", *, max_atoms=None, model=None, model_num=None, **limits):
    """Expand biological assembly ``assembly_id`` (default ``"1"``) from BinaryCIF bytes
    and return the same column dict as :func:`parse_atom_array` — the full assembly of
    one model, not the asymmetric unit. ``model`` and ``model_num`` are
    :func:`read_bcif`'s; with neither, the file's one model, and an ensemble raises.
    Every atom's ``model_num`` is that model's number. Expansion runs with the GIL
    released and is capped at ``max_atoms`` atoms (default 2^26). Raises ``TypeError``
    for both selectors or a ``bool``, and ``ValueError`` for an ensemble with neither,
    ``model=0``, a model the file does not hold, a model number that comes back, an
    unknown assembly id, a missing operator, or an assembly larger than the cap.

    Limit keywords: those of :func:`parse_atom_array`, ``max_models`` and
    ``max_oper_sequences``."""
    model, model_num = _selectors(model, model_num)
    if model_num is not None and not -(2**31) <= model_num < 2**31:
        raise ValueError(f"no model numbered {model_num}: model numbers are 32-bit integers")
    if model is not None and not -(2**63) <= model < 2**63:
        raise ValueError(f"no model at position {abs(model)}: past every file's models")
    return _arrays(_core.parse_assembly)(
        data, assembly_id, max_atoms=max_atoms, model=model, model_num=model_num, **limits
    )


def read_bcif_assembly(
    path, assembly_id="1", *, max_atoms=None, model=None, model_num=None, altloc="all", **limits
):
    """Read a BinaryCIF file and expand biological assembly ``assembly_id`` (default the
    first, ``"1"``) into a biotite ``AtomArray`` — the full biological assembly, applying
    the ``_pdbx_struct_assembly_gen`` operators to one model of the asymmetric unit,
    rather than the asymmetric unit alone. ``max_atoms``, ``model``, ``model_num`` and
    ``limits`` are those of :func:`parse_assembly`: an ensemble needs ``model`` or
    ``model_num``, which mean what they do in :func:`read_bcif`. ``altloc`` is
    :func:`read_bcif`'s. Same ``.coord`` float32 / ``coord_f64`` contract and
    ``pdbx_PDB_model_num`` annotation as :func:`read_bcif`. Raises as
    :func:`parse_assembly` does. The string annotations are charged as
    :func:`read_bcif`'s, or at 16 bytes per character of the assembly's strings where
    that is more. That second term is at most 16 times ``max_decoded_bytes``, which
    bounds those characters (8 GiB at the default)."""
    _check_altloc(altloc)
    model, model_num = _selectors(model, model_num)
    data = _read(path)
    columns = parse_assembly(
        data, assembly_id, max_atoms=max_atoms, model=model, model_num=model_num, **limits
    )
    columns = _select(columns, altloc, _numbered(columns))
    budget = _budget(limits, len(data))
    _charge_fixed_width(_atom_strings(columns), budget, _ASSEMBLY_BYTES_PER_CHAR)
    return _atom_array(columns)


def read_bcif_stack(path, *, altloc="all", **limits):
    """Read a BinaryCIF file into a biotite ``AtomArrayStack`` — one layer per model
    (:func:`split_models`'s, refused as it refuses them), the multi-model drop-in for
    NMR ensembles, as AtomWorks reads them. Every model must hold the same atoms
    (:func:`to_biotite_stack`); the layers' numbers are the stack's ``model_nums``, and
    ``number_assumed`` says whether they are assumed.
    ``altloc`` is :func:`read_bcif`'s, applied to each model."""
    return _read_atoms(parse_atom_array, path, limits, altloc=altloc, stack=True)


def read_mmcif_stack(path, *, altloc="all", **limits):
    """Read an mmCIF (text) file into a biotite ``AtomArrayStack``, one layer per model —
    the text-format sibling of :func:`read_bcif_stack`."""
    return _read_atoms(parse_mmcif, path, limits, altloc=altloc, stack=True)


def read_pdb_stack(path, *, altloc="all", **limits):
    """Read a legacy PDB (text) file into a biotite ``AtomArrayStack``, one layer per
    ``MODEL`` … ``ENDMDL`` span, an empty one included — the PDB-format sibling of
    :func:`read_bcif_stack`. A serial given twice is refused, even on adjacent records."""
    return _read_atoms(parse_pdb, path, limits, altloc=altloc, stack=True)


def read_mmcif_columns(path, **limits):
    """Read an mmCIF (text) file and return the raw AtomArray columns (the
    :func:`parse_mmcif` dict) — every float column is **float64**, bit-exact, exactly
    as the BinaryCIF path, and every row in file order with its ``model_num``. The
    text-format sibling of :func:`read_bcif_columns`.

    ``limits`` are the limit keywords of :func:`parse_mmcif`, here and in
    :func:`read_mmcif` and :func:`read_mmcif_stack`, which also take ``max_models``."""
    _no_columns_keywords("read_mmcif_columns", limits)
    with open(path, "rb") as handle:
        return parse_mmcif(handle.read(), **limits)


def read_mmcif(path, *, model=None, model_num=None, altloc="all", **limits):
    """Read an mmCIF (text) file into a biotite ``AtomArray`` — the text-format drop-in
    sibling of :func:`read_bcif`. Same ``.coord`` float32 / ``coord_f64`` contract, and
    the same ``model``, ``model_num`` and ``altloc``."""
    return _read_atoms(parse_mmcif, path, limits, model=model, model_num=model_num, altloc=altloc)


def read_pdb_columns(path, **limits):
    """Read a legacy fixed-column PDB (text) file and return the raw AtomArray columns
    (the :func:`parse_pdb` dict), coordinates **float64** and bit-exact: every atom in
    file order, its ``model_num`` its ``MODEL`` serial (1 with no ``MODEL`` record,
    ``number_assumed`` then true). ``model_spans`` holds each ``MODEL`` record's serial
    and atom count, so :func:`split_models` keeps two spans with one serial apart, and an
    empty span. A serial given twice is read here and refused by the model readers.

    ``limits`` are the limit keywords of :func:`parse_pdb`, as they are for every
    ``read_pdb*`` function here; the model readers also take ``max_models``."""
    _no_columns_keywords("read_pdb_columns", limits)
    with open(path, "rb") as handle:
        return parse_pdb(handle.read(), **limits)


def read_pdb(path, *, model=None, model_num=None, altloc="all", **limits):
    """Read a legacy fixed-column PDB (text) file into a biotite ``AtomArray`` — the
    PDB-format drop-in sibling of :func:`read_bcif`. Same ``.coord`` float32 /
    ``coord_f64`` contract, and the same ``model``, ``model_num`` and ``altloc``. A model
    is a ``MODEL`` … ``ENDMDL`` span, its number the ``MODEL`` serial; a serial given
    twice is refused, even on adjacent records."""
    return _read_atoms(parse_pdb, path, limits, model=model, model_num=model_num, altloc=altloc)


class CifColumn:
    """A single CIF category column, biotite ``CIFColumn``-shaped.

    Wraps a list of stringified cell values plus a per-cell presence mask (``.``/``?``
    cells are absent). ``as_array`` mirrors biotite's signature so AtomWorks'
    ``category_to_dict`` (``x.as_array()``) and its ``.as_array(str/int/float)`` calls
    work unchanged."""

    __slots__ = ("_mask", "_values")

    def __init__(self, values, mask):
        self._values = values
        self._mask = mask

    def as_array(self, dtype=str, masked_value=None):
        """The column as a numpy array of ``dtype`` (default ``str``, as biotite).

        Masked cells become ``masked_value`` when given, else the empty string (``str``)
        or ``0`` (numeric) — the same convention AtomWorks tolerates. Integer dtypes are
        routed through float first so a value like ``"1.0"`` casts cleanly."""
        import numpy as np

        np_dtype = np.dtype(dtype)
        if np_dtype.kind == "U":
            fill = "" if masked_value is None else str(masked_value)
            out = [v if p else fill for v, p in zip(self._values, self._mask)]
            return np.array(out, dtype=str)
        fill = "0" if masked_value is None else str(masked_value)
        out = [v if (p and v != "") else fill for v, p in zip(self._values, self._mask)]
        arr = np.array(out, dtype=str)
        if np_dtype.kind in "iu":
            return arr.astype(np.float64).astype(np_dtype)
        return arr.astype(np_dtype)

    def as_item(self):
        """The first cell's value as a string (biotite ``CIFColumn.as_item``); ``""``
        for an empty column."""
        return self._values[0] if self._values else ""

    @property
    def mask(self):
        """The per-cell presence mask (``True`` = present, ``False`` = ``.``/``?``)."""
        return self._mask

    def __len__(self):
        return len(self._values)


class CifCategory(_Mapping):
    """A CIF category (a table), biotite ``CIFCategory``-shaped: a read-only mapping of
    column name → :class:`CifColumn`, plus ``name`` and ``row_count``. ``dict(category)``
    yields ``{column: CifColumn}`` (what AtomWorks' ``category_to_dict`` iterates)."""

    def __init__(self, name, row_count, columns):
        self._name = name
        self._row_count = row_count
        self._columns = columns

    def __getitem__(self, key):
        return self._columns[key]

    def __iter__(self):
        return iter(self._columns)

    def __len__(self):
        return len(self._columns)

    @property
    def name(self):
        return self._name

    @property
    def row_count(self):
        return self._row_count


class CifBlock(_Mapping):
    """A CIF data block, biotite ``CIFBlock``-shaped: a read-only mapping of category name
    → :class:`CifCategory`. Supports ``block[category]``, ``category in block``, and
    ``block.get(category)`` — the surface AtomWorks reads directly (``cif_file.block``)
    for entity / entity_poly / struct_conn / assembly_gen / oper_list / entry."""

    def __init__(self, categories):
        self._categories = categories

    def __getitem__(self, key):
        return self._categories[key]

    def __iter__(self):
        return iter(self._categories)

    def __len__(self):
        return len(self._categories)


def _block_strings(raw):
    """``(name, rows, widest, characters)`` of every column of a categories dict."""
    for cat_name, cat in raw.items():
        for col_name, col in cat["columns"].items():
            yield _string_column(f"{cat_name}.{col_name}", col["values"])


def _block_from_raw(raw, budget):
    """Wrap the nested dict from ``mmcif_categories`` / ``bcif_categories`` in the shim,
    once the arrays ``as_array`` would make of every column are charged to ``budget``
    (:func:`_budget`)."""
    _charge_fixed_width(_block_strings(raw), budget)
    categories = {}
    for cat_name, cat in raw.items():
        columns = {
            col_name: CifColumn(col["values"], col["mask"])
            for col_name, col in cat["columns"].items()
        }
        categories[cat_name] = CifCategory(cat_name, cat["row_count"], columns)
    return CifBlock(categories)


def read_cif_block(path, categories=None, **limits):
    """Read an mmCIF (text) file's first data block as a :class:`CifBlock` — the
    biotite ``CIFBlock``-equivalent AtomWorks reads directly for the non-atom-site
    categories (entity, entity_poly, struct_conn, pdbx_struct_assembly_gen,
    pdbx_struct_oper_list, entry, …). ``categories`` (a list, no leading underscore)
    restricts the read; ``None`` reads all. ``limits`` are the limit keywords of
    :func:`mmcif_categories`, and ``max_decoded_bytes``: the arrays ``as_array`` would
    make of every column are charged when the block is read, as
    :func:`read_mmcif_biotite_block` charges its block."""
    budget_limits = {"max_decoded_bytes": limits.pop("max_decoded_bytes", None)}
    data = _read(path)
    raw = mmcif_categories(data, categories, **limits)
    return _block_from_raw(raw, _budget(budget_limits, len(data), per_byte_keyword=False))


def read_bcif_block(path, categories=None, **limits):
    """Read a BinaryCIF file's first data block as a :class:`CifBlock` — the bcif sibling
    of :func:`read_cif_block`, decoding each column's typed cells to the same string
    representation. ``limits`` are the limit keywords of :func:`bcif_categories`; the
    arrays ``as_array`` would make are charged as :func:`read_bcif_biotite_block`
    charges its block."""
    data = _read(path)
    raw = bcif_categories(data, categories, **limits)
    return _block_from_raw(raw, _budget(limits, len(data)))


def to_biotite_block(categories, *, max_decoded_bytes=None):
    """Build a **real** biotite ``CIFBlock`` from a :func:`mmcif_categories` /
    :func:`bcif_categories` dict — the Strategy-A AtomWorks drop-in.

    Unlike the pure-Python :class:`CifBlock` shim (which AtomWorks' ``category_to_dict``
    reads), this returns a genuine ``biotite.structure.io.pdbx.CIFBlock``, so biotite's
    own ``get_structure(block, model=None)`` runs on it unchanged and builds the
    ``AtomArrayStack`` (biotite handles the model split, altloc, bonds). Because
    foldParse did the decode, this does not depend on the installed biotite reading
    BinaryCIF itself.

    Every column is presented as a string column with a presence mask (``.``/``?`` →
    masked), exactly as biotite represents a text CIF; biotite's ``as_array(dtype)``
    then converts and applies ``masked_value``.

    ``atom_site`` always carries a ``pdbx_PDB_ins_code`` column (all-masked when the
    source omits it).

    Each column is a fixed-width array, every row as wide as its longest string: raises
    ``ValueError`` when the block's arrays would hold more than ``max_decoded_bytes``
    (default 512 MiB). The ``read_*_biotite_block`` functions charge them as the
    ``read_*`` functions charge :func:`to_biotite`'s. What ``get_structure`` then makes
    of the block is biotite's and is not charged."""
    return _cif_block(categories, _budget({"max_decoded_bytes": max_decoded_bytes}))


def _cif_block(categories, budget):
    """:func:`to_biotite_block` under ``budget`` (:func:`_budget`)."""
    import numpy as np
    from biotite.structure.io.pdbx import CIFBlock, CIFCategory, CIFColumn, CIFData

    added = [
        ("atom_site.pdbx_PDB_ins_code", cat["row_count"], 1, 0)
        for name, cat in categories.items()
        if name == "atom_site" and "pdbx_PDB_ins_code" not in cat["columns"]
    ]
    _charge_fixed_width([*_block_strings(categories), *added], budget)
    cats = {}
    for cat_name, cat in categories.items():
        columns = {}
        for col_name, col in cat["columns"].items():
            values = np.asarray(col["values"], dtype=str)
            mask = np.asarray(col["mask"], dtype=bool)
            if mask.all():
                columns[col_name] = CIFColumn(CIFData(values))
            else:
                # biotite MaskValue: PRESENT=0, INAPPLICABLE=1. foldParse collapses
                # `.`/`?` to "absent"; INAPPLICABLE is the safe code for get_structure.
                codes = np.where(mask, 0, 1).astype(np.uint8)
                columns[col_name] = CIFColumn(CIFData(values), CIFData(codes))
        if cat_name == "atom_site" and "pdbx_PDB_ins_code" not in columns:
            # All-INAPPLICABLE, so get_structure fills "".
            n = cat["row_count"]
            columns["pdbx_PDB_ins_code"] = CIFColumn(
                CIFData(np.full(n, ".", dtype=str)),
                CIFData(np.ones(n, dtype=np.uint8)),
            )
        cats[cat_name] = CIFCategory(columns, name=cat_name)
    return CIFBlock(cats)


def read_bcif_biotite_block(path, **limits):
    """Read a BinaryCIF file into a **real** biotite ``CIFBlock`` — pass it
    straight to ``biotite.structure.io.pdbx.get_structure(block, model=None)``. foldParse
    decodes the bcif; biotite builds the ``AtomArrayStack`` from the resulting block
    without reading the BinaryCIF bytes itself. ``limits`` are the limit keywords of
    :func:`bcif_categories`."""
    data = _read(path)
    raw = bcif_categories(data, **limits)
    return _cif_block(raw, _budget(limits, len(data)))


def read_mmcif_biotite_block(path, **limits):
    """Read an mmCIF (text) file into a real biotite ``CIFBlock`` — the text-format
    sibling of :func:`read_bcif_biotite_block`. ``limits`` are the limit keywords of
    :func:`mmcif_categories`, and :func:`to_biotite_block`'s ``max_decoded_bytes``."""
    budget_limits = {"max_decoded_bytes": limits.pop("max_decoded_bytes", None)}
    data = _read(path)
    raw = mmcif_categories(data, **limits)
    return _cif_block(raw, _budget(budget_limits, len(data), per_byte_keyword=False))


def read_structure(path, *, model=None, model_num=None, altloc="all", **limits):
    """Read any supported structure file into a biotite ``AtomArray``, dispatching on the
    file extension — the format-agnostic drop-in entry point that mirrors what
    ``atomworks.io.parse()`` accepts (mmCIF text, legacy PDB, BinaryCIF).

    ``.bcif`` → :func:`read_bcif`; ``.cif``/``.mmcif`` → :func:`read_mmcif`;
    ``.pdb``/``.ent`` → :func:`read_pdb`. Raises ``ValueError`` for an unrecognized
    extension (open the specific reader directly for a nonstandard name). The readers do
    not decompress, so a gzipped file (``.gz``) must be decompressed by the caller first.

    ``limits`` go to the reader the extension selects, which takes its own limit
    keywords and no others; ``max_models`` and ``max_decoded_bytes`` are common to the
    three. ``model``, ``model_num`` and ``altloc`` are :func:`read_bcif`'s: an ensemble
    raises ``ValueError`` unless ``model`` or ``model_num`` picks one."""
    _selectors(model, model_num)
    lower = str(path).lower()
    selected = {"model": model, "model_num": model_num, "altloc": altloc}
    if lower.endswith(".bcif"):
        return read_bcif(path, **selected, **limits)
    if lower.endswith((".cif", ".mmcif")):
        return read_mmcif(path, **selected, **limits)
    if lower.endswith((".pdb", ".ent")):
        return read_pdb(path, **selected, **limits)
    raise ValueError(
        f"unrecognized structure extension for {path!r}; "
        "use read_bcif / read_mmcif / read_pdb directly"
    )
