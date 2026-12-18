// SPDX-License-Identifier: BSD-3-Clause
//! What the fuzz targets in `fuzz_targets/` share.
//!
//! The codec targets assert a codec law (the roundtrip identity) inline. The writer
//! targets start from an arbitrary [`Atoms`], write it, read the output back and
//! compare; the limit targets read one input under two limit settings ([`limit`]).
//! Everything here is hand-written, with no MessagePack or serde crate, so the fuzz
//! tier adds no dependency beyond `libfuzzer-sys` and `arbitrary`.

use arbitrary::{Arbitrary, Result, Unstructured};
use core::fmt;
use core::num::NonZeroUsize;
use foldparse_binarycif::{DataColumn, OwnedBlock, OwnedCategory, OwnedColumn, OwnedFile};
use foldparse_model::{
    AtomArray, AtomArrayBuilder, Hierarchy, Model, ModelSelector, RES_ID_NULL, Range, StringColumn,
};

/// Text the writers' quoting and fixed-column rules turn on.
const WORDS: [&str; 46] = [
    "",
    ".",
    "?",
    "A",
    "CA",
    "FE",
    "HOH",
    "HD21",
    "ATOM",
    "HETATM",
    "data_",
    "loop_x",
    "STOP_",
    "global_",
    "save_a",
    "_a",
    "#",
    "$a",
    "[",
    "]",
    ";",
    "'",
    "\"",
    "a b",
    "a'b",
    "a' b",
    "a\" b",
    "' \"",
    "a' b\" c",
    "\t",
    " ",
    " A",
    "A ",
    "~AB",
    "1",
    "-1",
    "-999",
    "10000",
    "99999",
    "100000",
    "87440031",
    "2147483647",
    "+7",
    "1e3",
    "nan",
    "inf",
];

/// Numbers at the edges of the text writers' formats.
const FLOATS: [f64; 22] = [
    0.0,
    -0.0,
    0.5,
    -0.5,
    1.0,
    2.5,
    9.5,
    0.0005,
    -0.0004,
    0.005,
    9999.9996,
    -999.9996,
    999.995,
    99_999.999,
    1e15,
    1e300,
    f64::MAX,
    f64::MIN_POSITIVE,
    5e-324,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

/// The largest residue number PDB's four hybrid-36 columns hold.
const MAX_RES_SEQ: i32 = 2_436_111;
/// The largest serial PDB's five hybrid-36 columns hold.
const MAX_SERIAL: i32 = 87_440_031;

/// `min` to `max` ASCII characters, each from `first` to `last`.
fn chars(u: &mut Unstructured<'_>, min: u8, max: u8, first: u8, last: u8) -> Result<String> {
    let len = u.int_in_range(min..=max)?;
    let mut s = String::new();
    for _ in 0..len {
        s.push(char::from(u.int_in_range(first..=last)?));
    }
    Ok(s)
}

/// A whole number from `low` to `high` as text; no text one time in four.
fn number_text(u: &mut Unstructured<'_>, low: i32, high: i32) -> Result<String> {
    if u.ratio(1u8, 4u8)? {
        return Ok(String::new());
    }
    Ok(u.int_in_range(low..=high)?.to_string())
}

/// A number that fits PDB's columns and has more decimals than they keep.
fn tidy_float(u: &mut Unstructured<'_>) -> Result<f64> {
    Ok(f64::from(u.int_in_range(-400_000i32..=4_000_000)?) / 4096.0)
}

/// A text value: any string, a word of [`WORDS`], or a few printable ASCII bytes.
fn text(u: &mut Unstructured<'_>) -> Result<String> {
    Ok(match u.int_in_range(0u8..=3)? {
        0 => String::arbitrary(u)?,
        1 => String::from(*u.choose(&WORDS)?),
        _ => {
            let len = u.int_in_range(0u8..=4)?;
            let mut s = String::new();
            for _ in 0..len {
                s.push(char::from(u.int_in_range(0x20u8..=0x7e)?));
            }
            s
        }
    })
}

/// A number: any bit pattern, one of [`FLOATS`], thousandths or eighths.
fn float(u: &mut Unstructured<'_>) -> Result<f64> {
    Ok(match u.int_in_range(0u8..=3)? {
        0 => f64::from_bits(u.arbitrary()?),
        1 => *u.choose(&FLOATS)?,
        2 => f64::from(u.arbitrary::<i32>()?) / 1000.0,
        _ => f64::from(u.arbitrary::<i16>()?) / 8.0,
    })
}

/// One atom: a row of every column an [`AtomArray`] holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Atom {
    /// `label_asym_id`.
    pub chain_id: String,
    /// `label_seq_id`; `None` where the row has none.
    pub res_id: Option<i32>,
    /// `label_comp_id`.
    pub res_name: String,
    /// `label_atom_id`.
    pub atom_name: String,
    /// `type_symbol`.
    pub element: String,
    /// `HETATM`.
    pub hetero: bool,
    /// `Cartn_x`, `Cartn_y`, `Cartn_z`.
    pub coord: [f64; 3],
    /// `B_iso_or_equiv`.
    pub b_factor: f64,
    /// `occupancy`.
    pub occupancy: f64,
    /// `pdbx_formal_charge`.
    pub charge: f64,
    /// `label_entity_id`.
    pub label_entity_id: String,
    /// `auth_seq_id`.
    pub auth_seq_id: String,
    /// `_atom_site.id`.
    pub atom_id: String,
    /// `pdbx_PDB_ins_code`.
    pub ins_code: String,
    /// `label_alt_id`.
    pub alt_id: String,
    /// `auth_asym_id`.
    pub auth_asym_id: String,
}

impl Atom {
    /// An atom every writer takes: each text field fits its PDB column and has no
    /// space in it, each number fits its own. One time in eight the residue number
    /// and the serial run past PDB's decimal columns, into hybrid-36. The PDB text of
    /// such atoms settles ([`pdb_text_settles`]) unless the element is left out, which
    /// it is one time in eight.
    fn tidy(u: &mut Unstructured<'_>) -> Result<Self> {
        let (seq, serial) = if u.ratio(1u8, 8u8)? {
            (MAX_RES_SEQ, MAX_SERIAL)
        } else {
            (9999, 99_999)
        };
        Ok(Self {
            chain_id: chars(u, 1, 2, b'A', b'Z')?,
            res_id: if u.ratio(1u8, 8u8)? {
                None
            } else {
                Some(u.int_in_range(-999..=seq)?)
            },
            res_name: chars(u, 1, 3, b'!', b'~')?,
            atom_name: chars(u, 1, 4, b'!', b'~')?,
            element: if u.ratio(1u8, 8u8)? {
                String::new()
            } else {
                chars(u, 1, 2, b'A', b'Z')?
            },
            hetero: bool::arbitrary(u)?,
            coord: [tidy_float(u)?, tidy_float(u)?, tidy_float(u)?],
            b_factor: tidy_float(u)?,
            occupancy: tidy_float(u)?,
            charge: f64::from(u.int_in_range(-9i8..=9)?),
            label_entity_id: number_text(u, 1, 99)?,
            auth_seq_id: number_text(u, -999, seq)?,
            atom_id: number_text(u, -9999, serial)?,
            ins_code: chars(u, 0, 1, b'A', b'Z')?,
            alt_id: chars(u, 0, 1, b'!', b'~')?,
            auth_asym_id: chars(u, 0, 2, b'!', b'~')?,
        })
    }

    /// An atom of anything: most writers refuse most of these.
    fn wild(u: &mut Unstructured<'_>) -> Result<Self> {
        Ok(Self {
            chain_id: text(u)?,
            // The model keeps `RES_ID_NULL` for a row with no id.
            res_id: Option::<i32>::arbitrary(u)?.filter(|&id| id != RES_ID_NULL),
            res_name: text(u)?,
            atom_name: text(u)?,
            element: text(u)?,
            hetero: bool::arbitrary(u)?,
            coord: [float(u)?, float(u)?, float(u)?],
            b_factor: float(u)?,
            occupancy: float(u)?,
            charge: float(u)?,
            label_entity_id: text(u)?,
            auth_seq_id: text(u)?,
            atom_id: text(u)?,
            ins_code: text(u)?,
            alt_id: text(u)?,
            auth_asym_id: text(u)?,
        })
    }
}

/// Three atoms in four are [`Atom::tidy`], so that an array of several rows is
/// written and the checks behind the write run; the fourth is [`Atom::wild`].
impl<'a> Arbitrary<'a> for Atom {
    fn arbitrary(u: &mut Unstructured<'a>) -> Result<Self> {
        if u.ratio(3u8, 4u8)? {
            Self::tidy(u)
        } else {
            Self::wild(u)
        }
    }
}

/// A data block's name: mostly one the mmCIF writer takes.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockName(pub String);

impl<'a> Arbitrary<'a> for BlockName {
    fn arbitrary(u: &mut Unstructured<'a>) -> Result<Self> {
        Ok(Self(if u.ratio(1u8, 8u8)? {
            text(u)?
        } else {
            chars(u, 1, 8, b'!', b'~')?
        }))
    }
}

/// An arbitrary structure, row by row: what a writer target writes.
#[derive(Arbitrary, Debug, Clone, PartialEq)]
pub struct Atoms(pub Vec<Atom>);

impl Atoms {
    /// The rows as an [`AtomArray`], with no hierarchy. `None` only if the model
    /// refuses them, which these rows give it no reason to.
    #[must_use]
    pub fn array(&self) -> Option<AtomArray> {
        let rows = &self.0;
        let strings = |f: fn(&Atom) -> &String| StringColumn::from_str_iter(rows.iter().map(f));
        let floats = |f: fn(&Atom) -> f64| rows.iter().map(f).collect::<Vec<f64>>();
        AtomArrayBuilder {
            n: rows.len(),
            chain_id: strings(|a| &a.chain_id).ok()?,
            res_id: rows
                .iter()
                .map(|a| a.res_id.unwrap_or(RES_ID_NULL))
                .collect(),
            res_id_present: rows.iter().map(|a| a.res_id.is_some()).collect(),
            res_name: strings(|a| &a.res_name).ok()?,
            atom_name: strings(|a| &a.atom_name).ok()?,
            element: strings(|a| &a.element).ok()?,
            hetero: rows.iter().map(|a| a.hetero).collect(),
            coord_x: floats(|a| a.coord[0]),
            coord_y: floats(|a| a.coord[1]),
            coord_z: floats(|a| a.coord[2]),
            b_factor: floats(|a| a.b_factor),
            occupancy: floats(|a| a.occupancy),
            charge: floats(|a| a.charge),
            label_entity_id: strings(|a| &a.label_entity_id).ok()?,
            auth_seq_id: strings(|a| &a.auth_seq_id).ok()?,
            atom_id: strings(|a| &a.atom_id).ok()?,
            ins_code: strings(|a| &a.ins_code).ok()?,
            alt_id: strings(|a| &a.alt_id).ok()?,
            auth_asym_id: strings(|a| &a.auth_asym_id).ok()?,
            hierarchy: Hierarchy::default(),
        }
        .build()
        .ok()
    }

    /// The rows as the mmCIF and BinaryCIF readers return them: `res_name` and
    /// `element` in ASCII upper case, everything else as it is.
    #[must_use]
    pub fn upper_cased(&self) -> Self {
        Self(
            self.0
                .iter()
                .map(|atom| Atom {
                    res_name: atom.res_name.to_ascii_uppercase(),
                    element: atom.element.to_ascii_uppercase(),
                    ..atom.clone()
                })
                .collect(),
        )
    }
}

/// Whether two arrays hold the same atoms, numbers compared bit for bit, a NaN of any
/// bits as the one NaN the readers store: `==` on an [`AtomArray`] calls `-0.0` equal
/// to `0.0`.
#[must_use]
pub fn same_atoms(a: &AtomArray, b: &AtomArray) -> bool {
    let bits = |v: &[f64]| {
        v.iter()
            .map(|x| if x.is_nan() { f64::NAN } else { *x }.to_bits())
            .collect::<Vec<u64>>()
    };
    let floats = |f: fn(&AtomArray) -> &[f64]| bits(f(a)) == bits(f(b));
    a.len() == b.len()
        && a.chain_id() == b.chain_id()
        && a.res_id() == b.res_id()
        && a.res_id_present() == b.res_id_present()
        && a.res_name() == b.res_name()
        && a.atom_name() == b.atom_name()
        && a.element() == b.element()
        && a.hetero() == b.hetero()
        && floats(AtomArray::coord_x)
        && floats(AtomArray::coord_y)
        && floats(AtomArray::coord_z)
        && floats(AtomArray::b_factor)
        && floats(AtomArray::occupancy)
        && floats(AtomArray::charge)
        && a.label_entity_id() == b.label_entity_id()
        && a.auth_seq_id() == b.auth_seq_id()
        && a.atom_id() == b.atom_id()
        && a.ins_code() == b.ins_code()
        && a.alt_id() == b.alt_id()
        && a.auth_asym_id() == b.auth_asym_id()
        && a.hierarchy() == b.hierarchy()
}

/// Whether two models are the same: number, whether the number is assumed, and atoms
/// ([`same_atoms`]).
#[must_use]
pub fn same_model(a: &Model, b: &Model) -> bool {
    a.number == b.number && a.number_assumed == b.number_assumed && same_atoms(&a.atoms, &b.atoms)
}

/// [`same_model`] over the models a reader split a file into.
#[must_use]
pub fn same_models(a: &[Model], b: &[Model]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_model(x, y))
}

/// Whether `models` is the one model `number` (`assumed` if the file gave none) of
/// `atoms`.
#[must_use]
pub fn one_model(models: &[Model], number: i32, assumed: bool, atoms: &AtomArray) -> bool {
    matches!(models, [model] if same_model(model, &Model::new(number, assumed, atoms.clone())))
}

/// The positions and numbers to try as selectors, a handful whatever the count: the
/// first and last positions, one past the end, and the numbers of the first and last
/// models and one no model has.
fn probes(models: &[Model]) -> (Vec<usize>, Vec<i32>) {
    let count = models.len();
    let mut positions = vec![1, 2, 3];
    positions.extend([count.saturating_sub(2), count.saturating_sub(1), count]);
    positions.extend([count.saturating_add(1), count.saturating_add(2)]);
    positions.retain(|&k| k > 0);
    positions.sort_unstable();
    positions.dedup();
    let mut numbers: Vec<i32> = models
        .iter()
        .take(3)
        .chain(models.iter().skip(count.saturating_sub(3)))
        .map(|model| model.number)
        .collect();
    let absent = (0..)
        .take(count.saturating_add(1))
        .find(|n| models.iter().all(|model| model.number != *n))
        .unwrap_or(i32::MIN);
    numbers.push(absent);
    (positions, numbers)
}

/// Asserts that every [`ModelSelector`] reads what `all` (the reader's whole-file
/// split) says: if `all` is an error every selector is one; else `Nth(k)` is the
/// `k`-th model, `NthFromLast(k)` the `k`-th from the end, `Number(n)` the first model
/// numbered `n`, a position past the end is not found, and `Only` is the model of a
/// one-model file and a multiple-models refusal of any other.
/// Only a handful of selectors are tried, so the work is bounded whatever the count.
///
/// `one` reads one model; `not_found` and `multiple` say what its errors are
/// (`multiple` gives the number of models).
///
/// # Panics
/// If a selector reads anything else.
pub fn assert_selectors<E: fmt::Debug>(
    all: &core::result::Result<Vec<Model>, E>,
    one: impl Fn(ModelSelector) -> core::result::Result<Model, E>,
    not_found: impl Fn(&E) -> bool,
    multiple: impl Fn(&E) -> Option<usize>,
) {
    let Ok(models) = all else {
        let max = NonZeroUsize::MAX;
        for selector in [
            ModelSelector::Only,
            ModelSelector::Number(1),
            ModelSelector::Nth(NonZeroUsize::MIN),
            ModelSelector::NthFromLast(NonZeroUsize::MIN),
            ModelSelector::NthFromLast(max),
        ] {
            let read = one(selector);
            assert!(
                read.is_err(),
                "the whole split is refused ({all:?}); {selector:?} reads {read:?}"
            );
        }
        return;
    };
    let count = models.len();
    let (positions, numbers) = probes(models);
    let expect = |selector: ModelSelector, want: Option<&Model>| {
        let read = one(selector);
        let agrees = match (want, &read) {
            (Some(want), Ok(got)) => same_model(want, got),
            (None, Err(e)) => not_found(e),
            _ => false,
        };
        assert!(
            agrees,
            "{selector:?} reads {read:?}; the split of {count} models has {want:?}"
        );
    };
    for k in positions {
        let Some(nz) = NonZeroUsize::new(k) else {
            continue;
        };
        expect(
            ModelSelector::Nth(nz),
            k.checked_sub(1).and_then(|i| models.get(i)),
        );
        expect(
            ModelSelector::NthFromLast(nz),
            count.checked_sub(k).and_then(|i| models.get(i)),
        );
    }
    for n in numbers {
        expect(
            ModelSelector::Number(n),
            models.iter().find(|model| model.number == n),
        );
    }
    expect(ModelSelector::NthFromLast(NonZeroUsize::MAX), None);
    let only = one(ModelSelector::Only);
    let agrees = match (models.as_slice(), &only) {
        ([model], Ok(got)) => same_model(model, got),
        (_, Err(e)) if count > 1 => multiple(e) == Some(count),
        (_, Err(e)) if count == 0 => not_found(e),
        _ => false,
    };
    assert!(agrees, "Only reads {only:?} on {count} models");
}

/// [`assert_split`] for a CIF `_atom_site`: `numbers` is `model_column`'s answer, and
/// `None`, the column absent, is one model numbered 1, assumed, holding every row.
///
/// # Panics
/// If the models do not split the rows.
pub fn assert_column_split(models: &[Model], rows: &AtomArray, numbers: Option<&[i32]>) {
    let total: usize = models.iter().map(|model| model.atoms.len()).sum();
    assert_eq!(total, rows.len(), "the models' atoms are all the raw rows");
    if let Some(numbers) = numbers {
        assert_split(models, rows, numbers);
        return;
    }
    assert!(
        matches!(models, [m] if m.number == 1 && m.number_assumed),
        "no model column: one model numbered 1, assumed"
    );
    assert_split(models, rows, &vec![1; rows.len()]);
}

/// Asserts that `models`, which a grouping reader returned, split the raw rows `rows`
/// (`numbers` the model number of each) as the file lists them: the models' atoms,
/// every one with atoms, are `rows` in order, each model's rows have its number, and
/// no row is left over. A model with no atoms (a PDB `MODEL` span with no records)
/// adds no row.
///
/// # Panics
/// If the models do not split the rows.
pub fn assert_split(models: &[Model], rows: &AtomArray, numbers: &[i32]) {
    assert_eq!(numbers.len(), rows.len(), "one model number per raw row");
    let mut start = 0usize;
    for model in models {
        let len = model.atoms.len();
        if len == 0 {
            continue;
        }
        let range = Range { start, len };
        let part = rows.select_range(range);
        assert!(
            part.as_ref()
                .is_ok_and(|part| same_atoms(part, &model.atoms)),
            "model {} is not rows {range:?} of the raw array",
            model.number
        );
        let cells = range
            .end()
            .and_then(|end| numbers.get(start..end))
            .unwrap_or_default();
        assert!(
            cells.len() == len && cells.iter().all(|&n| n == model.number),
            "model {} holds rows numbered {cells:?}",
            model.number
        );
        start = start.saturating_add(len);
    }
    assert_eq!(start, rows.len(), "the models' atoms are all the raw rows");
}

/// Asserts that the mmCIF reader returns `expected` from `text`, which the writer
/// wrote from an array that reads as `expected`: one data block with an `_atom_site`
/// of those atoms, all of them model 1, the number the writer gives every row. And
/// that what was read is written as `expected` is: the writer's byte-idempotence,
/// where `text` was written from `expected` itself.
///
/// # Panics
/// If the reader refuses the text or returns other atoms, or the two texts differ.
pub fn assert_mmcif_reads(text: &str, expected: &AtomArray) {
    let read = foldparse_mmcif::parse(text);
    assert!(
        read.is_ok(),
        "the reader refuses the writer's text: {read:?}\n{text}"
    );
    let Ok(doc) = read else {
        return;
    };
    assert_eq!(doc.data_blocks().len(), 1, "one data block\n{text}");
    let category = doc
        .first_data_block()
        .and_then(|block| block.category_by_name("atom_site"));
    assert!(category.is_some(), "no _atom_site\n{text}");
    let Some(category) = category else {
        return;
    };
    let atoms = foldparse_mmcif::atom_array(category);
    assert!(
        atoms
            .as_ref()
            .is_ok_and(|atoms| same_atoms(atoms, expected)),
        "read {atoms:?}\nwrote {expected:?}\n{text}"
    );
    let models = foldparse_mmcif::atom_array_models(category);
    assert!(
        models
            .as_ref()
            .is_ok_and(|models| one_model(models, 1, expected.is_empty(), expected)),
        "models {models:?}\nwrote {expected:?}\n{text}"
    );
    let block = doc
        .first_data_block()
        .map_or("", foldparse_mmcif::DataBlock::header);
    if let Ok(atoms) = atoms {
        assert_eq!(
            foldparse_mmcif::to_mmcif(&atoms, block),
            foldparse_mmcif::to_mmcif(expected, block),
            "what was read is written as other text\n{text}"
        );
    }
}

/// Whether PDB text written from `atoms` is written again unchanged once it has been
/// read: where every atom has an element. The reader infers one from the atom name
/// where a record has none.
#[must_use]
pub fn pdb_text_settles(atoms: &AtomArray) -> bool {
    atoms.element().iter().all(|s| !s.trim_ascii().is_empty())
}

/// Asserts what the PDB writer owes an array the PDB reader returned. The writer
/// refuses `read`, or writes text the reader reads; writing what it read gives the
/// same text, where [`pdb_text_settles`]; and from that second text on nothing
/// changes: it reads as the same atoms and they are written as the same text.
///
/// # Panics
/// If the reader refuses the writer's text, or a text or an array differs.
pub fn assert_pdb_settled(read: &AtomArray) {
    let Ok(first) = foldparse_pdb::to_pdb(read) else {
        return;
    };
    let reread = foldparse_pdb::parse(&first);
    assert!(
        reread.is_ok(),
        "the reader refuses the writer's text: {reread:?}\n{first}"
    );
    let Ok(reread) = reread else {
        return;
    };
    let second = foldparse_pdb::to_pdb(&reread);
    assert!(
        second.is_ok(),
        "the writer refuses what the reader read: {second:?}\n{first}"
    );
    let Ok(second) = second else {
        return;
    };
    if pdb_text_settles(read) {
        assert_eq!(second, first, "writing what was read gives other text");
    }
    let last = foldparse_pdb::parse(&second);
    assert!(
        last.as_ref().is_ok_and(|last| same_atoms(last, &reread)),
        "read {last:?}\nbefore {reread:?}\n{second}"
    );
    if let Ok(last) = last {
        assert_eq!(
            foldparse_pdb::to_pdb(&last).as_ref(),
            Ok(&second),
            "the third text differs from the second"
        );
    }
}

/// A sink that refuses one write, the one numbered `fail_at` from 0, and takes every
/// other. A writer that drops the refusal goes on and returns `Ok`.
#[derive(Debug, Default)]
pub struct FailingSink {
    /// What the writes that were taken wrote.
    pub text: String,
    /// Whether the refused write was reached.
    pub failed: bool,
    writes: usize,
    fail_at: usize,
}

impl FailingSink {
    /// A sink that refuses write `fail_at`.
    #[must_use]
    pub fn new(fail_at: usize) -> Self {
        Self {
            fail_at,
            ..Self::default()
        }
    }

    /// How many writes were asked of the sink, the refused one included.
    #[must_use]
    pub fn writes(&self) -> usize {
        self.writes
    }
}

impl fmt::Write for FailingSink {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let write = self.writes;
        self.writes = write.saturating_add(1);
        if write == self.fail_at {
            self.failed = true;
            return Err(fmt::Error);
        }
        self.text.push_str(s);
        Ok(())
    }
}

/// Whether two columns hold the same cells, floats compared bit for bit.
fn same_cells(a: &DataColumn, b: &DataColumn) -> bool {
    match (a, b) {
        (DataColumn::F32(x), DataColumn::F32(y)) => x
            .iter()
            .map(|v| v.to_bits())
            .eq(y.iter().map(|v| v.to_bits())),
        (DataColumn::F64(x), DataColumn::F64(y)) => x
            .iter()
            .map(|v| v.to_bits())
            .eq(y.iter().map(|v| v.to_bits())),
        _ => a == b,
    }
}

/// Whether two BinaryCIF files hold the same blocks, categories, columns, cells and
/// mask codes, floats compared bit for bit.
#[must_use]
pub fn same_file(a: &OwnedFile, b: &OwnedFile) -> bool {
    let columns = |x: &OwnedColumn, y: &OwnedColumn| {
        x.name == y.name && x.mask == y.mask && same_cells(&x.data, &y.data)
    };
    let categories = |x: &OwnedCategory, y: &OwnedCategory| {
        x.name == y.name
            && x.row_count == y.row_count
            && x.columns.len() == y.columns.len()
            && x.columns.iter().zip(&y.columns).all(|(x, y)| columns(x, y))
    };
    let blocks = |x: &OwnedBlock, y: &OwnedBlock| {
        x.header == y.header
            && x.categories.len() == y.categories.len()
            && x.categories
                .iter()
                .zip(&y.categories)
                .all(|(x, y)| categories(x, y))
    };
    a.version == b.version
        && a.encoder == b.encoder
        && a.data_blocks.len() == b.data_blocks.len()
        && a.data_blocks
            .iter()
            .zip(&b.data_blocks)
            .all(|(x, y)| blocks(x, y))
}

/// The first `N` byte pairs of `data`, one for each field of a limit setting
/// ([`limit`]), and what follows them. `None` if `data` is shorter.
#[must_use]
pub fn limit_bytes<const N: usize>(data: &[u8]) -> Option<([[u8; 2]; N], &[u8])> {
    let mut pairs = [[0u8; 2]; N];
    let mut rest = data;
    for pair in &mut pairs {
        let (head, tail) = rest.split_first_chunk::<2>()?;
        *pair = *head;
        rest = tail;
    }
    Some((pairs, rest))
}

/// A limit from two bytes of input: zero and small counts, `default` and its
/// neighbours, a power of two, the largest `usize`; never more than `cap`, which
/// keeps a limit that bounds memory where the fuzzer can afford what it admits.
#[must_use]
pub fn limit(bytes: [u8; 2], default: usize, cap: usize) -> usize {
    let [kind, m] = bytes;
    let small = usize::from(m);
    let value = match kind % 8 {
        0 => small,
        1 => default,
        2 => default.saturating_sub(small),
        3 => default.saturating_add(small),
        4 => default
            .checked_div(small.saturating_add(1))
            .unwrap_or(default),
        5 => 1usize.checked_shl(u32::from(m)).unwrap_or(usize::MAX),
        6 => usize::MAX,
        _ => small.saturating_mul(256),
    };
    value.min(cap)
}

/// Two limit settings put in order field by field: the smaller of each pair, then
/// the larger.
#[must_use]
pub fn ordered<const N: usize>(a: [usize; N], b: [usize; N]) -> ([usize; N], [usize; N]) {
    let (mut tight, mut loose) = (a, b);
    for (tight, loose) in tight.iter_mut().zip(&mut loose) {
        if *tight > *loose {
            core::mem::swap(tight, loose);
        }
    }
    (tight, loose)
}

/// A read's outcome for a failure message: the error, or that there was none. A
/// value is not printed: it can be as large as the decode budget.
pub fn outcome<T, E: fmt::Debug>(result: &core::result::Result<T, E>) -> String {
    match result {
        Ok(_) => String::from("Ok"),
        Err(error) => format!("{error:?}"),
    }
}

/// Whether reading under a looser limit setting agrees with reading under a tighter
/// one. A limit only refuses: unless the tighter read stopped at a limit
/// (`is_limit`), the looser read took the same path and has the same result.
pub fn limits_agree<T, E: PartialEq>(
    tight: &core::result::Result<T, E>,
    loose: &core::result::Result<T, E>,
    is_limit: impl Fn(&E) -> bool,
    same: impl Fn(&T, &T) -> bool,
) -> bool {
    match (tight, loose) {
        (Err(e), _) if is_limit(e) => true,
        (Err(e), Err(f)) => e == f,
        (Ok(x), Ok(y)) => same(x, y),
        (Ok(_), Err(_)) | (Err(_), Ok(_)) => false,
    }
}
