#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Smoke test for the FASTA/MSA sequence reader exposed via PyO3."""

import numpy as np

import foldparse as fp

for name in ("parse_fasta", "encode_sequence", "PROTEIN_ALPHABET"):
    assert hasattr(fp, name), f"missing: {name}"

# Multi-record parse with a wrapped sequence -> list of (header, sequence) tuples.
recs = fp.parse_fasta(">seq1 desc\nACDE\nFGHI\n>seq2\nKLMN\n")
assert recs == [("seq1 desc", "ACDEFGHI"), ("seq2", "KLMN")], recs

# The shipped 20-AA alphabet, and encoding to a numpy uint8 token array.
assert fp.PROTEIN_ALPHABET == "ACDEFGHIKLMNPQRSTVWY"
tok = fp.encode_sequence("ACY-X", fp.PROTEIN_ALPHABET, 20)
assert isinstance(tok, np.ndarray) and tok.dtype == np.uint8
assert list(tok) == [0, 1, 19, 20, 20]  # A=0, C=1, Y=19; gap and X -> unknown (20)

# Malformed input (residue data before the first header) -> ValueError.
try:
    fp.parse_fasta("ACDE\n>a\nFG\n")
    raise AssertionError("expected ValueError on data-before-header")
except ValueError:
    pass

# Parse then encode.
recs = fp.parse_fasta(">p\nMKV\n")
assert list(fp.encode_sequence(recs[0][1], fp.PROTEIN_ALPHABET, 20)) == [10, 8, 17]

# a3m: lowercase insertion columns dropped -> a rectangular alignment.
a3m = fp.parse_a3m(">q\nACDEF\n>h\nAggC-EF\n")
assert a3m == [("q", "ACDEF"), ("h", "AC-EF")], a3m

# Stockholm: multi-block concatenation, markup skipped, // terminates.
sto = fp.parse_stockholm("# STOCKHOLM 1.0\ns1 ACDE\ns2 FGHI\n\ns1 KLMN\ns2 PQRS\n//\n")
assert sto == [("s1", "ACDEKLMN"), ("s2", "FGHIPQRS")], sto
# A multi-family file is refused, not cut to its first family.
try:
    fp.parse_stockholm("s1 ACDE\n//\ns9 KLMN\n//\n")
except ValueError as e:
    assert "more than one Stockholm alignment" in str(e), e
else:
    raise AssertionError("a second Stockholm family must raise")

# encode_msa -> a (n, cols) uint8 matrix; the gap '-' is token 20 in MSA_ALPHABET.
assert fp.MSA_ALPHABET == "ACDEFGHIKLMNPQRSTVWY-"
mat = fp.encode_msa([row[1] for row in a3m], fp.MSA_ALPHABET, 21)
assert isinstance(mat, np.ndarray) and mat.shape == (2, 5) and mat.dtype == np.uint8
assert mat.tolist() == [[0, 1, 2, 3, 4], [0, 1, 20, 3, 4]], mat.tolist()

# Writable arrays, and the empty cases keep their dtype and shape.
mat[0, 0] = 7
assert mat[0, 0] == 7
empty = fp.encode_sequence("", fp.PROTEIN_ALPHABET, 20)
assert empty.dtype == np.uint8 and empty.shape == (0,), (empty.dtype, empty.shape)
blank = fp.encode_msa(["", ""], fp.MSA_ALPHABET, 21)
assert blank.dtype == np.uint8 and blank.shape == (2, 0), (blank.dtype, blank.shape)

# A ragged MSA raises ValueError.
try:
    fp.encode_msa(["ACDE", "FG"], fp.MSA_ALPHABET, 21)
    raise AssertionError("expected ValueError on ragged MSA")
except ValueError:
    pass

print("smoke_seq: all sequence + MSA checks passed")
