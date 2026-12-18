#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
#
# install-lint-tools.sh DIR: install the lint tools `make lint` runs, at the versions the house
# standards name, into DIR/bin (x86_64 Linux): shellcheck and shfmt from their release binaries,
# each checked against its sha256 below; yamllint and zizmor from scripts/lint-requirements.txt
# (hashed wheels) into DIR/venv; rumdl by cargo, --locked. ruff is scripts/ruff.sh's.
set -eu

[ $# -eq 1 ] || {
  echo "usage: $0 DIR" >&2
  exit 2
}
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1/bin"
dir=$(cd "$1" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

SHELLCHECK=v0.11.0
SHELLCHECK_SHA256=8c3be12b05d5c177a04c29e3c78ce89ac86f1595681cab149b65b97c4e227198
SHFMT=v3.14.1
SHFMT_SHA256=76e77641faa025814b77f153b29796b8e6fa2fca03e0c76a691608b86c7ea7bf
RUMDL=0.3.4

# fetch URL FILE SHA256: download URL to FILE in $tmp and refuse it unless the hash matches.
fetch() {
  curl -sSfL -o "$tmp/$2" "$1"
  printf '%s  %s\n' "$3" "$tmp/$2" | sha256sum -c --quiet -
}

fetch "https://github.com/koalaman/shellcheck/releases/download/$SHELLCHECK/shellcheck-$SHELLCHECK.linux.x86_64.tar.xz" \
  shellcheck.tar.xz "$SHELLCHECK_SHA256"
tar -xJf "$tmp/shellcheck.tar.xz" -C "$tmp"
install -m 755 "$tmp/shellcheck-$SHELLCHECK/shellcheck" "$dir/bin/shellcheck"

fetch "https://github.com/mvdan/sh/releases/download/$SHFMT/shfmt_${SHFMT}_linux_amd64" \
  shfmt "$SHFMT_SHA256"
install -m 755 "$tmp/shfmt" "$dir/bin/shfmt"

python3 -m venv "$dir/venv"
"$dir/venv/bin/python" -m pip install --quiet --disable-pip-version-check \
  --require-hashes --only-binary :all: -r "$root/scripts/lint-requirements.txt"
ln -sf "$dir/venv/bin/yamllint" "$dir/venv/bin/zizmor" "$dir/bin/"

cargo +1.100.0 install --locked --quiet --root "$dir" rumdl --version "$RUMDL"

for t in shellcheck shfmt yamllint zizmor rumdl; do
  printf '%s: %s\n' "$t" "$("$dir/bin/$t" --version 2>&1 | grep -m1 -E '[0-9]+\.[0-9]+')"
done
