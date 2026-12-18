#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# doc-check.sh — fail on dead and orphaned Markdown in the tracked tree.
#
#   dead path   a .md path named in a tracked text file that is not a tracked
#               file. A path resolves from the repo root, from the directory
#               of the file that names it, or, in a .rs or .toml file, from
#               its crate root (the nearest directory above it with a
#               Cargo.toml). A token with ://, * or < in it is not a path.
#   orphan      a tracked .md that no other tracked file names, unless
#               scripts/doc-check-allowlist.tsv lists it. CHANGELOG.md does
#               not count as a naming file: a history is not a way in.
#   stale entry an allowlist entry that matches no tracked .md.
#
# The allowlist is `glob<TAB>why`; in the glob, * stays inside one directory and
# [...] is a character class.
# This script, its self-test and the allowlist are not scanned, and do not
# count as naming a file.
#
# DOC_ROOT overrides the tree checked (the self-test's copy, which is not a git
# checkout: there every file is scanned).
set -eu
# Bytes, not characters: in a UTF-8 locale grep -I skips a file with one
# invalid byte as binary.
LC_ALL=C
export LC_ALL

root="${DOC_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
allow=scripts/doc-check-allowlist.tsv
cd "$root"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/doc-check.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' INT TERM

if [ -e .git ]; then
  git -c core.quotePath=off ls-files
else
  find . -type f ! -path './.git/*' ! -path './target/*' | sed 's|^\./||'
fi >"$tmp/all"

grep -v -x -e scripts/doc-check.sh -e scripts/doc-check-selftest.sh -e "$allow" \
  "$tmp/all" >"$tmp/scanned" || true
[ -s "$tmp/scanned" ] || {
  echo "doc-check: no files to scan" >&2
  exit 1
}
total=$(grep -c . "$tmp/all")

# Every line that holds ".md", as path:line:text. grep exits 1 when a batch has
# none, which is fine; 2 is an error (an unreadable file), which makes that
# batch, and so xargs, fail.
if ! tr '\n' '\0' <"$tmp/scanned" | xargs -0 sh -c '
    grep -H -n -I -F -e ".md" -- "$@"
    [ $? -le 1 ]' sh >"$tmp/hits"; then
  echo "doc-check: grep failed" >&2
  exit 1
fi

awk -v allow="$allow" -v listfile="$tmp/all" '
    function norm(p,    n, a, i, k, out) {
        n = split(p, a, "/"); k = 0
        for (i = 1; i <= n; i++) {
            if (a[i] == "" || a[i] == ".") continue
            if (a[i] == "..") { if (k == 0) return ""; k--; continue }
            out[++k] = a[i]
        }
        p = ""
        for (i = 1; i <= k; i++) p = p (i > 1 ? "/" : "") out[i]
        return p
    }
    function dirof(p) { return index(p, "/") ? substr(p, 1, length(p) - length(base(p)) - 1) : "" }
    function base(p,    a, n) { n = split(p, a, "/"); return a[n] }
    function crateof(p,    d) {
        d = dirof(p)
        while (1) {
            if (((d == "" ? "" : d "/") "Cargo.toml") in tracked) return d
            if (d == "") return ""
            d = dirof(d)
        }
    }
    function globre(g) {
        gsub(/[().+?^${}|\\]/, "\\\\&", g)
        gsub(/\*/, "[^/]*", g)
        return "^" g "$"
    }
    function try(cand,    t) {
        t = norm(cand)
        if (t != "" && (t in tracked)) { found[t] = 1; return 1 }
        return 0
    }
    BEGIN {
        while ((getline f < listfile) > 0) {
            tracked[f] = 1
            if (f ~ /\.md$/) mds[++nmd] = f
        }
        FS = "\t"
        while ((getline line < allow) > 0) {
            if (line ~ /^#/ || line == "") continue
            split(line, e, "\t")
            if (e[1] == "" || e[2] == "") {
                printf "%s: entry without a glob and a reason: %s\n", allow, line
                bad = 1
                continue
            }
            na++; re[na] = globre(e[1]); glob[na] = e[1]; used[na] = 0
        }
        FS = " "
    }
    $0 == "" { next }
    {
        # path:line:text
        p = $0; sub(/:.*/, "", p)
        rest = substr($0, length(p) + 2)
        ln = rest; sub(/:.*/, "", ln)
        text = substr(rest, length(ln) + 2)
        gsub(/[][()"`\047,;|\r]/, " ", text)
        n = split(text, tok, /[ \t]+/)
        for (i = 1; i <= n; i++) {
            t = tok[i]
            if (t == "" || t ~ /:\/\// || t ~ /</) continue
            sub(/(\\[nrt])*\\*$/, "", t)   # a string escape or a line continuation after the path
            sub(/[.:]+$/, "", t)
            if (t ~ /^\*+\//) continue   # **/x.md is a glob
            if (t ~ /\*/) {
                sub(/^\*+/, "", t); sub(/\*+$/, "", t)   # **emphasis**, not a glob
                if (t ~ /\*/) continue
            }
            sub(/^.*=/, "", t)
            sub(/#[^ ]*$/, "", t)
            sub(/:[0-9]+$/, "", t)
            sub(/[.:]+$/, "", t)
            if (t !~ /\.md$/ || t !~ /^[A-Za-z0-9_.\/-]+$/ || base(t) == ".md") continue
            delete found
            if (t !~ /^\//) {
                try(t)
                try(dirof(p) == "" ? t : dirof(p) "/" t)
                if (p ~ /\.(rs|toml)$/) { c = crateof(p); try(c == "" ? t : c "/" t) }
            }
            m = 0
            for (f in found) { m++; if (f != p && p != "CHANGELOG.md") cited[f] = 1 }
            if (m == 0) {
                printf "%s:%s: dead path: %s\n", p, ln, t
                bad = 1
            }
        }
    }
    END {
        for (j = 1; j <= nmd; j++) {
            f = mds[j]
            if (f == "scripts/doc-check-selftest.sh") continue
            ok = 0
            for (i = 1; i <= na; i++) if (f ~ re[i]) { used[i] = 1; ok = 1 }
            if (!ok && !(f in cited)) {
                printf "%s: orphan: no other tracked file names it\n", f
                bad = 1
            }
        }
        for (i = 1; i <= na; i++)
            if (!used[i]) {
                printf "%s: entry matches nothing: %s\n", allow, glob[i]
                bad = 1
            }
        exit bad
    }' <"$tmp/hits"
echo "doc-check: no dead or orphaned Markdown in $total files"
