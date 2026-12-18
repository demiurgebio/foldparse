# foldparse-msa

A reader for multiple sequence alignments (MSAs) in FASTA, A3M and Stockholm formats, the
alignment inputs that structure-prediction pipelines read. It encodes each sequence as integer
tokens. It does not read structures and does not connect to `AtomArray`. `no_std` with `alloc`,
no dependencies. Part of [foldParse](https://github.com/demiurgebio/foldparse).

`parse_fasta`, `parse_a3m` and `parse_stockholm` return records whose headers borrow from the
input. `parse_fasta` keeps case, so A3M insertion columns survive; `parse_a3m` keeps only the
match columns, so the rows line up; `parse_stockholm` reads one alignment and rejects a second
one after `//`. `alignment_width` checks that the rows have one width, and `encode` maps each
residue to its index in an alphabet (`PROTEIN_ALPHABET`, or `MSA_ALPHABET` with the gap as its
own token).

Malformed input returns an error. The parser is fuzzed; no formal proof covers this crate. Its
lints deny `unwrap`, `expect`, indexing and unchecked arithmetic; a lint is not a proof.

BSD-3-Clause. Copyright (c) 2026 Demiurge.
