#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""oracle-decode.py — the mol* (ciftools) differential oracle, driven over a
whole BinaryCIF file.

This is the OUT-OF-PROCESS reference foldparse-binarycif is differentially
tested against (the L3 oracle). It is run at test time and its JSON output
compared to foldparse's decode — it is NEVER ported into Rust line-for-line. The
codec math is the `decode_cif_data` of the pinned ciftools package
(scripts/oracle-requirements.txt); this file only does the msgpack unwrap and the
category/column walk the reference decoder does not.

Setup (one time):
    python3.12 -m venv .venv-oracle && . .venv-oracle/bin/activate
    pip install -r scripts/oracle-requirements.txt

Usage:
    . .venv-oracle/bin/activate
    scripts/oracle-decode.py tests/data/bcif/1crn.bcif                # summary
    scripts/oracle-decode.py tests/data/bcif/1crn.bcif --json out.json # full dump
    scripts/oracle-decode.py tests/data/bcif/1crn.bcif --cat atom_site --col Cartn_x
"""

import argparse
import json
import sys

import msgpack
import numpy as np
from ciftools.binary.decoder import decode_cif_data


def _to_jsonable(arr):
    if isinstance(arr, np.ndarray):
        if arr.dtype == np.object_:
            return [str(x) for x in arr]
        return arr.tolist()
    return arr


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("bcif")
    ap.add_argument("--json", metavar="PATH", help="dump every decoded column to JSON")
    ap.add_argument("--cat", help="restrict to one category (e.g. atom_site)")
    ap.add_argument("--col", help="restrict to one column (requires --cat)")
    ap.add_argument(
        "--msgpack",
        metavar="PATH",
        help="dump every decoded column as MessagePack (drives the Rust differential)",
    )
    args = ap.parse_args()

    decode = decode_cif_data
    with open(args.bcif, "rb") as fh:
        f = msgpack.unpackb(fh.read(), raw=False)

    out = {"version": f.get("version"), "encoder": f.get("encoder"), "dataBlocks": []}
    for block in f["dataBlocks"]:
        b = {"header": block.get("header"), "categories": {}}
        for cat in block["categories"]:
            name = cat["name"].lstrip("_")
            if args.cat and name != args.cat:
                continue
            cols = {}
            for col in cat["columns"]:
                if args.col and col["name"] != args.col:
                    continue
                try:
                    values = decode(col["data"])
                    entry = {"rowCount": cat["rowCount"], "values": _to_jsonable(values)}
                    if col.get("mask") is not None:
                        entry["mask"] = _to_jsonable(decode(col["mask"]))
                except Exception as exc:  # noqa: BLE001  # oracle itself could not decode this column
                    entry = {"rowCount": cat["rowCount"], "error": str(exc)}
                cols[col["name"]] = entry
            b["categories"][name] = cols
        out["dataBlocks"].append(b)

    if args.json:
        with open(args.json, "w") as fh:
            json.dump(out, fh, indent=1, default=_to_jsonable)
        print(f"wrote {args.json}")
        return

    if args.msgpack:
        with open(args.msgpack, "wb") as fh:
            fh.write(
                msgpack.packb(out, default=lambda o: o.item() if hasattr(o, "item") else str(o))
            )
        print(f"wrote {args.msgpack}")
        return

    # human summary: block / category / column counts + one sample value each
    for b in out["dataBlocks"]:
        print(f"data_{b['header']}")
        for cname, cols in b["categories"].items():
            print(f"  _{cname}  ({len(cols)} cols)")
            for colname, e in cols.items():
                vals = e["values"]
                sample = vals[:3] if isinstance(vals, list) else vals
                print(f"    {colname:<22} n={len(vals):<7} {sample}")


if __name__ == "__main__":
    sys.exit(main())
