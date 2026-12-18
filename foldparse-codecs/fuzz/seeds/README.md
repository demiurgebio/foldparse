# Fuzz seeds

`make fuzz-seed` copies `seeds/<target>/` into the gitignored working corpus
`../corpus/<target>/`, so a target starts from a known set rather than from nothing.
Seeds are the raw bytes libFuzzer feeds the target; for `arbitrary`-typed targets they
decode via `Arbitrary`.

Only the hand-written seeds of `mmcif_parse`, `pdb_parse`, `hybrid_36_roundtrip` and
`seq_parse` are tracked.

Do **not** vendor bytes from the BinaryCIF specification's example files (no license) —
real seeds come from RCSB public-domain `.bcif` via `scripts/fetch-corpus.sh`, or are
hand-built clean-room.
