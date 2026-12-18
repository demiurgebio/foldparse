#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# build-wheel-manylinux.sh OUTDIR — build the foldparse abi3 wheel and the sdist inside a
# manylinux2014 container, so the wheel is tagged manylinux2014 (glibc 2.17) and not the
# build host's glibc. Runs INSIDE the container, which the `wheel` job in ci.yml starts.
#
# The toolchain is the one rust-toolchain.toml pins, installed minimal (no rustfmt, clippy
# or cross targets: this builds, it does not lint), with rust-src for the standard
# library's lock, from which the notices name the crates std links. maturin audits the wheel against the
# manylinux2014 policy and fails the build when it does not fit. Both archives carry the
# third-party notices of what the wheel links, checked as in build-python-dist.sh.
# Uploads nothing.
set -eu

out=${1:?usage: build-wheel-manylinux.sh OUTDIR}
root=$(cd "$(dirname "$0")/.." && pwd)

channel=$(awk -F'"' '/^channel *=/ { print $2; exit }' "$root/rust-toolchain.toml")
[ -n "$channel" ] || {
  echo "build-wheel-manylinux: no channel in rust-toolchain.toml" >&2
  exit 2
}

# This builds what is uploaded, so rustup-init and maturin are pinned: rustup-init by
# version and checksum, maturin by the exact version scripts/python-requirements.txt names.
rustup_version=1.29.3
rustup_sha256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
maturin=$(grep '^maturin==' "$root/scripts/python-requirements.txt") || {
  echo "build-wheel-manylinux: no maturin pin in scripts/python-requirements.txt" >&2
  exit 2
}

if ! command -v rustup >/dev/null 2>&1; then
  init=/tmp/rustup-init
  curl --proto '=https' --tlsv1.2 -sSf -o "$init" \
    "https://static.rust-lang.org/rustup/archive/$rustup_version/x86_64-unknown-linux-gnu/rustup-init"
  echo "$rustup_sha256  $init" | sha256sum -c -
  chmod +x "$init"
  "$init" -y --default-toolchain none --profile minimal
fi
PATH="$HOME/.cargo/bin:$PATH"
rustup toolchain install "$channel" --profile minimal --component rust-src
RUSTUP_TOOLCHAIN=$channel
export RUSTUP_TOOLCHAIN

py=/opt/python/cp312-cp312/bin/python
"$py" -m venv /tmp/build-venv
/tmp/build-venv/bin/pip install --quiet --disable-pip-version-check "$maturin"

# The home directory, the cargo registry and the checkout path stay out of the extension's
# panic and debug strings, as in build-python-dist.sh.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$root=/foldparse"
export RUSTFLAGS

mkdir -p "$out"
sh "$root/scripts/third-party-notices.sh" write "$root/foldparse-python/THIRD-PARTY-NOTICES"
cd "$root/foldparse-python"
/tmp/build-venv/bin/maturin build --release --locked --sdist --compatibility manylinux2014 -o "$out"

for whl in "$out"/*.whl; do
  case $whl in
    *-manylinux2014_*.whl | *-manylinux_2_17_*manylinux2014_*.whl) echo "build-wheel-manylinux: $(basename "$whl")" ;;
    *)
      echo "build-wheel-manylinux: $(basename "$whl") is not tagged manylinux2014" >&2
      exit 1
      ;;
  esac
done
sh "$root/scripts/third-party-notices.sh" check "$out"
