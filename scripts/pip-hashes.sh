#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
#
# pip-hashes.sh NAME==VERSION ...: print each pin as a hashed requirement, with the sha256 of
# every wheel PyPI holds for that version that CPython 3.12 or later can install (cp312 and
# up, abi3, py3); no sdist, so pip never builds a pinned package from source. Paste the
# output under a requirements file's header to bump it. Reads PyPI's JSON API; needs curl
# and jq.
set -eu

[ $# -gt 0 ] || {
  echo "usage: $0 NAME==VERSION ..." >&2
  exit 2
}
for pin in "$@"; do
  name=${pin%%==*}
  version=${pin#*==}
  [ "$name" != "$pin" ] && [ -n "$name" ] && [ -n "$version" ] || {
    echo "pip-hashes: $pin is not NAME==VERSION" >&2
    exit 2
  }
  hashes=$(curl -sSf "https://pypi.org/pypi/$name/$version/json" | jq -r '
    .urls[]
    | select(.packagetype == "bdist_wheel")
    | (.filename | rtrimstr(".whl") | split("-")) as $tag
    | select($tag[-2] == "abi3"
        or ($tag[-3] | test("(^|[.])py3([.]|$)"))
        or ($tag[-3] | test("^cp3(1[2-9]|[2-9][0-9])")))
    | .digests.sha256' | sort -u)
  [ -n "$hashes" ] || {
    echo "pip-hashes: no wheel of $pin for CPython 3.12 or later" >&2
    exit 1
  }
  printf '%s' "$pin"
  for h in $hashes; do
    printf ' \\\n    --hash=sha256:%s' "$h"
  done
  printf '\n'
done
