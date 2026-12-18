// SPDX-License-Identifier: BSD-3-Clause
//! [`StringColumn`] — a decoded string column kept in dictionary-encoded form.
//!
//! It lives in the model (the lowest crate) so both the codec layer that produces
//! it and the [`crate::AtomArray`] that stores it can share one type. The codec
//! constructs it directly from the wire dictionary via [`StringColumn::from_parts`];
//! the model bridges build it from resolved rows via [`StringColumn::from_str_iter`].

use crate::cif_value::Presence;
use crate::error::{ModelError, Result};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::borrow::Borrow;

/// A decoded string column kept in its **dictionary-encoded** form rather than
/// expanded to one owned `String` per row.
///
/// It holds one contiguous `data` blob of the unique strings, a `bounds` array of
/// their byte boundaries, and a per-row `idx` into them: row `i` is
/// `data[bounds[idx[i]] .. bounds[idx[i]+1]]`. This is **~3 allocations per column
/// regardless of row or unique count** — real string columns are ~98% repeated
/// (e.g. `_atom_site.group_PDB`: 2 unique values over 400k rows), and materializing
/// an owned `String` per row was the dominant source of decode/model allocation
/// churn. `data`/`bounds` mirror the wire `stringData`/`offsets`; dictionary entry 0
/// (`bounds[0..1]`, an empty slice) is the `-1` empty-row sentinel, so `idx` values
/// are the wire indices pre-shifted by `+1`.
///
/// The fields are private, and [`from_parts`](StringColumn::from_parts) checks that
/// `bounds` is non-decreasing, `bounds[0] == bounds[1] == 0`,
/// `*bounds.last() == data.len()`, every `bounds[k]` a UTF-8 char boundary of
/// `data`, and every `idx[i] + 1 < bounds.len()`, so [`get`](StringColumn::get)
/// resolves every row.
/// Offsets are `u32`: a column holds at most 4 GiB of distinct string data.
///
/// `==` compares the rows, not the dictionary: two columns holding the same rows
/// in different dictionaries are equal.
#[derive(Debug, Clone)]
pub struct StringColumn {
    data: String,
    bounds: Vec<u32>,
    idx: Vec<u32>,
}

/// `n` as a `u32` offset or index, or [`ModelError::StringColumnTooLarge`].
fn offset(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_too_wide| ModelError::StringColumnTooLarge)
}

impl StringColumn {
    /// Construct from dictionary parts: the unique-string blob `data`, the byte
    /// `bounds` of its entries (entry 0 is the empty row), and a per-row entry
    /// index `idx`.
    ///
    /// # Errors
    /// [`ModelError::InvalidStringColumn`] if the parts break an invariant in the
    /// type docs.
    pub fn from_parts(data: String, bounds: Vec<u32>, idx: Vec<u32>) -> Result<Self> {
        let well_formed = matches!(bounds.as_slice(), [0, 0, ..])
            && bounds.windows(2).all(|w| w.first() <= w.last())
            && bounds
                .last()
                .and_then(|&b| usize::try_from(b).ok())
                .is_some_and(|b| b == data.len())
            && bounds
                .iter()
                .all(|&b| usize::try_from(b).is_ok_and(|b| data.is_char_boundary(b)))
            && idx.iter().all(|&k| {
                usize::try_from(k)
                    .ok()
                    .and_then(|k| k.checked_add(1))
                    .is_some_and(|k1| k1 < bounds.len())
            });
        if !well_formed {
            return Err(ModelError::InvalidStringColumn);
        }
        Ok(Self { data, bounds, idx })
    }

    /// Build the dictionary form from per-row optional **values**, deduping on the
    /// value `T` (a cheap `Ord` compare) and formatting each unique only once —
    /// straight into the blob, with no intermediate `String`. `None` rows become the
    /// `""` sentinel.
    ///
    /// This is the numeric-column path: `from_str_iter` would dedup on the formatted
    /// *string* (a `Box<str>` key + `memcmp` per row), which is pure overhead for a
    /// column of unique integers like `_atom_site.id`. Here the key is the integer.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of distinct string data.
    pub fn from_display_values<T, I>(rows: I) -> Result<Self>
    where
        T: core::fmt::Display + PartialEq,
        I: IntoIterator<Item = Option<T>>,
    {
        use core::fmt::Write;
        let rows = rows.into_iter();
        let mut data = String::new();
        let mut bounds: Vec<u32> = Vec::with_capacity(2);
        bounds.push(0);
        bounds.push(0);
        let (lo, _) = rows.size_hint();
        let mut idx: Vec<u32> = Vec::with_capacity(lo);
        // Consecutive-run dedup — O(1) per row, no map. These columns are
        // run-structured (atoms are grouped by residue, so `auth_seq_id` repeats in
        // contiguous runs; `id` is strictly increasing, so every row is new and this
        // is simply flat). A masked row keeps `last` so a run survives a `.`/`?` gap.
        let mut next: u32 = 0;
        let mut last: Option<T> = None;
        let mut last_k: u32 = 0;
        for row in rows {
            let Some(val) = row else {
                idx.push(0);
                continue;
            };
            if last.as_ref() == Some(&val) {
                idx.push(last_k);
            } else {
                // A String never refuses a write, and Display may fail only when its writer does.
                let _infallible: core::fmt::Result = write!(data, "{val}");
                bounds.push(offset(data.len())?);
                next = next
                    .checked_add(1)
                    .ok_or(ModelError::StringColumnTooLarge)?;
                idx.push(next);
                last_k = next;
                last = Some(val);
            }
        }
        Ok(Self { data, bounds, idx })
    }

    /// Build the dictionary form from resolved rows (first-appearance dedup),
    /// borrowing each item — so it allocates on the order of the *unique* strings,
    /// not the rows. This is the bridge path: a reader resolves each row to a
    /// `&str`/`String` (applying its mask + default) and hands the iterator here.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of distinct string data.
    pub fn from_str_iter<S, I>(iter: I) -> Result<Self>
    where
        S: AsRef<str>,
        I: IntoIterator<Item = S>,
    {
        let iter = iter.into_iter();
        let mut data = String::new();
        // bounds[0] = 0 (sentinel start); bounds[1] = 0 (dict[0] = "" end, and the
        // first unique's start). Later pushes are the running `data.len()`.
        let mut bounds: Vec<u32> = Vec::with_capacity(2);
        bounds.push(0);
        bounds.push(0);
        let mut map: BTreeMap<Box<str>, u32> = BTreeMap::new();
        let (lo, _) = iter.size_hint();
        let mut idx: Vec<u32> = Vec::with_capacity(lo);
        for item in iter {
            let s = item.as_ref();
            if s.is_empty() {
                idx.push(0);
                continue;
            }
            let k = if let Some(&k) = map.get(s) {
                k
            } else {
                data.push_str(s);
                bounds.push(offset(data.len())?);
                // dict entry 0 is the "" sentinel, so uniques start at 1.
                let k = offset(map.len().saturating_add(1))?;
                map.insert(Box::from(s), k);
                k
            };
            idx.push(k);
        }
        Ok(Self { data, bounds, idx })
    }

    /// Build the dictionary form from rows, ASCII-upper-casing each **before** dedup —
    /// the element-symbol path. Holds the same rows as
    /// `from_str_iter(rows.map(|s| s.to_ascii_uppercase()))`, but reuses a single
    /// `scratch` buffer instead of allocating a fresh `String` per row, so it allocates
    /// on the order of the *unique* symbols, not the rows. (Profiling showed the naive
    /// per-row form was ~99.9% of the readers' temporary heap allocations.)
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of distinct string data.
    pub fn from_str_iter_ascii_uppercase<S, I>(iter: I) -> Result<Self>
    where
        S: AsRef<str>,
        I: IntoIterator<Item = S>,
    {
        let iter = iter.into_iter();
        let mut data = String::new();
        let mut bounds: Vec<u32> = Vec::with_capacity(2);
        bounds.push(0);
        bounds.push(0);
        let mut map: BTreeMap<Box<str>, u32> = BTreeMap::new();
        let (lo, _) = iter.size_hint();
        let mut idx: Vec<u32> = Vec::with_capacity(lo);
        let mut scratch = String::new();
        for item in iter {
            let s = item.as_ref();
            if s.is_empty() {
                idx.push(0);
                continue;
            }
            scratch.clear();
            scratch.push_str(s);
            scratch.make_ascii_uppercase();
            let k = if let Some(&k) = map.get(scratch.as_str()) {
                k
            } else {
                data.push_str(&scratch);
                bounds.push(offset(data.len())?);
                let k = offset(map.len().saturating_add(1))?;
                map.insert(Box::from(scratch.as_str()), k);
                k
            };
            idx.push(k);
        }
        Ok(Self { data, bounds, idx })
    }

    /// Send masked rows to the `""` sentinel (dictionary entry 0), **reusing the
    /// dictionary in place** — the fast model-flatten path when the reader's default
    /// is the empty string. `codes[i] != Present` sends row `i` to `""`. O(rows), no
    /// allocation and no re-dedup: the decoded `StringColumn` is returned as-is but
    /// for the masked indices, so the wire dictionary is kept intact.
    #[must_use]
    pub fn mask_to_empty(mut self, codes: &[Presence]) -> Self {
        for (slot, &code) in self.idx.iter_mut().zip(codes) {
            if code != Presence::Present {
                *slot = 0;
            }
        }
        self
    }

    /// The column [`from_str_iter`](Self::from_str_iter) builds from `f` of each row's
    /// string: every distinct result once, in the order the rows first hold it. `f` is
    /// called once for each dictionary entry the rows use and not once per row, so a
    /// long string on many rows is read once.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of distinct string data.
    pub fn map_strings<S: AsRef<str>>(&self, mut f: impl FnMut(&str) -> S) -> Result<Self> {
        let mut dictionary: Interned<Box<str>> = Interned::new();
        let idx = self.map_entries(|s| {
            let made = f(s);
            let made = made.as_ref();
            dictionary.entry(made, || Box::from(made))
        });
        dictionary.column(idx)
    }

    /// One value per row: `f` of the row's string, with `f` called once for each
    /// dictionary entry the rows use, in the order they first use it, and not once
    /// per row. A string held once and named by many rows is so read once, however
    /// long it is.
    ///
    /// Two entries may hold the same string; `f` is then called for each.
    pub fn map_entries<'a, T: Clone>(&'a self, mut f: impl FnMut(&'a str) -> T) -> Vec<T> {
        let mut memo: Memo<T> = Memo::new(self.bounds.len().saturating_sub(1), self.idx.len());
        let mut out = Vec::with_capacity(self.idx.len());
        for &k in &self.idx {
            let value = if let Some(seen) = memo.get(k) {
                seen.clone()
            } else {
                #[cfg(test)]
                visits::count();
                let made = f(self.entry_str(k).unwrap_or(""));
                memo.set(k, made.clone());
                made
            };
            out.push(value);
        }
        out
    }

    /// The rows of `columns`, one column after the other, in one dictionary: the
    /// column [`from_str_iter`](Self::from_str_iter) builds from the same rows, with
    /// each column's dictionary entries compared once each, not once per row.
    ///
    /// # Errors
    /// [`ModelError::StringColumnTooLarge`] past 4 GiB of distinct string data.
    pub fn concat<'a>(columns: impl IntoIterator<Item = &'a Self>) -> Result<Self> {
        let mut dictionary: Interned<&'a str> = Interned::new();
        let mut idx: Vec<u32> = Vec::new();
        for column in columns {
            idx.append(&mut column.map_entries(|s| dictionary.entry(s, || s)));
        }
        dictionary.column(idx)
    }

    /// For each row a number that rows share exactly when their strings are equal,
    /// and each number's string: the numbers count from 0 in the order the strings
    /// first appear. Each dictionary entry the rows use is compared once, so rows
    /// are then told apart by number, without reading a string again.
    pub(crate) fn classes(&self) -> (Vec<u32>, Vec<&str>) {
        let mut texts: Vec<&str> = Vec::new();
        let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
        let rows = self.map_entries(|s| {
            if let Some(&class) = seen.get(s) {
                return class;
            }
            // A column holds fewer than 2^32 entries, so the count fits.
            let class = u32::try_from(texts.len()).unwrap_or(u32::MAX);
            texts.push(s);
            seen.insert(s, class);
            class
        });
        (rows, texts)
    }

    /// The number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.idx.len()
    }

    /// `true` if the column has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    /// Row `i` as a borrowed string slice, or `None` if `i` is out of range.
    ///
    /// **Never panics**: the row/dictionary indices and slice bounds are all read
    /// through `get`/`try_from`/`str::get`, and a well-formed column resolves every
    /// in-range row to `Some`.
    #[must_use]
    pub fn get(&self, i: usize) -> Option<&str> {
        self.entry_str(*self.idx.get(i)?)
    }

    /// Dictionary entry `k` as a string slice, or `None` past the dictionary.
    pub(crate) fn entry_str(&self, k: u32) -> Option<&str> {
        let k = usize::try_from(k).ok()?;
        let lo = usize::try_from(*self.bounds.get(k)?).ok()?;
        let hi = usize::try_from(*self.bounds.get(k.checked_add(1)?)?).ok()?;
        self.data.get(lo..hi)
    }

    /// Row `i`'s dictionary entry, or `None` if `i` is out of range.
    pub(crate) fn entry(&self, i: usize) -> Option<u32> {
        self.idx.get(i).copied()
    }

    /// A column whose rows are `idx`, entries of this column's dictionary, which it
    /// copies whole.
    ///
    /// # Errors
    /// [`ModelError::InvalidStringColumn`] for an entry past the dictionary.
    pub(crate) fn with_entries(&self, idx: Vec<u32>) -> Result<Self> {
        Self::from_parts(self.data.clone(), self.bounds.clone(), idx)
    }

    /// The rows at `rows`, in that order, in a dictionary of only the entries they
    /// use. Entries are copied once each and never compared.
    ///
    /// # Errors
    /// [`ModelError::RangeOutOfBounds`] for a row past the column, and
    /// [`ModelError::StringColumnTooLarge`] as for the other constructors.
    pub(crate) fn select(&self, rows: &[usize]) -> Result<Self> {
        self.select_iter(rows.iter().copied())
    }

    /// [`select`](Self::select) over rows given as an iterator, such as a range.
    ///
    /// # Errors
    /// As [`select`](Self::select).
    pub(crate) fn select_iter(&self, rows: impl ExactSizeIterator<Item = usize>) -> Result<Self> {
        let mut remap: Memo<u32> = Memo::new(self.bounds.len().saturating_sub(1), rows.len());
        let mut data = String::new();
        let mut bounds: Vec<u32> = alloc::vec![0, 0];
        let mut idx: Vec<u32> = Vec::with_capacity(rows.len());
        for row in rows {
            let k = self.entry(row).ok_or(ModelError::RangeOutOfBounds {
                start: row,
                len: 1,
                parent_len: self.len(),
            })?;
            let new = match (k, remap.get(k).copied()) {
                (0, _) => 0,
                (_, Some(new)) => new,
                (_, None) => {
                    let new = offset(bounds.len().saturating_sub(1))?;
                    data.push_str(self.entry_str(k).unwrap_or(""));
                    bounds.push(offset(data.len())?);
                    remap.set(k, new);
                    new
                }
            };
            idx.push(new);
        }
        Ok(Self { data, bounds, idx })
    }

    /// The bytes [`select`](Self::select) copies when it is called once for each of
    /// `groups`: for each group, every dictionary entry its rows use, once. A row
    /// past the column counts nothing.
    pub(crate) fn selected_bytes(&self, groups: &[&[usize]]) -> usize {
        self.selected_bytes_iter(groups.iter().map(|rows| rows.iter().copied()))
    }

    /// [`selected_bytes`](Self::selected_bytes) over groups given as iterators, such as
    /// ranges.
    pub(crate) fn selected_bytes_iter<G: IntoIterator<Item = usize>>(
        &self,
        groups: impl IntoIterator<Item = G>,
    ) -> usize {
        // The last group that used each entry, so one pass counts every group.
        let mut last: Vec<usize> = alloc::vec![0; self.bounds.len().saturating_sub(1)];
        let mut bytes: usize = 0;
        for (group, rows) in groups.into_iter().enumerate() {
            let stamp = group.saturating_add(1);
            for row in rows {
                let Some(k) = self.entry(row) else { continue };
                let slot = usize::try_from(k).ok().and_then(|k| last.get_mut(k));
                if let Some(slot) = slot.filter(|slot| **slot != stamp) {
                    *slot = stamp;
                    bytes = bytes.saturating_add(self.entry_str(k).map_or(0, str::len));
                }
            }
        }
        bytes
    }

    /// The bytes of the dictionary's strings, for a test of what a column holds.
    #[cfg(test)]
    pub(crate) fn dictionary_bytes(&self) -> usize {
        self.data.len()
    }

    /// Iterate the rows as `&str`, dictionary-resolved with no allocation.
    pub fn iter(&self) -> impl Iterator<Item = &str> + '_ {
        (0..self.len()).map(move |i| self.get(i).unwrap_or(""))
    }

    /// Materialize to one owned `String` per row — the escape hatch for callers
    /// that need `Vec<String>`. This re-runs the per-row allocation the dictionary
    /// form avoids, so prefer [`get`](Self::get)/[`iter`](Self::iter) on hot paths.
    #[must_use]
    pub fn to_vec(&self) -> Vec<String> {
        self.iter().map(String::from).collect()
    }
}

/// What has been made of each dictionary entry met so far, for
/// [`StringColumn::select`] and [`StringColumn::map_entries`]: a table over the
/// dictionary when it is no longer than the rows, a map otherwise, so that a pass
/// costs on the order of its rows, not of the dictionary.
enum Memo<T> {
    Table(Vec<Option<T>>),
    Map(BTreeMap<u32, T>),
}

impl<T: Clone> Memo<T> {
    fn new(entries: usize, rows: usize) -> Self {
        if entries <= rows {
            Self::Table(alloc::vec![None; entries])
        } else {
            Self::Map(BTreeMap::new())
        }
    }

    fn get(&self, entry: u32) -> Option<&T> {
        match self {
            Self::Table(t) => usize::try_from(entry)
                .ok()
                .and_then(|k| t.get(k))
                .and_then(Option::as_ref),
            Self::Map(m) => m.get(&entry),
        }
    }

    fn set(&mut self, entry: u32, value: T) {
        match self {
            Self::Table(t) => {
                if let Some(slot) = usize::try_from(entry).ok().and_then(|k| t.get_mut(k)) {
                    *slot = Some(value);
                }
            }
            Self::Map(m) => {
                m.insert(entry, value);
            }
        }
    }
}

/// A dictionary as it is built, for [`StringColumn::map_strings`] and
/// [`StringColumn::concat`]: each distinct non-empty string once, in the order first
/// given, under the entry number its rows hold. `K` is what remembers a string: the
/// string where it outlives the dictionary, a copy where it does not.
struct Interned<K> {
    data: String,
    bounds: Vec<u32>,
    seen: BTreeMap<K, u32>,
    /// A string did not fit: the dictionary is past a column's 4 GiB.
    full: bool,
}

impl<K: Ord + Borrow<str>> Interned<K> {
    fn new() -> Self {
        Self {
            data: String::new(),
            bounds: alloc::vec![0, 0],
            seen: BTreeMap::new(),
            full: false,
        }
    }

    /// The entry number of `s`, which is added, remembered by `key()`, if it is new.
    /// The empty string is entry 0; so is a string that does not fit, and
    /// [`column`](Self::column) then fails.
    fn entry(&mut self, s: &str, key: impl FnOnce() -> K) -> u32 {
        if s.is_empty() {
            return 0;
        }
        if let Some(&k) = self.seen.get(s) {
            return k;
        }
        let end = offset(self.data.len().saturating_add(s.len()));
        let (Ok(end), Ok(k)) = (end, offset(self.seen.len().saturating_add(1))) else {
            self.full = true;
            return 0;
        };
        self.data.push_str(s);
        self.bounds.push(end);
        self.seen.insert(key(), k);
        k
    }

    /// The column of this dictionary whose rows hold the entries `idx`.
    fn column(self, idx: Vec<u32>) -> Result<StringColumn> {
        if self.full {
            return Err(ModelError::StringColumnTooLarge);
        }
        Ok(StringColumn {
            data: self.data,
            bounds: self.bounds,
            idx,
        })
    }
}

impl PartialEq for StringColumn {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for StringColumn {}

impl TryFrom<Vec<String>> for StringColumn {
    type Error = ModelError;

    /// Build the dictionary form from owned rows (first-appearance dedup) — the
    /// inverse of [`to_vec`](StringColumn::to_vec).
    fn try_from(rows: Vec<String>) -> Result<Self> {
        Self::from_str_iter(rows)
    }
}

impl Default for StringColumn {
    /// The empty column: no rows, the `""` sentinel dictionary entry only. `bounds`
    /// carries the `[0, 0]` sentinel so the `bounds.len() >= 2` invariant holds.
    fn default() -> Self {
        Self {
            data: String::new(),
            bounds: alloc::vec![0, 0],
            idx: Vec::new(),
        }
    }
}

/// The dictionary entries [`StringColumn::map_entries`] has read on this thread, for
/// a test of how often a string is read.
#[cfg(test)]
pub(crate) mod visits {
    use core::cell::Cell;

    std::thread_local! {
        static VISITS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn count() {
        VISITS.with(|v| v.set(v.get().saturating_add(1)));
    }

    /// The entries read while `f` ran.
    pub(crate) fn during<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let before = VISITS.with(Cell::get);
        let out = f();
        (out, VISITS.with(Cell::get).saturating_sub(before))
    }
}

#[cfg(test)]
mod tests {
    use super::{StringColumn, visits};
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;

    /// Entries 1 "x", 2 "yy", 3 "x" again and 4 "unused", over `rows` rows that name
    /// 1, 2, 3 and the empty row in turn.
    fn repeating(rows: usize) -> StringColumn {
        let idx = (0..rows).map(|i| [1u32, 2, 3, 0][i % 4]).collect();
        StringColumn::from_parts(String::from("xyyxunused"), vec![0, 0, 1, 3, 4, 10], idx).unwrap()
    }

    /// `map_entries` calls its function once for each entry the rows use, in the
    /// order they first use it, through the table (as many rows as entries) and
    /// through the map (fewer): never once per row, and never for an unused entry.
    #[test]
    fn map_entries_reads_each_entry_in_use_once() {
        for rows in [4usize, 5, 1000] {
            let col = repeating(rows);
            let mut read: Vec<&str> = Vec::new();
            let lens = col.map_entries(|s| {
                read.push(s);
                s.len()
            });
            assert_eq!(read, ["x", "yy", "x", ""], "{rows} rows");
            let want: Vec<usize> = col.iter().map(str::len).collect();
            assert_eq!(lens, want, "{rows} rows");
        }
        // Fewer rows than entries: only the entries those rows name.
        let col = repeating(2);
        let mut read: Vec<&str> = Vec::new();
        assert_eq!(col.map_entries(|s| read.push(s)).len(), 2);
        assert_eq!(read, ["x", "yy"]);
    }

    /// `map_strings` is `from_str_iter` of `f` of the rows, part for part: entries
    /// that become equal are one and an unused entry is gone. `f` runs once for each
    /// entry in use, the empty one too: 5 times for 6000 rows here.
    #[test]
    fn map_strings_is_from_str_iter_of_the_mapped_rows_with_each_entry_read_once() {
        // Entries fe, Fe, é, cl and one no row names; rows fe Fe "" cl fe é, and again.
        let col = StringColumn::from_parts(
            String::from("feFeéclunused"),
            vec![0, 0, 2, 4, 6, 8, 14],
            (0..6000).map(|i| [1u32, 2, 0, 4, 1, 3][i % 6]).collect(),
        )
        .unwrap();
        let (upper, read) = visits::during(|| col.map_strings(str::to_ascii_uppercase).unwrap());
        assert_eq!(read, 5);
        let by_row = StringColumn::from_str_iter_ascii_uppercase(col.iter()).unwrap();
        assert_eq!(upper.data, "FECLé");
        assert_eq!(upper.data, by_row.data);
        assert_eq!(upper.bounds, by_row.bounds);
        assert_eq!(upper.idx, by_row.idx);
        // A result that is empty is the empty row, and no entry.
        let blank = col.map_strings(|_| "").unwrap();
        assert_eq!((blank.len(), blank.data.as_str()), (6000, ""));
        assert_eq!(blank.bounds, [0, 0]);
    }

    /// `concat` is `from_str_iter` of the same rows, part for part, and reads each
    /// column's entries once each: 4 for each 1000-row column here, not 1000.
    #[test]
    fn concat_is_from_str_iter_with_each_entry_read_once() {
        let (a, b) = (repeating(1000), repeating(1001));
        let c = StringColumn::from_str_iter(["zz", "x", "", "zz", "new"]).unwrap();
        let (joined, read) = visits::during(|| StringColumn::concat([&a, &b, &c]).unwrap());
        assert_eq!(read, 4 + 4 + 4);
        let by_row = StringColumn::from_str_iter(a.iter().chain(b.iter()).chain(c.iter())).unwrap();
        assert_eq!(joined.data, by_row.data);
        assert_eq!(joined.data, "xyyzznew");
        assert_eq!(joined.bounds, by_row.bounds);
        assert_eq!(joined.idx, by_row.idx);
        let none: [&StringColumn; 0] = [];
        assert_eq!(StringColumn::concat(none).unwrap(), StringColumn::default());
    }

    /// `classes` numbers the rows by their text: two entries of one string share a
    /// number, and each entry in use is compared once.
    #[test]
    fn classes_number_rows_by_text_with_each_entry_read_once() {
        let col = repeating(1000);
        let ((rows, texts), read) = visits::during(|| col.classes());
        assert_eq!(read, 4);
        assert_eq!(texts, ["x", "yy", ""]);
        assert_eq!(rows.len(), 1000);
        assert_eq!(rows.get(..8), Some(&[0u32, 1, 0, 2, 0, 1, 0, 2][..]));
    }

    /// `select` keeps one dictionary entry per old entry it meets, in the order met,
    /// through the table (as many rows as entries) and through the map (fewer).
    #[test]
    fn select_keeps_only_the_entries_it_uses() {
        // Entries 1 "x", 2 "y", 3 "z" and 4 "unused"; rows x y x "" z x.
        let col = StringColumn::from_parts(
            String::from("xyzunused"),
            vec![0, 0, 1, 2, 3, 9],
            vec![1, 2, 1, 0, 3, 1],
        )
        .unwrap();
        for (rows, data, bounds, idx) in [
            (
                &[0usize, 2, 5, 1, 0][..],
                "xy",
                &[0u32, 0, 1, 2][..],
                &[1u32, 1, 1, 2, 1][..],
            ),
            (&[3, 1, 3, 1], "y", &[0, 0, 1], &[0, 1, 0, 1]),
            (&[4, 4], "z", &[0, 0, 1], &[1, 1]),
        ] {
            let out = col.select(rows).unwrap();
            assert_eq!(out.data, data);
            assert_eq!(out.bounds, bounds);
            assert_eq!(out.idx, idx);
        }
    }

    /// `selected_bytes` is the string data `select` copies, over every group.
    #[test]
    fn selected_bytes_is_what_select_copies() {
        // Entries 1 "x", 2 "yy", 3 "zzz" and 4 "unused"; rows x yy x "" zzz x.
        let col = StringColumn::from_parts(
            String::from("xyyzzzunused"),
            vec![0, 0, 1, 3, 6, 12],
            vec![1, 2, 1, 0, 3, 1],
        )
        .unwrap();
        for groups in [
            vec![vec![0usize, 1, 2, 3, 4, 5]],
            // "x" is on three groups and counts in each; a group of the empty row.
            vec![vec![0, 1], vec![2, 4], vec![5, 5, 0], vec![3], vec![]],
            // A group that returns to an entry an earlier group used.
            vec![vec![1], vec![4], vec![1]],
            vec![],
        ] {
            let copied: usize = groups
                .iter()
                .map(|rows| col.select(rows).unwrap().data.len())
                .sum();
            let slices: Vec<&[usize]> = groups.iter().map(Vec::as_slice).collect();
            assert_eq!(col.selected_bytes(&slices), copied, "{groups:?}");
        }
        assert_eq!(
            col.selected_bytes(&[&[0, 1], &[2, 4], &[5, 5, 0]]),
            3 + 4 + 1
        );
        // A row past the column counts nothing.
        assert_eq!(col.selected_bytes(&[&[1, 6, 99]]), 2);
    }
}
