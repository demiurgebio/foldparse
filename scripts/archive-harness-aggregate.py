#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Aggregate per-(batch,test) reports from archive-harness.sh into one table per
test, and set exit status to PASS/FAIL.

Usage: archive-harness-aggregate.py <state_dir> <test> <total_batches>
  <test> in {decode-scan, roundtrip, file-roundtrip, conformance}

Exit code 0 = pass (no errors/mismatches/disagreements), 1 = fail. Each batch
writes `<state>/<batch>.<test>.report` (the stdout of the matching example); we
sum the numbers across all such reports for the requested test.
"""

import glob
import os
import re
import sys
from collections import defaultdict

state, test, total = sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 0
reps = sorted(glob.glob(os.path.join(state, f"*.{test}.report")))


def ints(pattern, text, n=1):
    m = re.search(pattern, text)
    return tuple(int(g) for g in m.groups()) if m else (0,) * n


def read(path):
    with open(path, errors="replace") as f:
        return f.read()


if test == "decode-scan":
    files = open_err = with_err = cols = col_err = 0
    for r in reps:
        t = read(r)
        f, oe, we = ints(
            r"files:\s*(\d+)\s*\|\s*files_open_error:\s*(\d+)\s*\|\s*files_with_error:\s*(\d+)",
            t,
            3,
        )
        c, ce = ints(r"columns decoded:\s*(\d+)\s*\|\s*column_decode_errors:\s*(\d+)", t, 2)
        files += f
        open_err += oe
        with_err += we
        cols += c
        col_err += ce
    fail = open_err + with_err + col_err
    print(f"## decode-scan — {len(reps)}/{total} batches")
    print(f"- files: {files} | open_error: {open_err} | files_with_error: {with_err}")
    print(f"- columns decoded: {cols} | column_decode_errors: {col_err}")
    print(f"- RESULT: {'PASS' if fail == 0 else f'FAIL ({fail} errors)'}")
    sys.exit(0 if fail == 0 else 1)

if test == "roundtrip":
    files = 0
    codec = defaultdict(lambda: [0, 0, 0])
    for r in reps:
        t = read(r)
        files += ints(r"files:\s*(\d+)", t)[0]
        for name in ("byte_array", "delta", "run_length"):
            a, m, e = ints(
                rf"{name}:\s*attempted\s*(\d+)\s*\|\s*mismatch\s*(\d+)\s*\|\s*error\s*(\d+)", t, 3
            )
            codec[name][0] += a
            codec[name][1] += m
            codec[name][2] += e
    mism = sum(c[1] for c in codec.values())
    print(f"## roundtrip — {len(reps)}/{total} batches")
    print(f"- files: {files}")
    for name in ("byte_array", "delta", "run_length"):
        a, m, e = codec[name]
        print(f"- {name}: attempted {a} | mismatch {m} | error {e}")
    print(f"- TOTAL mismatches: {mism}")
    print(f"- RESULT: {'PASS' if mism == 0 else f'FAIL ({mism} mismatches)'}")
    sys.exit(0 if mism == 0 else 1)

if test == "file-roundtrip":
    files = ok = mism = err = 0
    for r in reps:
        t = read(r)
        files += ints(r"files:\s*(\d+)", t)[0]
        ok += ints(r"ok:\s*(\d+)", t)[0]
        mism += ints(r"mismatch:\s*\*{0,2}(\d+)", t)[0]
        err += ints(r"error:\s*(\d+)", t)[0]
    print(f"## file-roundtrip — {len(reps)}/{total} batches")
    print(f"- files: {files} | ok: {ok} | mismatch: {mism} | error (undecodable): {err}")
    print(f"- RESULT: {'PASS' if mism == 0 else f'FAIL ({mism} mismatches)'}")
    sys.exit(0 if mism == 0 else 1)

if test == "conformance":
    files = compared = missing = fp_err = 0
    cls = defaultdict(lambda: [0, 0])
    ROW = re.compile(r"^\|\s*([A-Za-z][^|]*?)\s*\|\s*(\d+)\s*\|\s*(\d+)\s*\|")
    for r in reps:
        t = read(r)
        f, c, mi = ints(
            r"files:\s*(\d+)\s*\|\s*both-decoded & compared:\s*(\d+)\s*\|"
            r"\s*oracle-missing/undecodable:\s*(\d+)",
            t,
            3,
        )
        files += f
        compared += c
        missing += mi
        fp_err += ints(r"decode errors[^:]*:\s*(\d+)", t)[0]
        for line in t.splitlines():
            mm = ROW.match(line)
            if mm and "TOTAL" not in line and not mm.group(1).lower().startswith("disagreement"):
                cls[mm.group(1).strip()][0] += int(mm.group(2))
                cls[mm.group(1).strip()][1] += int(mm.group(3))
    cc = sum(v[0] for v in cls.values())
    cd = sum(v[1] for v in cls.values())
    print(f"## conformance — {len(reps)}/{total} batches")
    print(f"- files compared: {compared} | oracle-missing: {missing}", end="")
    print(f" | foldParse decode errors: {fp_err}")
    print(f"- columns compared: {cc} | columns disagreeing: {cd}")
    for label, (c, d) in sorted(cls.items()):
        print(f"  - {label}: {c} compared, {d} disagreeing")
    fail = cd + fp_err
    print(f"- RESULT: {'PASS' if fail == 0 else f'FAIL ({cd} disagreements, {fp_err} errors)'}")
    sys.exit(0 if fail == 0 else 1)

print(f"unknown test: {test}", file=sys.stderr)
sys.exit(2)
