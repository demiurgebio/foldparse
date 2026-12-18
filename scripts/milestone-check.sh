#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# milestone-check.sh — fail on a plan milestone in the tree: an M-number (M0, M7,
# pre-M1) or the word "milestone" in any tracked text file. The text names the
# crate or the release instead. scripts/milestone-allowlist.tsv names each hit
# that is not a milestone: the file, a fixed string on the line, and why. An
# entry that matches nothing fails too. This script, its self-test and the
# allowlist are not scanned.
#
# MILESTONE_ROOT overrides the tree checked (the self-test's copy, which is not a
# git checkout: there every file is scanned).
set -eu
# Bytes, not characters: in a UTF-8 locale grep -I skips a file with one
# invalid byte as binary.
LC_ALL=C
export LC_ALL

root="${MILESTONE_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
allow=scripts/milestone-allowlist.tsv
cd "$root"

files() {
  if [ -e .git ]; then
    git -c core.quotePath=off ls-files
  else
    find . -type f ! -path './.git/*' ! -path './target/*' | sed 's|^\./||'
  fi | grep -v -x -e scripts/milestone-check.sh -e scripts/milestone-check-selftest.sh -e "$allow"
}

list=$(files)
scanned=$(printf '%s\n' "$list" | grep -c .)
[ "$scanned" -gt 0 ] || {
  echo "milestone-check: no files to scan" >&2
  exit 1
}

# grep exits 1 when a batch has no match, which is fine; 2 is an error (an
# unreadable file), which makes that batch, and so xargs, fail.
if ! hits=$(printf '%s\n' "$list" | tr '\n' '\0' | xargs -0 sh -c '
    grep -H -n -I -E -e "(^|[^A-Za-z0-9_])M[0-9]+([^A-Za-z0-9_]|\$)" \
        -e "[Mm][Ii][Ll][Ee][Ss][Tt][Oo][Nn][Ee]" -- "$@"
    [ $? -le 1 ]' sh); then
  echo "milestone-check: grep failed" >&2
  exit 1
fi

printf '%s\n' "$hits" | awk -v allow="$allow" '
    BEGIN {
        FS = "\t"
        while ((getline line < allow) > 0) {
            if (line ~ /^#/ || line == "") continue
            split(line, f, "\t")
            if (f[1] == "" || f[2] == "" || f[3] == "") {
                printf "%s: entry without a file, a string and a reason: %s\n", allow, line
                bad = 1
                continue
            }
            n++; path[n] = f[1]; text[n] = f[2]; used[n] = 0
        }
        FS = " "
    }
    $0 == "" { next }
    {
        # path:line:text
        p = $0; sub(/:.*/, "", p)
        rest = substr($0, length(p) + 2)
        ln = rest; sub(/:.*/, "", ln)
        body = substr(rest, length(ln) + 2)
        ok = 0
        for (i = 1; i <= n; i++)
            if (path[i] == p && index(body, text[i]) > 0) { used[i] = 1; ok = 1 }
        if (!ok) {
            printf "%s:%s: a plan milestone; name the crate or the release instead: %s\n", p, ln, body
            bad = 1
        }
    }
    END {
        for (i = 1; i <= n; i++)
            if (!used[i]) {
                printf "%s: entry matches nothing: %s\t%s\n", allow, path[i], text[i]
                bad = 1
            }
        exit bad
    }'
echo "milestone-check: no plan milestone in $scanned files"
