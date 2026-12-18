// SPDX-License-Identifier: BSD-3-Clause
//! Shared by the corpus tests.

use std::path::Path;

/// The bytes of the corpus file at `path`, or `None` when it is absent.
/// With `FOLDPARSE_REQUIRE_CORPUS=1` an absent file panics instead.
pub(crate) fn read_corpus(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            assert!(
                std::env::var("FOLDPARSE_REQUIRE_CORPUS").as_deref() != Ok("1"),
                "FOLDPARSE_REQUIRE_CORPUS=1 and {} is unreadable: {e}",
                path.display()
            );
            None
        }
    }
}
