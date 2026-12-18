#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# public-text-check.sh PATTERNS [ALLOWLIST] — fail if text meant to stay out of a
# public repository is in the files that would ship.
#
# Scanned: every `git ls-files` path, plus what `cargo package --list` names for
# the seven publishable crates (so an untracked file
# inside a packaged directory is caught too). Binary files are skipped.
#
# PATTERNS is untracked and holds the words themselves, so this script and the
# tree never carry them. One pattern per line, `SET REGEX`, SET one of:
#   other    another parser's name. Any mention fails unless ALLOWLIST lists the file.
#   private  home paths, private sibling names, internal design-doc names, named people. Never
#            allowlisted.
# REGEX is an extended regular expression, matched case-insensitively. Blank lines
# and lines starting with # are ignored.
#
# ALLOWLIST (default scripts/public-text-allowlist.tsv) is tracked and reviewed:
# `PATH<TAB>REASON`. PATH is a file, or a directory ending in `/`. REASON is
# required; it says why the file may name another parser (a differential-test
# oracle, a licence notice). It exempts the `other` set only. For a member of a
# PTC_ARCHIVES archive the path is the member (a source distribution's top directory
# dropped), so listing a tracked file covers its copy there; `@PATH` matches archive
# members only and may use * (the files a build writes, such as `@*.dist-info/METADATA`).
#
# The report names file, line and set, never the matched text, so a log of a failed
# run does not republish what the gate keeps out.
#
# Exit: 0 clean, 1 findings, 2 usage, an unreadable input or an empty pattern set.
# PTC_CRATES overrides the packaged crates (the self-test does). PTC_ARCHIVES, a
# space-separated list of .whl, .zip or .tar.gz paths, adds the members of built
# archives to the scan (the wheel and the sdist of foldparse-python).
set -eu
# Bytes, not characters: a file with invalid UTF-8 is scanned, not skipped as binary.
LC_ALL=C
export LC_ALL

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  echo "usage: $0 PATTERNS [ALLOWLIST]" >&2
  exit 2
fi
patterns=$1
root=$(git rev-parse --show-toplevel)
cd "$root"
allow=${2:-scripts/public-text-allowlist.tsv}
crates=${PTC_CRATES-foldparse-msgpack foldparse-model foldparse-codecs foldparse-binarycif foldparse-mmcif foldparse-pdb foldparse}

[ -f "$patterns" ] || {
  echo "public-text-check: no pattern file at $patterns" >&2
  exit 2
}
[ -f "$allow" ] || {
  echo "public-text-check: no allowlist at $allow" >&2
  exit 2
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# Pattern sets. An unknown SET word is an error, not a skipped line: a typo must
# not turn a set off.
: >"$tmp/other"
: >"$tmp/private"
bad=$(awk -v d="$tmp" '
    /^[[:space:]]*(#|$)/ { next }
    {
        set = $1
        sub(/^[[:space:]]*[^[:space:]]+[[:space:]]+/, "")
        if ((set != "other" && set != "private") || $0 == "") { printf "%d ", NR; next }
        print $0 >> (d "/" set)
    }' "$patterns")
if [ -n "$bad" ]; then
  echo "public-text-check: $patterns: bad line(s) $bad" >&2
  exit 2
fi
for set in other private; do
  if [ ! -s "$tmp/$set" ]; then
    echo "public-text-check: $patterns: the $set set is empty" >&2
    exit 2
  fi
done

# The allowlist: every entry needs a reason.
bad=$(awk -F'\t' '/^[[:space:]]*(#|$)/ { next } $1 == "" || $2 == "" { printf "%d ", NR }' "$allow")
if [ -n "$bad" ]; then
  echo "public-text-check: $allow: line(s) $bad lack a path or a reason" >&2
  exit 2
fi

# The files.
git -c core.quotePath=off ls-files >"$tmp/files.raw"
for c in $crates; do
  if ! cargo package --list -p "$c" --allow-dirty --offline >"$tmp/cargo.out" 2>"$tmp/cargo.err"; then
    cat "$tmp/cargo.err" >&2
    echo "public-text-check: cargo package --list failed for $c" >&2
    exit 2
  fi
  # A package lists paths relative to the crate; the workspace crates sit at the root.
  sed "s|^|$c/|" "$tmp/cargo.out" >>"$tmp/files.raw"
done
sort -u "$tmp/files.raw" | while IFS= read -r f; do
  [ -f "$f" ] && printf '%s\n' "$f"
done >"$tmp/files"

# Built archives (a wheel, a source distribution): each is unpacked, and every member
# is scanned under the name `ARCHIVE!member`, so a file the tree does not track but the
# build packs in is caught too.
: >"$tmp/arnames"
: >"$tmp/arfiles"
n=0
for a in ${PTC_ARCHIVES-}; do
  [ -f "$a" ] || {
    echo "public-text-check: no archive at $a" >&2
    exit 2
  }
  n=$((n + 1))
  mkdir -p "$tmp/ar/$n"
  case $a in
    *.whl | *.zip) unzip -q -o "$a" -d "$tmp/ar/$n" ;;
    *.tar.gz | *.tgz) tar -xzf "$a" -C "$tmp/ar/$n" ;;
    *)
      echo "public-text-check: $a is neither a wheel nor a tar.gz" >&2
      exit 2
      ;;
  esac || {
    echo "public-text-check: cannot unpack $a" >&2
    exit 2
  }
  # A member the build packed may carry any mode; make it readable so it is scanned.
  chmod -R u+rwX "$tmp/ar/$n"
  # One name per line below, so a name with a newline would be split and escape the scan.
  if [ -n "$(find "$tmp/ar/$n" -name "$(printf '*\n*')")" ]; then
    echo "public-text-check: $a has a member whose name holds a newline" >&2
    exit 2
  fi
  find "$tmp/ar/$n" -type f >>"$tmp/arfiles"
  printf '%s\t%s\n' "$tmp/ar/$n/" "$(basename "$a")!" >>"$tmp/arnames"
done

# grep's own errors (an unreadable file, a broken pattern) must stop the run: a scan that
# could not read something is not a clean one. Its messages can quote a pattern, so they
# are counted, never shown.
: >"$tmp/grep.err"
scan() { # SET -> "file:line" per hit
  [ -s "$tmp/$1" ] || return 0
  {
    # No match makes xargs exit 123; only grep's stderr says whether a read failed.
    # Tree files: text only. Archive members: binaries too (a built extension embeds
    # the build host's paths).
    tr '\n' '\0' <"$tmp/files" \
      | xargs -0 grep -H -I -n -i -E -f "$tmp/$1" -- 2>>"$tmp/grep.err" || true
    if [ -s "$tmp/arfiles" ]; then
      tr '\n' '\0' <"$tmp/arfiles" \
        | xargs -0 grep -H -a -n -i -E -f "$tmp/$1" -- 2>>"$tmp/grep.err" || true
    fi
  } \
    | cut -d: -f1,2 \
    | awk -F'\t' -v names="$tmp/arnames" '
            BEGIN { while ((getline l < names) > 0) { split(l, a, "\t"); m++; from[m] = a[1]; to[m] = a[2] } }
            { for (i = 1; i <= m; i++) if (index($0, from[i]) == 1) { $0 = to[i] substr($0, length(from[i]) + 1); break } print }'
}

scan private >"$tmp/hits.private"
scan other >"$tmp/hits.other.all"
if [ -s "$tmp/grep.err" ]; then
  echo "public-text-check: grep reported errors (an unreadable file or a broken pattern); the scan is incomplete" >&2
  exit 2
fi
awk -F'\t' -v allow="$allow" '
    BEGIN {
        while ((getline line < allow) > 0) {
            if (line ~ /^[[:space:]]*(#|$)/) continue
            split(line, a, "\t")
            n++; p[n] = a[1]
        }
    }
    # An entry matches a path exactly, or, ending in "/", a directory. For a hit inside an
    # archive the path is the member, without the top directory of a source distribution,
    # so a tracked path that is listed also covers its copy in the sdist. An entry that
    # starts with "@" matches archive members only (the files a build writes: a wheel'"'"'s
    # modules, PKG-INFO) and may use * for any run of characters, as in a version.
    function match_entry(e, f, glob,   re, k, c) {
        if (e == f) return 1
        if (substr(e, length(e)) == "/" && index(f, e) == 1) return 1
        if (!glob || index(e, "*") == 0) return 0
        re = ""
        for (k = 1; k <= length(e); k++) {
            c = substr(e, k, 1)
            if (c == "*") re = re ".*"
            else if (index(".+?(){}|^$[]\\", c) > 0) re = re "\\" c
            else re = re c
        }
        if (substr(e, length(e)) == "/") return f ~ ("^" re)
        return f ~ ("^" re "$")
    }
    {
        file = $0; sub(/:[0-9]+$/, "", file)
        member = ""
        if (index(file, "!") > 0) {
            member = substr(file, index(file, "!") + 1)
            if (file ~ /^[^!]*\.(tar\.gz|tgz)!/) sub(/^[^\/]*\//, "", member)
        }
        for (i = 1; i <= n; i++) {
            if (substr(p[i], 1, 1) == "@") {
                if (member != "" && match_entry(substr(p[i], 2), member, 1)) next
            } else if (match_entry(p[i], file, 0) || (member != "" && match_entry(p[i], member, 0))) next
        }
        print $0
    }' "$tmp/hits.other.all" >"$tmp/hits.other"

status=0
for set in private other; do
  if [ -s "$tmp/hits.$set" ]; then
    status=1
    sed "s|^|$set: |" "$tmp/hits.$set"
  fi
done
if [ "$status" -eq 0 ]; then
  echo "public-text-check: clean ($(cat "$tmp/files" "$tmp/arfiles" | wc -l | tr -d ' ') files)"
else
  echo "public-text-check: FAILED (file:line, set; the text is not echoed)" >&2
fi
exit "$status"
