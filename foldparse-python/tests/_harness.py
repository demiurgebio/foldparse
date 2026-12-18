# SPDX-License-Identifier: BSD-3-Clause
"""Shared skip handling for the smoke scripts.

Each smoke script degrades gracefully when the gitignored real-data corpus is absent, so
a fresh clone can still check that the module imports and the API is present. That is
useful locally and dishonest in CI: without a signal, a run where every substantive
check was skipped looks exactly like a run where they all passed.

`skip()` therefore always prints a machine-greppable `SKIP:` line, and honours
`FOLDPARSE_REQUIRE_CORPUS=1` by turning the skip into a failure. CI sets it, so a
missing corpus fails loudly instead of passing quietly.
"""

import os
import sys


def skip(what: str, reason: str) -> None:
    """Print a SKIP marker and exit 0 — or exit 1 if the corpus is required."""
    if os.environ.get("FOLDPARSE_REQUIRE_CORPUS") == "1":
        print(f"FAIL: {what} needs the corpus and FOLDPARSE_REQUIRE_CORPUS=1 is set ({reason})")
        sys.exit(1)
    print(f"SKIP: {what} — {reason}")
    sys.exit(0)
