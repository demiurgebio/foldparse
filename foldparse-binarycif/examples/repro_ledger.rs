// SPDX-License-Identifier: BSD-3-Clause
//! REPRODUCIBILITY LEDGER: decode every `.bcif` in a directory to an `AtomArray` and emit
//! its platform-independent content fingerprint (`foldparse_model::fingerprint`). The
//! fingerprint is computed only from `to_bits`/`*_le_bytes` in a fixed column order, so it
//! is identical on every architecture: the concrete artifact behind the f64
//! reproducibility thesis. It hashes the decoded values, so a file whose upstream
//! revision changed its coordinates or names has another fingerprint; each
//! line carries the entry's revision to tell that apart from a regression. The array is
//! every row of `_atom_site` (`atom_array_rows`), so an ensemble's line fingerprints all
//! its models together, in file order.
//!
//! Two modes:
//!   `repro_ledger <bcif_dir>`               — GENERATE: print
//!                                             `<stem>\t<hex>\t<atoms>\t<revision>`.
//!   `repro_ledger <bcif_dir> <golden.tsv>`  — VERIFY: compare each structure's
//!                                             fingerprint against the committed golden.
//!
//! With `--models` first, the ledger is per model: each file of more than one model
//! (`atom_array_models`) gives one line per model, `<stem>\t<number>\t<hex>\t<atoms>\t
//! <revision>`, and a file of one model none. It pins which atoms each model
//! number names, so a change to how models are grouped or numbered is a mismatch here even
//! where the whole-file fingerprint holds. An ensemble the grouping refuses does not
//! decode.
//!
//! The revision is the highest `major.minor` of the file's
//! `_pdbx_audit_revision_history` rows whose `data_content_type` is `Structure model`
//! (every row where the column is absent), or `-` if it has none or its columns do not
//! read. VERIFY fails on a golden entry with no file or a file that does not decode, on a
//! changed fingerprint unless the file's revision is later than the golden's (a
//! regression, or a `-`, or an older file left in the corpus), and when more than one
//! entry in twenty has a changed fingerprint at a later revision (REVISED: the ledger
//! needs those lines replaced by the ones printed).
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "an example program reports to its terminal"
)]
extern crate alloc;

use alloc::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use foldparse_binarycif::{DataBlock, DataColumn, File, atom_array_models, atom_array_rows};
use foldparse_model::fingerprint;

/// One ledger line: the fingerprint, the atom count and the revision.
#[derive(Clone, PartialEq, Eq)]
struct Entry {
    fp: u64,
    atoms: usize,
    revision: String,
}

impl Entry {
    fn line(&self, stem: &str) -> String {
        format!(
            "{stem}\t{:016x}\t{}\t{}",
            self.fp, self.atoms, self.revision
        )
    }
}

/// A column's values as integers, if it holds integers or integer text.
fn ints(column: DataColumn) -> Option<Vec<i64>> {
    Some(match column {
        DataColumn::I8(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::I16(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::I32(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::U8(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::U16(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::U32(v) => v.into_iter().map(i64::from).collect(),
        DataColumn::Strings(s) => s.iter().map(|t| t.parse().ok()).collect::<Option<_>>()?,
        _ => return None,
    })
}

/// The entry's coordinate revision, `major.minor`, or `-` (module docs).
fn revision(block: DataBlock<'_>) -> String {
    let highest = || -> Option<(i64, i64)> {
        let cat = block
            .category_by_name("_pdbx_audit_revision_history")
            .ok()?;
        let major = ints(cat.column_by_name("major_revision").ok()?.decode().ok()?)?;
        let minor = ints(cat.column_by_name("minor_revision").ok()?.decode().ok()?)?;
        let kinds = match cat.column_by_name("data_content_type") {
            Ok(column) => match column.decode().ok()? {
                DataColumn::Strings(s) => Some(s),
                _ => return None,
            },
            Err(_absent) => None,
        };
        if minor.len() != major.len() || kinds.as_ref().is_some_and(|k| k.len() != major.len()) {
            return None;
        }
        major
            .into_iter()
            .zip(minor)
            .enumerate()
            .filter(|&(row, _)| {
                kinds
                    .as_ref()
                    .is_none_or(|k| k.get(row) == Some("Structure model"))
            })
            .map(|(_, pair)| pair)
            .max()
    };
    highest().map_or_else(
        || "-".to_owned(),
        |(major, minor)| format!("{major}.{minor}"),
    )
}

/// A ledger revision as `(major, minor)`, or `None` for `-` or anything else.
fn revision_pair(revision: &str) -> Option<(i64, i64)> {
    let (major, minor) = revision.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Decode one BinaryCIF file to its ledger entry, or `None` if any step fails.
#[expect(
    clippy::large_stack_frames,
    reason = "holds an AtomArray and its Result, about 1 KB of column headers each"
)]
fn entry_of(bytes: &[u8]) -> Option<Entry> {
    let file = File::from_bytes(bytes).ok()?;
    let block = file.first_data_block().ok()?;
    let arr = atom_array_rows(block.category_by_name("_atom_site").ok()?).ok()?;
    Some(Entry {
        fp: fingerprint(&arr),
        atoms: arr.len(),
        revision: revision(block),
    })
}

/// One BinaryCIF file's per-model entries (the module docs' `--models`), each keyed
/// `<stem>\t<number>`: none for a file of one model, `None` if any step fails.
fn model_entries(stem: &str, bytes: &[u8]) -> Option<Vec<(String, Entry)>> {
    let file = File::from_bytes(bytes).ok()?;
    let block = file.first_data_block().ok()?;
    let models = atom_array_models(block.category_by_name("_atom_site").ok()?).ok()?;
    if models.len() < 2 {
        return Some(Vec::new());
    }
    let revision = revision(block);
    let entry = |model: &foldparse_model::Model| Entry {
        fp: fingerprint(&model.atoms),
        atoms: model.atoms.len(),
        revision: revision.clone(),
    };
    Some(
        models
            .iter()
            .map(|model| (format!("{stem}\t{}", model.number), entry(model)))
            .collect(),
    )
}

/// The ledger of the present corpus: each file's entry, or with `models` each model's,
/// `None` under the file's stem where it does not decode.
fn build_ledger(bcifs: &[PathBuf], models: bool) -> BTreeMap<String, Option<Entry>> {
    let mut ledger = BTreeMap::new();
    for path in bcifs {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
        let bytes = std::fs::read(path).ok();
        if !models {
            ledger.insert(stem.to_owned(), bytes.and_then(|b| entry_of(&b)));
            continue;
        }
        match bytes.and_then(|b| model_entries(stem, &b)) {
            Some(entries) => ledger.extend(entries.into_iter().map(|(key, e)| (key, Some(e)))),
            None => {
                ledger.insert(stem.to_owned(), None);
            }
        }
    }
    ledger
}

/// Parse the golden ledger; every non-empty line must be a whole entry and no key may
/// repeat, so a damaged golden fails instead of comparing fewer entries. A key is the
/// fields before the last three: the stem, or the stem and a model number.
fn parse_golden(text: &str) -> Result<BTreeMap<String, Entry>, String> {
    let mut golden = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let number = index.saturating_add(1);
        let cols: Vec<&str> = line.rsplitn(4, '\t').collect();
        let [revision, atoms, hex, stem] = cols.as_slice() else {
            return Err(format!("line {number}: want 4 or 5 tab-separated fields"));
        };
        let (Ok(fp), Ok(atoms)) = (u64::from_str_radix(hex, 16), atoms.parse()) else {
            return Err(format!("line {number}: bad fingerprint or atom count"));
        };
        let entry = Entry {
            fp,
            atoms,
            revision: (*revision).to_owned(),
        };
        if golden.insert((*stem).to_owned(), entry).is_some() {
            return Err(format!("line {number}: {stem} repeats"));
        }
    }
    if golden.is_empty() {
        return Err("no entries".to_owned());
    }
    Ok(golden)
}

/// VERIFY mode: load the golden and compare.
fn verify(ledger: &BTreeMap<String, Option<Entry>>, golden_path: &Path) -> ExitCode {
    let golden = match std::fs::read_to_string(golden_path)
        .map_err(|e| e.to_string())
        .and_then(|text| parse_golden(&text))
    {
        Ok(golden) => golden,
        Err(why) => {
            eprintln!("repro_ledger: golden {}: {why}", golden_path.display());
            return ExitCode::from(2);
        }
    };

    let (mut ok, mut mismatch, mut revised, mut stale, mut missing, mut unreadable) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    for (stem, want) in &golden {
        let now = match ledger.get(stem) {
            None => {
                missing = missing.saturating_add(1);
                continue;
            }
            Some(None) => {
                unreadable = unreadable.saturating_add(1);
                println!("UNREADABLE {stem}: the file does not decode");
                continue;
            }
            Some(Some(now)) => now,
        };
        if now.fp == want.fp {
            ok = ok.saturating_add(1);
            continue;
        }
        match (revision_pair(&want.revision), revision_pair(&now.revision)) {
            (Some(was), Some(is)) if is > was => {
                revised = revised.saturating_add(1);
                println!(
                    "REVISED {stem}: revision {} -> {}; its line is now: {}",
                    want.revision,
                    now.revision,
                    now.line(stem)
                );
            }
            (Some(was), Some(is)) if is < was => {
                stale = stale.saturating_add(1);
                println!(
                    "STALE {stem}: the file is at revision {}, older than the golden's {}; \
                     delete it and fetch again",
                    now.revision, want.revision
                );
            }
            _ => {
                mismatch = mismatch.saturating_add(1);
                println!(
                    "MISMATCH {stem}: golden {:016x} at revision {} != now {:016x} at \
                     revision {}",
                    want.fp, want.revision, now.fp, now.revision
                );
            }
        }
    }
    let new = ledger.keys().filter(|s| !golden.contains_key(*s)).count();

    println!(
        "\nrepro_ledger: {ok} reproduced, {mismatch} mismatched, {revised} revised upstream, \
         {stale} stale, {missing} missing (not in corpus), {unreadable} unreadable, {new} new \
         (not in golden) — {} golden entries",
        golden.len()
    );
    let mut fail = false;
    if missing != 0 || unreadable != 0 || stale != 0 {
        eprintln!(
            "REPRO LEDGER: FAIL — {missing} golden entries had no corpus file, {unreadable} \
             did not decode, {stale} were older than the golden"
        );
        fail = true;
    }
    if mismatch != 0 {
        eprintln!("REPRODUCIBILITY REGRESSION: {mismatch} fingerprints changed");
        fail = true;
    }
    if revised.saturating_mul(20) > golden.len() {
        eprintln!(
            "REPRO LEDGER: FAIL — {revised} entries were revised upstream, more than one in \
             twenty: replace their lines with those printed above"
        );
        fail = true;
    }
    if fail {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let models = args.next_if(|arg| arg == "--models").is_some();
    let Some(dir) = args.next().map(PathBuf::from) else {
        eprintln!("usage: repro_ledger [--models] <bcif_dir> [golden.tsv]");
        return ExitCode::from(2);
    };
    let golden_path = args.next().map(PathBuf::from);

    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("repro_ledger: cannot read {}: {e}", dir.display());
            return ExitCode::from(2);
        }
    };
    let mut bcifs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "bcif"))
        .collect();
    bcifs.sort();

    let ledger = build_ledger(&bcifs, models);

    let Some(golden_path) = golden_path else {
        // GENERATE mode: emit the ledger (this is what gets committed as the golden).
        let mut fail = false;
        for (stem, entry) in &ledger {
            if let Some(entry) = entry {
                println!("{}", entry.line(stem));
            } else {
                eprintln!("repro_ledger: {stem} does not decode");
                fail = true;
            }
        }
        return if fail {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        };
    };
    verify(&ledger, &golden_path)
}
