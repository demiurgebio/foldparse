#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""m2-oracle-dump.py — batch-decode a .bcif corpus to per-file MessagePack for the
conformance sweep, in ONE Python process (not one-per-file).

Each `<corpus>/<id>.bcif` is decoded by the reference ciftools decoder (the
`decode_cif_data` of the pinned ciftools package, never ported) and written
to `<out>/<id>.mp` with the shape `oracle-decode.py --msgpack` emits:

    {version, encoder, dataBlocks:[{header,
      categories:{name:{col:{rowCount, values, [mask], [error]}}}}]}

A column the oracle cannot decode is recorded as `{rowCount, error}` so the sweep
skips it rather than aborting the whole file.

Run under the oracle venv:
    .venv-oracle/bin/python scripts/m2-oracle-dump.py <corpus_dir> <out_dir>
"""

import os
import sys

import msgpack
import numpy as np
from ciftools.binary.decoder import decode_cif_data


def _jsonable(arr):
    if isinstance(arr, np.ndarray):
        if arr.dtype == np.object_:
            return [str(x) for x in arr]
        return arr.tolist()
    return arr


def dump_one(decode, path):
    with open(path, "rb") as fh:
        f = msgpack.unpackb(fh.read(), raw=False)
    out = {"version": f.get("version"), "encoder": f.get("encoder"), "dataBlocks": []}
    for block in f["dataBlocks"]:
        b = {"header": block.get("header"), "categories": {}}
        for cat in block["categories"]:
            cols = {}
            for col in cat["columns"]:
                try:
                    entry = {
                        "rowCount": cat["rowCount"],
                        "values": _jsonable(decode(col["data"])),
                    }
                    if col.get("mask") is not None:
                        entry["mask"] = _jsonable(decode(col["mask"]))
                except Exception as exc:  # noqa: BLE001  # oracle could not decode this column
                    entry = {"rowCount": cat["rowCount"], "error": str(exc)}
                cols[col["name"]] = entry
            b["categories"][cat["name"].lstrip("_")] = cols
        out["dataBlocks"].append(b)
    return out


def main():
    if len(sys.argv) != 3:
        print("usage: m2-oracle-dump.py <corpus_dir> <out_dir>", file=sys.stderr)
        return 2
    corpus, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    decode = decode_cif_data
    files = sorted(f for f in os.listdir(corpus) if f.endswith(".bcif"))
    ok = err = 0
    for fn in files:
        stem = fn[:-5]
        try:
            doc = dump_one(decode, os.path.join(corpus, fn))
            with open(os.path.join(out, stem + ".mp"), "wb") as fh:
                fh.write(
                    msgpack.packb(
                        doc,
                        default=lambda o: o.item() if hasattr(o, "item") else str(o),
                    )
                )
            ok += 1
        except Exception as exc:  # noqa: BLE001  # whole-file failure (truncated, not msgpack, ...)
            err += 1
            print(f"  oracle FAILED {fn}: {exc}", file=sys.stderr)
    print(f"oracle dumped {ok}/{len(files)} files ({err} failed) -> {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
