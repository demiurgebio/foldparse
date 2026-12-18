#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# third-party-notices.sh list | licence | write FILE | check DIR — the licence texts of
# what the foldparse extension module links: the crates of foldparse-python/Cargo.lock,
# and the Rust standard library with the crates it is built from.
#
#   list        the third-party crates linked into the module, one `name version` a line:
#               normal dependencies for every target, without proc-macros or build
#               scripts, which are not linked, and without this repository's crates; then
#               std and what it links for the host target, read from the pinned
#               toolchain's own lock (its rust-src component), each crate checked
#               against the standard library the toolchain ships. A crate of the
#               toolchain's own tree is versioned as rustc is.
#   licence     the wheel's licence expression: BSD-3-Clause and each crate's own.
#   write FILE  FILE gets, for each of those crates, a `== name version (licence)` line
#               and every licence, copying and notice file its package ships; a crate of
#               the toolchain's tree that ships none points to the toolchain's licence
#               texts, which close the file. A crate with neither is an error.
#   check DIR   DIR holds one wheel and one sdist; the crates each one's
#               THIRD-PARTY-NOTICES names must be exactly `list`, and the licence
#               expression of each one's metadata `licence`, or this fails.
#
# A toolchain bump changes std's lock, its crates or rustc's version, so the file of a
# build before it no longer checks.
# Needs cargo, the pinned toolchain's rust-src and the network the first time (cargo
# fetch); check needs unzip and tar.
set -eu
LC_ALL=C
export LC_ALL

root=$(cd "$(dirname "$0")/.." && pwd)
manifest="$root/foldparse-python/Cargo.toml"
# FILE or DIR, absolute: rustc and cargo run in the checkout, as rust-toolchain.toml
# pins them, wherever this is run from.
path=${2-}
case $path in '' | /*) ;; *) path="$(pwd)/$path" ;; esac
cd "$root"
sysroot=$(rustc --print sysroot)
host=$(rustc -vV | awk '/^host:/ { print $2 }')
rustc_version=$(rustc -vV | awk '/^release:/ { print $2 }')
library="$sysroot/lib/rustlib/src/rust/library"
licenses="$sysroot/share/doc/rust/licenses"
# The standard library as the toolchain is distributed: with backtraces, unwinding.
std_features=backtrace,panic-unwind
# What the toolchain ships for the host target that std does not link: the test harness
# and its crates, proc_macro, the profiler runtime, the sysroot crate and the shim
# that names std to crates built as part of it.
not_linked='getopts proc_macro profiler_builtins rustc_literal_escaper rustc_std_workspace_std sysroot test'

[ -f "$library/Cargo.lock" ] || {
  echo "third-party-notices: no rust-src in $sysroot; rustup component add rust-src" >&2
  exit 1
}

# `name version|licence|dir` lines of one cargo tree, sorted; dir is a path crate's
# directory and empty for a registry crate. A licence `A/B` is the old form of `A OR B`.
# A crate with no licence expression (a licence file only) is an error.
tree_crates() {
  lines=$(awk -F'|' '{
        split($1, p, " "); sub(/^v/, "", p[2]); l = $2; sub(/ \(\*\)$/, "", l)
        gsub(/ *\/ */, " OR ", l)
        if (l == "") { print "third-party-notices: " p[1] " " p[2] " has no licence expression" > "/dev/stderr"; bad = 1 }
        dir = ""; if (p[3] ~ /^\(\//) { dir = p[3]; sub(/^\(/, "", dir); sub(/\)$/, "", dir) }
        print p[1] " " p[2] "|" l "|" dir
    }
    END { exit bad }') || return 1
  printf '%s\n' "$lines" | sort -u -t'|' -k1,1
}

# The crates of foldparse-python/Cargo.lock: registry crates only.
lock_crates() {
  tree=$(cargo tree --manifest-path "$manifest" --locked -e normal,no-proc-macro --target all \
    --prefix none -f '{p}|{l}') || return 1
  crates=$(printf '%s\n' "$tree" | tree_crates) || return 1
  printf '%s\n' "$crates" | awk -F'|' '$3 == ""'
}

# std and what it links for the host, from the toolchain's lock; a path crate is the
# toolchain's own and takes rustc's version. Each must be a library the toolchain ships,
# and each library it ships must be one of them or in not_linked.
std_crates() {
  tree=$(cargo tree --manifest-path "$library/Cargo.toml" --locked -p std \
    --features "$std_features" --target "$host" -e normal,no-proc-macro \
    --prefix none -f '{p}|{l}') || return 1
  crates=$(printf '%s\n' "$tree" | tree_crates) || return 1
  crates=$(printf '%s\n' "$crates" | awk -F'|' -v v="$rustc_version" 'BEGIN { OFS = "|" }
        $3 != "" { split($1, p, " "); $1 = p[1] " " v } { print }')
  # The rust-std component's own file list: other components (rustc-dev) put their
  # libraries in the same directory.
  std_manifest="$sysroot/lib/rustlib/manifest-rust-std-$host"
  [ -f "$std_manifest" ] || {
    echo "third-party-notices: no $std_manifest" >&2
    return 1
  }
  shipped=$(grep '\.rlib$' "$std_manifest" | sed 's|.*/lib||; s|-[0-9a-f]*\.rlib$||' | sort -u)
  linked=$(printf '%s\n' "$crates" | awk '{ n = $1; gsub(/-/, "_", n); print n }' | sort -u)
  missing=$(printf '%s\n' "$linked" | while read -r n; do
    printf '%s\n' "$shipped" | grep -qx "$n" || printf '%s ' "$n"
  done)
  extra=$(printf '%s\n' "$shipped" | while read -r n; do
    # shellcheck disable=SC2086 # not_linked is a list of words
    printf '%s\n' "$linked" $not_linked | grep -qx "$n" || printf '%s ' "$n"
  done)
  if [ -n "$missing$extra" ]; then
    echo "third-party-notices: std's tree ($std_features) and the libraries the toolchain" >&2
    echo "ships for $host differ: not shipped: ${missing:-none}; not in the tree: ${extra:-none}" >&2
    return 1
  fi
  printf '%s\n' "$crates"
}

# Every crate, sorted; a crate in both trees once.
linked() {
  lock=$(lock_crates) || return 1
  std=$(std_crates) || return 1
  [ -n "$lock" ] || {
    echo "third-party-notices: cargo tree found no third-party crate" >&2
    return 1
  }
  printf '%s\n%s\n' "$lock" "$std" | sort -u -t'|' -k1,1
}

# The wheel's licence expression from `linked` lines: BSD-3-Clause, then each distinct
# crate licence, its alternatives sorted when it is a plain OR, in parentheses when it
# has more than one term.
expression() {
  awk -F'|' '{
        l = $2
        # One pair of parentheses around the whole of a plain OR says nothing.
        if (l ~ /^\([^()]*\)$/ && l !~ / AND | WITH /) l = substr(l, 2, length(l) - 2)
        if (l !~ /[()]| AND | WITH /) {
            n = split(l, t, / OR /)
            for (i = 2; i <= n; i++) for (j = i; j > 1 && t[j - 1] > t[j]; j--) {
                s = t[j]; t[j] = t[j - 1]; t[j - 1] = s
            }
            l = t[1]; for (i = 2; i <= n; i++) l = l " OR " t[i]
        }
        if (l ~ / /) l = "(" l ")"
        print l
    }' | sort -u | awk 'BEGIN { e = "BSD-3-Clause" } $0 != "BSD-3-Clause" { e = e " AND " $0 } END { print e }'
}

# The crates a notices file names, sorted.
named() {
  awk '/^== / { print $2 " " $3 }' | sort
}

# The licence, copying and notice files in directory $1.
licence_files() {
  find "$1" -maxdepth 1 -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' \
    -o -iname 'notice*' -o -iname 'copyright*' \) | sort
}

case ${1-} in
  list)
    crates=$(linked)
    printf '%s\n' "$crates" | cut -d'|' -f1
    ;;
  licence)
    crates=$(linked)
    printf '%s\n' "$crates" | expression
    ;;
  write)
    [ -n "$path" ] || {
      echo "usage: third-party-notices.sh write FILE" >&2
      exit 2
    }
    out=$path
    cargo fetch --manifest-path "$manifest" --locked
    cargo fetch --manifest-path "$library/Cargo.toml" --locked
    crates=$(linked)
    cargo_home=${CARGO_HOME:-$HOME/.cargo}
    # The licences the toolchain's own crates name, whose texts close the file.
    ids=$(printf '%s\n' "$crates" | awk -F'|' '$3 != "" { print $2 }' \
      | tr '()' '  ' | tr ' ' '\n' | grep -v -e '^$' -e '^AND$' -e '^OR$' -e '^WITH$' | sort -u)
    for id in $ids; do
      [ -f "$licenses/$id.txt" ] || {
        echo "third-party-notices: the toolchain ships no text of $id in $licenses" >&2
        exit 1
      }
    done
    tmp="$out.tmp"
    {
      echo "Third-party software linked into the foldparse extension module, with the"
      echo "licence and notice files each package ships: the crates of Cargo.lock, and the"
      echo "Rust standard library of rustc $rustc_version with the crates it is built from."
      printf '%s\n' "$crates" | while IFS='|' read -r crate licence dir; do
        name=${crate% *}
        version=${crate#* }
        files=
        if [ -n "$dir" ]; then
          # The toolchain's own crate: its files, or its parent's up to library/.
          d=$dir
          while [ -z "$files" ] && [ "$d" != "$library" ] && [ "$d" != / ]; do
            files=$(licence_files "$d")
            d=$(dirname "$d")
          done
        else
          src=$(find "$cargo_home/registry/src" -mindepth 2 -maxdepth 2 -type d -name "$name-$version" | head -n 1)
          [ -n "$src" ] || {
            echo "third-party-notices: no source for $name $version" >&2
            exit 1
          }
          files=$(licence_files "$src")
          [ -n "$files" ] || {
            echo "third-party-notices: $name $version ships no licence file" >&2
            exit 1
          }
        fi
        echo
        echo "== $name $version ($licence)"
        if [ -z "$files" ]; then
          echo
          echo "-- part of the Rust standard library; its licence texts are those of the Rust"
          echo "   toolchain, at the end of this file"
        fi
        # One path a line: a home directory may hold a space.
        printf '%s\n' "$files" | while IFS= read -r f; do
          [ -n "$f" ] || continue
          echo
          echo "-- $(basename "$f")"
          echo
          cat "$f"
        done
      done
      echo
      echo "## The Rust toolchain's licence texts (rustc $rustc_version, share/doc/rust/licenses)"
      for id in $ids; do
        echo
        echo "-- $id.txt"
        echo
        cat "$licenses/$id.txt"
      done
    } >"$tmp"
    mv "$tmp" "$out"
    echo "third-party-notices: $(named <"$out" | wc -l) crates in $out"
    ;;
  check)
    [ -n "$path" ] || {
      echo "usage: third-party-notices.sh check DIR" >&2
      exit 2
    }
    dir=$path
    whl=$(ls "$dir"/*.whl)
    sdist=$(ls "$dir"/*.tar.gz)
    base=$(basename "$sdist" .tar.gz)
    crates=$(linked)
    want=$(printf '%s\n' "$crates" | cut -d'|' -f1)
    expr=$(printf '%s\n' "$crates" | expression)
    # same ARCHIVE NAMED: fail, with the difference, unless NAMED is the linked list.
    same() {
      [ "$2" = "$want" ] && return 0
      echo "third-party-notices: the $1's THIRD-PARTY-NOTICES and the linked crates differ (< linked, > $1):" >&2
      work=$(mktemp -d)
      printf '%s\n' "$want" >"$work/linked"
      printf '%s\n' "$2" >"$work/$1"
      diff "$work/linked" "$work/$1" >&2 || true
      rm -rf "$work"
      exit 1
    }
    # licensed ARCHIVE METADATA: fail unless METADATA's License-Expression is expr.
    licensed() {
      got=$(printf '%s\n' "$2" | sed -n 's/^License-Expression: //p')
      [ "$got" = "$expr" ] && return 0
      echo "third-party-notices: the $1's License-Expression is not what it links" >&2
      echo "  has:    ${got:-none}" >&2
      echo "  wanted: $expr (foldparse-python/pyproject.toml, license)" >&2
      exit 1
    }
    same wheel "$(unzip -p "$whl" '*.dist-info/licenses/THIRD-PARTY-NOTICES' | named)"
    same sdist "$(tar -xzOf "$sdist" "$base/THIRD-PARTY-NOTICES" | named)"
    licensed wheel "$(unzip -p "$whl" '*.dist-info/METADATA')"
    licensed sdist "$(tar -xzOf "$sdist" "$base/PKG-INFO")"
    echo "third-party-notices: the wheel and the sdist name the $(printf '%s\n' "$want" | wc -l) linked crates and their licences"
    ;;
  *)
    echo "usage: third-party-notices.sh list | licence | write FILE | check DIR" >&2
    exit 2
    ;;
esac
