// SPDX-License-Identifier: BSD-3-Clause
//! `parse(to_mmcif(a)) == a` for the `AtomArray` of every corpus file, every row
//! (`atom_array_rows`, so an ensemble's models as one array), read through the
//! BinaryCIF path. Skips a file when the gitignored corpus is absent, unless
//! `FOLDPARSE_REQUIRE_CORPUS=1`.
#![allow(
    clippy::expect_used,
    clippy::large_stack_frames,
    clippy::unwrap_used,
    reason = "the corpus helpers outside #[test] functions unwrap, and the test holds two arrays \
              on the host stack; a bad corpus file fails the test"
)]

use foldparse_mmcif::{AtomArray, atom_array_rows, parse, to_mmcif};

const CORPUS: [&str; 10] = [
    "1ake", "1bna", "1crn", "1ehz", "1l2y", "1m4x", "1tqn", "2buk", "4hhb", "5cmd",
];

fn corpus(id: &str) -> Option<Vec<u8>> {
    let path = format!(
        "{}/../tests/data/bcif/{id}.bcif",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            assert!(
                std::env::var("FOLDPARSE_REQUIRE_CORPUS").as_deref() != Ok("1"),
                "FOLDPARSE_REQUIRE_CORPUS=1 and {path} is unreadable: {e}"
            );
            None
        }
    }
}

fn from_bcif(bytes: &[u8]) -> AtomArray {
    let file = foldparse_binarycif::File::from_bytes(bytes).expect("decode .bcif");
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    foldparse_binarycif::atom_array_rows(atoms).expect("build AtomArray")
}

#[test]
fn corpus_round_trips_through_mmcif_text() {
    let mut read = 0;
    for id in CORPUS {
        let Some(bytes) = corpus(id) else {
            eprintln!("skipping {id}: corpus absent");
            continue;
        };
        let a = from_bcif(&bytes);
        let text = to_mmcif(&a, id).expect("write mmCIF");
        let doc = parse(&text).expect("parse mmCIF");
        let atoms = doc
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap();
        let back = atom_array_rows(atoms).expect("read mmCIF");
        assert!(back == a, "{id}: parse(to_mmcif(a)) != a");
        read += 1;
    }
    eprintln!("{read} of {} corpus files round-tripped", CORPUS.len());
}
