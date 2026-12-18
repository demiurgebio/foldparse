// SPDX-License-Identifier: BSD-3-Clause
//! The adversarial fixtures in `tests/data/bcif-adversarial/`: PDB entry 1CRN with one
//! malicious field each. Each test decodes every column of the file and asserts the
//! exact set of errors, so a decoder that accepts the field fails, and so does one
//! that rejects some other column. The fixtures are tracked: a missing one fails.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "the helpers outside #[test] functions fail the test on a bad or missing fixture"
)]

use foldparse_binarycif::{
    BinarycifError, CodecError, File, Limits, MAX_ROWS_PER_INPUT_BYTE, ModelSelector, assembly,
    atom_array, atom_array_models,
};

/// `rowCount` written by the `HUGE-ROWCOUNT` fixtures, and `srcSize` by `HUGE-SRCSIZE`.
const HUGE: usize = 0x7FFF_FFFF;

/// 1CRN's atom count.
const ATOMS: usize = 327;

/// Where an error was raised: `(category, column)`, or `(category, "")` for the
/// category's own `rowCount`.
type Site = (String, String);

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../tests/data/bcif-adversarial/{name}.bcif",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Every error the file raises: each category's checked `rowCount`, then each column's
/// decode.
fn sweep(file: &File<'_>) -> Vec<(Site, BinarycifError)> {
    let block = file.first_data_block().expect("data block");
    let mut errors = Vec::new();
    for category in block.categories() {
        let name = category.name().expect("category name");
        if let Err(e) = category.row_count().checked() {
            errors.push(((name.to_owned(), String::new()), e));
        }
        for column in category.columns() {
            if let Err(e) = column.decode() {
                let site = (
                    name.to_owned(),
                    column.name().expect("column name").to_owned(),
                );
                errors.push((site, e));
            }
        }
    }
    errors
}

fn site(category: &str, column: &str) -> Site {
    (category.to_owned(), column.to_owned())
}

/// What an expected error must satisfy. The error variants are `#[non_exhaustive]`, so an
/// integration test cannot build the expected value: it pins each field in a pattern.
type Want<'a> = Box<dyn Fn(&BinarycifError) -> bool + 'a>;

/// The expected error is `BinarycifError::Codec(c)` with `want(c)`.
fn codec<'a>(want: impl Fn(&CodecError) -> bool + 'a) -> Want<'a> {
    Box::new(move |e| matches!(e, BinarycifError::Codec(c) if want(c)))
}

/// Asserts `actual` has exactly the sites of `expected`, in order, each error satisfying
/// its `Want`.
fn assert_sweep(name: &str, actual: &[(Site, BinarycifError)], expected: &[(Site, Want<'_>)]) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{name}: the number of errors, got {actual:?}"
    );
    for ((got_site, got), (want_site, want)) in actual.iter().zip(expected) {
        assert_eq!(got_site, want_site, "{name}: the site of an error");
        assert!(want(got), "{name}: {got_site:?} raised {got:?}");
    }
}

/// Opens `name`, asserts its sweep is exactly `expected`, and returns the results of
/// the three model readers: the flat array's length, the model count and the length
/// of assembly 1.
fn check(
    name: &str,
    expected: &[(Site, Want<'_>)],
) -> (
    Result<usize, BinarycifError>,
    Result<usize, BinarycifError>,
    Result<usize, BinarycifError>,
) {
    let bytes = fixture(name);
    let file = File::from_bytes(&bytes).expect("the container opens");
    assert_sweep(name, &sweep(&file), expected);
    let block = file.first_data_block().expect("data block");
    let atoms = block.category_by_name("_atom_site").expect("_atom_site");
    (
        atom_array(atoms).map(|a| a.len()),
        atom_array_models(atoms).map(|m| m.len()),
        assembly(block, "1", ModelSelector::Only).map(|m| m.atoms.len()),
    )
}

/// The field is outside `_atom_site`: the model readers do not decode it.
fn readers_unaffected(name: &str, expected: &[(Site, Want<'_>)]) {
    assert_eq!(
        check(name, expected),
        (Ok(ATOMS), Ok(1), Ok(ATOMS)),
        "{name}"
    );
}

/// The field is `_atom_site.id`: every model reader fails with the column's error.
fn readers_fail(name: &str, want: fn(&CodecError) -> bool) {
    let expected = [(site("_atom_site", "id"), codec(want))];
    let (flat, models, assembled) = check(name, &expected);
    for (reader, result) in [
        ("atom_array", flat),
        ("atom_array_models", models),
        ("assembly", assembled),
    ] {
        assert!(
            matches!(&result, Err(BinarycifError::Codec(c)) if want(c)),
            "{name}: {reader} returned {result:?}"
        );
    }
}

/// The errors of a `HUGE-ROWCOUNT` fixture whose field is `category`'s: the category's
/// own, then `column_error` for each of `columns`.
fn huge_row_count<'a>(
    category: &str,
    columns: &[&str],
    column_error: &'a dyn Fn(&BinarycifError) -> bool,
) -> Vec<(Site, Want<'a>)> {
    let mut expected: Vec<(Site, Want<'a>)> = vec![(
        site(category, ""),
        Box::new(|e| {
            matches!(
                e,
                BinarycifError::RowCountTooLarge {
                    row_count: HUGE,
                    ..
                }
            )
        }),
    )];
    for column in columns {
        expected.push((site(category, column), Box::new(column_error)));
    }
    expected
}

/// `srcSize` = -1 on a RunLength step: not a valid size.
#[test]
fn neg_srcsize_run_length() {
    readers_fail("atom_site-F-NEG-SRCSIZE-RLE", |c| {
        matches!(c, CodecError::MalformedDescriptor)
    });
    readers_unaffected(
        "meta-F-NEG-SRCSIZE-RLE",
        &[(
            site("_entity_poly_seq", "num"),
            codec(|c| matches!(c, CodecError::MalformedDescriptor)),
        )],
    );
}

/// `srcSize` = -1 on an IntegerPacking step.
#[test]
fn neg_srcsize_integer_packing() {
    readers_fail("atom_site-F-NEG-SRCSIZE-IP", |c| {
        matches!(c, CodecError::MalformedDescriptor)
    });
    readers_unaffected(
        "meta-F-NEG-SRCSIZE-IP",
        &[(
            site("_pdbx_audit_revision_history", "ordinal"),
            codec(|c| matches!(c, CodecError::MalformedDescriptor)),
        )],
    );
}

/// `srcSize` = 2^31 - 1 on an IntegerPacking step: refused against the decoded length,
/// not allocated.
#[test]
fn huge_srcsize() {
    readers_fail("atom_site-F-HUGE-SRCSIZE", |c| {
        matches!(
            c,
            CodecError::SrcSizeMismatch {
                expected: HUGE,
                actual: 4,
                ..
            }
        )
    });
    readers_unaffected(
        "meta-F-HUGE-SRCSIZE",
        &[(
            site("_pdbx_audit_revision_history", "ordinal"),
            codec(|c| {
                matches!(
                    c,
                    CodecError::SrcSizeMismatch {
                        expected: HUGE,
                        actual: 6,
                        ..
                    }
                )
            }),
        )],
    );
}

/// `byteCount` = 0 on an IntegerPacking step.
#[test]
fn zero_byte_count() {
    readers_fail("atom_site-F-ZERO-BYTECOUNT", |c| {
        matches!(c, CodecError::InvalidByteCount(0))
    });
    readers_unaffected(
        "meta-F-ZERO-BYTECOUNT",
        &[(
            site("_pdbx_audit_revision_history", "ordinal"),
            codec(|c| matches!(c, CodecError::InvalidByteCount(0))),
        )],
    );
}

/// A StringArray whose `stringData` is empty while its offsets still span the strings.
/// The `atom_site` fixture's field is in `_atom_sites`, not `_atom_site`.
#[test]
fn string_offsets_past_data() {
    readers_unaffected(
        "atom_site-F-STR-OOB-OFFSET",
        &[(
            site("_atom_sites", "entry_id"),
            codec(|c| matches!(c, CodecError::InvalidOffsets)),
        )],
    );
    readers_unaffected(
        "meta-F-STR-OOB-OFFSET",
        &[(
            site("_entry", "id"),
            codec(|c| matches!(c, CodecError::InvalidOffsets)),
        )],
    );
}

/// A StringArray whose `stringData` is invalid UTF-8 sent as MessagePack bin, not str:
/// refused for its wire type.
#[test]
fn string_data_not_str() {
    readers_unaffected(
        "atom_site-F-STR-BAD-UTF8",
        &[(
            site("_atom_sites", "entry_id"),
            codec(|c| matches!(c, CodecError::MalformedDescriptor)),
        )],
    );
    readers_unaffected(
        "meta-F-STR-BAD-UTF8",
        &[(
            site("_entry", "id"),
            codec(|c| matches!(c, CodecError::MalformedDescriptor)),
        )],
    );
}

/// A category's `rowCount` = 2^31 - 1 over columns of one row: the category refuses the
/// count, and each column refuses it as more rows than a file of its size can hold,
/// before it decodes anything. Under limits that pass the count, each column still
/// refuses it against its decoded length.
/// The `atom_site` fixture's field is in `_atom_sites`, not `_atom_site`.
#[test]
fn huge_row_count_category() {
    let matrix = [
        "entry_id",
        "fract_transf_matrix[1][1]",
        "fract_transf_matrix[1][2]",
        "fract_transf_matrix[1][3]",
        "fract_transf_matrix[2][1]",
        "fract_transf_matrix[2][2]",
        "fract_transf_matrix[2][3]",
        "fract_transf_matrix[3][1]",
        "fract_transf_matrix[3][2]",
        "fract_transf_matrix[3][3]",
        "fract_transf_vector[1]",
        "fract_transf_vector[2]",
        "fract_transf_vector[3]",
    ];
    for (name, category, columns) in [
        ("atom_site-F-HUGE-ROWCOUNT", "_atom_sites", &matrix[..]),
        ("meta-F-HUGE-ROWCOUNT", "_entry", &["id"][..]),
    ] {
        let bytes = fixture(name);
        let input_len = bytes.len();
        let too_dense = |e: &BinarycifError| {
            matches!(
                e,
                BinarycifError::RowsPerByteTooHigh {
                    row_count: HUGE,
                    input_len: got,
                    max_per_byte: MAX_ROWS_PER_INPUT_BYTE,
                    ..
                } if *got == input_len
            )
        };
        readers_unaffected(name, &huge_row_count(category, columns, &too_dense));

        let mut lifted = Limits::default();
        lifted.max_rows_per_input_byte = usize::MAX;
        lifted.max_decoded_bytes = usize::MAX;
        let file = File::from_bytes(&bytes)
            .expect("the container opens")
            .with_limits(lifted);
        let mismatch = |e: &BinarycifError| {
            matches!(
                e,
                BinarycifError::RowCountMismatch {
                    expected: HUGE,
                    actual: 1,
                    ..
                }
            )
        };
        assert_sweep(
            &format!("{name}, limits lifted"),
            &sweep(&file),
            &huge_row_count(category, columns, &mismatch),
        );
    }
}
