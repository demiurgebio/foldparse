// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz: StringArray `decode ∘ encode = id` over arbitrary row lists —
//! empty rows (the `-1` sentinel), repeats (dictionary reuse), and arbitrary
//! UTF-8. Coverage-guided sibling of `prop_string_array_roundtrip`. This is a
//! TESTED-tier codec (UTF-8/heap → no Lean proof), so this target plus the
//! differential sweep are its main correctness evidence. Oracle = roundtrip id.
#![no_main]

use foldparse_codecs::codecs::string_array;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|rows: Vec<String>| {
    if let Ok(enc) = string_array::encode(&rows) {
        // A dictionary that holds every row as its own entry, repeats and empty
        // strings too: the column encoder, which reads entries and not rows, writes
        // what the row encoder writes.
        let mut offsets = vec![0i32];
        let mut end = 0i32;
        for row in &rows {
            end = end.saturating_add(i32::try_from(row.len()).unwrap_or(i32::MAX));
            offsets.push(end);
        }
        let indices: Vec<i32> = (0i32..).take(rows.len()).collect();
        let by_entry = string_array::decode(&rows.concat(), &offsets, &indices)
            .and_then(|column| string_array::encode_string_column(&column));
        assert_eq!(
            by_entry.as_ref(),
            Ok(&enc),
            "string_array encode_string_column ≠ encode"
        );
        assert_eq!(
            string_array::decode(&enc.string_data, &enc.offsets, &enc.indices).map(|c| c.to_vec()),
            Ok(rows),
            "string_array decode∘encode ≠ id"
        );
    }
});
