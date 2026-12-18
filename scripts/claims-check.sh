#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
#
# claims-check.sh — the honesty gate. Validate reference/verification-claims.tsv
# (the single machine-readable source of truth for what each codec proves) against
# the actual artifacts on disk, then keep the claim table in README.md generated
# from it. Run by `make check`; mirrors the sbom.sh / gen-msgpack-suite --check
# idiom (a committed artifact that fails the gate if it drifts).
#
# It rejects a public "Proved" headline over tested-only or
# nonexistent code. Concretely it asserts, per manifest row:
#   • no cell is empty;
#   • a codec claiming a Lean full-domain proof (lean_key not none/planned) has its
#     spec_file present AND carrying an axiom-gated `#guard_msgs in` spec;
#   • a codec claiming Kani (kani_key=yes) has a proofs/<codec>.rs `#[kani::proof]`;
#   • a `planned` codec (src_module=none) has NOT silently grown source/proofs;
#   • every codec source and proof harness on disk has a manifest row (reverse
#     coverage — a new codec cannot dodge the manifest);
#   • the README claim table is byte-identical to the table rendered from the
#     manifest (so the most-read surface cannot overclaim or drift).
#
# And over the prose of the documents (`docs` below):
#   • DESIGN.md's crate graph is byte-identical to the graph rendered from
#     `cargo metadata` (each crate and its run-time foldparse dependencies);
#   • every `foldparse-*` crate a document, reference/*.md or Cargo.toml names exists;
#   • a count of codecs or of Lean-proved cores ("seven codecs", "four integer
#     cores") equals the manifest's;
#   • a crate README says Kani, Lean or "proved" only for a crate that has that
#     proof, unless a negation (no, not, never, without) comes before it in the clause;
#   • every Lean theorem (`*_spec`) and `.lean` file a document names exists;
#   • lean/README.md names every `*Spec.lean`, and README.md every hand-written Lean
#     model outside the specs (the trusted base it adds);
#   • no document says the readers were validated over the whole PDB archive: no
#     run kept the record a count needs.
# `scripts/claims-check-selftest.sh` seeds false claims and expects each to fail.
#
# Usage:
#   scripts/claims-check.sh            # --check: validate + assert both blocks in sync
#   scripts/claims-check.sh --write    # validate + regenerate the README table and graph
# CLAIMS_ROOT overrides the tree checked (the self-test's copy).
set -euo pipefail

root="${CLAIMS_ROOT:-$(cd "$(dirname "$0")/.." && pwd)}"
tsv="$root/reference/verification-claims.tsv"
readme="$root/README.md"
arch="$root/DESIGN.md"
proofs_dir="$root/foldparse-codecs/proofs"
codecs_dir="$root/foldparse-codecs/src/codecs"
lean_dir="$root/lean/Foldparse"
begin='<!-- BEGIN verification-claims'
end='<!-- END verification-claims -->'
gbegin='<!-- BEGIN crate-graph'
gend='<!-- END crate-graph -->'

mode="${1:---check}"
fail=0
err() {
  echo "claims-check: $*" >&2
  fail=1
}

# The manifest's rows, each ended by a newline (a last row without one is still read)
# and split on \037, not tab: tab is IFS whitespace, so `read` would merge an empty
# cell into its neighbour and shift every field after it.
rows() {
  awk 1 "$tsv" | tr '\t' '\037'
}

# Canonical display name for a codec (the camelCase proper nouns the docs use).
pretty() {
  case "$1" in
    delta) echo "Delta" ;;
    run_length) echo "RunLength" ;;
    integer_packing) echo "IntegerPacking" ;;
    fixed_point) echo "FixedPoint" ;;
    interval_quantization) echo "IntervalQuantization" ;;
    string_array) echo "StringArray" ;;
    byte_array) echo "ByteArray" ;;
    hybrid_36) echo "hybrid-36" ;;
    *) echo "$1" ;;
  esac
}

# Per-codec crate location. The BinaryCIF codecs live in foldparse-codecs; hybrid-36
# is a PDB codec in foldparse-pdb. Source dir holds <src_module>, proofs dir <codec>.rs.
codec_src_dir() {
  case "$1" in
    hybrid_36) echo "$root/foldparse-pdb/src" ;;
    *) echo "$codecs_dir" ;;
  esac
}
codec_proofs_dir() {
  case "$1" in
    hybrid_36) echo "$root/foldparse-pdb/proofs" ;;
    *) echo "$proofs_dir" ;;
  esac
}

codecs_seen=""

validate() {
  while IFS=$'\037' read -r codec lean_key kani_key spec_file src_module display theorems; do
    case "$codec" in '' | \#*) continue ;; *) ;; esac
    codecs_seen="$codecs_seen $codec"

    for _cell in "$lean_key" "$kani_key" "$spec_file" "$src_module" "$display" "$theorems"; do
      if [ -z "$_cell" ]; then
        err "$codec: a manifest cell is empty (write none, or the claim)"
        break
      fi
    done

    cdir="$(codec_src_dir "$codec")"
    pdir="$(codec_proofs_dir "$codec")"

    # src_module presence, and the 'planned' guard (no source yet).
    if [ "$src_module" = none ]; then
      if [ -f "$cdir/$codec.rs" ]; then
        err "$codec: manifest says src_module=none but $cdir/$codec.rs exists — a 'planned' codec has grown source; update the manifest and its claims"
      fi
    elif [ ! -f "$cdir/$src_module" ]; then
      err "$codec: src_module '$src_module' not found at $cdir/$src_module"
    fi

    # Lean full-domain claim must be backed by an axiom-gated spec.
    case "$lean_key" in
      none | planned)
        if [ "$spec_file" != none ]; then
          err "$codec: lean_key=$lean_key must set spec_file=none (got '$spec_file')"
        fi
        ;;
      *)
        if [ "$spec_file" = none ]; then
          err "$codec: lean_key=$lean_key claims a Lean proof but spec_file=none"
        elif [ ! -f "$lean_dir/$spec_file" ]; then
          err "$codec: spec_file '$spec_file' not found at $lean_dir/$spec_file"
        elif ! grep -q '#guard_msgs in' "$lean_dir/$spec_file"; then
          err "$codec: spec_file '$spec_file' carries no axiom-gated (#guard_msgs in) spec — the Lean claim is unbacked"
        fi
        # A Lean claim must NAME the theorem(s) backing it, and each must really carry
        # the axiom gate. Without this the row need only point at a file that contains
        # the string '#guard_msgs in' somewhere — it could gate an unrelated lemma.
        if [ -z "$theorems" ] || [ "$theorems" = none ]; then
          err "$codec: lean_key=$lean_key must name the backing theorem(s) in the 'theorems' column"
        else
          for thm in $(printf '%s' "$theorems" | tr ',' ' '); do
            if ! grep -rqE "^#print axioms[[:space:]]+${thm}[[:space:]]*$" "$lean_dir"/*.lean; then
              err "$codec: theorem '$thm' has no '#print axioms $thm' anywhere in $lean_dir"
            elif ! grep -rB1 -E "^#print axioms[[:space:]]+${thm}[[:space:]]*$" "$lean_dir"/*.lean \
              | grep -q '#guard_msgs in'; then
              err "$codec: theorem '$thm' is printed but NOT axiom-gated (#guard_msgs in must precede it)"
            fi
          done
        fi
        ;;
    esac

    # The rendered cell must not claim a stronger result than lean_key encodes. This
    # closes the hole where lean_display — free text copied verbatim into README — was
    # validated against nothing, so a row could advertise decode correctness while the
    # key (and the theorem) covered only the encode direction.
    disp_lc="$(printf '%s' "$display" | tr '[:upper:]' '[:lower:]')"
    case "$lean_key" in
      decode+roundtrip) ;; # the strongest key: any phrasing is within scope
      *)
        case "$disp_lc" in
          *"decode + roundtrip"* | *"decode+roundtrip"*)
            err "$codec: lean_display claims 'decode + roundtrip' but lean_key='$lean_key' does not prove it"
            ;;
          *) ;;
        esac
        # 'full-domain' is legitimate for any key that names a real Lean proof —
        # expand-core / encode-roundtrip / int-guard are full-domain, just narrower.
        # It is only a violation for none/planned, which mean no proof exists at all;
        # and even there "planned (Lean full-domain leg)" honestly describes future work.
        case "$lean_key,$disp_lc" in
          none,*full-domain* | planned,*full-domain*)
            case "$disp_lc" in
              *planned* | *"tested-tier"*) ;;
              *) err "$codec: lean_display says 'full-domain' but lean_key='$lean_key' means there is no Lean proof" ;;
            esac
            ;;
          *) ;;
        esac
        ;;
    esac

    # Kani claim must be backed by a harness.
    case "$kani_key" in
      yes)
        if [ ! -f "$pdir/$codec.rs" ]; then
          err "$codec: kani_key=yes but no harness $pdir/$codec.rs"
        elif ! grep -q '#\[kani::proof' "$pdir/$codec.rs"; then
          err "$codec: $pdir/$codec.rs has no #[kani::proof] harness"
        fi
        ;;
      planned)
        if [ -f "$pdir/$codec.rs" ]; then
          err "$codec: kani_key=planned but harness $pdir/$codec.rs exists — update the manifest"
        fi
        ;;
      *) err "$codec: unknown kani_key '$kani_key'" ;;
    esac
  done < <(rows)

  # Reverse coverage: every codec source and proof harness has a manifest row.
  for f in "$codecs_dir"/*.rs; do
    b="$(basename "$f" .rs)"
    if [ "$b" = mod ]; then continue; fi
    case " $codecs_seen " in
      *" $b "*) ;;
      *) err "codec source $b.rs has no row in verification-claims.tsv" ;;
    esac
  done
  for f in "$proofs_dir"/*.rs; do
    b="$(basename "$f" .rs)"
    case " $codecs_seen " in
      *" $b "*) ;;
      *) err "proof harness $b.rs has no row in verification-claims.tsv" ;;
    esac
  done
  # foldparse-pdb proof harnesses (a proofs dir holds only codec harnesses).
  for f in "$root/foldparse-pdb/proofs"/*.rs; do
    [ -e "$f" ] || continue
    b="$(basename "$f" .rs)"
    case " $codecs_seen " in
      *" $b "*) ;;
      *) err "proof harness (pdb) $b.rs has no row in verification-claims.tsv" ;;
    esac
  done
}

render() {
  echo "| Codec | Lean (full-domain, axiom-gated) | Kani (bounded: no-panic + OOB) |"
  echo "| --- | --- | --- |"
  while IFS=$'\037' read -r codec _lean_key kani_key _spec_file _src_module lean_display _theorems; do
    case "$codec" in '' | \#*) continue ;; *) ;; esac
    case "$kani_key" in
      yes) kdisp="yes" ;;
      planned) kdisp="planned" ;;
      *) kdisp="$kani_key" ;;
    esac
    printf '| %s | %s | %s |\n' "$(pretty "$codec")" "$lean_display" "$kdisp"
  done < <(rows)
}

# The crates of the tree: the workspace members, then each excluded crate that is
# not a fuzz crate. One line each: name, a tab, its run-time foldparse dependencies.
crates() {
  {
    cargo metadata --no-deps --format-version 1 --offline \
      --manifest-path "$root/Cargo.toml" || exit 1
    sh "$root/scripts/workspace-excludes.sh" | while IFS= read -r ex; do
      case "$ex" in */fuzz) continue ;; *) ;; esac
      cargo metadata --no-deps --format-version 1 --offline \
        --manifest-path "$root/$ex/Cargo.toml" || exit 1
    done
  } | jq -r '.packages[]
    | [.name, ([.dependencies[] | select(.kind == null and .path != null) | .name]
               | unique | join(", "))]
    | @tsv'
}

render_graph() {
  printf '%s\n' "$1" | awk -F'\t' '
    { n[NR] = $1; d[NR] = $2; if (length($1) > w) w = length($1) }
    END {
      print "```text"
      fmt = "%-" w "s  → %s\n"
      for (i = 1; i <= NR; i++)
        if (d[i] == "") print n[i]
        else printf fmt, n[i], d[i]
      print "```"
    }'
}

extract_block() { # FILE BEGIN END
  awk -v b="$2" -v e="$3" '
    index($0, b) { f = 1; next }
    index($0, e) { f = 0 }
    f
  ' "$1"
}

# Each marker on exactly one line, BEGIN before END; else err and return 1.
markers_ok() { # FILE BEGIN END
  if ! awk -v b="$2" -v e="$3" '
    index($0, b) { nb++; lb = NR }
    index($0, e) { ne++; le = NR }
    END { exit !(nb == 1 && ne == 1 && lb < le) }
  ' "$1"; then
    err "${1#"$root"/} needs its generated-block markers once each, in order ($2 … $3)"
    return 1
  fi
}

write_block() { # FILE BEGIN END CONTENT
  markers_ok "$1" "$2" "$3" || return 0
  # The content goes through the environment: awk -v would rewrite backslashes.
  BLOCK="$4" awk -v b="$2" -v e="$3" '
    index($0, b) { print; print ENVIRON["BLOCK"]; skip = 1; next }
    index($0, e) { skip = 0 }
    !skip
  ' "$1" >"$1.tmp"
  mv "$1.tmp" "$1"
}

# err once per non-empty line of stdin: prose runs in a subshell and prints its
# findings, and this, in the main shell, fails the gate on them.
report() {
  while IFS= read -r _l; do
    [ -n "$_l" ] && err "$_l"
  done
  return 0
}

# The documents whose prose is checked: the fixed set, and every crate README.
docs="README.md DESIGN.md CHANGELOG.md INTEGRATION.md lean/README.md"
for _d in "$root"/foldparse-*/README.md; do
  [ -f "$_d" ] && docs="$docs ${_d#"$root"/}"
done

prose() {
  local f d names lean_n codec_n has_kani has_lean thms
  for f in $docs; do
    [ -f "$root/$f" ] || echo "$f: a checked document is missing"
  done

  # Crates named in prose, in reference/ and in Cargo.toml's comments exist.
  names=" $(printf '%s\n' "$crate_list" | cut -f1 | tr '\n' ' ') "
  for f in $docs Cargo.toml $(cd "$root" && ls reference/*.md); do
    [ -f "$root/$f" ] || continue
    { grep -noE 'foldparse-[a-z][a-z0-9_-]*[a-z0-9]' "$root/$f" || true; } \
      | while IFS=: read -r ln tok; do
        case "$names" in
          *" $tok "*) ;;
          *) echo "$f:$ln: names $tok, which is not a crate of this tree" ;;
        esac
      done
  done

  # Counts of codecs and of Lean-proved cores match the manifest.
  lean_n=0
  codec_n=0
  while IFS=$'\037' read -r codec lean_key _rest; do
    case "$codec" in '' | \#*) continue ;; *) ;; esac
    case "$lean_key" in none | planned) ;; *) lean_n=$((lean_n + 1)) ;; esac
    if [ "$(codec_src_dir "$codec")" = "$codecs_dir" ]; then
      codec_n=$((codec_n + 1))
    fi
  done < <(rows)
  for f in $docs; do
    [ -f "$root/$f" ] || continue
    awk -v f="$f" -v lean_n="$lean_n" -v codec_n="$codec_n" '
      function num(w) {
        if (w ~ /^[0-9]+$/) return w + 0
        return (w == "one") ? 1 : (w == "two") ? 2 : (w == "three") ? 3 : \
          (w == "four") ? 4 : (w == "five") ? 5 : (w == "six") ? 6 : \
          (w == "seven") ? 7 : (w == "eight") ? 8 : (w == "nine") ? 9 : 10
      }
      {
        s = tolower($0)
        while (match(s, /(^|[^a-z0-9.-])(one|two|three|four|five|six|seven|eight|nine|ten|[0-9]+) ([a-z-]+ )?([a-z-]+ )?([a-z-]+ )?(codecs|cores)([^a-z]|$)/)) {
          m = substr(s, RSTART, RLENGTH)
          s = substr(s, RSTART + RLENGTH)
          sub(/^[^a-z0-9]+/, "", m)
          w = m
          sub(/ .*/, "", w)
          want = (m ~ /cores|lean|integer/) ? lean_n : codec_n
          if (num(w) != want) {
            sub(/[^a-z]$/, "", m)
            printf "%s:%d: says \"%s\"; the manifest has %d\n", f, FNR, m, want
          }
        }
      }' "$root/$f"
  done

  # A crate README claims Kani, Lean or a proof only for a crate that has it.
  for d in "$root"/foldparse-*/; do
    d="${d%/}"
    f="${d#"$root"/}/README.md"
    [ -f "$root/$f" ] || continue
    has_kani=0
    if grep -rqsF --include='*.rs' '#[kani::proof' "$d"; then has_kani=1; fi
    # The Lean leg extracts foldparse-codecs (scripts/aeneas-extract.sh).
    has_lean=0
    if [ "$d" = "$root/foldparse-codecs" ] && [ "$lean_n" -gt 0 ]; then has_lean=1; fi
    awk -v f="$f" -v k="$has_kani" -v l="$has_lean" '
      # A clause ends at sentence punctuation, a table cell, ", and", ", but", ", as" and
      # " but "; no_std and no-panic are not negations.
      function negated(pre, n, parts) {
        n = split(pre, parts, /[.;:!?|]|, (and|but|as) | but /)
        return parts[n] ~ /(^|[^a-z_-])(no|not|never|none|without)([^a-z_-]|$)/
      }
      # Case-folded, except Lean: the adjective "lean" is not a claim.
      function scan(re, what, s, off) {
        s = (what == "Lean") ? $0 : tolower($0)
        off = 0
        while (match(s, re)) {
          # The space stands in for the boundary character the match may hold.
          if (!negated(substr(tolower($0), 1, off + RSTART - 1) " "))
            printf "%s:%d: says %s, and this crate has no such proof\n", f, FNR, what
          off += RSTART + RLENGTH - 1
          s = substr(s, RSTART + RLENGTH)
        }
      }
      {
        if (!k) scan("kani", "Kani")
        if (!l) scan("(^|[^A-Za-z])Lean([^A-Za-z]|$)", "Lean")
        if (!k && !l) scan("(^|[^a-z])(proved|proven|formally[- ]verified)([^a-z]|$)", "proved")
      }' "$root/$f"
  done

  # Lean theorems and files named in prose exist.
  thms=" $({ grep -hoE '^theorem [A-Za-z0-9_]+' "$lean_dir"/*.lean || true; } \
    | cut -d' ' -f2 | tr '\n' ' ') "
  for f in $docs; do
    [ -f "$root/$f" ] || continue
    awk -v f="$f" '{
        s = $0
        while (match(s, /[A-Za-z0-9_.]*_spec([^A-Za-z0-9_]|$)/)) {
          t = substr(s, RSTART, RLENGTH)
          s = substr(s, RSTART + RLENGTH)
          sub(/[^A-Za-z0-9_]$/, "", t)
          sub(/.*\./, "", t)
          if (t != "_spec") printf "thm\t%s:%d\t%s\n", f, FNR, t
        }
        s = $0
        while (match(s, /(^|[^*A-Za-z0-9_])[A-Za-z0-9_]+\.lean/)) {
          t = substr(s, RSTART, RLENGTH)
          s = substr(s, RSTART + RLENGTH)
          sub(/^[^A-Za-z0-9_]/, "", t)
          printf "file\t%s:%d\t%s\n", f, FNR, t
        }
      }' "$root/$f"
  done | while IFS=$'\t' read -r kind at tok; do
    case "$kind" in
      thm)
        case "$thms" in
          *" $tok "*) ;;
          *) echo "$at: names Lean theorem $tok, which lean/Foldparse does not have" ;;
        esac
        ;;
      file)
        [ -f "$lean_dir/$tok" ] || [ -f "$root/lean/$tok" ] \
          || echo "$at: names $tok, which lean/ does not have"
        ;;
      *) echo "$at: claims-check found a name of unknown kind '$kind'" ;;
    esac
  done

  # lean/README.md names every spec; README.md every hand-written Lean model.
  for f in "$lean_dir"/*.lean; do
    b="$(basename "$f")"
    case "$b" in
      *Spec.lean)
        grep -qF "$b" "$root/lean/README.md" \
          || echo "lean/README.md does not name $b, a Lean spec"
        ;;
      *)
        if head -n 2 "$f" | grep -q 'AUTOMATICALLY GENERATED'; then continue; fi
        grep -qF "$b" "$readme" \
          || echo "README.md does not name lean/Foldparse/$b, which the Lean proofs trust"
        ;;
    esac
  done

  # No claim of a validation run over the whole archive.
  for f in $docs; do
    [ -f "$root/$f" ] || continue
    awk -v f="$f" 'tolower($0) ~ /(validated|tested|differential|swept|checked|compared|verified)[^.]*(across|against|on|over) the (full |whole |entire )?(pdb |wwpdb |rcsb )?archive/ {
        printf "%s:%d: claims a run over the PDB archive; no run kept the record a count needs\n", f, FNR
      }' "$root/$f"
  done
}

validate
table="$(render)"
if crate_list="$(crates)" && [ -n "$crate_list" ]; then
  graph="$(render_graph "$crate_list")"
else
  err "cargo metadata failed; the crate graph cannot be checked"
  crate_list=""
  graph=""
fi
# The scan aborts on any unexpected error, and an aborted scan fails the gate. Bash
# ignores -e inside an if or || test, so the status is taken with -e off around it.
set +e
findings="$(
  set -e
  prose
)"
status=$?
set -e
report <<<"$findings"
[ "$status" -eq 0 ] || err "the prose scan stopped early (status $status)"

case "$mode" in
  --check)
    if markers_ok "$readme" "$begin" "$end" \
      && [ "$(extract_block "$readme" "$begin" "$end")" != "$table" ]; then
      err "README verification-claims table is stale — run: scripts/claims-check.sh --write"
    fi
    if markers_ok "$arch" "$gbegin" "$gend" \
      && [ "$(extract_block "$arch" "$gbegin" "$gend")" != "$graph" ]; then
      err "DESIGN.md crate graph is stale — run: scripts/claims-check.sh --write"
    fi
    ;;
  --write)
    write_block "$readme" "$begin" "$end" "$table"
    [ -n "$graph" ] && write_block "$arch" "$gbegin" "$gend" "$graph"
    [ "$fail" -eq 0 ] && echo "claims-check: wrote README verification-claims table and DESIGN.md crate graph"
    ;;
  *)
    echo "usage: claims-check.sh [--check|--write]" >&2
    exit 2
    ;;
esac

if [ "$fail" -ne 0 ]; then
  echo "claims-check: FAILED — see above" >&2
  exit 1
fi
echo "claims-check: manifest matches artifacts; README claim table, crate graph and prose in sync"
