// SPDX-License-Identifier: BSD-3-Clause
//! Shared by the corpus tests.

/// The bytes of `tests/data/bcif/{id}.bcif`, or `None` when the corpus is absent.
/// With `FOLDPARSE_REQUIRE_CORPUS=1` an absent file panics instead.
pub(crate) fn corpus(id: &str) -> Option<Vec<u8>> {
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
