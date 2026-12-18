// SPDX-License-Identifier: BSD-3-Clause
//! Unit tests: mask logic on hand-built columns, and navigation / structural
//! errors on hand-built MessagePack. The corpus does not exercise malformed
//! masks or missing fields, so these load-bear the no-panic floor.

use crate::DecodeBudgetLimit;
use crate::atom_array;
use crate::error::BinarycifError;
use crate::mask::{CifValueColumn, Mask};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use foldparse_codecs::Column as DataColumn;
use foldparse_model::{
    AtomArray, CifValue, Model, ModelError, ModelSelector, Presence, RES_ID_NULL, StringColumn,
};

use crate::view::{Category, DataBlock, File};

/// [`crate::assembly`] of the file's one model, without the model number.
fn only_assembly(block: DataBlock<'_>, assembly_id: &str) -> crate::Result<AtomArray> {
    crate::assembly(block, assembly_id, ModelSelector::Only).map(|model| model.atoms)
}

/// `Nth(k)` for a test's `k`, which is never 0.
fn nth(k: usize) -> ModelSelector {
    ModelSelector::Nth(core::num::NonZeroUsize::new(k).unwrap())
}

/// `NthFromLast(k)` for a test's `k`, which is never 0.
fn nth_from_last(k: usize) -> ModelSelector {
    ModelSelector::NthFromLast(core::num::NonZeroUsize::new(k).unwrap())
}

/// A model's number and atoms, for comparing with a test's expectation.
fn parts(model: Model) -> (i32, AtomArray) {
    (model.number, model.atoms)
}

// ───────────────────────── mask logic (no msgpack) ─────────────────────────

#[test]
fn mask_from_valid_u8_codes() {
    let column = DataColumn::U8(vec![0, 1, 2, 0]);
    let mask = Mask::from_column(&column, 4).unwrap();
    assert_eq!(mask.len(), 4);
    assert_eq!(
        mask.codes(),
        &[
            Presence::Present,
            Presence::NotSpecified,
            Presence::Unknown,
            Presence::Present,
        ]
    );
    assert!(!mask.all_present());
}

#[test]
fn mask_length_mismatch_is_error() {
    let column = DataColumn::U8(vec![0, 0]);
    assert_eq!(
        Mask::from_column(&column, 3),
        Err(BinarycifError::MaskLengthMismatch {
            expected: 3,
            actual: 2
        })
    );
}

#[test]
fn mask_invalid_code_is_error() {
    let column = DataColumn::U8(vec![0, 3]); // 3 is not present/./?
    assert_eq!(
        Mask::from_column(&column, 2),
        Err(BinarycifError::InvalidMaskCode(3))
    );
}

#[test]
fn a_mask_of_any_integer_width_reads_alike() {
    let expected = [Presence::Present, Presence::NotSpecified, Presence::Unknown];
    for column in [
        DataColumn::I8(vec![0, 1, 2]),
        DataColumn::I16(vec![0, 1, 2]),
        DataColumn::I32(vec![0, 1, 2]),
        DataColumn::U8(vec![0, 1, 2]),
        DataColumn::U16(vec![0, 1, 2]),
        DataColumn::U32(vec![0, 1, 2]),
    ] {
        assert_eq!(Mask::from_column(&column, 3).unwrap().codes(), &expected);
    }
    // A code is read at its own width and sign: 256 is not 0, and -1 is not 255.
    let refused = |column: DataColumn, code: i64| {
        assert_eq!(
            Mask::from_column(&column, 1),
            Err(BinarycifError::InvalidMaskCode(code))
        );
    };
    refused(DataColumn::U16(vec![256]), 256);
    refused(DataColumn::U32(vec![1 << 16]), 1 << 16);
    refused(DataColumn::I8(vec![-1]), -1);
    refused(DataColumn::I16(vec![-256]), -256);
    refused(DataColumn::I32(vec![i32::MIN]), i64::from(i32::MIN));
}

#[test]
fn mask_non_integer_is_error() {
    assert_eq!(
        Mask::from_column(&DataColumn::F32(vec![0.0, 1.0]), 2),
        Err(BinarycifError::MaskNotInteger)
    );
    assert_eq!(
        Mask::from_column(
            &DataColumn::Strings(vec![String::from("0")].try_into().unwrap()),
            1
        ),
        Err(BinarycifError::MaskNotInteger)
    );
}

#[test]
fn mask_wide_integer_codes_ok() {
    // Mask width varies on the wire; codes read via i64, never assuming u8.
    let mask = Mask::from_column(&DataColumn::I32(vec![0, 1, 2]), 3).unwrap();
    assert_eq!(mask.len(), 3);
}

#[test]
fn all_present_synthesizes_present_run() {
    let mask = Mask::all_present_of_len(5);
    assert_eq!(mask.len(), 5);
    assert!(mask.all_present());
}

#[test]
fn cellcolumn_overlay_drops_masked_values() {
    let data = DataColumn::I32(vec![10, 99, 20, 99]);
    let mask = Mask::from_column(&DataColumn::U8(vec![0, 1, 0, 2]), 4).unwrap();
    let cells = CifValueColumn::overlay(data, &mask).unwrap();
    assert_eq!(
        cells,
        CifValueColumn::I32(vec![
            CifValue::Present(10),
            CifValue::NotSpecified,
            CifValue::Present(20),
            CifValue::Unknown,
        ])
    );
}

#[test]
fn cells_keep_the_integer_type_of_their_column() {
    use CifValue::{Present, Unknown};
    let mask = Mask::from_column(&DataColumn::U8(vec![0, 2]), 2).unwrap();
    let cells = |data| CifValueColumn::overlay(data, &mask);
    assert_eq!(
        cells(DataColumn::I8(vec![-3, 9])),
        Ok(CifValueColumn::I8(vec![Present(-3), Unknown]))
    );
    assert_eq!(
        cells(DataColumn::I16(vec![-300, 9])),
        Ok(CifValueColumn::I16(vec![Present(-300), Unknown]))
    );
    assert_eq!(
        cells(DataColumn::U8(vec![200, 9])),
        Ok(CifValueColumn::U8(vec![Present(200), Unknown]))
    );
    assert_eq!(
        cells(DataColumn::U16(vec![60_000, 9])),
        Ok(CifValueColumn::U16(vec![Present(60_000), Unknown]))
    );
    assert_eq!(
        cells(DataColumn::U32(vec![4_000_000_000, 9])),
        Ok(CifValueColumn::U32(vec![Present(4_000_000_000), Unknown]))
    );
}

#[test]
fn masks_and_cells_say_when_they_have_no_rows() {
    let none = Mask::from_column(&DataColumn::U8(vec![]), 0).unwrap();
    let two = Mask::from_column(&DataColumn::U8(vec![0, 1]), 2).unwrap();
    assert!(none.is_empty());
    assert!(!two.is_empty());
    // A `&Mask` iterates its rows.
    let mut rows = Vec::new();
    for &presence in &two {
        rows.push(presence);
    }
    assert_eq!(rows, [Presence::Present, Presence::NotSpecified]);

    let cells = |data, mask: &Mask| CifValueColumn::overlay(data, mask).unwrap();
    assert!(cells(DataColumn::I32(vec![]), &none).is_empty());
    assert!(!cells(DataColumn::I32(vec![1, 2]), &two).is_empty());
    let strings = |rows: Vec<String>, mask: &Mask| {
        let CifValueColumn::Strings(cells) =
            cells(DataColumn::Strings(rows.try_into().unwrap()), mask)
        else {
            panic!("not string cells");
        };
        cells
    };
    assert!(strings(Vec::new(), &none).is_empty());
    assert!(!strings(vec![String::from("a"), String::from("b")], &two).is_empty());
}

#[test]
fn cellcolumn_overlay_keeps_empty_string_present() {
    // The StringArray -1 sentinel decodes to a *present* empty string — distinct
    // from NotSpecified / Unknown.
    let data = DataColumn::Strings(vec![String::new(), String::from("x")].try_into().unwrap());
    let mask = Mask::from_column(&DataColumn::U8(vec![0, 0]), 2).unwrap();
    let CifValueColumn::Strings(cells) = CifValueColumn::overlay(data, &mask).unwrap() else {
        panic!("not string cells");
    };
    assert_eq!(
        cells.iter().collect::<Vec<_>>(),
        [CifValue::Present(""), CifValue::Present("x")]
    );
}

#[test]
fn string_cells_compare_cells_not_placeholders() {
    // A masked row's placeholder is not a cell, so it does not make cells unequal.
    let mask = Mask::from_column(&DataColumn::U8(vec![0, 1, 2]), 3).unwrap();
    let cells = |rows: [&str; 3]| {
        let data = DataColumn::Strings(StringColumn::from_str_iter(rows).unwrap());
        CifValueColumn::overlay(data, &mask).unwrap()
    };
    assert_eq!(cells(["a", "x", "y"]), cells(["a", "", "z"]));
    assert_ne!(cells(["a", "x", "y"]), cells(["b", "x", "y"]));
    let CifValueColumn::Strings(s) = cells(["a", "x", "y"]) else {
        panic!("not string cells");
    };
    assert_eq!(s.get(1), Some(CifValue::NotSpecified));
    assert_eq!(s.get(2), Some(CifValue::Unknown));
    assert_eq!(s.get(3), None);
}

/// One `len`-byte dictionary entry on `rows` rows, every row present.
fn one_long_entry(len: usize, rows: usize) -> StringColumn {
    StringColumn::from_parts(
        "a".repeat(len),
        vec![0, 0, u32::try_from(len).unwrap()],
        vec![1; rows],
    )
    .unwrap()
}

#[test]
fn string_cells_share_one_dictionary_and_their_copies_are_charged() {
    // One 1 MiB dictionary entry on 600 rows: the cells borrow it, while a copy per
    // row would be ~600 MiB, from a few kilobytes of indices.
    let (len, rows) = (1usize << 20, 600usize);
    let mask = Mask::all_present_of_len(rows);
    let CifValueColumn::Strings(cells) =
        CifValueColumn::overlay(DataColumn::Strings(one_long_entry(len, rows)), &mask).unwrap()
    else {
        panic!("not string cells");
    };
    assert_eq!(cells.len(), rows);
    assert!(
        cells
            .iter()
            .all(|c| c.present().is_some_and(|s| s.len() == len))
    );

    // The assembly bridge copies `oper_expression` once per row: refused before the copy.
    let gen_rows = OwnedCategory {
        name: "_pdbx_struct_assembly_gen".to_string(),
        row_count: rows,
        columns: vec![
            scol("assembly_id", &vec!["1"; rows]),
            OwnedColumn {
                name: "oper_expression".to_string(),
                data: DataColumn::Strings(one_long_entry(len, rows)),
                mask: None,
            },
            scol("asym_id_list", &vec!["A"; rows]),
        ],
    };
    let mut atom_site: Vec<OwnedColumn> = MANDATORY.iter().map(|m| scol(m, &["1"])).collect();
    atom_site.extend(["Cartn_x", "Cartn_y", "Cartn_z"].map(|c| fcol(c, &[0.0])));
    let owned = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![
                OwnedCategory {
                    name: "_atom_site".to_string(),
                    row_count: 1,
                    columns: atom_site,
                },
                gen_rows,
            ],
        }],
    };
    let bytes = serialize(&owned).unwrap();
    let file = File::from_bytes(&bytes).unwrap();
    assert!(matches!(
        only_assembly(file.first_data_block().unwrap(), "1"),
        Err(BinarycifError::DecodedSizeTooLarge { .. })
    ));
}

// ───────────────────────── hand-built MessagePack ─────────────────────────
// Minimal writers (test-only, so loose casts/unwrap are fine).

fn mp_str(s: &str) -> Vec<u8> {
    let len = u8::try_from(s.len()).expect("fixstr len < 32");
    assert!(len < 32);
    let mut v = vec![0xa0 | len];
    v.extend_from_slice(s.as_bytes());
    v
}

fn mp_bin(b: &[u8]) -> Vec<u8> {
    let len = u8::try_from(b.len()).expect("bin8 len < 256");
    let mut v = vec![0xc4, len];
    v.extend_from_slice(b);
    v
}

fn mp_fixmap(n: u8) -> Vec<u8> {
    assert!(n < 16);
    vec![0x80 | n]
}

fn mp_fixarray(n: u8) -> Vec<u8> {
    assert!(n < 16);
    vec![0x90 | n]
}

fn mp_uint(n: u8) -> Vec<u8> {
    assert!(n < 128);
    vec![n] // positive fixint
}

fn mp_nil() -> Vec<u8> {
    vec![0xc0]
}

fn mp_u32(n: u32) -> Vec<u8> {
    let mut v = vec![0xce]; // uint32
    v.extend_from_slice(&n.to_be_bytes());
    v
}

fn le_i32(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// `{ encoding: [{kind:ByteArray, type:3}], data: bin(le_i32(values)) }`
fn encoded_i32(values: &[i32]) -> Vec<u8> {
    let step = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(3),
    ]
    .concat();
    let encoding = [mp_fixarray(1), step].concat();
    [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&le_i32(values)),
    ]
    .concat()
}

/// `{ encoding: [{kind:ByteArray, type:6}], data: bin(le_u32(values)) }`
fn encoded_u32(values: &[u32]) -> Vec<u8> {
    let step = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(6),
    ]
    .concat();
    let encoding = [mp_fixarray(1), step].concat();
    let data: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(&data),
    ]
    .concat()
}

/// `{ encoding: [{kind:ByteArray, type:4}], data: bin(codes) }` — a u8 mask.
fn encoded_u8_mask(codes: &[u8]) -> Vec<u8> {
    let step = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(4),
    ]
    .concat();
    let encoding = [mp_fixarray(1), step].concat();
    [
        mp_fixmap(2),
        mp_str("encoding"),
        encoding,
        mp_str("data"),
        mp_bin(codes),
    ]
    .concat()
}

fn column(name: &str, data: Vec<u8>, mask: Vec<u8>) -> Vec<u8> {
    [
        mp_fixmap(3),
        mp_str("name"),
        mp_str(name),
        mp_str("data"),
        data,
        mp_str("mask"),
        mask,
    ]
    .concat()
}

/// A column with no `mask` key at all (the synthesized-all-present path).
fn column_no_mask(name: &str, data: Vec<u8>) -> Vec<u8> {
    [
        mp_fixmap(2),
        mp_str("name"),
        mp_str(name),
        mp_str("data"),
        data,
    ]
    .concat()
}

/// A category whose `rowCount` is supplied as raw MessagePack bytes (for codes a
/// fixint cannot express, e.g. a memory-bomb rowCount).
fn category_raw_rc(name: &str, row_count: Vec<u8>, columns: &[Vec<u8>]) -> Vec<u8> {
    let n = u8::try_from(columns.len()).unwrap();
    let cols = core::iter::once(mp_fixarray(n))
        .chain(columns.iter().cloned())
        .collect::<Vec<_>>()
        .concat();
    [
        mp_fixmap(3),
        mp_str("name"),
        mp_str(name),
        mp_str("rowCount"),
        row_count,
        mp_str("columns"),
        cols,
    ]
    .concat()
}

fn category(name: &str, row_count: u8, columns: &[Vec<u8>]) -> Vec<u8> {
    let n = u8::try_from(columns.len()).unwrap();
    let cols = core::iter::once(mp_fixarray(n))
        .chain(columns.iter().cloned())
        .collect::<Vec<_>>()
        .concat();
    [
        mp_fixmap(3),
        mp_str("name"),
        mp_str(name),
        mp_str("rowCount"),
        mp_uint(row_count),
        mp_str("columns"),
        cols,
    ]
    .concat()
}

fn one_block_file(categories: &[Vec<u8>]) -> Vec<u8> {
    let n = u8::try_from(categories.len()).unwrap();
    let cats = core::iter::once(mp_fixarray(n))
        .chain(categories.iter().cloned())
        .collect::<Vec<_>>()
        .concat();
    let block = [
        mp_fixmap(2),
        mp_str("header"),
        mp_str("T"),
        mp_str("categories"),
        cats,
    ]
    .concat();
    [
        mp_fixmap(3),
        mp_str("version"),
        mp_str("0.3.0"),
        mp_str("encoder"),
        mp_str("test"),
        mp_str("dataBlocks"),
        [mp_fixarray(1), block].concat(),
    ]
    .concat()
}

#[test]
fn navigation_happy_path() {
    let bytes = one_block_file(&[category(
        "_test",
        2,
        &[column("x", encoded_i32(&[10, 20]), mp_nil())],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    assert_eq!(file.version(), Some("0.3.0"));
    assert_eq!(file.encoder(), Some("test"));
    assert_eq!(file.data_block_count(), 1);

    let block = file.first_data_block().unwrap();
    assert_eq!(block.header(), Some("T"));
    assert_eq!(block.category_count(), 1);

    let cat = block.category_by_name("_test").unwrap();
    assert_eq!(cat.name(), Some("_test"));
    assert_eq!(cat.row_count().get(), 2);
    assert_eq!(cat.column_count(), 1);

    let col = cat.column_by_name("x").unwrap();
    assert_eq!(col.name(), Some("x"));
    assert!(!col.has_mask());
    assert_eq!(col.decode().unwrap(), DataColumn::I32(vec![10, 20]));
    assert!(col.decode_mask().unwrap().all_present());
    assert_eq!(
        col.decode_cells().unwrap(),
        CifValueColumn::I32(vec![CifValue::Present(10), CifValue::Present(20)])
    );
}

#[test]
fn iterators_visit_every_item() {
    let bytes = one_block_file(&[
        category("_a", 1, &[column("p", encoded_i32(&[1]), mp_nil())]),
        category(
            "_b",
            1,
            &[
                column("q", encoded_i32(&[2]), mp_nil()),
                column("r", encoded_i32(&[3]), mp_nil()),
            ],
        ),
    ]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(block.categories().count(), 2);
    assert_eq!(block.categories().len(), 2); // ExactSizeIterator
    let names: Vec<_> = block.categories().filter_map(Category::name).collect();
    assert_eq!(names, ["_a", "_b"]);
    let b = block.category_by_name("_b").unwrap();
    assert_eq!(b.columns().count(), 2);
    // The counts are those of the file as built: one block, two categories, and
    // two columns in `_b`.
    assert_eq!(file.data_block_count(), 1);
    assert_eq!(block.category_count(), 2);
    assert_eq!(b.column_count(), 2);
    // Each iterator knows how many items are left, before and after one is taken.
    let mut blocks = file.data_blocks();
    assert_eq!(blocks.size_hint(), (1, Some(1)));
    assert!(blocks.next().is_some());
    assert_eq!(blocks.size_hint(), (0, Some(0)));
    let mut categories = block.categories();
    assert_eq!(categories.size_hint(), (2, Some(2)));
    assert!(categories.next().is_some());
    assert_eq!(categories.size_hint(), (1, Some(1)));
    let mut columns = b.columns();
    assert_eq!(columns.size_hint(), (2, Some(2)));
    assert!(columns.next().is_some());
    assert_eq!(columns.size_hint(), (1, Some(1)));
}

#[test]
fn missing_data_blocks_is_error() {
    let bytes = [mp_fixmap(1), mp_str("version"), mp_str("0.3.0")].concat();
    let file = File::from_bytes(&bytes).unwrap();
    assert_eq!(file.data_block_count(), 0);
    assert_eq!(
        file.first_data_block().err(),
        Some(BinarycifError::MissingField("dataBlocks"))
    );
}

#[test]
fn data_block_index_out_of_range() {
    let bytes = one_block_file(&[category("_t", 0, &[])]);
    let file = File::from_bytes(&bytes).unwrap();
    assert_eq!(
        file.data_block(9).err(),
        Some(BinarycifError::DataBlockIndexOutOfRange)
    );
}

#[test]
fn category_and_column_not_found() {
    let bytes = one_block_file(&[category(
        "_test",
        1,
        &[column("x", encoded_i32(&[1]), mp_nil())],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        block.category_by_name("_nope").err(),
        Some(BinarycifError::CategoryNotFound)
    );
    let cat = block.category_by_name("_test").unwrap();
    assert_eq!(
        cat.column_by_name("nope").err(),
        Some(BinarycifError::ColumnNotFound)
    );
    assert_eq!(
        cat.column(9).err(),
        Some(BinarycifError::ColumnIndexOutOfRange)
    );
}

#[test]
fn row_count_mismatch_is_error() {
    // rowCount says 5, the column decodes to 2.
    let bytes = one_block_file(&[category(
        "_test",
        5,
        &[column("x", encoded_i32(&[10, 20]), mp_nil())],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    let col = file
        .first_data_block()
        .unwrap()
        .category_by_name("_test")
        .unwrap()
        .column_by_name("x")
        .unwrap();
    assert_eq!(
        col.decode(),
        Err(BinarycifError::RowCountMismatch {
            expected: 5,
            actual: 2
        })
    );
}

/// `EncodedData` for `[RunLength, ByteArray(Int32)]` over the `(value, count)`
/// pairs, declaring `src_size`.
fn run_length_i32(pairs: &[i32], src_size: u32) -> Vec<u8> {
    let rle = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("RunLength"),
        mp_str("srcType"),
        mp_uint(3),
        mp_str("srcSize"),
        mp_u32(src_size),
    ]
    .concat();
    let bytes_step = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(3),
    ]
    .concat();
    [
        mp_fixmap(2),
        mp_str("encoding"),
        mp_fixarray(2),
        rle,
        bytes_step,
        mp_str("data"),
        mp_bin(&le_i32(pairs)),
    ]
    .concat()
}

#[test]
fn run_length_src_size_past_row_count_is_refused_before_expansion() {
    // rowCount 2; one RunLength pair (7, 2^26) declaring srcSize 2^26. The codec would
    // allocate 256 MiB before the rowCount check; the limit refuses it first.
    let data = run_length_i32(&[7, 1 << 26], 1 << 26);
    let bytes = one_block_file(&[category("_test", 2, &[column("x", data, mp_nil())])]);
    let file = File::from_bytes(&bytes).unwrap();
    let col = file
        .first_data_block()
        .unwrap()
        .category_by_name("_test")
        .unwrap()
        .column_by_name("x")
        .unwrap();
    let decoded = col.decode();
    assert!(
        matches!(
            decoded,
            Err(BinarycifError::Codec(CodecError::TooLong {
                len: 0x0400_0000,
                max_len: 2,
                ..
            }))
        ),
        "{decoded:?}"
    );
}

#[test]
fn mask_with_a_bad_src_size_is_refused() {
    // The mask is decoded under the same rowCount limit as the data.
    let mask_of = |mask: Vec<u8>| {
        let bytes = one_block_file(&[category(
            "_test",
            2,
            &[column("x", encoded_i32(&[1, 2]), mask)],
        )]);
        let file = File::from_bytes(&bytes).unwrap();
        let col = file
            .first_data_block()
            .unwrap()
            .category_by_name("_test")
            .unwrap()
            .column_by_name("x")
            .unwrap();
        (col.decode_mask(), col.decode_cells().err())
    };
    // srcSize 2^26 against rowCount 2: refused before the runs are expanded.
    let (mask, cells) = mask_of(run_length_i32(&[1, 1 << 26], 1 << 26));
    assert!(
        matches!(
            mask,
            Err(BinarycifError::Codec(CodecError::TooLong {
                len: 0x0400_0000,
                max_len: 2,
                ..
            }))
        ),
        "{mask:?}"
    );
    assert!(
        matches!(
            cells,
            Some(BinarycifError::Codec(CodecError::TooLong {
                len: 0x0400_0000,
                max_len: 2,
                ..
            }))
        ),
        "{cells:?}"
    );
    // srcSize 2 over runs that sum to 1.
    let (mask, _) = mask_of(run_length_i32(&[1, 1], 2));
    assert!(
        matches!(
            mask,
            Err(BinarycifError::Codec(CodecError::SrcSizeMismatch {
                expected: 2,
                actual: 1,
                ..
            }))
        ),
        "{mask:?}"
    );
}

#[test]
fn duplicate_category_name_is_error() {
    // Two categories named "_dup" (ignoring case).
    let bytes = one_block_file(&[
        category("_dup", 1, &[column("x", encoded_i32(&[1]), mp_nil())]),
        category("_DUP", 2, &[column("x", encoded_i32(&[1, 2]), mp_nil())]),
        category("_other", 1, &[column("x", encoded_i32(&[1]), mp_nil())]),
    ]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        block.category_by_name("_dup").err(),
        Some(BinarycifError::DuplicateCategory)
    );
    // A name given once still resolves, ignoring case.
    assert!(block.category_by_name("_OTHER").is_ok());
}

#[test]
fn duplicate_column_name_is_error() {
    let bytes = one_block_file(&[category(
        "_c",
        1,
        &[
            column("x", encoded_i32(&[1]), mp_nil()),
            column("X", encoded_i32(&[2]), mp_nil()),
            column("y", encoded_i32(&[3]), mp_nil()),
        ],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    let cat = file
        .first_data_block()
        .unwrap()
        .category_by_name("_c")
        .unwrap();
    assert_eq!(
        cat.column_by_name("x").err(),
        Some(BinarycifError::DuplicateColumn)
    );
    assert!(cat.column_by_name("Y").is_ok());
}

#[test]
fn mask_present_decodes_to_cells() {
    let bytes = one_block_file(&[category(
        "_test",
        3,
        &[column(
            "s",
            encoded_i32(&[7, 8, 9]),
            encoded_u8_mask(&[0, 1, 2]),
        )],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    let col = file
        .first_data_block()
        .unwrap()
        .category_by_name("_test")
        .unwrap()
        .column_by_name("s")
        .unwrap();
    assert!(col.has_mask());
    let mask = col.decode_mask().unwrap();
    assert_eq!(
        mask.codes(),
        &[Presence::Present, Presence::NotSpecified, Presence::Unknown,]
    );
    assert_eq!(
        col.decode_cells().unwrap(),
        CifValueColumn::I32(vec![
            CifValue::Present(7),
            CifValue::NotSpecified,
            CifValue::Unknown
        ])
    );
}

#[test]
fn absent_row_count_is_missing_field() {
    // A category with `name` + `columns` but NO `rowCount` — must error like every
    // other required field, not silently coerce to 0 and misreport a mismatch.
    let cat = [
        mp_fixmap(2),
        mp_str("name"),
        mp_str("_test"),
        mp_str("columns"),
        [mp_fixarray(1), column("x", encoded_i32(&[1]), mp_nil())].concat(),
    ]
    .concat();
    let bytes = one_block_file(&[cat]);
    let file = File::from_bytes(&bytes).unwrap();
    let col = file
        .first_data_block()
        .unwrap()
        .category_by_name("_test")
        .unwrap()
        .column_by_name("x")
        .unwrap();
    assert_eq!(col.row_count().get(), 0); // accessor is best-effort
    assert_eq!(
        col.decode().err(),
        Some(BinarycifError::MissingField("rowCount"))
    );
    assert_eq!(
        col.decode_mask().err(),
        Some(BinarycifError::MissingField("rowCount"))
    );
}

#[test]
fn huge_row_count_does_not_allocate() {
    // A tiny header claiming ~1.1e9 rows + no mask: the synthesized all-present
    // mask must be rejected, not turned into a ~1 GiB allocation.
    let huge: usize = (1usize << 30) + 1;
    let bytes = one_block_file(&[category_raw_rc(
        "_bomb",
        mp_u32(u32::try_from(huge).unwrap()),
        &[column_no_mask("x", encoded_i32(&[1]))],
    )]);
    let mask_under = |limits: Limits| {
        let file = File::from_bytes(&bytes).unwrap().with_limits(limits);
        let block = file.first_data_block().unwrap();
        let col = block.category_by_name("_bomb").unwrap();
        col.column_by_name("x").unwrap().decode_mask().err()
    };
    // The file's limits refuse it first: no input this small holds so many rows.
    assert_eq!(
        mask_under(Limits::default()),
        Some(BinarycifError::RowsPerByteTooHigh {
            row_count: huge,
            input_len: bytes.len(),
            max_per_byte: MAX_ROWS_PER_INPUT_BYTE,
        })
    );
    // With every limit lifted the fixed row cap still does.
    let lifted = Limits {
        max_rows_per_input_byte: usize::MAX,
        max_decoded_bytes: usize::MAX,
        ..Limits::default()
    };
    assert_eq!(
        mask_under(lifted),
        Some(BinarycifError::RowCountTooLarge { row_count: huge })
    );
}

#[test]
fn assembly_huge_oper_list_row_count_is_rejected() {
    // `_pdbx_struct_oper_list` declaring ~1.1e9 rows with its
    // columns absent. `read_oper_list` fills an absent column with
    // `vec![String::new(); rowCount]`, so `RowCount::checked` rejects the raw
    // wire count first. A minimal valid `_atom_site` is required because
    // `assembly()` reads the asymmetric unit before the operator list.
    let huge: usize = (1usize << 30) + 1;
    let mut atom_columns = mandatory_except(1, &[]);
    atom_columns.extend([
        column("Cartn_x", encoded_i32(&[0]), mp_nil()),
        column("Cartn_y", encoded_i32(&[0]), mp_nil()),
        column("Cartn_z", encoded_i32(&[0]), mp_nil()),
    ]);
    let bytes = one_block_file(&[
        category("_atom_site", 1, &atom_columns),
        category_raw_rc(
            "_pdbx_struct_oper_list",
            mp_u32(u32::try_from(huge).unwrap()),
            &[],
        ),
    ]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        only_assembly(block, "1").err(),
        Some(BinarycifError::RowCountTooLarge { row_count: huge }),
    );
}

#[test]
fn row_count_checked_pins_the_cap_boundary() {
    // The row-count cap is a DoS control; pin the exact threshold so an off-by-one
    // (`>` vs `>=`) in RowCount::checked is caught. `.checked()` is pure (it only
    // compares, never allocates), so exercising it at MAX itself is cheap — unlike
    // the assembly/atom_array KATs, which use a far-above-cap value.
    for (rc, ok) in [
        (crate::view::RowCount::MAX, true), // exactly at the cap: accepted
        (crate::view::RowCount::MAX + 1, false), // one past: rejected
    ] {
        let bytes = one_block_file(&[category_raw_rc(
            "_c",
            mp_u32(u32::try_from(rc).unwrap()),
            &[],
        )]);
        let file = File::from_bytes(&bytes).unwrap();
        let cat = file
            .first_data_block()
            .unwrap()
            .category_by_name("_c")
            .unwrap();
        assert_eq!(cat.row_count().checked().is_ok(), ok, "rowCount {rc}");
    }
}

#[test]
fn overlay_length_mismatch_is_error() {
    // overlay enforces its own data==mask precondition (no silent zip truncation).
    let data = DataColumn::I32(vec![10, 20, 30]);
    let mask = Mask::from_column(&DataColumn::U8(vec![0, 0]), 2).unwrap();
    assert_eq!(
        CifValueColumn::overlay(data, &mask).err(),
        Some(BinarycifError::MaskLengthMismatch {
            expected: 3,
            actual: 2
        })
    );
}

// ───────────────────── _atom_site -> AtomArray bridge ─────────────────────

/// The `_atom_site` items the dictionary marks mandatory, which `atom_array` requires.
const MANDATORY: [&str; 9] = [
    "id",
    "type_symbol",
    "label_atom_id",
    "label_alt_id",
    "label_comp_id",
    "label_asym_id",
    "label_entity_id",
    "label_seq_id",
    "auth_asym_id",
];

/// A column of `n` rows, every one masked `.`.
fn masked(name: &str, n: usize) -> Vec<u8> {
    column(name, encoded_i32(&vec![0; n]), encoded_u8_mask(&vec![1; n]))
}

/// Every mandatory item as a maskless `i32` column of `n` zeros: the smallest
/// encoding, for fixtures that must stay tiny.
fn mandatory_plain(n: usize) -> Vec<Vec<u8>> {
    MANDATORY
        .iter()
        .map(|m| column_no_mask(m, encoded_i32(&vec![0; n])))
        .collect()
}

/// Masked columns for each mandatory item not in `except`.
fn mandatory_except(n: usize, except: &[&str]) -> Vec<Vec<u8>> {
    MANDATORY
        .iter()
        .filter(|m| !except.contains(m))
        .map(|m| masked(m, n))
        .collect()
}

/// A `_atom_site` of `row_count` rows: `columns`, after masked columns for every
/// mandatory item that `columns` does not name in `given`.
fn atom_site_with(row_count: u8, given: &[&str], columns: &[Vec<u8>]) -> Vec<u8> {
    let mut all = mandatory_except(usize::from(row_count), given);
    all.extend(columns.iter().cloned());
    atom_site(row_count, &all)
}

fn atom_site(row_count: u8, columns: &[Vec<u8>]) -> Vec<u8> {
    one_block_file(&[category("_atom_site", row_count, columns)])
}

fn build_atom_array(bytes: &[u8]) -> crate::Result<AtomArray> {
    let file = File::from_bytes(bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    atom_array(atoms)
}

#[test]
fn atom_array_requires_coordinates() {
    // Missing Cartn_z.
    let bytes = atom_site_with(
        1,
        &[],
        &[
            column("Cartn_x", encoded_i32(&[1]), mp_nil()),
            column("Cartn_y", encoded_i32(&[1]), mp_nil()),
        ],
    );
    assert_eq!(
        build_atom_array(&bytes).err(),
        Some(BinarycifError::MissingColumn { column: "Cartn_z" })
    );
}

#[test]
fn atom_array_missing_mandatory_item_errors() {
    // Each dictionary-mandatory item, left out in turn, is named by the error.
    let coords = || {
        vec![
            column("Cartn_x", encoded_i32(&[0]), mp_nil()),
            column("Cartn_y", encoded_i32(&[0]), mp_nil()),
            column("Cartn_z", encoded_i32(&[0]), mp_nil()),
        ]
    };
    assert!(build_atom_array(&atom_site_with(1, &[], &coords())).is_ok());
    for missing in MANDATORY {
        let mut columns = mandatory_except(1, &[missing]);
        columns.extend(coords());
        assert_eq!(
            build_atom_array(&atom_site(1, &columns)).err(),
            Some(BinarycifError::MissingColumn { column: missing }),
            "{missing}"
        );
    }
}

#[test]
fn atom_array_applies_absent_column_defaults() {
    // The mandatory items are all-masked here; every optional column is absent.
    let bytes = atom_site_with(
        2,
        &[],
        &[
            column("Cartn_x", encoded_i32(&[1, 2]), mp_nil()),
            column("Cartn_y", encoded_i32(&[3, 4]), mp_nil()),
            column("Cartn_z", encoded_i32(&[5, 6]), mp_nil()),
        ],
    );
    let a = build_atom_array(&bytes).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a.coord_x(), &[1.0, 2.0]);
    assert_eq!(a.occupancy(), &[1.0, 1.0]); // absent occupancy -> 1.0
    assert_eq!(a.charge(), &[0.0, 0.0]); // absent charge -> 0.0
    assert!(a.chain_id().iter().all(str::is_empty)); // masked string -> ""
    assert!(a.ins_code().iter().all(str::is_empty)); // absent string -> ""
    assert!(a.hetero().iter().all(|&h| !h)); // absent group_PDB -> "ATOM"
    assert_eq!(a.res_id(), &[RES_ID_NULL, RES_ID_NULL]); // masked label_seq_id
    assert_eq!(a.res_id_present(), &[false, false]);
}

#[test]
fn atom_array_malformed_label_seq_id_errors() {
    // A masked row is absent; a present value that is not an i32 other than
    // RES_ID_NULL is an error at its row, whatever the wire type.
    let read = |label_seq_id: OwnedColumn| {
        let mut columns: Vec<OwnedColumn> = MANDATORY
            .iter()
            .filter(|&&m| m != "label_seq_id")
            .map(|m| scol(m, &["x", "x"]))
            .collect();
        columns.extend([
            label_seq_id,
            fcol("Cartn_x", &[0.0, 0.0]),
            fcol("Cartn_y", &[0.0, 0.0]),
            fcol("Cartn_z", &[0.0, 0.0]),
        ]);
        let file = OwnedFile {
            version: None,
            encoder: None,
            data_blocks: vec![OwnedBlock {
                header: None,
                categories: vec![OwnedCategory {
                    name: "_atom_site".to_string(),
                    row_count: 2,
                    columns,
                }],
            }],
        };
        build_atom_array(&serialize(&file).unwrap())
    };
    let invalid_row_1 = Err(BinarycifError::InvalidValue {
        column: "label_seq_id",
        row: 1,
    });
    let a = read(scol("label_seq_id", &["3", "+4"])).unwrap();
    assert_eq!(a.res_id(), &[3, 4]);
    assert_eq!(read(scol("label_seq_id", &["3", "4A"])), invalid_row_1);
    assert_eq!(read(scol("label_seq_id", &["3", "1.5"])), invalid_row_1);
    assert_eq!(
        read(scol("label_seq_id", &["3", "-2147483648"])),
        invalid_row_1
    );
    assert_eq!(
        read(fcol("label_seq_id", &[3.0, 4.0])),
        Err(BinarycifError::InvalidValue {
            column: "label_seq_id",
            row: 0
        })
    );
    // An integer wire column holding the reserved RES_ID_NULL.
    let mut columns = mandatory_except(2, &["label_seq_id"]);
    columns.extend([
        column_no_mask("label_seq_id", encoded_i32(&[3, i32::MIN])),
        column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
    ]);
    assert_eq!(build_atom_array(&atom_site(2, &columns)), invalid_row_1);
    // An unsigned wire column: i32::MAX reads, one past it is refused.
    let read_u32 = |values: &[u32]| {
        let mut columns = mandatory_except(2, &["label_seq_id"]);
        columns.extend([
            column_no_mask("label_seq_id", encoded_u32(values)),
            column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
        ]);
        build_atom_array(&atom_site(2, &columns))
    };
    let max = u32::try_from(i32::MAX).unwrap();
    assert_eq!(read_u32(&[3, max]).unwrap().res_id(), &[3, i32::MAX]);
    assert_eq!(read_u32(&[3, max + 1]), invalid_row_1);
}

#[test]
fn atom_array_comp_id_upper_cased_like_element() {
    // One case rule, shared with the mmCIF reader: label_comp_id and type_symbol
    // upper-cased, other identity strings kept.
    let mut columns: Vec<OwnedColumn> = MANDATORY
        .iter()
        .filter(|&&m| !["type_symbol", "label_comp_id", "label_atom_id"].contains(&m))
        .map(|m| scol(m, &["1"]))
        .collect();
    columns.extend([
        scol("type_symbol", &["fe"]),
        scol("label_comp_id", &["sep"]),
        scol("label_atom_id", &["ca"]),
        fcol("Cartn_x", &[0.0]),
        fcol("Cartn_y", &[0.0]),
        fcol("Cartn_z", &[0.0]),
    ]);
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![OwnedCategory {
                name: "_atom_site".to_string(),
                row_count: 1,
                columns,
            }],
        }],
    };
    let a = build_atom_array(&serialize(&file).unwrap()).unwrap();
    assert_eq!(a.element().get(0), Some("FE"));
    assert_eq!(a.res_name().get(0), Some("SEP"));
    assert_eq!(a.atom_name().get(0), Some("ca"));
}

#[test]
fn atom_array_flattens_masks() {
    // label_seq_id [5,6] mask [present, '.'] ; charge [1,2] mask all '?'.
    let bytes = atom_site_with(
        2,
        &["label_seq_id"],
        &[
            column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
            column(
                "label_seq_id",
                encoded_i32(&[5, 6]),
                encoded_u8_mask(&[0, 1]),
            ),
            column(
                "pdbx_formal_charge",
                encoded_i32(&[1, 2]),
                encoded_u8_mask(&[2, 2]),
            ),
        ],
    );
    let a = build_atom_array(&bytes).unwrap();
    assert_eq!(a.res_id(), &[5, RES_ID_NULL]); // '.' -> NULL
    assert_eq!(a.res_id_present(), &[true, false]);
    assert_eq!(a.charge(), &[0.0, 0.0]); // all '?' -> 0.0
}

#[test]
fn atom_array_rejects_bomb_row_count() {
    // A tiny _atom_site claiming ~1.1e9 rows must be rejected before any
    // vec![default; n] for an absent column.
    let huge: usize = (1usize << 30) + 1;
    let bytes = one_block_file(&[category_raw_rc(
        "_atom_site",
        mp_u32(u32::try_from(huge).unwrap()),
        &[],
    )]);
    assert_eq!(
        build_atom_array(&bytes).err(),
        Some(BinarycifError::RowCountTooLarge { row_count: huge })
    );
}

#[test]
fn element_symbols_are_uppercased() {
    // AtomWorks contract: element is uppercase (wire "fe" -> "FE").
    let input = StringColumn::try_from(vec![
        String::from("fe"),
        String::from("Cl"),
        String::from("C"),
    ])
    .unwrap();
    let got = crate::atom_site::uppercased(&input).unwrap();
    assert_eq!(
        got.to_vec(),
        vec![String::from("FE"), String::from("CL"), String::from("C")]
    );
}

// ───────────────────────── whole-file serializer roundtrip ─────────────────────────

use crate::serialize::{
    OwnedBlock, OwnedCategory, OwnedColumn, OwnedFile, decode_to_owned, serialize,
};

/// A representative file: floats, dictionary strings (dupes + an empty), an int
/// column, and a column carrying a real `.`/`?` mask. Built directly as an
/// `OwnedFile`, serialized, re-parsed, and re-decoded — the whole-file
/// decode→encode→decode loop, exercising every column kind + the mask path.
fn sample_owned_file() -> OwnedFile {
    OwnedFile {
        version: Some(String::from("0.3.0")),
        encoder: Some(String::from("foldparse")),
        data_blocks: vec![OwnedBlock {
            header: Some(String::from("1ABC")),
            categories: vec![OwnedCategory {
                name: String::from("_atom_site"),
                row_count: 4,
                columns: vec![
                    OwnedColumn {
                        name: String::from("Cartn_x"),
                        data: DataColumn::F32(vec![1.5, -2.25, 0.0, 12.345]),
                        mask: None,
                    },
                    OwnedColumn {
                        name: String::from("label_atom_id"),
                        data: DataColumn::Strings(
                            vec![
                                String::from("CA"),
                                String::from("CB"),
                                String::from("CA"),
                                String::new(),
                            ]
                            .try_into()
                            .unwrap(),
                        ),
                        mask: None,
                    },
                    OwnedColumn {
                        name: String::from("occupancy"),
                        data: DataColumn::F64(vec![1.0, 0.5, 0.0, 1.0]),
                        // present / `.` / `?` / present — the full three-state mask.
                        mask: Some(vec![0, 1, 2, 0]),
                    },
                    OwnedColumn {
                        name: String::from("id"),
                        data: DataColumn::I32(vec![1, 2, 3, 4]),
                        mask: None,
                    },
                ],
            }],
        }],
    }
}

#[test]
fn whole_file_roundtrips_through_serializer() {
    let original = sample_owned_file();
    let bytes = serialize(&original).expect("serialize");
    let file = File::from_bytes(&bytes).expect("reparse");
    let recovered = decode_to_owned(&file).expect("re-decode");
    assert_eq!(recovered, original);
}

#[test]
fn serializer_is_byte_idempotent() {
    // serialize is a pure function of the owned tree, so re-serializing a
    // round-tripped file reproduces the exact bytes (writer idempotence).
    let original = sample_owned_file();
    let bytes = serialize(&original).expect("serialize");
    let recovered =
        decode_to_owned(&File::from_bytes(&bytes).expect("reparse")).expect("re-decode");
    assert_eq!(serialize(&recovered).expect("re-serialize"), bytes);
}

#[test]
fn reencode_preserves_decoded_columns_from_wire_input() {
    // Drive `File::reencode` from hand-built wire input (an i32 column with a
    // real mask + a maskless column), then re-parse and check decoded columns
    // and masks survive.
    let bytes = one_block_file(&[category(
        "_test",
        3,
        &[
            column("v", encoded_i32(&[10, -7, 4]), encoded_u8_mask(&[0, 2, 0])),
            column_no_mask("w", encoded_i32(&[1, 2, 3])),
        ],
    )]);
    let file = File::from_bytes(&bytes).expect("parse wire");
    let reencoded = file.reencode().expect("reencode");

    let file2 = File::from_bytes(&reencoded).expect("reparse");
    let cat = file2
        .first_data_block()
        .unwrap()
        .category_by_name("_test")
        .unwrap();
    let v = cat.column_by_name("v").unwrap();
    assert_eq!(v.decode().unwrap(), DataColumn::I32(vec![10, -7, 4]));
    assert_eq!(
        v.decode_mask().unwrap().codes(),
        &[Presence::Present, Presence::Unknown, Presence::Present]
    );
    let w = cat.column_by_name("w").unwrap();
    assert_eq!(w.decode().unwrap(), DataColumn::I32(vec![1, 2, 3]));
    assert!(!w.has_mask());
    assert!(w.decode_mask().unwrap().all_present());
}

#[test]
fn reencode_rejects_row_count_past_cap() {
    let huge: usize = (1usize << 30) + 1;
    let bytes = one_block_file(&[category_raw_rc(
        "_bomb",
        mp_u32(u32::try_from(huge).unwrap()),
        &[column_no_mask("x", encoded_i32(&[1]))],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    assert_eq!(
        file.reencode().err(),
        Some(BinarycifError::RowCountTooLarge { row_count: huge })
    );
}

#[test]
fn reencode_rejects_row_count_implausible_for_input() {
    // Under the row cap, but far more rows than this input could encode.
    let rows: u32 = 1 << 24;
    let bytes = one_block_file(&[category_raw_rc(
        "_bomb",
        mp_u32(rows),
        &[column_no_mask("x", encoded_i32(&[1]))],
    )]);
    let file = File::from_bytes(&bytes).unwrap();
    assert!(matches!(
        file.reencode(),
        Err(BinarycifError::RowsPerByteTooHigh { .. })
    ));
}

/// One category of `columns` RunLength `Uint8` columns of `rows` ones each: cheap to
/// decode (one byte a row) but charged the full eight bytes a row by `decode_to_owned`.
fn wide_file(rows: u32, columns: u16) -> Vec<u8> {
    one_block_file(&[wide_category(rows, columns)])
}

/// [`wide_file`] with `pad` more bytes of input: a second entry of `categories` that
/// is a `bin 32`, which every read skips.
fn padded_wide_file(rows: u32, columns: u16, pad: usize) -> Vec<u8> {
    let mut padding = vec![0xc6];
    padding.extend_from_slice(&u32::try_from(pad).unwrap().to_be_bytes());
    padding.extend(core::iter::repeat_n(0, pad));
    one_block_file(&[wide_category(rows, columns), padding])
}

/// The category of [`wide_file`].
fn wide_category(rows: u32, columns: u16) -> Vec<u8> {
    let run_length = [
        mp_fixmap(3),
        mp_str("kind"),
        mp_str("RunLength"),
        mp_str("srcType"),
        mp_uint(4),
        mp_str("srcSize"),
        mp_u32(rows),
    ]
    .concat();
    let byte_array = [
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(3),
    ]
    .concat();
    let data = [
        mp_fixmap(2),
        mp_str("encoding"),
        mp_fixarray(2),
        run_length,
        byte_array,
        mp_str("data"),
        mp_bin(&le_i32(&[1, i32::try_from(rows).unwrap()])),
    ]
    .concat();
    let mut cols = vec![0xdc];
    cols.extend_from_slice(&columns.to_be_bytes());
    for i in 0..columns {
        cols.extend(column_no_mask(&alloc::format!("c{i}"), data.clone()));
    }
    [
        mp_fixmap(3),
        mp_str("name"),
        mp_str("_wide"),
        mp_str("rowCount"),
        mp_u32(rows),
        mp_str("columns"),
        cols,
    ]
    .concat()
}

#[test]
fn decode_to_owned_charges_every_column_against_one_budget() {
    // 2^18 rows at eight bytes is 2 MiB a column: 256 columns reach the 512 MiB budget
    // exactly, and a 257th passes it, though each column alone is far under it. The
    // file is far under the 8 MiB past which the budget grows with the input.
    let rows = 1 << 18;
    let at_budget = wide_file(rows, 256);
    assert!(decode_to_owned(&File::from_bytes(&at_budget).unwrap()).is_ok());
    let over = wide_file(rows, 257);
    assert!(matches!(
        decode_to_owned(&File::from_bytes(&over).unwrap()),
        Err(BinarycifError::DecodedSizeTooLarge {
            projected_bytes,
            budget_bytes: MAX_DECODED_BYTES,
            ..
        }) if projected_bytes == MAX_DECODED_BYTES + (2 << 20)
    ));
    // With the floor raised by that column's 2 MiB, the same file decodes.
    let raised = Limits {
        max_decoded_bytes: MAX_DECODED_BYTES + (2 << 20),
        ..Limits::default()
    };
    let file = File::from_bytes(&over).unwrap().with_limits(raised);
    let owned = decode_to_owned(&file).unwrap();
    assert_eq!(owned.data_blocks[0].categories[0].columns.len(), 257);
}

#[test]
fn decode_to_owned_budget_per_input_byte_is_the_callers() {
    // Past 8 MiB of input the budget is 64 bytes per input byte. The 257th column's
    // 2 MiB is more than the few kilobytes of columns add to it: refused at the
    // default, decoded at 65 bytes per input byte.
    let over = padded_wide_file(1 << 18, 257, 8 << 20);
    let budget = over.len() * MAX_DECODED_BYTES_PER_INPUT_BYTE;
    assert!(budget > MAX_DECODED_BYTES && budget < 257 * (2 << 20));
    assert_eq!(
        decode_to_owned(&File::from_bytes(&over).unwrap()),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: 1 << 18,
            projected_bytes: 257 * (2 << 20),
            budget_bytes: budget,
            limit: DecodeBudgetLimit::MaxDecodedBytesPerInputByte,
        })
    );
    let raised = Limits {
        max_decoded_bytes_per_input_byte: MAX_DECODED_BYTES_PER_INPUT_BYTE + 1,
        ..Limits::default()
    };
    let file = File::from_bytes(&over).unwrap().with_limits(raised);
    let owned = decode_to_owned(&file).unwrap();
    assert_eq!(owned.data_blocks[0].categories[0].columns.len(), 257);
}

#[test]
fn budget_check_bytes_admits_the_budget_and_refuses_one_byte_more() {
    let default = Limits::default();
    assert!(default.budget_check_bytes(1, MAX_DECODED_BYTES).is_ok());
    assert!(matches!(
        default.budget_check_bytes(1, MAX_DECODED_BYTES + 1),
        Err(BinarycifError::DecodedSizeTooLarge { .. })
    ));
    // The floor in force, not the constant.
    let lowered = Limits {
        max_decoded_bytes: 10,
        ..default
    };
    assert!(lowered.budget_check_bytes(1, 10).is_ok());
    assert_eq!(
        lowered.budget_check_bytes(1, 11),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: 1,
            projected_bytes: 11,
            budget_bytes: 10,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    );
}

// ── Assembly bridge: oper_list/assembly_gen → expanded AtomArray ──────────────

use alloc::string::ToString;

fn fcol(name: &str, vals: &[f64]) -> OwnedColumn {
    OwnedColumn {
        name: name.to_string(),
        data: DataColumn::F64(vals.to_vec()),
        mask: None,
    }
}

fn scol(name: &str, vals: &[&str]) -> OwnedColumn {
    OwnedColumn {
        name: name.to_string(),
        data: DataColumn::Strings(
            vals.iter()
                .copied()
                .map(String::from)
                .collect::<Vec<String>>()
                .try_into()
                .unwrap(),
        ),
        mask: None,
    }
}

/// A fixture: asym unit of two atoms (chain "A" at (1,0,0), chain "B" at (0,1,0)),
/// two operators (id "1" = identity, id "2" = translate +x by 10), and one
/// assembly-gen row replicating the chains in `asym_id_list` under `oper_expr`.
fn assembly_fixture(oper_expr: &str, asym_id_list: &str) -> Vec<u8> {
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: 2,
        columns: vec![
            scol("id", &["1", "2"]),
            scol("type_symbol", &["C", "C"]),
            scol("label_atom_id", &["CA", "CA"]),
            scol("label_alt_id", &["", ""]),
            scol("label_comp_id", &["ALA", "GLY"]),
            scol("label_asym_id", &["A", "B"]),
            scol("label_entity_id", &["1", "1"]),
            scol("label_seq_id", &["1", "1"]),
            scol("auth_asym_id", &["A", "B"]),
            fcol("Cartn_x", &[1.0, 0.0]),
            fcol("Cartn_y", &[0.0, 1.0]),
            fcol("Cartn_z", &[0.0, 0.0]),
        ],
    };
    assembly_file(atom_site, oper_expr, asym_id_list)
}

/// [`assembly_fixture`]'s operators and assembly-gen row over the given `_atom_site`.
fn assembly_file(atom_site: OwnedCategory, oper_expr: &str, asym_id_list: &str) -> Vec<u8> {
    assembly_file_gens(atom_site, &[(oper_expr, asym_id_list)])
}

/// [`assembly_file`] with one assembly-gen row of assembly 1 per `(oper_expr, asym_id_list)`.
fn assembly_file_gens(atom_site: OwnedCategory, gens: &[(&str, &str)]) -> Vec<u8> {
    let oper_list = OwnedCategory {
        name: "_pdbx_struct_oper_list".to_string(),
        row_count: 2,
        columns: vec![
            scol("id", &["1", "2"]),
            fcol("matrix[1][1]", &[1.0, 1.0]),
            fcol("matrix[1][2]", &[0.0, 0.0]),
            fcol("matrix[1][3]", &[0.0, 0.0]),
            fcol("matrix[2][1]", &[0.0, 0.0]),
            fcol("matrix[2][2]", &[1.0, 1.0]),
            fcol("matrix[2][3]", &[0.0, 0.0]),
            fcol("matrix[3][1]", &[0.0, 0.0]),
            fcol("matrix[3][2]", &[0.0, 0.0]),
            fcol("matrix[3][3]", &[1.0, 1.0]),
            fcol("vector[1]", &[0.0, 10.0]),
            fcol("vector[2]", &[0.0, 0.0]),
            fcol("vector[3]", &[0.0, 0.0]),
        ],
    };
    let exprs: Vec<&str> = gens.iter().map(|g| g.0).collect();
    let lists: Vec<&str> = gens.iter().map(|g| g.1).collect();
    let ag = OwnedCategory {
        name: "_pdbx_struct_assembly_gen".to_string(),
        row_count: gens.len(),
        columns: vec![
            scol("assembly_id", &vec!["1"; gens.len()]),
            scol("oper_expression", &exprs),
            scol("asym_id_list", &lists),
        ],
    };
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![atom_site, oper_list, ag],
        }],
    };
    serialize(&file).unwrap()
}

#[test]
fn assembly_operators_held_across_generations_are_bounded() {
    // Each row's 600,000 ids pass alone; together they pass 2^20, refused before
    // any id is looked up.
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: 1,
        columns: vec![
            scol("id", &["1"]),
            scol("type_symbol", &["C"]),
            scol("label_atom_id", &["CA"]),
            scol("label_alt_id", &[""]),
            scol("label_comp_id", &["ALA"]),
            scol("label_asym_id", &["A"]),
            scol("label_entity_id", &["1"]),
            scol("label_seq_id", &["1"]),
            scol("auth_asym_id", &["A"]),
            fcol("Cartn_x", &[0.0]),
            fcol("Cartn_y", &[0.0]),
            fcol("Cartn_z", &[0.0]),
        ],
    };
    let bytes = assembly_file_gens(atom_site, &[("(1-600000)", "A"), ("(1-600000)", "A")]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert!(matches!(
        only_assembly(block, "1"),
        Err(BinarycifError::Model(ModelError::AssemblyTooLarge { .. }))
    ));
    // One such row gets past the bound and fails on its first absent operator.
    assert_eq!(
        only_assembly(
            File::from_bytes(&assembly_fixture("(1-600000)", "A"))
                .unwrap()
                .first_data_block()
                .unwrap(),
            "1"
        ),
        Err(BinarycifError::OperNotFound)
    );
}

#[test]
fn assembly_expands_product_with_transforms() {
    let bytes = assembly_fixture("(1,2)", "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    let out = only_assembly(block, "1").unwrap();
    // 2 operators × chain A (1 atom) = 2 atoms; chain B is not in asym_id_list.
    assert_eq!(out.len(), 2);
    assert_eq!(
        out.chain_id().to_vec(),
        vec!["A-1".to_string(), "A-2".to_string()]
    );
    // op "1" identity keeps (1,0,0); op "2" translate +x10 → (11,0,0).
    assert_eq!(out.coord_x(), &[1.0, 11.0]);
    assert_eq!(out.coord_y(), &[0.0, 0.0]);
    assert_eq!(out.res_name().len(), 2); // identity columns carried through
}

#[test]
fn assembly_replicates_both_listed_chains() {
    let bytes = assembly_fixture("(1)", "A,B");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    let out = only_assembly(block, "1").unwrap();
    // 1 operator × 2 chains = 2 atoms.
    assert_eq!(out.len(), 2);
    assert_eq!(
        out.chain_id().to_vec(),
        vec!["A-1".to_string(), "B-1".to_string()]
    );
}

#[test]
fn assembly_unknown_assembly_id_errors() {
    let bytes = assembly_fixture("(1,2)", "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        only_assembly(block, "99").err(),
        Some(BinarycifError::AssemblyNotFound)
    );
}

#[test]
fn assembly_unknown_operator_errors() {
    // oper_expression names operator "5", absent from _pdbx_struct_oper_list.
    let bytes = assembly_fixture("(5)", "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        only_assembly(block, "1").err(),
        Some(BinarycifError::OperNotFound)
    );
}

#[test]
fn assembly_refuses_an_ensemble_and_assembly_from_replicates_the_model_given() {
    // Three chain-A rows in two models; model 2 comes first.
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: 3,
        columns: vec![
            scol("id", &["1", "2", "3"]),
            scol("type_symbol", &["C", "C", "C"]),
            scol("label_atom_id", &["CA", "CA", "CA"]),
            scol("label_alt_id", &["", "", ""]),
            scol("label_comp_id", &["ALA", "ALA", "ALA"]),
            scol("label_asym_id", &["A", "A", "A"]),
            scol("label_entity_id", &["1", "1", "1"]),
            scol("label_seq_id", &["1", "2", "1"]),
            scol("auth_asym_id", &["A", "A", "A"]),
            fcol("Cartn_x", &[1.0, 2.0, 5.0]),
            fcol("Cartn_y", &[0.0, 0.0, 0.0]),
            fcol("Cartn_z", &[0.0, 0.0, 0.0]),
            model_col(DataColumn::I32(vec![2, 2, 1]), None),
        ],
    };
    let bytes = assembly_file(atom_site, "(1,2)", "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert_eq!(
        only_assembly(block, "1").err(),
        Some(BinarycifError::MultipleModels { models: 2 })
    );
    // The first model, numbered 2: its two rows under the identity, then under +x10.
    let first = atom_array_model(block.category_by_name("_atom_site").unwrap(), nth(1)).unwrap();
    assert_eq!((first.number, first.number_assumed), (2, false));
    let out = crate::assembly_from(block, &first.atoms, "1").unwrap();
    assert_eq!(out.coord_x(), &[1.0, 2.0, 11.0, 12.0]);
    // assembly takes the selector and returns the number with the atoms.
    for selector in [nth(1), ModelSelector::Number(2), nth_from_last(2)] {
        let model = crate::assembly(block, "1", selector).unwrap();
        assert_eq!(parts(model), (2, out.clone()), "{selector}");
    }

    // assembly_from replicates the model it is given: model 1's one row.
    let models = atom_array_models(block.category_by_name("_atom_site").unwrap()).unwrap();
    let model_1 = &models[1].atoms;
    assert_eq!(models[1].number, 1);
    let out = crate::assembly_from(block, model_1, "1").unwrap();
    assert_eq!(out.coord_x(), &[5.0, 15.0]);
    for selector in [nth(2), ModelSelector::Number(1), nth_from_last(1)] {
        let model = crate::assembly(block, "1", selector).unwrap();
        assert_eq!(parts(model), (1, out.clone()), "{selector}");
    }
    // A model the file does not hold is an error, as in atom_array_model.
    for selector in [nth(3), ModelSelector::Number(3), nth_from_last(3)] {
        assert_eq!(
            crate::assembly(block, "1", selector),
            Err(BinarycifError::ModelNotFound {
                selector,
                present: vec![2, 1]
            })
        );
    }

    // Its atom limit is the file's: two atoms are over a limit of one.
    let one_atom = Limits {
        max_assembly_atoms: 1,
        ..Limits::default()
    };
    let file = File::from_bytes(&bytes).unwrap().with_limits(one_atom);
    assert_eq!(
        crate::assembly_from(file.first_data_block().unwrap(), model_1, "1"),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            2,
            1,
            "max_assembly_atoms",
        )))
    );
}

/// A category identical to [`category`] but with a 32-bit `rowCount`, for the
/// memory-amplification guard below (which needs counts far past `u8`).
fn category_wide(name: &str, row_count: u32, columns: &[Vec<u8>]) -> Vec<u8> {
    let n = u8::try_from(columns.len()).unwrap();
    let cols = core::iter::once(mp_fixarray(n))
        .chain(columns.iter().cloned())
        .collect::<Vec<_>>()
        .concat();
    [
        mp_fixmap(3),
        mp_str("name"),
        mp_str(name),
        mp_str("rowCount"),
        mp_u32(row_count),
        mp_str("columns"),
        cols,
    ]
    .concat()
}

/// A tiny file declaring an enormous `rowCount` must be rejected before any column
/// is materialized.
///
/// `rowCount` alone is not a sufficient bound: an ABSENT column is still built as
/// `vec![default; rowCount]`, so the real cost is `rowCount x per-row width` over ~19
/// columns. Both bounds are asserted here: the size
/// ratio (no input this small can encode this many rows) and the absolute budget.
#[test]
fn tiny_file_declaring_enormous_row_count_is_rejected() {
    // Only the three required coordinate columns, each two values; every other
    // column is absent and would otherwise be materialized at full length.
    let bytes = one_block_file(&[category_wide(
        "_atom_site",
        1 << 24,
        &[
            column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
            column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
        ],
    )]);
    assert!(
        bytes.len() < 1024,
        "fixture should stay tiny; got {} bytes",
        bytes.len()
    );

    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    let cat = block.category_by_name("_atom_site").unwrap();
    match atom_array(cat) {
        Err(BinarycifError::RowsPerByteTooHigh { row_count, .. }) => {
            assert_eq!(row_count, 1 << 24);
        }
        Err(e) => panic!("expected RowsPerByteTooHigh, got {e:?}"),
        Ok(a) => panic!("amplification not caught: allocated {} rows", a.len()),
    }
}

/// The same amplification through the **assembly** categories, which capped rows but
/// not bytes until this guard existed.
///
/// `_pdbx_struct_oper_list` materializes twelve `vec![0.0; n]` matrix/vector columns
/// plus a `vec![String::new(); n]`, and `columns: []` makes every one of them absent
/// at once — so an empty column list is the *worst* case, not a degenerate one.
/// A valid `_atom_site` is
/// required because `assembly` reads the asymmetric unit before either bomb category.
#[test]
fn tiny_file_declaring_enormous_oper_list_row_count_is_rejected() {
    let mut atom_columns = mandatory_plain(2);
    atom_columns.extend([
        column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
    ]);
    let bytes = one_block_file(&[
        category_wide("_atom_site", 2, &atom_columns),
        category_wide("_pdbx_struct_oper_list", 1 << 24, &[]),
    ]);
    assert!(bytes.len() < 1024, "fixture should stay tiny");

    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    match only_assembly(block, "1") {
        Err(BinarycifError::RowsPerByteTooHigh { row_count, .. }) => {
            assert_eq!(row_count, 1 << 24);
        }
        other => panic!("oper_list amplification not caught: {other:?}"),
    }
}

/// The `_pdbx_struct_assembly_gen` sibling: three absent `vec![String::new(); n]`
/// columns plus a `Vec::with_capacity(n)` of `GenRow`, none of them bounded by the
/// row cap alone.
#[test]
fn tiny_file_declaring_enormous_assembly_gen_row_count_is_rejected() {
    let mut atom_columns = mandatory_plain(2);
    atom_columns.extend([
        column("Cartn_x", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_y", encoded_i32(&[0, 0]), mp_nil()),
        column("Cartn_z", encoded_i32(&[0, 0]), mp_nil()),
    ]);
    let bytes = one_block_file(&[
        category_wide("_atom_site", 2, &atom_columns),
        category_wide("_pdbx_struct_assembly_gen", 1 << 24, &[]),
    ]);
    assert!(bytes.len() < 1024, "fixture should stay tiny");

    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    match only_assembly(block, "1") {
        Err(BinarycifError::RowsPerByteTooHigh { row_count, .. }) => {
            assert_eq!(row_count, 1 << 24);
        }
        other => panic!("assembly_gen amplification not caught: {other:?}"),
    }
}

#[test]
fn strict_read_errors_display_what_failed() {
    use alloc::string::ToString;
    let shown = [
        (
            BinarycifError::DuplicateCategory,
            "two categories share the requested name",
        ),
        (
            BinarycifError::DuplicateColumn,
            "two columns share the requested name",
        ),
        (
            BinarycifError::MissingColumn {
                column: "label_alt_id",
            },
            "missing the required column `label_alt_id`",
        ),
        (
            BinarycifError::InvalidValue {
                column: "label_seq_id",
                row: 3,
            },
            "column `label_seq_id`, row 3 (0-based): not a valid value of its type",
        ),
        (
            BinarycifError::InvalidValue {
                column: "B_iso_or_equiv",
                row: 3,
            },
            "column `B_iso_or_equiv`, row 3 (0-based): not a valid value of its type; a \
             number must be finite, and NaN is read only in B and in the coordinates of an \
             unresolved atom (all three NaN, occupancy 0)",
        ),
        (
            BinarycifError::TooManyModels { max: 10 },
            "_atom_site reached 11 models, over max_models (10); not counted further",
        ),
        (
            BinarycifError::RowCountTooLarge { row_count: 1 << 27 },
            "rowCount 134217728 exceeds RowCount::MAX (67108864)",
        ),
        (
            BinarycifError::DecodedSizeTooLarge {
                row_count: 9,
                projected_bytes: 700,
                budget_bytes: 600,
                limit: DecodeBudgetLimit::MaxDecodedBytes,
            },
            "rowCount 9 would allocate ~700 bytes, over the 600-byte decode budget (max_decoded_bytes)",
        ),
        (
            BinarycifError::RowsPerByteTooHigh {
                row_count: 65,
                input_len: 1,
                max_per_byte: 64,
            },
            "rowCount 65 in a 1-byte input is over max_rows_per_input_byte (64 rows per byte)",
        ),
    ];
    for (error, text) in shown {
        assert_eq!(error.to_string(), text);
    }
}

// ───────────────────── _atom_site -> one AtomArray per model ─────────────────────

use crate::{MAX_MODELS, atom_array_model, atom_array_models};

/// A `_atom_site` of `n` rows, row `i` at x = `i`, with `extra` columns after the
/// mandatory items and coordinates.
fn atom_site_owned(n: usize, extra: Vec<OwnedColumn>) -> Vec<u8> {
    let mut columns: Vec<OwnedColumn> = MANDATORY.iter().map(|m| scol(m, &vec!["1"; n])).collect();
    let xs: Vec<f64> = (0..n)
        .map(|i| f64::from(u32::try_from(i).unwrap()))
        .collect();
    columns.extend([
        fcol("Cartn_x", &xs),
        fcol("Cartn_y", &vec![0.0; n]),
        fcol("Cartn_z", &vec![0.0; n]),
    ]);
    columns.extend(extra);
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![OwnedCategory {
                name: "_atom_site".to_string(),
                row_count: n,
                columns,
            }],
        }],
    };
    serialize(&file).unwrap()
}

/// The models of `bytes`, under `limits`.
fn models_under(bytes: &[u8], limits: Limits) -> crate::Result<Vec<Model>> {
    let file = File::from_bytes(bytes).unwrap().with_limits(limits);
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    atom_array_models(atoms)
}

/// The models of `bytes`, each as its number and atoms.
fn build_models(bytes: &[u8]) -> crate::Result<Vec<(i32, AtomArray)>> {
    models_under(bytes, Limits::default()).map(|models| models.into_iter().map(parts).collect())
}

/// Every row of `bytes` and its model number: the raw layer.
fn build_rows(bytes: &[u8]) -> crate::Result<(AtomArray, Option<Vec<i32>>)> {
    let file = File::from_bytes(bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    Ok((crate::atom_array_rows(atoms)?, crate::model_column(atoms)?))
}

/// `pdbx_PDB_model_num` as the wire column `data`, with an optional mask.
fn model_col(data: DataColumn, mask: Option<Vec<u8>>) -> OwnedColumn {
    OwnedColumn {
        name: "pdbx_PDB_model_num".to_string(),
        data,
        mask,
    }
}

/// The models of an `n`-row `_atom_site` whose model column is `data`.
fn models_of(n: usize, data: DataColumn) -> crate::Result<Vec<(i32, AtomArray)>> {
    build_models(&atom_site_owned(n, vec![model_col(data, None)]))
}

/// An `_atom_site` whose model column is `nums`, one row each.
fn numbered(nums: &[i32]) -> Vec<u8> {
    atom_site_owned(
        nums.len(),
        vec![model_col(DataColumn::I32(nums.to_vec()), None)],
    )
}

/// Each model's number and the x of its rows.
fn model_xs(models: &[(i32, AtomArray)]) -> Vec<(i32, Vec<f64>)> {
    models
        .iter()
        .map(|(num, atoms)| (*num, atoms.coord_x().to_vec()))
        .collect()
}

#[test]
fn atom_array_models_groups_rows_by_number() {
    let read =
        |nums: &[i32]| model_xs(&models_of(nums.len(), DataColumn::I32(nums.to_vec())).unwrap());
    assert_eq!(
        read(&[1, 1, 2, 2]),
        [(1, vec![0.0, 1.0]), (2, vec![2.0, 3.0])]
    );
    // Models in file order, whatever their numbers; any i32 is a model number.
    assert_eq!(read(&[2, 1]), [(2, vec![0.0]), (1, vec![1.0])]);
    assert_eq!(
        read(&[30, 1, 1, 2]),
        [(30, vec![0.0]), (1, vec![1.0, 2.0]), (2, vec![3.0])]
    );
    assert_eq!(
        read(&[i32::MIN, 0]),
        [(i32::MIN, vec![0.0]), (0, vec![1.0])]
    );
    // Other integer and string wire types.
    let max = u32::try_from(i32::MAX).unwrap();
    assert_eq!(
        model_xs(&models_of(2, DataColumn::U32(vec![max, 3])).unwrap()),
        [(i32::MAX, vec![0.0]), (3, vec![1.0])]
    );
    let strings = DataColumn::Strings(
        vec![String::from("4"), String::from(" +5 ")]
            .try_into()
            .unwrap(),
    );
    assert_eq!(
        model_xs(&models_of(2, strings).unwrap()),
        [(4, vec![0.0]), (5, vec![1.0])]
    );
}

#[test]
fn a_model_number_that_comes_back_is_refused_and_the_raw_layer_reads_it() {
    // A number that comes back after another model's rows: the file does not say
    // whether its rows are one model or two. The error names the number and the first
    // row of its second run.
    for (nums, number, row) in [
        (&[1, 2, 1][..], 1, 2),
        (&[1, 2, 1, 2], 1, 2),
        (&[3, 1, 3, 1, 3], 3, 2),
        (&[1, 1, 2, 3, 2], 2, 4),
    ] {
        let bytes = numbered(nums);
        let error = BinarycifError::Model(ModelError::non_contiguous_model(number, row));
        let refused = Some(error.clone());
        assert_eq!(build_models(&bytes).err(), refused, "{nums:?}");
        assert_eq!(build_atom_array(&bytes).err(), refused, "{nums:?}");
        for selector in [
            ModelSelector::Only,
            ModelSelector::Number(number),
            nth(1),
            nth_from_last(1),
        ] {
            assert_eq!(
                build_model(&bytes, selector).err(),
                refused,
                "{nums:?} {selector}"
            );
        }
        // The raw layer reads every row, in file order, with its number.
        let (rows, column) = build_rows(&bytes).unwrap();
        assert_eq!(rows.len(), nums.len());
        assert_eq!(column.as_deref(), Some(nums));
        let message = error.to_string();
        assert!(
            message.contains("atom_array_rows and model_column"),
            "{message}"
        );
    }
}

#[test]
fn the_raw_layer_is_the_models_in_a_row() {
    // Where the grouping reads a file, its models laid end to end are the raw rows,
    // and each row's number is its model's.
    for nums in [&[1, 1, 2, 2][..], &[30, 1, 2], &[7, 7, 7], &[5]] {
        let bytes = numbered(nums);
        let (rows, column) = build_rows(&bytes).unwrap();
        let models = build_models(&bytes).unwrap();
        let xs: Vec<f64> = models
            .iter()
            .flat_map(|(_, atoms)| atoms.coord_x().iter().copied())
            .collect();
        let numbers: Vec<i32> = models
            .iter()
            .flat_map(|(num, atoms)| core::iter::repeat_n(*num, atoms.len()))
            .collect();
        assert_eq!(rows.coord_x(), xs.as_slice(), "{nums:?}");
        assert_eq!(column, Some(numbers), "{nums:?}");
    }
    // No model column: the raw layer has no numbers, the grouping one model numbered 1.
    let (_, column) = build_rows(&atom_site_owned(2, Vec::new())).unwrap();
    assert_eq!(column, None);
}

#[test]
fn a_number_column_of_any_wire_type_reads_as_its_decimal_text() {
    // `auth_seq_id` is read as strings. Rows: 7, a masked `.`, 9; the float
    // columns end on 9.5. The expected text is the number as one writes it.
    let wire: [(DataColumn, &str); 8] = [
        (DataColumn::I8(vec![7, 5, 9]), "9"),
        (DataColumn::I16(vec![7, 5, 9]), "9"),
        (DataColumn::I32(vec![7, 5, 9]), "9"),
        (DataColumn::U8(vec![7, 5, 9]), "9"),
        (DataColumn::U16(vec![7, 5, 9]), "9"),
        (DataColumn::U32(vec![7, 5, 9]), "9"),
        (DataColumn::F32(vec![7.0, 5.0, 9.5]), "9.5"),
        (DataColumn::F64(vec![7.0, 5.0, 9.5]), "9.5"),
    ];
    for (data, last) in wire {
        let kind = alloc::format!("{data:?}");
        let column = OwnedColumn {
            name: "auth_seq_id".to_string(),
            data,
            mask: Some(vec![0, 1, 0]),
        };
        let atoms = build_atom_array(&atom_site_owned(3, vec![column])).unwrap();
        assert_eq!(atoms.auth_seq_id().to_vec(), ["7", "", last], "{kind}");
    }
}

#[test]
fn atom_array_models_refuses_a_bad_model_number() {
    let invalid = |row| {
        Err(BinarycifError::InvalidValue {
            column: "pdbx_PDB_model_num",
            row,
        })
    };
    // Masked `.` and `?`.
    for code in [1, 2] {
        let column = model_col(DataColumn::I32(vec![1, 1]), Some(vec![0, code]));
        assert_eq!(build_models(&atom_site_owned(2, vec![column])), invalid(1));
    }
    for bad in ["abc", "1.5", "2147483648"] {
        let strings = DataColumn::Strings(
            vec![String::from("1"), String::from(bad)]
                .try_into()
                .unwrap(),
        );
        assert_eq!(models_of(2, strings), invalid(1), "{bad}");
    }
    let past = u32::try_from(i32::MAX).unwrap() + 1;
    assert_eq!(models_of(2, DataColumn::U32(vec![1, past])), invalid(1));
    // A float column, even of whole numbers.
    assert_eq!(models_of(2, DataColumn::F64(vec![1.0, 2.0])), invalid(0));
    assert_eq!(models_of(1, DataColumn::F32(vec![1.0])), invalid(0));
}

#[test]
fn atom_array_models_one_model_is_atom_array() {
    // No model column, no rows, or one number: one model, as atom_array reads it. Its
    // number is assumed with no column or no rows.
    let absent = atom_site_owned(2, Vec::new());
    let one = atom_site_owned(3, vec![model_col(DataColumn::I32(vec![7; 3]), None)]);
    let empty = atom_site_owned(0, vec![model_col(DataColumn::I32(Vec::new()), None)]);
    for (bytes, num, assumed) in [(&absent, 1, true), (&one, 7, false), (&empty, 1, true)] {
        let flat = build_atom_array(bytes).unwrap();
        let models = models_under(bytes, Limits::default()).unwrap();
        assert_eq!(models, vec![Model::new(num, assumed, flat.clone())]);
        for selector in [ModelSelector::Only, ModelSelector::Number(num), nth(1)] {
            let model = build_model(bytes, selector).unwrap();
            assert_eq!(model, Model::new(num, assumed, flat.clone()), "{selector}");
        }
    }
}

#[test]
fn atom_array_models_refuses_a_duplicated_model_column() {
    // Read as absent, it would make an ensemble one model.
    let mut second = model_col(DataColumn::I32(vec![1, 2]), None);
    second.name = "PDBX_PDB_MODEL_NUM".to_string();
    let bytes = atom_site_owned(
        2,
        vec![model_col(DataColumn::I32(vec![1, 2]), None), second],
    );
    assert_eq!(build_models(&bytes), Err(BinarycifError::DuplicateColumn));
}

#[test]
fn atom_array_models_caps_the_model_count() {
    // One atom per model costs a whole array per atom, so the count is capped.
    let count = i32::try_from(MAX_MODELS).unwrap();
    let nums: Vec<i32> = (1..=count + 1).collect();
    let over = Some(BinarycifError::TooManyModels { max: MAX_MODELS });
    assert_eq!(
        models_of(nums.len(), DataColumn::I32(nums.clone())).err(),
        over
    );
    // Every reader that groups refuses it, the one-model ones before MultipleModels.
    let bytes = numbered(&nums);
    assert_eq!(build_atom_array(&bytes).err(), over);
    assert_eq!(build_model(&bytes, nth(1)).err(), over);
    // The cap itself reads, and many rows of few models are not capped.
    let at_cap = models_of(MAX_MODELS, DataColumn::I32(nums[..MAX_MODELS].to_vec()));
    assert_eq!(at_cap.unwrap().len(), MAX_MODELS);
    let few: Vec<i32> = (0..=count).map(|i| i32::from(i > count / 2)).collect();
    assert_eq!(models_of(few.len(), DataColumn::I32(few)).unwrap().len(), 2);
}

#[test]
fn the_model_refusals_come_in_file_order() {
    // [1, 2, 1]: the third run passes a limit of 2 and repeats 1, the repeat found
    // first; under a limit of 1 the second run is over the limit before any repeat.
    let bytes = numbered(&[1, 2, 1]);
    let limit = |max_models| Limits {
        max_models,
        ..Limits::default()
    };
    assert_eq!(
        models_under(&bytes, limit(1)),
        Err(BinarycifError::TooManyModels { max: 1 })
    );
    assert_eq!(
        models_under(&bytes, limit(2)),
        Err(BinarycifError::Model(ModelError::non_contiguous_model(
            1, 2
        )))
    );
    // Two models: a limit of 2 reads them, of 1 refuses.
    let two = numbered(&[1, 2]);
    assert_eq!(models_under(&two, limit(2)).unwrap().len(), 2);
    assert_eq!(
        models_under(&two, limit(1)),
        Err(BinarycifError::TooManyModels { max: 1 })
    );
    // One model is a model whether numbered or not: a limit of 0 refuses each of them,
    // in every model reader; a limit of 1 reads each.
    let one = numbered(&[7, 7]);
    let absent = atom_site_owned(2, Vec::new());
    let empty = atom_site_owned(0, vec![model_col(DataColumn::I32(Vec::new()), None)]);
    for bytes in [&one, &absent, &empty] {
        let over = Some(BinarycifError::TooManyModels { max: 0 });
        assert_eq!(models_under(bytes, limit(0)).err(), over);
        let file = File::from_bytes(bytes).unwrap().with_limits(limit(0));
        let atoms = file
            .first_data_block()
            .unwrap()
            .category_by_name("_atom_site")
            .unwrap();
        assert_eq!(atom_array(atoms).err(), over);
        assert_eq!(atom_array_model(atoms, nth(1)).err(), over);
        assert_eq!(models_under(bytes, limit(1)).unwrap().len(), 1);
    }
}

#[test]
fn an_assembly_carries_its_models_number_and_whether_it_was_assumed() {
    // No model column: number 1, assumed. A column of 7s: number 7, given.
    let unnumbered = assembly_fixture("(1)", "A");
    let file = File::from_bytes(&unnumbered).unwrap();
    let model =
        crate::assembly(file.first_data_block().unwrap(), "1", ModelSelector::Only).unwrap();
    assert_eq!((model.number, model.number_assumed), (1, true));
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: 1,
        columns: vec![
            scol("id", &["1"]),
            scol("type_symbol", &["C"]),
            scol("label_atom_id", &["CA"]),
            scol("label_alt_id", &[""]),
            scol("label_comp_id", &["ALA"]),
            scol("label_asym_id", &["A"]),
            scol("label_entity_id", &["1"]),
            scol("label_seq_id", &["1"]),
            scol("auth_asym_id", &["A"]),
            fcol("Cartn_x", &[1.0]),
            fcol("Cartn_y", &[0.0]),
            fcol("Cartn_z", &[0.0]),
            model_col(DataColumn::I32(vec![7]), None),
        ],
    };
    let bytes = assembly_file(atom_site, "(1)", "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    for selector in [ModelSelector::Only, ModelSelector::Number(7), nth(1)] {
        let model = crate::assembly(block, "1", selector).unwrap();
        assert_eq!(
            (model.number, model.number_assumed),
            (7, false),
            "{selector}"
        );
    }
}

#[test]
fn atom_array_models_sizes_nothing_from_row_count() {
    // A tiny `_atom_site` declaring a huge rowCount, with no model column:
    // atom_array runs first and refuses the count.
    let tiny =
        |row_count: u32| one_block_file(&[category_raw_rc("_atom_site", mp_u32(row_count), &[])]);
    let over_cap = tiny(1 << 28);
    assert!(over_cap.len() < 128, "{} bytes", over_cap.len());
    assert_eq!(
        build_models(&over_cap),
        Err(BinarycifError::RowCountTooLarge { row_count: 1 << 28 })
    );
    assert!(matches!(
        build_models(&tiny(1 << 24)),
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: 16_777_216,
            ..
        })
    ));
}

/// The one model `atom_array_model` reads from `bytes`.
fn build_model(bytes: &[u8], model: ModelSelector) -> crate::Result<Model> {
    let file = File::from_bytes(bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    atom_array_model(atoms, model)
}

#[test]
fn atom_array_model_is_one_entry_of_atom_array_models() {
    let three = numbered(&[3, 3, 1, 1, 2]);
    // Model 30 listed first, then 1 and 2: position and number differ.
    let thirty_first = numbered(&[30, 1, 1, 2]);
    // No model numbered 1.
    let from_21 = numbered(&[21, 22, 23, 24]);
    let one = atom_site_owned(3, vec![model_col(DataColumn::I32(vec![7; 3]), None)]);
    let absent = atom_site_owned(2, Vec::new());
    let empty = atom_site_owned(0, vec![model_col(DataColumn::I32(Vec::new()), None)]);
    for bytes in [&three, &thirty_first, &from_21, &one, &absent, &empty] {
        let models = models_under(bytes, Limits::default()).unwrap();
        let count = models.len();
        let numbers: Vec<i32> = models.iter().map(|m| m.number).collect();
        let file = File::from_bytes(bytes).unwrap();
        let site = file.first_data_block().unwrap();
        let flat = atom_array(site.category_by_name("_atom_site").unwrap());
        if count == 1 {
            assert_eq!(
                build_model(bytes, ModelSelector::Only).as_ref(),
                Ok(&models[0])
            );
            assert_eq!(flat.as_ref(), Ok(&models[0].atoms));
        } else {
            let multiple = Some(BinarycifError::MultipleModels { models: count });
            assert_eq!(flat.err(), multiple);
            assert_eq!(build_model(bytes, ModelSelector::Only).err(), multiple);
        }
        // Position k from the first or the last, and the number, each name one entry.
        for (k, model) in (1..).zip(&models) {
            assert_eq!(build_model(bytes, nth(k)).as_ref(), Ok(model));
            assert_eq!(
                build_model(bytes, nth_from_last(count + 1 - k)).as_ref(),
                Ok(model)
            );
            assert_eq!(
                build_model(bytes, ModelSelector::Number(model.number)).as_ref(),
                Ok(model)
            );
        }
        // Past either end, and numbers the file does not hold.
        let missing = [
            nth(count + 1),
            nth(usize::MAX),
            nth_from_last(count + 1),
            nth_from_last(usize::MAX),
            ModelSelector::Number(0),
            ModelSelector::Number(-1),
            ModelSelector::Number(i32::MIN),
            ModelSelector::Number(i32::MAX),
        ];
        for selector in missing {
            assert_eq!(
                build_model(bytes, selector),
                Err(BinarycifError::ModelNotFound {
                    selector,
                    present: numbers.clone()
                }),
                "{selector}"
            );
        }
    }
    let x = |selector| {
        let model = build_model(&thirty_first, selector).unwrap();
        (model.number, model.atoms.coord_x().to_vec())
    };
    assert_eq!(x(nth(1)), (30, vec![0.0]));
    assert_eq!(x(nth(2)), (1, vec![1.0, 2.0]));
    assert_eq!(x(ModelSelector::Number(1)), x(nth(2)));
    assert_eq!(x(ModelSelector::Number(30)), x(nth(1)));
    assert_eq!(x(nth_from_last(1)), (2, vec![3.0]));
    // A number is checked against the file even where it holds one model.
    assert_eq!(
        build_model(&one, ModelSelector::Number(1)),
        Err(BinarycifError::ModelNotFound {
            selector: ModelSelector::Number(1),
            present: vec![7]
        })
    );
    // The message lists the numbers the file holds, consecutive ones as a range.
    let message = build_model(&from_21, ModelSelector::Number(1))
        .unwrap_err()
        .to_string();
    assert_eq!(
        message,
        "_atom_site has no model numbered 1; its models, in file order: 21..24"
    );
    // Numbers 0 and below are model numbers like any other.
    let low = numbered(&[0, -1]);
    assert_eq!(
        build_model(&low, ModelSelector::Number(-1)).unwrap().number,
        -1
    );
    assert_eq!(
        build_model(&low, ModelSelector::Number(0)).unwrap().number,
        0
    );
    // A bad model number is refused whichever model is asked for.
    let bad = atom_site_owned(2, vec![model_col(DataColumn::F64(vec![1.0, 2.0]), None)]);
    let invalid = Err(BinarycifError::InvalidValue {
        column: "pdbx_PDB_model_num",
        row: 0,
    });
    assert_eq!(build_model(&bad, ModelSelector::Only), invalid);
    assert_eq!(build_model(&bad, nth(1)), invalid);
}

#[test]
fn atom_array_refuses_an_unusable_coordinate_cell() {
    // Row 1 of each coordinate under each of: masked, NaN, infinite, unparseable text.
    // B-factor and occupancy keep their defaults for a masked row.
    let read = |coord: OwnedColumn, extra: Vec<OwnedColumn>| {
        let mut columns: Vec<OwnedColumn> =
            MANDATORY.iter().map(|m| scol(m, &["1", "1"])).collect();
        for axis in ["Cartn_x", "Cartn_y", "Cartn_z"] {
            if axis != coord.name {
                columns.push(fcol(axis, &[0.0, 0.0]));
            }
        }
        columns.push(coord);
        columns.extend(extra);
        let file = OwnedFile {
            version: None,
            encoder: None,
            data_blocks: vec![OwnedBlock {
                header: None,
                categories: vec![OwnedCategory {
                    name: "_atom_site".to_string(),
                    row_count: 2,
                    columns,
                }],
            }],
        };
        build_atom_array(&serialize(&file).unwrap())
    };
    for axis in ["Cartn_x", "Cartn_y", "Cartn_z"] {
        let invalid = Err(BinarycifError::InvalidValue {
            column: axis,
            row: 1,
        });
        let mut masked = fcol(axis, &[1.0, 0.0]);
        masked.mask = Some(vec![0, 2]);
        assert_eq!(read(masked, vec![]), invalid);
        assert_eq!(read(fcol(axis, &[1.0, f64::NAN]), vec![]), invalid);
        assert_eq!(read(fcol(axis, &[1.0, f64::INFINITY]), vec![]), invalid);
        assert_eq!(read(scol(axis, &["1.5", "abc"]), vec![]), invalid);
    }
    let mut b = fcol("B_iso_or_equiv", &[5.0, 9.0]);
    b.mask = Some(vec![0, 1]);
    let mut occ = fcol("occupancy", &[0.5, 9.0]);
    occ.mask = Some(vec![0, 2]);
    let a = read(fcol("Cartn_x", &[1.0, 2.0]), vec![b, occ]).unwrap();
    assert_eq!(a.b_factor(), &[5.0, 0.0]);
    assert_eq!(a.occupancy(), &[0.5, 1.0]);
}

/// Two atoms whose numbers are `columns`, each two rows; the mandatory items `1`.
fn numbers_atoms(columns: Vec<OwnedColumn>) -> crate::Result<AtomArray> {
    let mut all: Vec<OwnedColumn> = MANDATORY.iter().map(|m| scol(m, &["1", "1"])).collect();
    all.extend(columns);
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![OwnedCategory {
                name: "_atom_site".to_string(),
                row_count: 2,
                columns: all,
            }],
        }],
    };
    build_atom_array(&serialize(&file).unwrap())
}

#[test]
fn atom_array_reads_a_charge_that_is_not_a_finite_number_as_0() {
    for charge in [
        fcol("pdbx_formal_charge", &[1.0, f64::NAN]),
        fcol("pdbx_formal_charge", &[1.0, f64::NEG_INFINITY]),
        scol("pdbx_formal_charge", &["1", "nan"]),
        scol("pdbx_formal_charge", &["1", "x"]),
    ] {
        let columns = ["Cartn_x", "Cartn_y", "Cartn_z"].map(|axis| fcol(axis, &[1.0, 2.0]));
        let a = numbers_atoms(columns.into_iter().chain([charge]).collect()).unwrap();
        assert_eq!(a.charge(), &[1.0, 0.0]);
    }
}

/// A resolved atom, then one with coordinates `xyz`, occupancy `occ` (no column for
/// `None`) and B `b`, all as `f64` columns.
fn second_atom(xyz: [f64; 3], occ: Option<f64>, b: f64) -> crate::Result<AtomArray> {
    let mut columns = vec![
        fcol("Cartn_x", &[1.0, xyz[0]]),
        fcol("Cartn_y", &[2.0, xyz[1]]),
        fcol("Cartn_z", &[3.0, xyz[2]]),
        fcol("B_iso_or_equiv", &[1.0, b]),
    ];
    columns.extend(occ.map(|o| fcol("occupancy", &[1.0, o])));
    numbers_atoms(columns)
}

#[test]
fn atom_array_reads_an_unresolved_atom_with_the_one_nan() {
    let canonical = f64::NAN.to_bits();
    for bits in [
        canonical,
        0xfff8_0000_0000_0000,
        0x7ff8_0000_0000_0001,
        0x7ff0_0000_0000_0001,
    ] {
        let nan = f64::from_bits(bits);
        let a = second_atom([nan; 3], Some(0.0), nan).unwrap();
        for column in [a.coord_x(), a.coord_y(), a.coord_z(), a.b_factor()] {
            assert_eq!(column[1].to_bits(), canonical, "{bits:#x}");
        }
        assert_eq!(a.occupancy(), &[1.0, 0.0]);
        // A finite B and a negative zero occupancy.
        let a = second_atom([nan; 3], Some(-0.0), 7.5).unwrap();
        assert_eq!(a.b_factor(), &[1.0, 7.5]);
    }
    // A number written as a string: the mmCIF rule.
    let a = numbers_atoms(vec![
        scol("Cartn_x", &["1", "nan"]),
        scol("Cartn_y", &["2", "NaN"]),
        scol("Cartn_z", &["3", "NAN"]),
        scol("occupancy", &["1.0(2)", "0"]),
        scol("B_iso_or_equiv", &["1", "nan"]),
    ])
    .unwrap();
    assert_eq!(a.coord_y()[1].to_bits(), canonical);
    assert_eq!(a.b_factor()[1].to_bits(), canonical);
    assert_eq!(a.occupancy(), &[1.0, 0.0]);
}

#[test]
fn atom_array_reads_a_nan_b_on_a_resolved_atom() {
    let canonical = f64::NAN.to_bits();
    for bits in [
        canonical,
        0xfff8_0000_0000_0000,
        0x7ff8_0000_0000_0001,
        0x7ff0_0000_0000_0001,
    ] {
        let a = second_atom([4.0, 5.0, 6.0], Some(1.0), f64::from_bits(bits)).unwrap();
        assert_eq!(a.b_factor()[1].to_bits(), canonical, "{bits:#x}");
        assert_eq!(
            (a.coord_x(), a.coord_y(), a.coord_z()),
            (&[1.0, 4.0][..], &[2.0, 5.0][..], &[3.0, 6.0][..])
        );
        assert_eq!(a.occupancy(), &[1.0, 1.0]);
    }
    // In an f32 column, and as the string token; a signed or infinite B stays refused.
    let f32b = OwnedColumn {
        name: "B_iso_or_equiv".to_string(),
        data: DataColumn::F32(vec![1.0, f32::from_bits(0xffc0_0001)]),
        mask: None,
    };
    let xyz = ["Cartn_x", "Cartn_y", "Cartn_z"].map(|axis| fcol(axis, &[1.0, 2.0]));
    let a = numbers_atoms(xyz.iter().cloned().chain([f32b]).collect()).unwrap();
    assert_eq!(a.b_factor()[1].to_bits(), canonical);
    let string_b = |b: &str| {
        let columns = xyz.iter().cloned();
        numbers_atoms(columns.chain([scol("B_iso_or_equiv", &["1", b])]).collect())
    };
    for token in ["nan", "NaN", " NAN "] {
        assert_eq!(string_b(token).unwrap().b_factor()[1].to_bits(), canonical);
    }
    for token in ["-nan", "+nan", "inf", "nan(1)"] {
        assert_eq!(
            string_b(token),
            Err(BinarycifError::InvalidValue {
                column: "B_iso_or_equiv",
                row: 1
            }),
            "{token}"
        );
    }
    // The models read and the rows read: two models, a NaN B in each.
    let b = fcol("B_iso_or_equiv", &[1.0, f64::NAN, 2.0, f64::NAN]);
    let nums = model_col(DataColumn::I32(vec![1, 1, 2, 2]), None);
    let bytes = atom_site_owned(4, vec![b, nums]);
    let models = build_models(&bytes).unwrap();
    assert_eq!(models.len(), 2);
    for (_, atoms) in &models {
        assert_eq!(atoms.b_factor()[1].to_bits(), canonical);
    }
    let (rows, _) = build_rows(&bytes).unwrap();
    let nan_rows: Vec<bool> = rows.b_factor().iter().map(|b| b.is_nan()).collect();
    assert_eq!(nan_rows, [false, true, false, true]);
}

#[test]
fn atom_array_refuses_a_nan_off_an_unresolved_atom_and_garbage_in_occupancy_or_b() {
    let (nan, inf) = (f64::NAN, f64::INFINITY);
    for (xyz, occ, b, column) in [
        ([nan, 2.0, 3.0], Some(0.0), 1.0, "Cartn_x"),
        ([1.0, nan, nan], Some(0.0), 1.0, "Cartn_y"),
        ([nan, nan, inf], Some(0.0), 1.0, "Cartn_z"),
        ([nan; 3], Some(0.5), 1.0, "Cartn_x"),
        ([nan; 3], Some(-1.0), 1.0, "Cartn_x"),
        // An absent occupancy column reads 1.0.
        ([nan; 3], None, 1.0, "Cartn_x"),
        ([nan; 3], Some(nan), 1.0, "occupancy"),
        ([1.0, 2.0, 3.0], Some(nan), 1.0, "occupancy"),
        ([1.0, 2.0, 3.0], Some(inf), 1.0, "occupancy"),
        // A NaN B makes no atom unresolved.
        ([nan, 2.0, 3.0], Some(1.0), nan, "Cartn_x"),
        ([1.0, 2.0, nan], Some(0.0), nan, "Cartn_z"),
        ([1.0, 2.0, 3.0], Some(1.0), -inf, "B_iso_or_equiv"),
        ([nan; 3], Some(0.0), inf, "B_iso_or_equiv"),
    ] {
        assert_eq!(
            second_atom(xyz, occ, b),
            Err(BinarycifError::InvalidValue { column, row: 1 }),
            "{xyz:?} {occ:?} {b}"
        );
    }
    // A masked occupancy reads 1.0, so no atom is unresolved.
    let mut occ = fcol("occupancy", &[1.0, 0.0]);
    occ.mask = Some(vec![0, 1]);
    let nan2 = [1.0, f64::NAN];
    let columns = ["Cartn_x", "Cartn_y", "Cartn_z"].map(|axis| fcol(axis, &nan2));
    assert_eq!(
        numbers_atoms(columns.into_iter().chain([occ]).collect()),
        Err(BinarycifError::InvalidValue {
            column: "Cartn_x",
            row: 1
        })
    );
    // Strings: a signed nan is no token, and garbage is an error, not the default.
    let strings = |x: &str, occ: &str, b: &str| {
        numbers_atoms(vec![
            scol("Cartn_x", &["1", x]),
            scol("Cartn_y", &["2", "nan"]),
            scol("Cartn_z", &["3", "nan"]),
            scol("occupancy", &["1", occ]),
            scol("B_iso_or_equiv", &["1", b]),
        ])
    };
    let invalid = |column| Err(BinarycifError::InvalidValue { column, row: 1 });
    assert_eq!(strings("-nan", "0", "1"), invalid("Cartn_x"));
    assert_eq!(strings("inf", "0", "1"), invalid("Cartn_x"));
    assert_eq!(strings("nan", "abc", "1"), invalid("occupancy"));
    assert_eq!(strings("nan", "0", "1,5"), invalid("B_iso_or_equiv"));
    // A `.` or `?` written as a string is text, not a mask.
    assert_eq!(strings("nan", ".", "1"), invalid("occupancy"));
    assert_eq!(strings("nan", "0", "?"), invalid("B_iso_or_equiv"));
    assert!(strings("nan", "0", "1").is_ok());

    // `f32` cells: a NaN of any bits is the one NaN, an infinity is refused.
    let f32col = |name: &str, second: f32| OwnedColumn {
        name: name.to_string(),
        data: DataColumn::F32(vec![1.0, second]),
        mask: None,
    };
    let payload = f32::from_bits(0xffc0_0001);
    let a = numbers_atoms(vec![
        f32col("Cartn_x", payload),
        f32col("Cartn_y", f32::NAN),
        f32col("Cartn_z", f32::NAN),
        f32col("occupancy", 0.0),
        f32col("B_iso_or_equiv", payload),
    ])
    .unwrap();
    for column in [a.coord_x(), a.coord_y(), a.coord_z(), a.b_factor()] {
        assert_eq!(column[1].to_bits(), f64::NAN.to_bits());
    }
    assert_eq!(
        numbers_atoms(vec![
            f32col("Cartn_x", 1.0),
            f32col("Cartn_y", 2.0),
            f32col("Cartn_z", f32::INFINITY),
        ]),
        invalid("Cartn_z")
    );
}

#[test]
fn assembly_refuses_a_bad_operator_list() {
    // Start from the good fixture and damage its `_pdbx_struct_oper_list`.
    let run = |damage: &dyn Fn(&mut Vec<OwnedColumn>)| {
        let bytes = assembly_fixture("(1,2)", "A");
        let file = File::from_bytes(&bytes).unwrap();
        let mut owned = decode_to_owned(&file).unwrap();
        let opers = owned.data_blocks[0]
            .categories
            .iter_mut()
            .find(|c| c.name == "_pdbx_struct_oper_list")
            .unwrap();
        damage(&mut opers.columns);
        let bytes = serialize(&owned).unwrap();
        let file = File::from_bytes(&bytes).unwrap();
        only_assembly(file.first_data_block().unwrap(), "1").map(|a| a.len())
    };
    assert_eq!(run(&|_| {}), Ok(2));
    for column in ["id", "matrix[2][2]", "vector[3]"] {
        let missing = run(&|cols| cols.retain(|c| c.name != column));
        assert!(
            matches!(missing, Err(BinarycifError::MissingColumn { column: got }) if got == column),
            "{column}: {missing:?}"
        );
    }
    let masked = run(&|cols| {
        let c = cols.iter_mut().find(|c| c.name == "vector[1]").unwrap();
        c.mask = Some(vec![0, 1]);
    });
    assert_eq!(
        masked,
        Err(BinarycifError::InvalidValue {
            column: "vector[1]",
            row: 1
        })
    );
    let unparseable = run(&|cols| {
        let c = cols.iter_mut().find(|c| c.name == "vector[2]").unwrap();
        *c = scol("vector[2]", &["0", "x"]);
    });
    assert_eq!(
        unparseable,
        Err(BinarycifError::InvalidValue {
            column: "vector[2]",
            row: 1
        })
    );
    let infinite = run(&|cols| {
        let c = cols.iter_mut().find(|c| c.name == "vector[3]").unwrap();
        *c = fcol("vector[3]", &[0.0, f64::INFINITY]);
    });
    assert_eq!(
        infinite,
        Err(BinarycifError::InvalidValue {
            column: "vector[3]",
            row: 1
        })
    );
    let duplicate = run(&|cols| {
        let c = cols.iter_mut().find(|c| c.name == "id").unwrap();
        *c = scol("id", &["1", "1"]);
    });
    assert_eq!(duplicate, Err(BinarycifError::DuplicateOperator));
}

use crate::{
    Limits, MAX_ASSEMBLY_ATOMS, MAX_DECODED_BYTES, MAX_DECODED_BYTES_PER_INPUT_BYTE,
    MAX_ROWS_PER_INPUT_BYTE,
};
use foldparse_codecs::CodecError;
use foldparse_msgpack::MsgpackError;

/// [`Limits::budget_check`] under the default limits.
fn budget_check(n: usize, input_len: Option<usize>, bytes_per_row: usize) -> crate::Result<()> {
    Limits::default().budget_check(n, input_len, bytes_per_row)
}

/// [`Limits::decode_budget`] under the default limits.
fn decode_budget(input_len: Option<usize>) -> usize {
    Limits::default().decode_budget(input_len)
}

#[test]
fn budget_check_ratio_bound_at_and_one_over() {
    let len = 100;
    let at = len * MAX_ROWS_PER_INPUT_BYTE;
    assert_eq!(budget_check(at, Some(len), 1), Ok(()));
    match budget_check(at + 1, Some(len), 1) {
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count,
            input_len,
            max_per_byte,
        }) => {
            assert_eq!(
                (row_count, input_len, max_per_byte),
                (at + 1, len, MAX_ROWS_PER_INPUT_BYTE)
            );
        }
        other => panic!("expected RowsPerByteTooHigh, got {other:?}"),
    }
}

#[test]
fn budget_check_byte_bound_at_and_one_over() {
    // With no input length only the absolute budget applies.
    assert_eq!(budget_check(MAX_DECODED_BYTES, None, 1), Ok(()));
    assert!(matches!(
        budget_check(MAX_DECODED_BYTES + 1, None, 1),
        Err(BinarycifError::DecodedSizeTooLarge { .. })
    ));
    assert_eq!(budget_check(MAX_DECODED_BYTES / 8, None, 8), Ok(()));
    assert!(matches!(
        budget_check(MAX_DECODED_BYTES / 8 + 1, None, 8),
        Err(BinarycifError::DecodedSizeTooLarge { .. })
    ));
}

#[test]
fn decode_budget_is_the_floor_until_the_input_pays_for_more() {
    let knee = MAX_DECODED_BYTES / MAX_DECODED_BYTES_PER_INPUT_BYTE;
    assert_eq!(decode_budget(None), MAX_DECODED_BYTES);
    assert_eq!(decode_budget(Some(0)), MAX_DECODED_BYTES);
    assert_eq!(decode_budget(Some(knee)), MAX_DECODED_BYTES);
    assert_eq!(
        decode_budget(Some(knee + 1)),
        (knee + 1) * MAX_DECODED_BYTES_PER_INPUT_BYTE
    );
    assert_eq!(decode_budget(Some(usize::MAX)), usize::MAX);
    // The limit a refusal names changes where the budget does: at the knee the
    // input has not yet paid for more than the floor. The knee is written out, a
    // 512 MiB floor at 64 bytes an input byte being 8 MiB of input, so that a
    // changed default moves this side only.
    let limits = Limits::default();
    let at_knee = limits.decode_budget_limit(Some(8 << 20));
    assert_eq!(at_knee, DecodeBudgetLimit::MaxDecodedBytes);
    assert_eq!(at_knee.to_string(), "max_decoded_bytes");
    let past_knee = limits.decode_budget_limit(Some((8 << 20) + 1));
    assert_eq!(past_knee, DecodeBudgetLimit::MaxDecodedBytesPerInputByte);
    assert_eq!(
        past_knee.to_string(),
        "max_decoded_bytes_per_input_byte per input byte"
    );
}

#[cfg(target_pointer_width = "64")]
#[test]
fn budget_check_byte_bound_grows_with_the_input() {
    // 9FQR: 209,292,027 bytes of BinaryCIF, 4,527,463 atoms, 867,481,472 bytes once
    // every column is decoded. A fixed 512 MiB refused it.
    let len = 209_292_027;
    let budget = len * MAX_DECODED_BYTES_PER_INPUT_BYTE;
    assert_eq!(budget_check(4_527_463, Some(len), 191), Ok(()));
    assert_eq!(budget_check(budget / 8, Some(len), 8), Ok(()));
    assert_eq!(
        budget_check(budget / 8 + 1, Some(len), 8),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: budget / 8 + 1,
            projected_bytes: budget + 8,
            budget_bytes: budget,
            limit: DecodeBudgetLimit::MaxDecodedBytesPerInputByte,
        })
    );
    // Without the input length the same rows get only the floor.
    assert!(budget_check(4_527_463, None, 191).is_err());
}

#[test]
fn max_assembly_atoms_is_the_documented_two_to_the_26() {
    // The CHANGELOG and the constant's docs state 2^26; a change to either is caught here.
    assert_eq!(MAX_ASSEMBLY_ATOMS, 1 << 26);
}

#[test]
fn the_default_atom_limit_is_the_constant() {
    // 1100 atoms under 2^16 operator sequences is past MAX_ASSEMBLY_ATOMS (2^26).
    let n = 1100;
    let ones: Vec<&str> = vec!["1"; n];
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: n,
        columns: vec![
            scol("id", &ones),
            scol("type_symbol", &vec!["C"; n]),
            scol("label_atom_id", &vec!["CA"; n]),
            scol("label_alt_id", &vec![""; n]),
            scol("label_comp_id", &vec!["ALA"; n]),
            scol("label_asym_id", &vec!["A"; n]),
            scol("label_entity_id", &ones),
            scol("label_seq_id", &ones),
            scol("auth_asym_id", &vec!["A"; n]),
            fcol("Cartn_x", &vec![0.0; n]),
            fcol("Cartn_y", &vec![0.0; n]),
            fcol("Cartn_z", &vec![0.0; n]),
        ],
    };
    let expr = "(1,2)".repeat(16);
    let bytes = assembly_file(atom_site, &expr, "A");
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    // The length, so that a failure prints a number and not 72 million atoms.
    assert_eq!(
        only_assembly(block, "1").map(|a| a.len()),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            MAX_ASSEMBLY_ATOMS + 1,
            MAX_ASSEMBLY_ATOMS,
            "max_assembly_atoms",
        )))
    );
}

#[test]
fn from_bytes_wraps_a_msgpack_error() {
    // 0xc1 is the one byte MessagePack never uses.
    assert!(matches!(
        File::from_bytes(&[0xc1]),
        Err(BinarycifError::Msgpack(MsgpackError::Unsupported(0xc1)))
    ));
}

#[test]
fn undecodable_column_wraps_a_decode_error() {
    let step = [mp_fixmap(1), mp_str("kind"), mp_str("Bogus")].concat();
    let data = [
        mp_fixmap(2),
        mp_str("encoding"),
        [mp_fixarray(1), step].concat(),
        mp_str("data"),
        mp_bin(&[]),
    ]
    .concat();
    let bytes = one_block_file(&[category("_t", 0, &[column_no_mask("x", data)])]);
    let file = File::from_bytes(&bytes).unwrap();
    let cat = file
        .first_data_block()
        .unwrap()
        .category_by_name("_t")
        .unwrap();
    assert_eq!(
        cat.column(0).unwrap().decode().err(),
        Some(BinarycifError::Codec(CodecError::UnknownCodecKind))
    );
}

#[test]
fn category_index_out_of_range() {
    let bytes = one_block_file(&[category("_t", 0, &[])]);
    let file = File::from_bytes(&bytes).unwrap();
    let block = file.first_data_block().unwrap();
    assert!(block.category(0).is_ok());
    assert_eq!(
        block.category(1).err(),
        Some(BinarycifError::CategoryIndexOutOfRange)
    );
}

// ───────────────────────── caller-set limits ─────────────────────────

#[test]
fn the_default_limits_are_the_constants() {
    let default = Limits {
        max_decoded_bytes: MAX_DECODED_BYTES,
        max_decoded_bytes_per_input_byte: MAX_DECODED_BYTES_PER_INPUT_BYTE,
        max_rows_per_input_byte: MAX_ROWS_PER_INPUT_BYTE,
        max_models: MAX_MODELS,
        max_assembly_atoms: MAX_ASSEMBLY_ATOMS,
        max_oper_sequences: foldparse_model::MAX_OPER_SEQUENCES,
    };
    assert_eq!(Limits::default(), default);
    let bytes = one_block_file(&[category("_t", 0, &[])]);
    assert_eq!(File::from_bytes(&bytes).unwrap().limits(), &default);
    let root = foldparse_msgpack::decode(&bytes).unwrap();
    assert_eq!(File::from_value(root).limits(), &default);
}

#[test]
fn every_view_carries_the_files_limits() {
    let limits = Limits {
        max_models: 7,
        ..Limits::default()
    };
    let bytes = one_block_file(&[category("_t", 0, &[])]);
    let file = File::from_bytes(&bytes).unwrap().with_limits(limits);
    assert_eq!(file.limits(), &limits);
    let block = file.first_data_block().unwrap();
    assert_eq!(block.limits(), &limits);
    assert_eq!(file.data_block(0).unwrap().limits(), &limits);
    assert_eq!(file.data_blocks().next().unwrap().limits(), &limits);
    assert_eq!(block.category(0).unwrap().limits(), &limits);
    assert_eq!(block.category_by_name("_t").unwrap().limits(), &limits);
    assert_eq!(block.categories().next().unwrap().limits(), &limits);
}

/// The three decodes of a column, as the lengths they return.
type ColumnReads = (
    crate::Result<usize>,
    crate::Result<usize>,
    crate::Result<usize>,
);

/// `decode`, `decode_mask` and `decode_cells` of `col`.
fn column_reads(col: crate::Column<'_>) -> ColumnReads {
    (
        col.decode().map(|data| data.len()),
        col.decode_mask().map(|mask| mask.len()),
        col.decode_cells().map(|cells| cells.len()),
    )
}

/// A file of one category `_t`: ten rows, one masked `i32` column `x`.
fn ten_row_column() -> Vec<u8> {
    let values: Vec<i32> = (0..10).collect();
    let x = column("x", encoded_i32(&values), encoded_u8_mask(&[0; 10]));
    one_block_file(&[category("_t", 10, &[x])])
}

#[test]
fn a_column_decodes_under_the_files_limits() {
    let bytes = ten_row_column();
    let read = |limits: Limits| {
        let file = File::from_bytes(&bytes).unwrap().with_limits(limits);
        let cat = file.first_data_block().unwrap().category(0).unwrap();
        column_reads(cat.column_by_name("x").unwrap())
    };
    assert_eq!(read(Limits::default()), (Ok(10), Ok(10), Ok(10)));
    // Ten rows are charged 250 bytes as cells, 80 as data and 10 as a mask: each is
    // read at its charge and refused one byte under it.
    let over = |charge, floor| over_floor(10, charge, floor);
    assert_eq!(read(floor_of(250)), (Ok(10), Ok(10), Ok(10)));
    assert_eq!(read(floor_of(249)), (Ok(10), Ok(10), over(250, 249)));
    assert_eq!(read(floor_of(80)), (Ok(10), Ok(10), over(250, 80)));
    assert_eq!(read(floor_of(79)), (over(80, 79), Ok(10), over(250, 79)));
    assert_eq!(read(floor_of(10)), (over(80, 10), Ok(10), over(250, 10)));
    assert_eq!(read(floor_of(9)), (over(80, 9), over(10, 9), over(250, 9)));
    // The rows a byte of input may declare.
    let none = Limits {
        max_rows_per_input_byte: 0,
        ..Limits::default()
    };
    let refused = || {
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: 10,
            input_len: bytes.len(),
            max_per_byte: 0,
        })
    };
    assert_eq!(read(none), (refused(), refused(), refused()));
}

#[test]
fn a_column_with_no_mask_is_charged_for_the_mask_it_returns() {
    // The all-present mask of a column that carries none is sized by `rowCount` alone:
    // no codec stands between the count and the allocation.
    let values: Vec<i32> = (0..10).collect();
    let x = column_no_mask("x", encoded_i32(&values));
    let bytes = one_block_file(&[category("_t", 10, &[x])]);
    let read = |limits: Limits| {
        let file = File::from_bytes(&bytes).unwrap().with_limits(limits);
        let cat = file.first_data_block().unwrap().category(0).unwrap();
        column_reads(cat.column_by_name("x").unwrap())
    };
    let over = |charge, floor| over_floor(10, charge, floor);
    assert_eq!(read(floor_of(250)), (Ok(10), Ok(10), Ok(10)));
    assert_eq!(read(floor_of(10)), (over(80, 10), Ok(10), over(250, 10)));
    assert_eq!(read(floor_of(9)), (over(80, 9), over(10, 9), over(250, 9)));
}

#[test]
fn a_mask_for_a_column_with_none_is_made_at_the_row_cap_and_not_past_it() {
    // A value tree has no input length, so only the row cap stands before the mask
    // of a column that carries none: at the cap, 2^26 rows (DESIGN.md, Input
    // limits), 64 MiB of presence codes.
    let mask_len = |rows: usize| {
        let x = column_no_mask("x", encoded_i32(&[]));
        let row_count = mp_u32(u32::try_from(rows).unwrap());
        let bytes = one_block_file(&[category_raw_rc("_t", row_count, &[x])]);
        let file = File::from_value(foldparse_msgpack::decode(&bytes).unwrap());
        let cat = file.first_data_block().unwrap().category(0).unwrap();
        let mask = cat.column_by_name("x").unwrap().decode_mask();
        mask.map(|m| m.len())
    };
    let cap = 1usize << 26;
    assert_eq!(mask_len(cap), Ok(cap));
    assert_eq!(
        mask_len(cap + 1),
        Err(BinarycifError::RowCountTooLarge { row_count: cap + 1 })
    );
}

#[test]
fn a_column_carries_the_limits_however_it_is_reached() {
    let bytes = ten_row_column();
    let file = File::from_bytes(&bytes).unwrap().with_limits(floor_of(9));
    let cat = file.first_data_block().unwrap().category(0).unwrap();
    for col in [
        cat.column(0).unwrap(),
        cat.column_by_name("x").unwrap(),
        cat.columns().next().unwrap(),
    ] {
        assert_eq!(
            column_reads(col),
            (
                over_floor(10, 80, 9),
                over_floor(10, 10, 9),
                over_floor(10, 250, 9)
            )
        );
    }
}

#[test]
fn a_column_of_a_value_tree_has_no_input_length_to_be_checked_against() {
    // `File::from_value` knows no input length: the rows-per-byte limit does not
    // apply, the byte floor does.
    let bytes = ten_row_column();
    let read = |limits: Limits| {
        let file = File::from_value(foldparse_msgpack::decode(&bytes).unwrap()).with_limits(limits);
        let cat = file.first_data_block().unwrap().category(0).unwrap();
        column_reads(cat.column_by_name("x").unwrap())
    };
    let none = Limits {
        max_rows_per_input_byte: 0,
        ..Limits::default()
    };
    assert_eq!(read(none), (Ok(10), Ok(10), Ok(10)));
    let floor = Limits {
        max_decoded_bytes: 79,
        ..none
    };
    assert_eq!(
        read(floor),
        (over_floor(10, 80, 79), Ok(10), over_floor(10, 250, 79))
    );
}

#[test]
fn a_tiny_file_cannot_decode_a_column_of_two_to_the_26_rows() {
    // One RunLength pair spells 2^26 values in a file of some 150 bytes: 256 MiB as
    // data, 1 GiB more as cells. No input this small holds so many rows.
    let rows: u32 = 1 << 26;
    let data = run_length_i32(&[7, 1 << 26], rows);
    let bytes = one_block_file(&[category_raw_rc(
        "_t",
        mp_u32(rows),
        &[column_no_mask("x", data)],
    )]);
    assert!(bytes.len() < 200);
    let file = File::from_bytes(&bytes).unwrap();
    let cat = file.first_data_block().unwrap().category(0).unwrap();
    let refused = || {
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: 1 << 26,
            input_len: bytes.len(),
            max_per_byte: MAX_ROWS_PER_INPUT_BYTE,
        })
    };
    assert_eq!(
        column_reads(cat.column_by_name("x").unwrap()),
        (refused(), refused(), refused())
    );
}

#[test]
fn budget_check_reads_the_limits_in_force() {
    let default = Limits::default();
    // Rows per input byte: one row over the default passes at 65 a byte.
    let len = 100;
    let over = len * MAX_ROWS_PER_INPUT_BYTE + 1;
    assert!(default.budget_check(over, Some(len), 1).is_err());
    let raised = Limits {
        max_rows_per_input_byte: MAX_ROWS_PER_INPUT_BYTE + 1,
        ..default
    };
    assert_eq!(raised.budget_check(over, Some(len), 1), Ok(()));
    let lowered = Limits {
        max_rows_per_input_byte: 1,
        ..default
    };
    assert_eq!(lowered.budget_check(len, Some(len), 1), Ok(()));
    assert_eq!(
        lowered.budget_check(len + 1, Some(len), 1),
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: len + 1,
            input_len: len,
            max_per_byte: 1,
        })
    );
    // The floor: one byte over the default passes once it is raised by one.
    assert!(
        default
            .budget_check(MAX_DECODED_BYTES + 1, None, 1)
            .is_err()
    );
    let raised = Limits {
        max_decoded_bytes: MAX_DECODED_BYTES + 1,
        ..default
    };
    assert_eq!(raised.budget_check(MAX_DECODED_BYTES + 1, None, 1), Ok(()));
    let lowered = Limits {
        max_decoded_bytes: 600,
        ..default
    };
    assert_eq!(lowered.decode_budget(None), 600);
    assert_eq!(lowered.budget_check(600, None, 1), Ok(()));
    assert_eq!(
        lowered.budget_check(601, None, 1),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: 601,
            projected_bytes: 601,
            budget_bytes: 600,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    );
    // Bytes per input byte: 16 MiB of input buys 1 GiB at the default, and one 8-byte
    // row more at 65 a byte.
    let len = 16 << 20;
    let budget = len * MAX_DECODED_BYTES_PER_INPUT_BYTE;
    assert_eq!(default.decode_budget(Some(len)), budget);
    let rows = budget / 8 + 1;
    assert_eq!(
        default.budget_check(rows, Some(len), 8),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: rows,
            projected_bytes: budget + 8,
            budget_bytes: budget,
            limit: DecodeBudgetLimit::MaxDecodedBytesPerInputByte,
        })
    );
    let raised = Limits {
        max_decoded_bytes_per_input_byte: MAX_DECODED_BYTES_PER_INPUT_BYTE + 1,
        ..default
    };
    assert_eq!(raised.budget_check(rows, Some(len), 8), Ok(()));
    let lowered = Limits {
        max_decoded_bytes: 100,
        max_decoded_bytes_per_input_byte: 2,
        ..default
    };
    assert_eq!(lowered.decode_budget(Some(1000)), 2000);
    assert_eq!(lowered.decode_budget(Some(10)), 100);
    assert_eq!(
        lowered.budget_check(2001, Some(1000), 1),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: 2001,
            projected_bytes: 2001,
            budget_bytes: 2000,
            limit: DecodeBudgetLimit::MaxDecodedBytesPerInputByte,
        })
    );
    // The free functions are the default limits.
    assert_eq!(decode_budget(Some(len)), default.decode_budget(Some(len)));
    assert_eq!(
        budget_check(over, Some(100), 1),
        default.budget_check(over, Some(100), 1)
    );
}

/// A `_atom_site` of about a kilobyte declaring `rows` rows: each mandatory item and
/// coordinate is one RunLength pair.
fn run_length_atom_site(rows: u32) -> Vec<u8> {
    let run = i32::try_from(rows).unwrap();
    let columns: Vec<Vec<u8>> = MANDATORY
        .iter()
        .copied()
        .chain(["Cartn_x", "Cartn_y", "Cartn_z"])
        .map(|name| column_no_mask(name, run_length_i32(&[1, run], rows)))
        .collect();
    one_block_file(&[category_wide("_atom_site", rows, &columns)])
}

/// `atom_array` of `bytes` under `limits`.
fn build_atom_array_with(bytes: &[u8], limits: Limits) -> crate::Result<AtomArray> {
    let file = File::from_bytes(bytes).unwrap().with_limits(limits);
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    atom_array(atoms)
}

#[test]
fn atom_array_reads_under_raised_limits_what_the_default_refuses() {
    // 200,000 rows in about a kilobyte: over 64 rows a byte, and 18 MB as an array.
    let rows = 200_000;
    let bytes = run_length_atom_site(u32::try_from(rows).unwrap());
    let len = bytes.len();
    assert!(len * MAX_ROWS_PER_INPUT_BYTE < rows, "{len} bytes");
    assert_eq!(
        build_atom_array(&bytes),
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: rows,
            input_len: len,
            max_per_byte: MAX_ROWS_PER_INPUT_BYTE,
        })
    );
    let dense = Limits {
        max_rows_per_input_byte: rows / len + 1,
        ..Limits::default()
    };
    let atoms = build_atom_array_with(&bytes, dense).unwrap();
    assert_eq!(atoms.len(), rows);
    assert_eq!(atoms.coord_x()[rows - 1].to_bits(), 1.0_f64.to_bits());

    // The decode budget, with its floor lowered to 1 MiB so that this file meets it.
    let projected = rows * 90;
    let floor = Limits {
        max_decoded_bytes: 1 << 20,
        ..dense
    };
    assert_eq!(
        build_atom_array_with(&bytes, floor)
            .unwrap_err()
            .to_string(),
        alloc::format!(
            "rowCount 200000 would allocate ~{projected} bytes, over the 1048576-byte decode \
             budget (max_decoded_bytes)"
        )
    );
    let floor_raised = Limits {
        max_decoded_bytes: projected,
        ..floor
    };
    assert_eq!(
        build_atom_array_with(&bytes, floor_raised).unwrap().len(),
        rows
    );
    // The same 1 MiB floor, and the bytes per input byte that just cover the array.
    let per_byte = projected / len + 1;
    let ratio_raised = Limits {
        max_decoded_bytes_per_input_byte: per_byte,
        ..floor
    };
    assert_eq!(
        build_atom_array_with(&bytes, ratio_raised).unwrap().len(),
        rows
    );
    let ratio_short = Limits {
        max_decoded_bytes_per_input_byte: per_byte - 1,
        ..floor
    };
    assert_eq!(
        build_atom_array_with(&bytes, ratio_short),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: rows,
            projected_bytes: projected,
            budget_bytes: len * (per_byte - 1),
            limit: DecodeBudgetLimit::MaxDecodedBytesPerInputByte,
        })
    );
}

#[test]
fn a_lowered_rows_per_byte_limit_refuses_what_the_default_reads() {
    let bytes = atom_site_owned(4, Vec::new());
    assert_eq!(build_atom_array(&bytes).unwrap().len(), 4);
    let none = Limits {
        max_rows_per_input_byte: 0,
        ..Limits::default()
    };
    assert_eq!(
        build_atom_array_with(&bytes, none).unwrap_err().to_string(),
        alloc::format!(
            "rowCount 4 in a {}-byte input is over max_rows_per_input_byte (0 rows per byte)",
            bytes.len()
        )
    );
    // The whole-file decode reads the same limits.
    let file = File::from_bytes(&bytes).unwrap().with_limits(none);
    assert!(matches!(
        decode_to_owned(&file),
        Err(BinarycifError::RowsPerByteTooHigh {
            max_per_byte: 0,
            ..
        })
    ));
    assert!(matches!(
        file.reencode(),
        Err(BinarycifError::RowsPerByteTooHigh { .. })
    ));
}

/// `atom_array_models` of `bytes` under a `max_models` limit.
fn build_models_with(bytes: &[u8], max_models: usize) -> crate::Result<Vec<(i32, AtomArray)>> {
    let limits = Limits {
        max_models,
        ..Limits::default()
    };
    models_under(bytes, limits).map(|models| models.into_iter().map(parts).collect())
}

#[test]
fn the_model_limit_is_the_callers() {
    // One model over the default: refused, and read once the limit is raised by one.
    let count = i32::try_from(MAX_MODELS).unwrap();
    let nums: Vec<i32> = (1..=count + 1).collect();
    let over = atom_site_owned(nums.len(), vec![model_col(DataColumn::I32(nums), None)]);
    assert_eq!(
        build_models(&over),
        Err(BinarycifError::TooManyModels { max: MAX_MODELS })
    );
    assert_eq!(
        build_models_with(&over, MAX_MODELS + 1).unwrap().len(),
        MAX_MODELS + 1
    );
    // Lowered, it refuses what the default reads, in both model readers.
    let three = atom_site_owned(3, vec![model_col(DataColumn::I32(vec![1, 2, 3]), None)]);
    assert_eq!(build_models(&three).unwrap().len(), 3);
    assert_eq!(build_models_with(&three, 3).unwrap().len(), 3);
    assert_eq!(
        build_models_with(&three, 2).unwrap_err().to_string(),
        "_atom_site reached 3 models, over max_models (2); not counted further"
    );
    let limits = Limits {
        max_models: 2,
        ..Limits::default()
    };
    let file = File::from_bytes(&three).unwrap().with_limits(limits);
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    assert_eq!(
        atom_array_model(atoms, ModelSelector::Only),
        Err(BinarycifError::TooManyModels { max: 2 })
    );
}

/// `assembly` "1" of `bytes` under `limits`.
fn assembly_with(bytes: &[u8], limits: Limits) -> crate::Result<AtomArray> {
    let file = File::from_bytes(bytes).unwrap().with_limits(limits);
    only_assembly(file.first_data_block().unwrap(), "1")
}

#[test]
fn the_assembly_atom_limit_is_the_callers() {
    // 2 operators x 2 atoms = 4 atoms.
    let bytes = assembly_fixture("(1,2)", "A,B");
    let atoms = |max_assembly_atoms| Limits {
        max_assembly_atoms,
        ..Limits::default()
    };
    assert_eq!(assembly_with(&bytes, atoms(4)).unwrap().len(), 4);
    assert_eq!(
        assembly_with(&bytes, atoms(3)).unwrap_err().to_string(),
        "model: assembly too large: at least 4, over max_assembly_atoms (3)"
    );
    // `assembly_from` reads under the same limit, and the refusal names the file's field.
    let file = File::from_bytes(&bytes).unwrap().with_limits(atoms(3));
    let block = file.first_data_block().unwrap();
    let asym = atom_array(block.category_by_name("_atom_site").unwrap()).unwrap();
    assert_eq!(
        crate::assembly_from(block, &asym, "1"),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            4,
            3,
            "max_assembly_atoms",
        )))
    );
}

/// A block of `_pdbx_struct_oper_list`, one identity operator per id in `ids`, and
/// `_pdbx_struct_assembly_gen`, `gens` rows of assembly 1 that each place chain A under
/// operator 1. It has no `_atom_site`: [`assembly_of_nothing`] reads it.
fn oper_and_gen_file(ids: &[&str], gens: usize) -> Vec<u8> {
    oper_and_gen_columns(
        scol("id", ids),
        vec![
            scol("assembly_id", &vec!["1"; gens]),
            scol("oper_expression", &vec!["(1)"; gens]),
            scol("asym_id_list", &vec!["A"; gens]),
        ],
    )
}

/// [`oper_and_gen_file`] from columns: one identity operator per row of the operator
/// `id` column, and `_pdbx_struct_assembly_gen` with the columns `gens`.
fn oper_and_gen_columns(id: OwnedColumn, gens: Vec<OwnedColumn>) -> Vec<u8> {
    let n = id.data.len();
    let (one, zero) = (vec![1.0; n], vec![0.0; n]);
    let oper_list = OwnedCategory {
        name: "_pdbx_struct_oper_list".to_string(),
        row_count: n,
        columns: vec![
            id,
            fcol("matrix[1][1]", &one),
            fcol("matrix[1][2]", &zero),
            fcol("matrix[1][3]", &zero),
            fcol("matrix[2][1]", &zero),
            fcol("matrix[2][2]", &one),
            fcol("matrix[2][3]", &zero),
            fcol("matrix[3][1]", &zero),
            fcol("matrix[3][2]", &zero),
            fcol("matrix[3][3]", &one),
            fcol("vector[1]", &zero),
            fcol("vector[2]", &zero),
            fcol("vector[3]", &zero),
        ],
    };
    let ag = OwnedCategory {
        name: "_pdbx_struct_assembly_gen".to_string(),
        row_count: gens.first().map_or(0, |column| column.data.len()),
        columns: gens,
    };
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![oper_list, ag],
        }],
    };
    serialize(&file).unwrap()
}

/// Assembly "1" of `bytes` over an empty asymmetric unit, under `limits`: only the
/// operator and generator categories are read.
fn assembly_of_nothing(bytes: &[u8], limits: Limits) -> crate::Result<AtomArray> {
    let file = File::from_bytes(bytes).unwrap().with_limits(limits);
    crate::assembly_from(file.first_data_block().unwrap(), &AtomArray::default(), "1")
}

#[test]
fn the_assembly_categories_read_under_the_files_limits() {
    let floor = |max_decoded_bytes| Limits {
        max_decoded_bytes,
        max_decoded_bytes_per_input_byte: 0,
        ..Limits::default()
    };
    let over = |row_count, projected_bytes, budget_bytes| {
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count,
            projected_bytes,
            budget_bytes,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    };
    // One operator row projects 120 bytes and two generator rows 144: each category
    // is refused under the floor the other passes.
    let bytes = oper_and_gen_file(&["1"], 2);
    assert_eq!(assembly_of_nothing(&bytes, floor(144)).unwrap().len(), 0);
    assert_eq!(assembly_of_nothing(&bytes, floor(143)), over(2, 144, 143));
    assert_eq!(assembly_of_nothing(&bytes, floor(119)), over(1, 120, 119));
    // Rows per input byte: the operator category is read first.
    let no_rows = Limits {
        max_rows_per_input_byte: 0,
        ..Limits::default()
    };
    assert_eq!(
        assembly_of_nothing(&bytes, no_rows),
        Err(BinarycifError::RowsPerByteTooHigh {
            row_count: 1,
            input_len: bytes.len(),
            max_per_byte: 0,
        })
    );
    // The strings copied out of a column: an operator id of 200 bytes costs them and
    // a `String`, over a floor its row's 120 bytes pass. Once it fits, the id is read
    // and the generator's operator 1 is not among them.
    let id = "x".repeat(200);
    let bytes = oper_and_gen_file(&[&id], 1);
    let copied = id.len() + size_of::<String>();
    assert_eq!(
        assembly_of_nothing(&bytes, floor(copied - 1)),
        over(1, copied, copied - 1)
    );
    assert_eq!(
        assembly_of_nothing(&bytes, floor(copied)),
        Err(BinarycifError::OperNotFound)
    );
}

#[test]
fn the_assembly_atom_limit_can_pass_the_default() {
    // 1100 atoms under 2^16 operator sequences: 72,089,600 atoms, past the default 2^26.
    // Reading them would take 7 GB, so the raised limit is set one atom short and the
    // refusal shows it in force.
    let n = 1100;
    let ones: Vec<&str> = vec!["1"; n];
    let atom_site = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: n,
        columns: vec![
            scol("id", &ones),
            scol("type_symbol", &vec!["C"; n]),
            scol("label_atom_id", &vec!["CA"; n]),
            scol("label_alt_id", &vec![""; n]),
            scol("label_comp_id", &vec!["ALA"; n]),
            scol("label_asym_id", &vec!["A"; n]),
            scol("label_entity_id", &ones),
            scol("label_seq_id", &ones),
            scol("auth_asym_id", &vec!["A"; n]),
            fcol("Cartn_x", &vec![0.0; n]),
            fcol("Cartn_y", &vec![0.0; n]),
            fcol("Cartn_z", &vec![0.0; n]),
        ],
    };
    let bytes = assembly_file(atom_site, &"(1,2)".repeat(16), "A");
    let total = n << 16;
    assert!(total > MAX_ASSEMBLY_ATOMS);
    let raised = Limits {
        max_assembly_atoms: total - 1,
        ..Limits::default()
    };
    // The length, so that a failure prints a number and not 72 million atoms.
    assert_eq!(
        assembly_with(&bytes, raised).map(|a| a.len()),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            total,
            total - 1,
            "max_assembly_atoms",
        )))
    );
}

#[test]
fn the_operator_sequence_limit_is_the_callers() {
    let sequences = |max_oper_sequences| Limits {
        max_oper_sequences,
        ..Limits::default()
    };
    let default = foldparse_model::MAX_OPER_SEQUENCES;
    // Two groups of 1025 ids: 1,050,625 sequences, past the default. No chain is "Z",
    // so nothing is expanded once they are counted.
    let group = alloc::format!("({})", vec!["1"; 1025].join(","));
    let product = assembly_fixture(&alloc::format!("{group}{group}"), "Z");
    assert_eq!(
        assembly_with(&product, Limits::default()),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            default + 1,
            default,
            "max_oper_sequences",
        )))
    );
    assert_eq!(
        assembly_with(&product, sequences(1025 * 1025))
            .unwrap()
            .len(),
        0
    );
    // The ids two generations hold together: 1,200,000, refused at the default. With
    // the limit raised they are looked up, and the first absent operator is the error.
    let one_atom = OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: 1,
        columns: vec![
            scol("id", &["1"]),
            scol("type_symbol", &["C"]),
            scol("label_atom_id", &["CA"]),
            scol("label_alt_id", &[""]),
            scol("label_comp_id", &["ALA"]),
            scol("label_asym_id", &["A"]),
            scol("label_entity_id", &["1"]),
            scol("label_seq_id", &["1"]),
            scol("auth_asym_id", &["A"]),
            fcol("Cartn_x", &[0.0]),
            fcol("Cartn_y", &[0.0]),
            fcol("Cartn_z", &[0.0]),
        ],
    };
    let held = assembly_file_gens(one_atom, &[("(1-600000)", "A"), ("(1-600000)", "A")]);
    assert_eq!(
        assembly_with(&held, Limits::default()),
        Err(BinarycifError::Model(ModelError::assembly_too_large(
            default + 1,
            default,
            "max_oper_sequences",
        )))
    );
    assert_eq!(
        assembly_with(&held, sequences(1_200_000)),
        Err(BinarycifError::OperNotFound)
    );
    // Lowered, it refuses what the default reads.
    let two = assembly_fixture("(1,2)", "A");
    assert_eq!(assembly_with(&two, sequences(2)).unwrap().len(), 2);
    assert_eq!(
        assembly_with(&two, sequences(1)).unwrap_err().to_string(),
        "model: assembly too large: at least 2, over max_oper_sequences (1)"
    );
}

// ─────────────── what a small file can make the readers copy ───────────────

/// Limits whose decode budget is `max_decoded_bytes` whatever the input's length.
fn floor_of(max_decoded_bytes: usize) -> Limits {
    Limits {
        max_decoded_bytes,
        max_decoded_bytes_per_input_byte: 0,
        ..Limits::default()
    }
}

/// The refusal of `projected_bytes` under [`floor_of`]`(budget_bytes)`.
fn over_floor<T>(
    row_count: usize,
    projected_bytes: usize,
    budget_bytes: usize,
) -> crate::Result<T> {
    Err(BinarycifError::DecodedSizeTooLarge {
        row_count,
        projected_bytes,
        budget_bytes,
        limit: DecodeBudgetLimit::MaxDecodedBytes,
    })
}

/// An unmasked column of `data`.
fn dcol(name: &str, data: DataColumn) -> OwnedColumn {
    OwnedColumn {
        name: name.to_string(),
        data,
        mask: None,
    }
}

/// A string column whose row `i` holds `entries[rows[i]]`, built without a `String`
/// per row: a long entry is held once however many rows name it.
fn dict_col(name: &str, entries: &[&str], rows: &[usize]) -> OwnedColumn {
    let column = StringColumn::from_str_iter(rows.iter().map(|&k| entries[k])).unwrap();
    dcol(name, DataColumn::Strings(column))
}

/// A `_atom_site` of `n` rows: `columns`, then the mandatory items they do not name
/// as "1", then coordinates at the origin.
fn atom_site_around(n: usize, mut columns: Vec<OwnedColumn>) -> OwnedCategory {
    let given: Vec<String> = columns.iter().map(|c| c.name.clone()).collect();
    let rest = MANDATORY.iter().filter(|m| !given.iter().any(|g| g == *m));
    columns.extend(rest.map(|m| scol(m, &vec!["1"; n])));
    columns.extend(["Cartn_x", "Cartn_y", "Cartn_z"].map(|c| fcol(c, &vec![0.0; n])));
    OwnedCategory {
        name: "_atom_site".to_string(),
        row_count: n,
        columns,
    }
}

/// The file of one data block holding `categories`.
fn file_of(categories: Vec<OwnedCategory>) -> Vec<u8> {
    let file = OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories,
        }],
    };
    serialize(&file).unwrap()
}

/// `atom_array_models` of `bytes` under `limits`.
fn build_models_under(bytes: &[u8], limits: Limits) -> crate::Result<Vec<(i32, AtomArray)>> {
    models_under(bytes, limits).map(|models| models.into_iter().map(parts).collect())
}

/// Assembly `id` of `bytes` over an empty asymmetric unit, at the default limits.
fn assembly_id_of_nothing(bytes: &[u8], id: &str) -> crate::Result<AtomArray> {
    let file = File::from_bytes(bytes).unwrap();
    crate::assembly_from(file.first_data_block().unwrap(), &AtomArray::default(), id)
}

#[test]
fn assembly_rows_of_another_assembly_are_not_copied() {
    // One row of assembly 1 and a hundred of assembly 2 that share a 1000-byte
    // `asym_id_list`. Reading assembly 1 costs its own row and the 72 bytes every row
    // is charged before a column is decoded; a copy of each list would be 100,000.
    let n = 101;
    let list = "A,".repeat(500);
    let mut which = vec![1usize; n];
    which[0] = 0;
    let bytes = oper_and_gen_columns(
        scol("id", &["1"]),
        vec![
            dict_col("assembly_id", &["1", "2"], &which),
            scol("oper_expression", &vec!["(1)"; n]),
            dict_col("asym_id_list", &["A", &list], &which),
        ],
    );
    let rows = n * 72;
    assert_eq!(
        assembly_of_nothing(&bytes, floor_of(rows)).unwrap().len(),
        0
    );
    assert_eq!(
        assembly_of_nothing(&bytes, floor_of(rows - 1)),
        over_floor(n, rows, rows - 1)
    );
    // Asked for, assembly 2's rows are charged: the first is its expression, its list
    // and a `String` for the expression and each of the 500 ids.
    let row = 3 + 1000 + 501 * size_of::<String>();
    let file = File::from_bytes(&bytes)
        .unwrap()
        .with_limits(floor_of(rows));
    assert_eq!(
        crate::assembly_from(file.first_data_block().unwrap(), &AtomArray::default(), "2"),
        over_floor(n, row, rows)
    );
}

#[test]
fn the_requested_assembly_rows_are_charged_before_they_are_split() {
    let gens = |lists: &[&str]| {
        oper_and_gen_columns(
            scol("id", &["1"]),
            vec![
                scol("assembly_id", &vec!["1"; lists.len()]),
                scol("oper_expression", &vec!["(1)"; lists.len()]),
                scol("asym_id_list", lists),
            ],
        )
    };
    // A row costs its expression (3 bytes), its list, and a `String` for the
    // expression and for each id split from the list: here 1000 ids in 2000 bytes.
    let one = gens(&[&"A,".repeat(1000)]);
    let cost = 3 + 2000 + 1001 * size_of::<String>();
    assert_eq!(
        assembly_of_nothing(&one, floor_of(cost - 1)),
        over_floor(1, cost, cost - 1)
    );
    assert_eq!(assembly_of_nothing(&one, floor_of(cost)).unwrap().len(), 0);
    // The rows are charged together: two of 500 ids each.
    let half = "A,".repeat(500);
    let two = gens(&[&half, &half]);
    let cost = 2 * (3 + 1000 + 501 * size_of::<String>());
    assert_eq!(
        assembly_of_nothing(&two, floor_of(cost - 1)),
        over_floor(2, cost, cost - 1)
    );
    assert_eq!(assembly_of_nothing(&two, floor_of(cost)).unwrap().len(), 0);
}

#[test]
fn assembly_gen_columns_are_read_as_text_whatever_their_type() {
    // `assembly_id` and `oper_expression` as numbers. Operator 1 exists and 7 does not.
    let gens = |ids: DataColumn| {
        oper_and_gen_columns(
            scol("id", &["1"]),
            vec![
                dcol("assembly_id", ids),
                dcol("oper_expression", DataColumn::I32(vec![1, 7])),
                scol("asym_id_list", &["A", "A"]),
            ],
        )
    };
    let read = |ids: DataColumn| assembly_id_of_nothing(&gens(ids), "1").map(|out| out.len());
    assert_eq!(read(DataColumn::I32(vec![1, 2])), Ok(0));
    assert_eq!(
        read(DataColumn::F64(vec![2.5, 1.0])),
        Err(BinarycifError::OperNotFound)
    );
    assert_eq!(
        read(DataColumn::U8(vec![2, 3])),
        Err(BinarycifError::AssemblyNotFound)
    );
    assert_eq!(
        assembly_id_of_nothing(&gens(DataColumn::F64(vec![2.5, 1.0])), "2.5").map(|out| out.len()),
        Ok(0)
    );
    // With no `assembly_id` column no row is of assembly 1.
    let unnamed = oper_and_gen_columns(
        scol("id", &["1"]),
        vec![
            scol("oper_expression", &["(1)"]),
            scol("asym_id_list", &["A"]),
        ],
    );
    assert_eq!(
        assembly_id_of_nothing(&unnamed, "1"),
        Err(BinarycifError::AssemblyNotFound)
    );
}

#[test]
fn an_operator_id_printed_from_a_float_is_charged() {
    // 1e300 prints to 301 digits: `Display` writes no exponent. Once the id fits it is
    // read, and the generator's operator 1 is not it.
    let bytes = oper_and_gen_columns(
        dcol("id", DataColumn::F64(vec![1e300])),
        vec![
            scol("assembly_id", &["1"]),
            scol("oper_expression", &["(1)"]),
            scol("asym_id_list", &["A"]),
        ],
    );
    let cost = 301 + size_of::<String>();
    assert_eq!(
        assembly_of_nothing(&bytes, floor_of(cost - 1)),
        over_floor(1, cost, cost - 1)
    );
    assert_eq!(
        assembly_of_nothing(&bytes, floor_of(cost)),
        Err(BinarycifError::OperNotFound)
    );
}

#[test]
fn the_chain_ids_an_assembly_makes_are_charged() {
    // One atom whose chain id is 1000 bytes, under two operators: each copy makes the
    // chain id with "-N" (1002 bytes) and the author id "1-N" (3).
    let chain = "C".repeat(1000);
    let site = || atom_site_around(1, vec![scol("label_asym_id", &[&chain])]);
    let bytes = assembly_file(site(), "(1,2)", &chain);
    let made = 2 * (1002 + 3);
    assert_eq!(
        assembly_with(&bytes, floor_of(made - 1)),
        over_floor(1, made, made - 1)
    );
    let out = assembly_with(&bytes, floor_of(made)).unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!(out.chain_id().get(1).map(str::len), Some(1002));
    assert_eq!(out.auth_asym_id().get(1), Some("1-2"));
    // A chain the generation does not list is not copied, and not charged.
    let unlisted = assembly_file(site(), "(1,2)", "Z");
    assert_eq!(
        assembly_with(&unlisted, floor_of(made - 1)).unwrap().len(),
        0
    );

    // A larger file may make more: eight copies, under a budget per input byte.
    let eight = assembly_file(site(), &"(1,2)".repeat(3), &chain);
    let made = 8 * (1002 + 3);
    let per_byte = |max_decoded_bytes_per_input_byte| Limits {
        max_decoded_bytes: 1100,
        max_decoded_bytes_per_input_byte,
        ..Limits::default()
    };
    assert!(eight.len() > 1100 && eight.len() < made && made <= eight.len() * 8);
    assert_eq!(
        assembly_with(&eight, per_byte(1)).unwrap_err().to_string(),
        alloc::format!(
            "rowCount 1 would allocate ~{made} bytes, over the {}-byte decode budget \
             (max_decoded_bytes_per_input_byte per input byte)",
            eight.len()
        )
    );
    assert_eq!(assembly_with(&eight, per_byte(8)).unwrap().len(), 8);
}

#[test]
fn a_chain_id_is_charged_for_each_dictionary_entry_that_holds_it() {
    use foldparse_model::{AtomArrayBuilder, Hierarchy};
    // Three atoms whose chain ids are three dictionary entries of the same 200 bytes:
    // each entry makes an id for each copy, so a copy costs three of 202 bytes and the
    // author id "1-N" (3), not one.
    let (n, chain) = (3usize, "C".repeat(200));
    let ones = || StringColumn::from_str_iter(core::iter::repeat_n("1", n)).unwrap();
    let asym = AtomArrayBuilder {
        n,
        chain_id: StringColumn::from_parts(
            chain.repeat(n),
            vec![0, 0, 200, 400, 600],
            vec![1, 2, 3],
        )
        .unwrap(),
        res_id: vec![1; n],
        res_id_present: vec![true; n],
        res_name: ones(),
        atom_name: ones(),
        element: ones(),
        hetero: vec![false; n],
        coord_x: vec![0.0; n],
        coord_y: vec![0.0; n],
        coord_z: vec![0.0; n],
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: ones(),
        auth_seq_id: ones(),
        atom_id: ones(),
        ins_code: ones(),
        alt_id: ones(),
        auth_asym_id: ones(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap();
    let bytes = oper_and_gen_columns(
        scol("id", &["1", "2"]),
        vec![
            scol("assembly_id", &["1"]),
            scol("oper_expression", &["(1,2)"]),
            scol("asym_id_list", &[&chain]),
        ],
    );
    let expand = |limits: Limits| {
        let file = File::from_bytes(&bytes).unwrap().with_limits(limits);
        crate::assembly_from(file.first_data_block().unwrap(), &asym, "1")
    };
    let made = 2 * (3 * 202 + 3);
    assert_eq!(expand(floor_of(made - 1)), over_floor(n, made, made - 1));
    let out = expand(floor_of(made)).unwrap();
    assert_eq!(out.len(), 6);
    assert_eq!(out.chain_id().get(5).map(str::len), Some(202));
}

#[test]
fn the_strings_a_model_split_copies_are_charged() {
    // One-atom models that share a 1000-byte chain id: each model copies it and its
    // seven one-byte strings.
    let chain = "C".repeat(1000);
    let models = |nums: &[i32]| {
        file_of(vec![atom_site_around(
            nums.len(),
            vec![
                scol("label_asym_id", &vec![chain.as_str(); nums.len()]),
                model_col(DataColumn::I32(nums.to_vec()), None),
            ],
        )])
    };
    let three = models(&[1, 2, 3]);
    let copied = 3 * 1007;
    assert_eq!(
        build_models_under(&three, floor_of(copied - 1)),
        over_floor(3, copied, copied - 1)
    );
    let out = build_models_under(&three, floor_of(copied)).unwrap();
    assert_eq!(out.len(), 3);
    assert_eq!(out[2].1.chain_id().get(0), Some(chain.as_str()));
    // Two rows of one model copy it once.
    let two = models(&[1, 1, 2]);
    let copied = 2 * 1007;
    assert_eq!(
        build_models_under(&two, floor_of(copied - 1)),
        over_floor(3, copied, copied - 1)
    );
    assert_eq!(build_models_under(&two, floor_of(copied)).unwrap().len(), 2);
    // A file of one model is the array as read, and one model of several is one copy:
    // neither is charged past the 90 bytes a row.
    let rows = 3 * 90;
    assert_eq!(
        build_models_under(&models(&[7, 7, 7]), floor_of(rows))
            .unwrap()
            .len(),
        1
    );
    let file = File::from_bytes(&three)
        .unwrap()
        .with_limits(floor_of(rows));
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    let second = atom_array_model(atoms, nth(2)).unwrap();
    assert_eq!((second.number, second.atoms.len()), (2, 1));

    // A larger file may copy more: ten models, under a budget per input byte.
    let ten = models(&(1..=10).collect::<Vec<i32>>());
    let copied = 10 * 1007;
    let per_byte = |max_decoded_bytes_per_input_byte| Limits {
        max_decoded_bytes: 900,
        max_decoded_bytes_per_input_byte,
        ..Limits::default()
    };
    assert!(ten.len() > 900 && ten.len() < copied && copied <= ten.len() * 8);
    assert_eq!(
        build_models_under(&ten, per_byte(1))
            .unwrap_err()
            .to_string(),
        alloc::format!(
            "rowCount 10 would allocate ~{copied} bytes, over the {}-byte decode budget \
             (max_decoded_bytes_per_input_byte per input byte)",
            ten.len()
        )
    );
    assert_eq!(build_models_under(&ten, per_byte(8)).unwrap().len(), 10);
}

#[test]
fn float_identity_columns_are_charged_as_they_print() {
    // `id` as f64: 1e300 on two rows prints once (301 digits), 2e300 once more.
    // `auth_seq_id` as f32: 1.5 either side of a masked row is one run, 3 bytes. The
    // columns are charged together, in the order they are read.
    let bytes = file_of(vec![atom_site_around(
        3,
        vec![
            dcol("id", DataColumn::F64(vec![1e300, 1e300, 2e300])),
            OwnedColumn {
                name: "auth_seq_id".to_string(),
                data: DataColumn::F32(vec![1.5, 1.5, 1.5]),
                mask: Some(vec![0, 1, 0]),
            },
        ],
    )]);
    let printed = 301 + 301 + 3;
    assert_eq!(
        build_atom_array_with(&bytes, floor_of(printed - 1)),
        over_floor(3, printed, printed - 1)
    );
    let atoms = build_atom_array_with(&bytes, floor_of(printed)).unwrap();
    assert_eq!(
        atoms.atom_id().iter().map(str::len).collect::<Vec<_>>(),
        [301, 301, 301]
    );
    assert_eq!(
        atoms.auth_seq_id().iter().collect::<Vec<_>>(),
        ["1.5", "", "1.5"]
    );
}

#[test]
fn a_megabyte_chain_id_on_5000_models_is_refused_at_the_default() {
    // 5000 one-atom models share one 1 MiB chain id: 5 GiB of copies from a file of
    // about a megabyte.
    let (len, n) = (1usize << 20, 5000usize);
    let bytes = file_of(vec![atom_site_around(
        n,
        vec![
            dcol("label_asym_id", DataColumn::Strings(one_long_entry(len, n))),
            model_col(DataColumn::I32((1..=5000).collect()), None),
        ],
    )]);
    assert!(bytes.len() < 2 * len);
    assert_eq!(
        build_models(&bytes),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: n,
            projected_bytes: n * (len + 7),
            budget_bytes: MAX_DECODED_BYTES,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    );
    // One of them is one copy.
    let file = File::from_bytes(&bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    for selector in [nth(4000), ModelSelector::Number(4000)] {
        let (num, model) = parts(atom_array_model(atoms, selector).unwrap());
        assert_eq!((num, model.len()), (4000, 1));
        assert_eq!(model.chain_id().get(0).map(str::len), Some(len));
    }
}

#[test]
fn a_megabyte_id_list_on_another_assemblys_rows_costs_nothing() {
    // 400 rows of assembly 2 share a 1 MiB `asym_id_list` of 524,288 ids: a `String`
    // for each id of each row is about 11 GB.
    let n = 401;
    let list = "A,".repeat(1 << 19);
    let mut which = vec![1usize; n];
    which[0] = 0;
    let bytes = oper_and_gen_columns(
        scol("id", &["1"]),
        vec![
            dict_col("assembly_id", &["1", "2"], &which),
            scol("oper_expression", &vec!["(1)"; n]),
            dict_col("asym_id_list", &["A", &list], &which),
        ],
    );
    assert!(bytes.len() < 2 * list.len());
    assert_eq!(assembly_id_of_nothing(&bytes, "1").unwrap().len(), 0);
    // Asked for, assembly 2 is refused at its 40th row, before a list is split.
    let row = 3 + list.len() + ((1 << 19) + 1) * size_of::<String>();
    assert_eq!(
        assembly_id_of_nothing(&bytes, "2"),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: n,
            projected_bytes: 40 * row,
            budget_bytes: MAX_DECODED_BYTES,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    );
}

#[test]
fn a_megabyte_chain_id_under_1024_operators_is_refused_at_the_default() {
    // One atom, 1024 copies: the atom limit passes it, and its chain ids are 1 GiB.
    // Each copy is charged the id and "-1024", and 6 bytes for the author id "1-1024".
    let chain = "C".repeat(1 << 20);
    let site = atom_site_around(1, vec![scol("label_asym_id", &[&chain])]);
    let bytes = assembly_file(site, &"(1,2)".repeat(10), &chain);
    assert_eq!(
        assembly_with(&bytes, Limits::default()),
        Err(BinarycifError::DecodedSizeTooLarge {
            row_count: 1,
            projected_bytes: 1024 * (chain.len() + 5 + 6),
            budget_bytes: MAX_DECODED_BYTES,
            limit: DecodeBudgetLimit::MaxDecodedBytes,
        })
    );
}

// ── A string the file holds once is read once, however many rows name it ──────

use crate::mask::visits;

/// A string column as the file holds it, encoded by hand so its dictionary is
/// `entries` as given, a repeated and an unused entry kept: row `i` names
/// `entries[rows[i]]`, and `-1` the empty string.
fn encoded_strings(entries: &[&str], rows: &[i32]) -> Vec<u8> {
    let byte_array = [
        mp_fixarray(1),
        mp_fixmap(2),
        mp_str("kind"),
        mp_str("ByteArray"),
        mp_str("type"),
        mp_uint(3),
    ]
    .concat();
    let mut offsets = vec![0i32];
    let mut end = 0usize;
    for entry in entries {
        end = end.saturating_add(entry.len());
        offsets.push(i32::try_from(end).unwrap());
    }
    let step = [
        mp_fixmap(5),
        mp_str("kind"),
        mp_str("StringArray"),
        mp_str("dataEncoding"),
        byte_array.clone(),
        mp_str("stringData"),
        mp_str(&entries.concat()),
        mp_str("offsetEncoding"),
        byte_array,
        mp_str("offsets"),
        mp_bin(&le_i32(&offsets)),
    ]
    .concat();
    [
        mp_fixmap(2),
        mp_str("encoding"),
        [mp_fixarray(1), step].concat(),
        mp_str("data"),
        mp_bin(&le_i32(rows)),
    ]
    .concat()
}

/// Twelve rows that name the first three of a dictionary's entries in turn.
const TWELVE: [i32; 12] = [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2];

/// A 12-row `_atom_site`: `columns`, masked columns for the mandatory items not in
/// `given`, and the coordinates not in `given` at the origin.
fn twelve_rows(given: &[&str], columns: &[Vec<u8>]) -> Vec<u8> {
    let mut all = columns.to_vec();
    for coordinate in ["Cartn_x", "Cartn_y", "Cartn_z"] {
        if !given.contains(&coordinate) {
            all.push(column_no_mask(coordinate, encoded_i32(&[0; 12])));
        }
    }
    atom_site_with(12, given, &all)
}

/// The dictionary entries `column`'s rows use, in the order they first use them.
fn entries_in_use(column: &StringColumn) -> Vec<&str> {
    let mut entries = Vec::new();
    column.map_entries(|s| entries.push(s));
    entries
}

/// The strings a read of [`twelve_rows`] reads beside the column under test: the
/// empty row of a masked `label_comp_id` and of a masked `type_symbol`, which are
/// upper-cased, and the empty row that stands for an absent `group_PDB`.
const MASKED_NAMES: usize = 2;
const ABSENT_GROUP: usize = 1;

#[test]
fn upper_casing_reads_each_dictionary_entry_once_and_merges_what_becomes_equal() {
    // The dictionaries hold an entry in two cases, and an entry no row names: three
    // entries in use each, upper-cased once each for the twelve rows. The result is
    // the dictionary a rebuild from the rows gives: ALA once, the unused entry gone.
    let bytes = twelve_rows(
        &["label_comp_id", "type_symbol"],
        &[
            column_no_mask(
                "label_comp_id",
                encoded_strings(&["ala", "ALA", "gly", "unk"], &TWELVE),
            ),
            column_no_mask(
                "type_symbol",
                encoded_strings(&["fe", "Fe", "c", "zn"], &TWELVE),
            ),
        ],
    );
    let (atoms, read) = visits::during(|| build_atom_array(&bytes).unwrap());
    assert_eq!(read, 3 + 3 + ABSENT_GROUP);
    assert_eq!(entries_in_use(atoms.res_name()), ["ALA", "GLY"]);
    assert_eq!(entries_in_use(atoms.element()), ["FE", "C"]);
    let names: Vec<&str> = atoms.res_name().iter().take(4).collect();
    assert_eq!(names, ["ALA", "ALA", "GLY", "ALA"]);
    let symbols: Vec<&str> = atoms.element().iter().take(4).collect();
    assert_eq!(symbols, ["FE", "FE", "C", "FE"]);
}

#[test]
fn group_pdb_is_read_once_for_each_dictionary_entry() {
    // HETATM twice in the dictionary, ATOM, and an entry no row names; the last row
    // is masked. The four strings read are the three entries in use and the masked
    // row's empty one, for twelve rows.
    let mut mask = [0u8; 12];
    mask[11] = 1;
    let bytes = twelve_rows(
        &[],
        &[column(
            "group_PDB",
            encoded_strings(&["HETATM", "HETATM", "ATOM", "HOH"], &TWELVE),
            encoded_u8_mask(&mask),
        )],
    );
    let (atoms, read) = visits::during(|| build_atom_array(&bytes).unwrap());
    assert_eq!(read, 4 + MASKED_NAMES);
    let mut hetero = [true, true, false].repeat(4);
    // Row 11 names ATOM; row 10 names HETATM. Mask row 10 instead and it is not hetero.
    assert_eq!(atoms.hetero(), hetero.as_slice());
    mask = [0u8; 12];
    mask[10] = 2;
    let bytes = twelve_rows(
        &[],
        &[column(
            "group_PDB",
            encoded_strings(&["HETATM", "HETATM", "ATOM", "HOH"], &TWELVE),
            encoded_u8_mask(&mask),
        )],
    );
    hetero[10] = false;
    assert_eq!(
        build_atom_array(&bytes).unwrap().hetero(),
        hetero.as_slice()
    );
}

#[test]
fn a_float_held_as_a_string_is_parsed_once_for_each_dictionary_entry() {
    // A coordinate: "1.5" twice in the dictionary, "2", and an entry no row names
    // that is no number. Three parses for twelve rows.
    let bytes = twelve_rows(
        &["Cartn_x"],
        &[column_no_mask(
            "Cartn_x",
            encoded_strings(&["1.5", " 1.5 ", "2", "x"], &TWELVE),
        )],
    );
    let (atoms, read) = visits::during(|| build_atom_array(&bytes).unwrap());
    assert_eq!(read, 3 + MASKED_NAMES + ABSENT_GROUP);
    assert_eq!(atoms.coord_x(), [1.5, 1.5, 2.0].repeat(4).as_slice());

    // A column that may be absent: each entry is read once, a standard uncertainty
    // dropped.
    let bytes = twelve_rows(
        &[],
        &[column_no_mask(
            "occupancy",
            encoded_strings(&["0.5", "1(1)", "0.5", "x"], &TWELVE),
        )],
    );
    let (atoms, read) = visits::during(|| build_atom_array(&bytes).unwrap());
    assert_eq!(read, 3 + MASKED_NAMES + ABSENT_GROUP);
    assert_eq!(atoms.occupancy(), [0.5, 1.0, 0.5].repeat(4).as_slice());

    // An entry in use that is no number is refused at the first row that names it, in
    // a coordinate and in a column that may be absent alike. A standard uncertainty
    // that is not one or more digits is no number, as in the mmCIF text reader.
    for bad in ["half", "1.0()", "1.0(a)", "(2)", "1.0(2"] {
        let bytes = twelve_rows(
            &[],
            &[column_no_mask(
                "occupancy",
                encoded_strings(&["0.5", bad, "0.5", "x"], &TWELVE),
            )],
        );
        assert_eq!(
            build_atom_array(&bytes),
            Err(BinarycifError::InvalidValue {
                column: "occupancy",
                row: 1
            }),
            "{bad}"
        );
    }
    let bytes = twelve_rows(
        &["Cartn_x"],
        &[column_no_mask(
            "Cartn_x",
            encoded_strings(&["1.5", "1.5", "x"], &TWELVE),
        )],
    );
    assert_eq!(
        build_atom_array(&bytes),
        Err(BinarycifError::InvalidValue {
            column: "Cartn_x",
            row: 2
        })
    );
}

#[test]
fn a_label_seq_id_held_as_a_string_is_parsed_once_for_each_dictionary_entry() {
    let bytes = twelve_rows(
        &["label_seq_id"],
        &[column_no_mask(
            "label_seq_id",
            encoded_strings(&["7", " 7", "-8", "x"], &TWELVE),
        )],
    );
    let (atoms, read) = visits::during(|| build_atom_array(&bytes).unwrap());
    assert_eq!(read, 3 + MASKED_NAMES + ABSENT_GROUP);
    assert_eq!(atoms.res_id(), [7, 7, -8].repeat(4).as_slice());
    // An entry in use that is no integer is refused at the first row that names it.
    let bytes = twelve_rows(
        &["label_seq_id"],
        &[column_no_mask(
            "label_seq_id",
            encoded_strings(&["7", "7", "x"], &TWELVE),
        )],
    );
    assert_eq!(
        build_atom_array(&bytes),
        Err(BinarycifError::InvalidValue {
            column: "label_seq_id",
            row: 2
        })
    );
}

#[test]
fn a_model_number_held_as_a_string_is_parsed_once_for_each_dictionary_entry() {
    // Entries "1" and " 1" on the first eight rows, "2" on the last four: two models.
    let bytes = twelve_rows(
        &[],
        &[column_no_mask(
            "pdbx_PDB_model_num",
            encoded_strings(
                &["1", " 1", "2", "x"],
                &[0, 1, 0, 1, 0, 1, 0, 1, 2, 2, 2, 2],
            ),
        )],
    );
    let (models, read) = visits::during(|| build_models(&bytes).unwrap());
    assert_eq!(read, 3 + MASKED_NAMES + ABSENT_GROUP);
    let sizes: Vec<(i32, usize)> = models.iter().map(|(num, m)| (*num, m.len())).collect();
    assert_eq!(sizes, [(1, 8), (2, 4)]);

    // An entry in use that is no integer is refused at the first row that names it.
    let bytes = twelve_rows(
        &[],
        &[column_no_mask(
            "pdbx_PDB_model_num",
            encoded_strings(&["1", "1.5", "2"], &TWELVE),
        )],
    );
    assert_eq!(
        build_models(&bytes).err(),
        Some(BinarycifError::InvalidValue {
            column: "pdbx_PDB_model_num",
            row: 1
        })
    );
}

#[test]
fn an_operator_cell_held_as_a_string_is_parsed_once_for_each_dictionary_entry() {
    // "1" twice in the dictionary, "0.5", and an entry no row names; a masked cell is
    // not a number whatever it names.
    let column = StringColumn::from_parts(
        String::from("110.5x"),
        vec![0, 0, 1, 2, 5, 6],
        (0..3000).map(|i| [1u32, 2, 3][i % 3]).collect(),
    )
    .unwrap();
    let mut codes = vec![0u8; 3000];
    codes[2999] = 2;
    let mask = Mask::from_column(&DataColumn::U8(codes), 3000).unwrap();
    let cells = CifValueColumn::overlay(DataColumn::Strings(column), &mask).unwrap();
    let (values, read) = visits::during(|| crate::assembly::cells_to_f64(cells));
    assert_eq!(read, 3);
    assert_eq!(values.get(..3), Some(&[1.0, 1.0, 0.5][..]));
    assert_eq!(values.len(), 3000);
    assert!(values[2999].is_nan());
    assert_eq!(values.iter().filter(|v| v.is_nan()).count(), 1);
}
