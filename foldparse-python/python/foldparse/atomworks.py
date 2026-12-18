# SPDX-License-Identifier: BSD-3-Clause
"""Strategy-B AtomWorks drop-in: an f64-preserving ``get_structure``.

Strategy A (``read_bcif_biotite_block`` → biotite's own ``get_structure``) is
byte-identical to biotite and works at archive scale, but biotite re-derives **float32**
coords from the string-column block, so the asym unit that flows through
``atomworks.io.parse()`` is f32 — forfeiting foldParse's f64 value-prop.

Strategy B swaps the **``get_structure``** seam instead of ``read_any``. This
``get_structure`` has biotite's ``pdbx.get_structure`` signature and delegates to it for
the entire structure (so it matches Strategy A atom-for-atom — same annotations, altloc
filtering, model split, bonds), then **overlays foldParse's exact float64 coordinates**
as a ``coord_f64`` annotation (single model) / attribute (stack). The bit-exact f64 then
survives end-to-end into the asym unit / featurization, readable via
:func:`foldparse.bit_exact_coords`.

Wire it in by pointing AtomWorks' ``get_structure`` at this one, e.g.::

    import foldparse.atomworks as fpa
    monkeypatch.setattr("atomworks.io.utils.io_utils.get_structure", ...)  # via the
    #   biotite pdbx.get_structure it calls, or use fpa.get_structure directly.

The f64 overlay works whenever the block carries full-precision coordinates — true for a
foldParse block (``read_bcif_biotite_block``/``read_mmcif_biotite_block``), whose Cartn
columns are foldParse's f64 stringified. On a biotite-native block (coords already f32)
it degrades gracefully to f32-precision values.
"""

_CARTN = ("Cartn_x", "Cartn_y", "Cartn_z")


def _resolve_block(pdbx_file, data_block):
    """Mirror biotite's ``_get_block``: the CIFBlock to read Cartn columns from."""
    from biotite.structure.io.pdbx import BinaryCIFBlock, CIFBlock

    if isinstance(pdbx_file, (CIFBlock, BinaryCIFBlock)):
        return pdbx_file
    if data_block is None:
        return pdbx_file.block
    return pdbx_file[data_block]


def _probe_block(block):
    """A copy of ``block`` whose ``atom_site`` Cartn_x/y/z are replaced by the atom's
    row index, so running biotite's ``get_structure`` on it yields — as the ``.coord`` —
    the surviving atoms' original row indices, in biotite's exact post-filter order.

    Integer indices up to 2**24 (~16.7M) are exact in float32, so the index survives
    biotite's f32 coord narrowing losslessly for any asym unit.
    """
    import numpy as np
    from biotite.structure.io.pdbx import CIFBlock, CIFCategory, CIFColumn, CIFData

    atom_site = block["atom_site"]
    n = atom_site.row_count
    index_col = CIFColumn(CIFData(np.arange(n).astype(str)))
    columns = {key: (index_col if key in _CARTN else atom_site[key]) for key in atom_site}
    # Only atom_site is needed to reproduce the atom selection/order (bonds off).
    return CIFBlock({"atom_site": CIFCategory(columns, name="atom_site")})


def _attach_f64(structure, coord_f64):
    """Attach bit-exact f64 coords to a biotite ``AtomArray`` (as a ``coord_f64`` (n,3)
    annotation) or ``AtomArrayStack`` (as a ``coord_f64`` (depth,n,3) attribute — a
    stack's annotations are per-atom shared, so per-model f64 cannot be an annotation;
    :func:`bit_exact_coords` reads either)."""
    if coord_f64.ndim == 2:
        structure.set_annotation("coord_f64", coord_f64)
    else:
        # object.__setattr__ bypasses biotite's annotation-coercing __setattr__ (a
        # (depth,n,3) array is not a valid per-atom annotation).
        object.__setattr__(structure, "coord_f64", coord_f64)


def get_structure(
    pdbx_file,
    model=None,
    data_block=None,
    altloc="first",
    extra_fields=None,
    use_author_fields=None,
    include_bonds=False,
):
    """A biotite-``pdbx.get_structure``-compatible entry that preserves foldParse's f64
    coordinates. Returns the same ``AtomArray`` / ``AtomArrayStack`` biotite
    would (all args honored), with bit-exact float64 coords overlaid as ``coord_f64``
    (read via :func:`foldparse.bit_exact_coords`). ``use_author_fields`` left out is
    the installed biotite's default: ``True`` before biotite 2.0, ``False`` from it."""
    import numpy as np
    from biotite.structure.io import pdbx

    kwargs = {
        "model": model,
        "data_block": data_block,
        "altloc": altloc,
        "extra_fields": extra_fields,
    }
    if use_author_fields is not None:
        kwargs["use_author_fields"] = use_author_fields
    # The structure exactly as biotite builds it (Strategy A), incl. bonds if requested.
    structure = pdbx.get_structure(pdbx_file, include_bonds=include_bonds, **kwargs)

    # foldParse's exact f64 coords for every source row, and — via the index probe run
    # through the SAME filtering — which rows survived, in biotite's output order.
    block = _resolve_block(pdbx_file, data_block)
    atom_site = block["atom_site"]
    source = np.stack([atom_site[c].as_array(np.float64) for c in _CARTN], axis=1)
    probe = pdbx.get_structure(_probe_block(block), include_bonds=False, **kwargs)
    index = np.rint(probe.coord[..., 0]).astype(np.int64)  # (...) same shape as coords
    coord_f64 = source[index]  # (n,3) for a model, (depth,n,3) for a stack

    _attach_f64(structure, coord_f64)
    return structure
