#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
#
# make msrv: build each published library crate on the stable rustc its manifest
# states as rust-version, not on the Kani nightly that rust-toolchain.toml pins for
# everything else. A call to a standard-library item newer than that rustc fails
# here. Crates that state the same version are built together.
#
# The versions are read from the manifests (cargo metadata), never written twice,
# and each toolchain must be installed. This script installs nothing; it says what
# to install.
#
# Only the libraries are built: that is what a user of the crate compiles.
# Tests, doctests and dev-dependencies compile on the pinned nightly, but clippy's
# incompatible_msrv lint reads the same rust-version, so `make clippy` holds every
# target of these crates to their stated standard library too.
#
#   scripts/msrv.sh              build each crate on its stated toolchain
#   scripts/msrv.sh --toolchain  print the toolchain names only, one per line
#                                (CI installs them)
set -eu

mode=${1:-build}

CRATES="foldparse-msgpack foldparse-model foldparse-codecs
foldparse-binarycif foldparse-mmcif foldparse-pdb foldparse"

case $mode in
  --toolchain | build) ;;
  *)
    echo "msrv: unknown argument '$mode'" >&2
    exit 1
    ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

meta=$(cargo metadata --no-deps --format-version 1)

# One "toolchain crate" line per crate.
pairs=""
for crate in $CRATES; do
  version=$(printf '%s\n' "$meta" \
    | jq -r --arg n "$crate" '.packages[] | select(.name == $n) | .rust_version // ""')
  # rust-version "1.85" names the toolchain "1.85.0"; rustup does not alias the two.
  case $version in
    "")
      echo "msrv: $crate states no rust-version" >&2
      exit 1
      ;;
    *.*.*) toolchain=$version ;;
    *.*) toolchain=$version.0 ;;
    *)
      echo "msrv: $crate rust-version '$version' is not MAJOR.MINOR[.PATCH]" >&2
      exit 1
      ;;
  esac
  pairs="$pairs$toolchain $crate
"
done

toolchains=$(printf '%s' "$pairs" | awk '!seen[$1]++ { print $1 }')

if [ "$mode" = --toolchain ]; then
  printf '%s\n' "$toolchains"
  exit 0
fi

missing=""
for toolchain in $toolchains; do
  if ! rustup run "$toolchain" rustc --version >/dev/null 2>&1; then
    missing="$missing $toolchain"
  fi
done
if [ -n "$missing" ]; then
  echo "msrv: not installed:$missing. Install with:" >&2
  for toolchain in $missing; do
    echo "  rustup toolchain install $toolchain --profile minimal" >&2
  done
  exit 1
fi

for toolchain in $toolchains; do
  crates=$(printf '%s' "$pairs" \
    | awk -v t="$toolchain" '$1 == t { printf "%s%s", sep, $2; sep = " " }')
  echo "msrv: $crates on rustc $(rustup run "$toolchain" rustc --version | cut -d' ' -f2)"
  set --
  for crate in $crates; do
    set -- "$@" -p "$crate"
  done
  # Its own target dir, so a stable build never invalidates the nightly one.
  CARGO_TARGET_DIR="$root/target/msrv" cargo "+$toolchain" build --lib "$@"
done
