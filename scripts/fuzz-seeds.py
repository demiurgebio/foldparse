#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""fuzz-seeds.py — (re)generate the cargo-fuzz seed corpus for foldparse-codecs.

The fuzz `corpus/` dir is gitignored (regenerable), so seeds are not tracked;
this rebuilds them from two sources:

  * real EncodedData — every column's {encoding, data} from each .bcif in
    tests/data/bcif/ (needs the corpus: scripts/fetch-corpus.sh), seeding the
    full bytes->decode path with chains PDB ships, and
  * float-codec bootstraps — hand-built FixedPoint / IntervalQuantization chains,
    so the fuzzer reaches these codecs whatever the fetched files hold.

Run under the oracle venv (which has msgpack):
    .venv-oracle/bin/python scripts/fuzz-seeds.py
"""

import glob
import os
import struct

import msgpack

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BCIF = os.path.join(ROOT, "tests", "data", "bcif")
CORPUS = os.path.join(ROOT, "foldparse-codecs", "fuzz", "corpus")
MP_DIR = os.path.join(CORPUS, "msgpack_decode")
ED_DIR = os.path.join(CORPUS, "bcif_decode")


def le_i32(vs):
    return b"".join(struct.pack("<i", v) for v in vs)


# FixedPoint / IntervalQuantization chains.
BOOTSTRAPS = {
    "seed-fixedpoint-f64.mp": {
        "encoding": [
            {"kind": "FixedPoint", "factor": 100.0, "srcType": 33},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([100, 250, -75, 0, 1000]),
    },
    "seed-fixedpoint-f32.mp": {
        "encoding": [
            {"kind": "FixedPoint", "factor": 1000.0, "srcType": 32},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([1234, -5678, 0, 42]),
    },
    "seed-intervalq-f64.mp": {
        "encoding": [
            {"kind": "IntervalQuantization", "min": 0.0, "max": 1.0, "numSteps": 4, "srcType": 33},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([0, 1, 2, 3]),
    },
    "seed-intervalq-f32.mp": {
        "encoding": [
            {
                "kind": "IntervalQuantization",
                "min": -1.5,
                "max": 1.5,
                "numSteps": 256,
                "srcType": 32,
            },
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([0, 128, 255, 64]),
    },
    "seed-delta-fixedpoint.mp": {  # decode reverse: ByteArray -> Delta -> FixedPoint
        "encoding": [
            {"kind": "FixedPoint", "factor": 100.0, "srcType": 33},
            {"kind": "Delta", "origin": 0, "srcType": 3},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([100, 5, 5, -3]),
    },
    # ── Malformed-descriptor bootstraps: real .bcif columns are always well-formed,
    # so they exercise only the ACCEPTING paths. These land directly on the deep
    # REJECTING branches (the actual no-panic contract) that mutation reaches only
    # by luck. Pure hand-built data — fully clean-room.
    "seed-bad-ip-sentinel-no-residual.mp": {  # IntegerPacking: stream ends on a sentinel
        "encoding": [
            {"kind": "IntegerPacking", "byteCount": 1, "srcSize": 1, "isUnsigned": False},
            {"kind": "ByteArray", "type": 1},
        ],
        "data": bytes(
            [127, 127]
        ),  # two sentinels, no terminating residual -> SentinelWithoutResidual
    },
    "seed-bad-ip-output-overrun.mp": {  # IntegerPacking: srcSize smaller than decoded count
        "encoding": [
            {"kind": "IntegerPacking", "byteCount": 1, "srcSize": 1, "isUnsigned": False},
            {"kind": "ByteArray", "type": 1},
        ],
        "data": bytes([1, 2, 3]),  # 3 values but srcSize=1 -> OutputOverrun / SrcSizeMismatch
    },
    "seed-bad-rle-count-mismatch.mp": {  # RunLength: Sigma(count) != srcSize
        "encoding": [
            {"kind": "RunLength", "srcType": 3, "srcSize": 99},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([7, 3]),  # value 7, count 3 -> Sigma=3 != srcSize 99
    },
    "seed-bad-rle-zero-count.mp": {  # RunLength: a zero (non-positive) run count
        "encoding": [
            {"kind": "RunLength", "srcType": 3, "srcSize": 0},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([7, 0]),  # count 0 -> NonPositiveCount
    },
    "seed-bad-fp-zero-factor.mp": {  # FixedPoint: factor 0 -> the factor guard
        "encoding": [
            {"kind": "FixedPoint", "factor": 0.0, "srcType": 33},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([1, 2, 3]),  # factor <= 0 -> NonFiniteFactor
    },
    "seed-bad-fp-subnormal-factor.mp": {  # FixedPoint: subnormal factor -> a quotient overflows
        "encoding": [
            {"kind": "FixedPoint", "factor": 5e-324, "srcType": 33},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([1, 2, 3]),  # i32::MIN / 5e-324 == -inf -> NonFiniteFactor
    },
    "seed-bad-iq-index-oob.mp": {  # IntervalQuantization: step index >= numSteps
        "encoding": [
            {"kind": "IntervalQuantization", "min": 0.0, "max": 1.0, "numSteps": 4, "srcType": 33},
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([0, 4, 9]),  # 4 and 9 are outside [0, numSteps-1] -> IndexOutOfRange
    },
    "seed-bad-iq-span-overflow.mp": {  # IntervalQuantization: max-min overflows to non-finite
        "encoding": [
            {
                "kind": "IntervalQuantization",
                "min": -1e308,
                "max": 1e308,
                "numSteps": 4,
                "srcType": 33,
            },
            {"kind": "ByteArray", "type": 3},
        ],
        "data": le_i32([0, 1, 2]),  # span 2e308 -> +inf step -> NonFiniteInterval
    },
}


def main():
    os.makedirs(MP_DIR, exist_ok=True)
    os.makedirs(ED_DIR, exist_ok=True)
    files = sorted(glob.glob(os.path.join(BCIF, "*.bcif")))
    if not files:
        print(f"no .bcif in {BCIF} — run scripts/fetch-corpus.sh first")

    # msgpack_decode: whole real files exercise the reader broadly. One file per
    # size-magnitude keeps container-nesting/length diversity without seeding the
    # entire 1.6 GB fetch (libFuzzer loads the whole corpus at startup).
    mp_pick = {}
    for path in files:
        mp_pick.setdefault(os.path.getsize(path).bit_length(), path)
    for path in sorted(mp_pick.values()):
        with open(path, "rb") as fh:
            data = fh.read()
        with open(os.path.join(MP_DIR, os.path.basename(path)), "wb") as out:
            out.write(data)
    n_mp = len(mp_pick)

    # bcif_decode: real columns DEDUPLICATED BY ENCODING-CHAIN SIGNATURE.
    #
    # Decoder coverage follows the signature — the ordered codec chain plus its
    # branch-relevant params (byteCount, isUnsigned, srcType, type) — not the PDB
    # entry. RCSB's encoder is deterministic, so the whole archive collapses to
    # a couple dozen signatures (measured: 130,796 columns -> 13 signatures). Writing
    # every column produced a 1.6M-file / 7.4 GB corpus that libFuzzer must load
    # WHOLESALE at startup — an OOM hazard, for zero extra coverage.
    #
    # We keep one exemplar per (signature, size-magnitude) bucket: signature gives
    # branch diversity, the size bucket gives length diversity (short vs long runs,
    # narrow vs wide packing). Memory stays bounded — we never hold the full corpus.
    PER_BUCKET = 40
    PER_BUCKET_RARE = 600  # Delta/RunLength chains: rare in the archive, branch-rich
    keep = {}
    n_cols = 0
    for path in files:
        with open(path, "rb") as fh:
            doc = msgpack.unpackb(fh.read(), raw=False)
        for blk in doc["dataBlocks"]:
            for cat in blk["categories"]:
                for col in cat["columns"]:
                    ed = col["data"]
                    sig = tuple(
                        (
                            e.get("kind"),
                            e.get("byteCount"),
                            e.get("isUnsigned"),
                            e.get("srcType"),
                            e.get("type"),
                        )
                        for e in ed["encoding"]
                    )
                    blob = msgpack.packb(ed)
                    # Keep up to PER_BUCKET exemplars per (signature, size-magnitude).
                    # The signature fixes WHICH codecs run; the branches INSIDE them
                    # are value-dependent (overflow paths, run boundaries, width
                    # transitions), so a single exemplar per bucket loses real
                    # coverage. Generous here, then `cargo fuzz cmin` reduces this to
                    # the true minimal cover — cmin measures redundancy, we don't guess.
                    # Signature-aware cap. StringArray/ByteArray columns dominate the
                    # archive (~86k + ~26k per 200 files) while the branch-rich
                    # Delta -> RunLength chains are only ~2.5k — a flat cap therefore
                    # UNDER-samples exactly the two codecs whose branches are most
                    # value-dependent (measured: delta.rs 100% -> 76%, run_length
                    # 96% -> 83% under a flat cap). Sample those chains far deeper.
                    kinds = {e[0] for e in sig}
                    cap = PER_BUCKET_RARE if (kinds & {"Delta", "RunLength"}) else PER_BUCKET
                    bucket = keep.setdefault((sig, len(blob).bit_length()), [])
                    if len(bucket) < cap:
                        bucket.append(blob)
                    n_cols += 1

    n = 0
    sig_ids = {}
    for (sig, mag), blobs in sorted(keep.items(), key=lambda kv: (str(kv[0][0]), kv[0][1])):
        sid = sig_ids.setdefault(sig, len(sig_ids))
        for j, blob in enumerate(blobs):
            with open(os.path.join(ED_DIR, f"sig{sid:02d}-m{mag:02d}-{j:02d}.mp"), "wb") as out:
                out.write(blob)
            n += 1
    print(f"  bcif_decode: {n_cols} real columns -> {len(sig_ids)} signatures, {n} exemplars")
    for name, ed in BOOTSTRAPS.items():
        with open(os.path.join(ED_DIR, name), "wb") as out:
            out.write(msgpack.packb(ed))

    print(
        f"seeds: {n_mp} size-diverse files (of {len(files)}) -> msgpack_decode; "
        f"{n} signature exemplars + {len(BOOTSTRAPS)} bootstraps -> bcif_decode"
    )


if __name__ == "__main__":
    main()
