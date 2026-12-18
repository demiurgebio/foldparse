// SPDX-License-Identifier: BSD-3-Clause
//! Tokenizer golden vectors — the CIF 1.1 quoting and limit traps,
//! exercised on hand-written input (no corpus).

use crate::{Lexer, MmcifError, Token, Value};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use foldparse_model::ModelError;

fn toks(s: &str) -> Vec<Token<'_>> {
    Lexer::tokenize(s).unwrap()
}

fn lex_err(s: &str) -> MmcifError {
    Lexer::tokenize(s).unwrap_err()
}

#[test]
fn data_block_tag_value() {
    assert_eq!(
        toks("data_1ABC\n_cell.length_a 12.34\n"),
        vec![
            Token::Data("1ABC"),
            Token::Tag("cell.length_a"),
            Token::Value(Value::Bare("12.34")),
        ]
    );
}

#[test]
fn loop_header_and_rows() {
    assert_eq!(
        toks("loop_\n_atom_site.id\n_atom_site.type_symbol\n1 C\n2 N\n"),
        vec![
            Token::Loop,
            Token::Tag("atom_site.id"),
            Token::Tag("atom_site.type_symbol"),
            Token::Value(Value::Bare("1")),
            Token::Value(Value::Bare("C")),
            Token::Value(Value::Bare("2")),
            Token::Value(Value::Bare("N")),
        ]
    );
}

#[test]
fn dot_and_question_are_distinct_presence() {
    assert_eq!(
        toks("_a . _b ?"),
        vec![
            Token::Tag("a"),
            Token::Value(Value::Inapplicable),
            Token::Tag("b"),
            Token::Value(Value::Unknown),
        ]
    );
}

#[test]
fn q3_single_quote_embedded_apostrophe() {
    // The apostrophe in "dog's" is literal — it is not followed by whitespace, so
    // it does not close the string.
    assert_eq!(
        toks("_t 'a dog's life'"),
        vec![Token::Tag("t"), Token::Value(Value::Quoted("a dog's life"))]
    );
}

#[test]
fn q3_sugar_atom_bareword_keeps_apostrophe() {
    // O5' / C3' nucleic-acid atom names: a bareword whose trailing `'` is a literal
    // character, never a quote delimiter.
    assert_eq!(
        toks("_atom_site.label_atom_id O5'"),
        vec![
            Token::Tag("atom_site.label_atom_id"),
            Token::Value(Value::Bare("O5'")),
        ]
    );
}

#[test]
fn a_semicolon_opens_a_text_field_only_at_the_start_of_a_line() {
    // CIF 1.1: an unquoted string may begin with `;` anywhere but in column one.
    assert_eq!(
        toks("_t ;x"),
        vec![Token::Tag("t"), Token::Value(Value::Bare(";x"))]
    );
}

#[test]
fn double_quoted() {
    assert_eq!(
        toks("_t \"hello world\""),
        vec![Token::Tag("t"), Token::Value(Value::Quoted("hello world"))]
    );
}

#[test]
fn q2_quote_close_requires_trailing_whitespace() {
    // 'ab'cd' : the interior `'` (before c) is not followed by whitespace → literal;
    // the final `'` (before EOF) closes. Inner = "ab'cd".
    assert_eq!(
        toks("_t 'ab'cd'"),
        vec![Token::Tag("t"), Token::Value(Value::Quoted("ab'cd"))]
    );
}

#[test]
fn q4_text_field_retains_interior_whitespace() {
    assert_eq!(
        toks("_d\n;line one\n  line two\n;\n"),
        vec![
            Token::Tag("d"),
            Token::Value(Value::Text("line one\n  line two")),
        ]
    );
}

#[test]
fn text_field_preserves_interior_crlf_verbatim() {
    // The lexer returns raw borrowed slices, so an
    // interior CRLF is preserved as `\r\n`, not normalized to `\n`. Normalization
    // is the structural layer's job. The closing-`;` scan eats the
    // final CRLF, so only the interior one survives.
    assert_eq!(
        toks("_d\n;line one\r\nline two\r\n;\r\n"),
        vec![
            Token::Tag("d"),
            Token::Value(Value::Text("line one\r\nline two")),
        ]
    );
}

#[test]
fn data_empty_code_is_accepted() {
    // A bare `data_` lexes to an empty block code; the
    // CIF-1.1 ">= 1 code char" rule is enforced by the structural layer, not here.
    assert_eq!(toks("data_\n"), vec![Token::Data("")]);
}

#[test]
fn q5_comments_skipped() {
    assert_eq!(
        toks("# header comment\n_a 1 # trailing comment\n"),
        vec![Token::Tag("a"), Token::Value(Value::Bare("1"))]
    );
}

#[test]
fn q6_reserved_words_rejected_as_values() {
    assert!(matches!(
        lex_err("_a stop_"),
        MmcifError::UnsupportedReserved { .. }
    ));
    assert!(matches!(
        lex_err("global_"),
        MmcifError::UnsupportedReserved { .. }
    ));
}

#[test]
fn q7_dollar_leading_char_rejected() {
    assert!(matches!(
        lex_err("_a $frame"),
        MmcifError::UnsupportedReserved { .. }
    ));
    assert!(matches!(
        lex_err("_a $"),
        MmcifError::UnsupportedReserved { .. }
    ));
    assert!(matches!(
        lex_err("loop_\n_a.x\n_a.y\n[ $x\n"),
        MmcifError::UnsupportedReserved { line: 4 }
    ));
}

#[test]
fn bracket_leading_bare_values_read() {
    // CIF 1.1 reserves a leading `[` and `]`; the reader takes such a word as a bare
    // value, since other writers leave it unquoted.
    for v in ["[]", "[", "]", "]x", "[bracket", "[1,2]", "][", "x[y]"] {
        let text = alloc::format!("_a {v}\n");
        assert_eq!(
            toks(&text),
            vec![Token::Tag("a"), Token::Value(Value::Bare(v))],
            "{v:?}"
        );
    }
    // The first value of a loop row, and a later one.
    assert_eq!(
        toks("loop_\n_a.x\n_a.y\n[ ]\n"),
        vec![
            Token::Loop,
            Token::Tag("a.x"),
            Token::Tag("a.y"),
            Token::Value(Value::Bare("[")),
            Token::Value(Value::Bare("]")),
        ]
    );
    // Quoted, it was always a value.
    assert_eq!(
        toks("_a \"[]\" _b '[x'"),
        vec![
            Token::Tag("a"),
            Token::Value(Value::Quoted("[]")),
            Token::Tag("b"),
            Token::Value(Value::Quoted("[x")),
        ]
    );
}

#[test]
fn cif2_magic_refused_by_name() {
    // A CIF 2.0 list in a loop row would lex as three plain values; the magic code
    // keeps the file out before any token.
    let cif2 = "#\\#CIF_2.0\ndata_x\nloop_\n_a.x\n_a.y\n[1 2 3] 4\n";
    let err = lex_err(cif2);
    assert_eq!(err, MmcifError::Cif2Unsupported { line: 1 });
    assert!(alloc::format!("{err}").contains("CIF 2.0"), "{err}");
    assert_eq!(
        parse(cif2).unwrap_err(),
        MmcifError::Cif2Unsupported { line: 1 }
    );
    // After a byte-order mark, at the end of input, and before each whitespace byte.
    for text in [
        "\u{feff}#\\#CIF_2.0\ndata_x\n",
        "#\\#CIF_2.0",
        "#\\#CIF_2.0 trailing comment\n",
        "#\\#CIF_2.0\ttrailing comment\n",
        "#\\#CIF_2.0\rdata_x\n",
        "#\\#CIF_2.0\r\ndata_x\n",
    ] {
        assert_eq!(
            lex_err(text),
            MmcifError::Cif2Unsupported { line: 1 },
            "{text:?}"
        );
    }
    // Anything else is a comment: the CIF 1.1 magic, a longer code, the magic later
    // in the file or not in column 1.
    for text in [
        "#\\#CIF_1.1\ndata_x\n",
        "#\\#CIF_2.01\ndata_x\n",
        "#\\#cif_2.0\ndata_x\n",
        "data_x\n#\\#CIF_2.0\n",
        " #\\#CIF_2.0\ndata_x\n",
    ] {
        assert_eq!(toks(text), vec![Token::Data("x")], "{text:?}");
    }
}

#[test]
fn q8_keywords_case_insensitive_values_case_preserved() {
    assert_eq!(toks("DATA_xY LOOP_"), vec![Token::Data("xY"), Token::Loop]);
    // A value's byte case is preserved verbatim.
    assert_eq!(
        toks("_t MixedCase"),
        vec![Token::Tag("t"), Token::Value(Value::Bare("MixedCase"))]
    );
}

#[test]
fn data_and_save_codes() {
    assert_eq!(
        toks("data_TEST save_frame1"),
        vec![Token::Data("TEST"), Token::Save("frame1")]
    );
}

#[test]
fn crlf_and_cr_line_endings() {
    assert_eq!(
        toks("_a 1\r\n_b 2\r"),
        vec![
            Token::Tag("a"),
            Token::Value(Value::Bare("1")),
            Token::Tag("b"),
            Token::Value(Value::Bare("2")),
        ]
    );
}

#[test]
fn l5_invalid_char_rejected() {
    // Vertical tab (0x0B) is not CIF whitespace — reject it.
    let err = Lexer::tokenize("_a va\x0blue").unwrap_err();
    assert!(matches!(err, MmcifError::InvalidChar { byte: 0x0b, .. }));
}

#[test]
fn line_over_cap_rejected() {
    // The cap is a DoS ceiling (MAX_LINE_LEN), not the CIF 1.1 2048 limit; one byte
    // over it still errors.
    let mut s = String::from("_a ");
    s.push_str(&"x".repeat(crate::MAX_LINE_LEN + 1));
    assert!(matches!(lex_err(&s), MmcifError::LineTooLong { .. }));
}

#[test]
fn name_over_cap_rejected() {
    let mut s = String::from("_");
    s.push_str(&"a".repeat(crate::MAX_NAME_LEN + 1)); // one over the cap
    s.push_str(" 1");
    assert!(matches!(lex_err(&s), MmcifError::NameTooLong { .. }));
}

#[test]
fn line_at_cap_accepted() {
    let mut s = String::from("_a ");
    s.push_str(&"x".repeat(crate::MAX_LINE_LEN - 3));
    assert!(Lexer::tokenize(&s).is_ok());
}

#[test]
fn line_one_byte_over_cap_rejected() {
    let mut s = String::from("_a ");
    s.push_str(&"x".repeat(crate::MAX_LINE_LEN - 2));
    assert!(matches!(lex_err(&s), MmcifError::LineTooLong { .. }));
}

#[test]
fn name_at_cap_accepted() {
    // The cap counts the leading `_`.
    let mut s = String::from("_");
    s.push_str(&"a".repeat(crate::MAX_NAME_LEN - 1));
    s.push_str(" 1");
    assert!(Lexer::tokenize(&s).is_ok());
}

#[test]
fn block_and_frame_codes_at_cap_accepted_and_over_cap_rejected() {
    for prefix in ["data_", "save_"] {
        let at_cap = format!("{prefix}{}", "c".repeat(crate::MAX_CODE_LEN));
        assert!(Lexer::tokenize(&at_cap).is_ok(), "{prefix} at cap");
        let over = format!("{prefix}{}", "c".repeat(crate::MAX_CODE_LEN + 1));
        assert!(
            matches!(lex_err(&over), MmcifError::CodeTooLong { line: 1, .. }),
            "{prefix} over cap"
        );
    }
}

#[test]
fn lexer_limit_messages_name_the_limit_and_the_value() {
    let mut s = String::from("_a ");
    s.push_str(&"x".repeat(crate::MAX_LINE_LEN));
    assert_eq!(
        lex_err(&s).to_string(),
        format!(
            "line 1: longer than max_line_len ({} bytes); not measured further",
            crate::MAX_LINE_LEN
        )
    );
    let name = format!("_{} 1", "a".repeat(crate::MAX_NAME_LEN));
    assert_eq!(
        lex_err(&name).to_string(),
        format!(
            "line 1: data name is {} bytes, over max_name_len ({})",
            crate::MAX_NAME_LEN + 1,
            crate::MAX_NAME_LEN
        )
    );
    let code = format!("data_{}", "c".repeat(crate::MAX_CODE_LEN + 1));
    assert_eq!(
        lex_err(&code).to_string(),
        format!(
            "line 1: block/frame code is {} bytes, over max_code_len ({})",
            crate::MAX_CODE_LEN + 1,
            crate::MAX_CODE_LEN
        )
    );
}

/// The first block's first value's text length, parsed under `limits`.
fn parsed_len(cif: &str, limits: crate::Limits) -> crate::Result<usize> {
    let doc = crate::parse_with_limits(cif, limits)?;
    let value = doc.data_blocks()[0].categories()[0].columns()[0].values()[0];
    Ok(match value {
        Value::Bare(s) | Value::Quoted(s) | Value::Text(s) => s.len(),
        Value::Inapplicable | Value::Unknown => 0,
    })
}

#[test]
fn the_default_limits_are_the_constants() {
    assert_eq!(
        crate::Limits::default(),
        crate::Limits {
            max_line_len: crate::MAX_LINE_LEN,
            max_name_len: crate::MAX_NAME_LEN,
            max_code_len: crate::MAX_CODE_LEN,
            max_models: MAX_MODELS,
        }
    );
}

#[test]
fn a_raised_limit_reads_what_the_default_refuses() {
    let default = crate::Limits::default();
    // A line one byte over the default.
    let value = "x".repeat(crate::MAX_LINE_LEN - 2);
    let line = format!("data_x\n_a {value}\n");
    assert!(matches!(
        parse(&line),
        Err(MmcifError::LineTooLong { line: 2, max }) if max == crate::MAX_LINE_LEN
    ));
    let raised = crate::Limits {
        max_line_len: crate::MAX_LINE_LEN + 1,
        ..default
    };
    assert_eq!(parsed_len(&line, raised), Ok(value.len()));
    // A data name one byte over the default.
    let name = format!("data_x\n_{} 1\n", "a".repeat(crate::MAX_NAME_LEN));
    assert!(matches!(parse(&name), Err(MmcifError::NameTooLong { .. })));
    let raised = crate::Limits {
        max_name_len: crate::MAX_NAME_LEN + 1,
        ..default
    };
    assert_eq!(parsed_len(&name, raised), Ok(1));
    // A block code one byte over the default.
    let code = format!("data_{}\n_a 1\n", "c".repeat(crate::MAX_CODE_LEN + 1));
    assert!(matches!(parse(&code), Err(MmcifError::CodeTooLong { .. })));
    let raised = crate::Limits {
        max_code_len: crate::MAX_CODE_LEN + 1,
        ..default
    };
    assert_eq!(parsed_len(&code, raised), Ok(1));
}

#[test]
fn a_lowered_limit_refuses_what_the_default_reads_and_names_its_value() {
    let default = crate::Limits::default();
    let cif = "data_abcde\n_cat.item value\n";
    assert_eq!(parsed_len(cif, default), Ok(5));
    let refused = |limits: crate::Limits| parsed_len(cif, limits).unwrap_err().to_string();
    // `_cat.item value` is 15 bytes: 15 reads it, 14 does not.
    let at = crate::Limits {
        max_line_len: 15,
        ..default
    };
    assert_eq!(parsed_len(cif, at), Ok(5));
    assert_eq!(
        refused(crate::Limits {
            max_line_len: 14,
            ..default
        }),
        "line 2: longer than max_line_len (14 bytes); not measured further"
    );
    // `_cat.item` is 9 bytes with its underscore.
    let at = crate::Limits {
        max_name_len: 9,
        ..default
    };
    assert_eq!(parsed_len(cif, at), Ok(5));
    assert_eq!(
        refused(crate::Limits {
            max_name_len: 8,
            ..default
        }),
        "line 2: data name is 9 bytes, over max_name_len (8)"
    );
    // `abcde` is 5 bytes.
    let at = crate::Limits {
        max_code_len: 5,
        ..default
    };
    assert_eq!(parsed_len(cif, at), Ok(5));
    assert_eq!(
        refused(crate::Limits {
            max_code_len: 4,
            ..default
        }),
        "line 1: block/frame code is 5 bytes, over max_code_len (4)"
    );
}

#[test]
fn the_lexer_takes_limits_and_tokenize_keeps_the_defaults() {
    let limits = crate::Limits {
        max_name_len: 2,
        ..crate::Limits::default()
    };
    let mut lexer = Lexer::new("_ab 1").with_limits(limits);
    assert_eq!(
        lexer.next_token(),
        Err(MmcifError::NameTooLong {
            line: 1,
            len: 3,
            max: 2
        })
    );
    assert_eq!(Lexer::tokenize("_ab 1").unwrap().len(), 2);
}

#[test]
fn accepts_deposited_long_names_and_lines() {
    // Regression: a real 87-char PDBx item name and a ~20 KB one-line
    // value are valid deposited mmCIF (they exceed the CIF 1.1 §L1/L2 spec limits) and
    // must lex + parse, not error.
    let long_name =
        "_pdbx_serial_crystallography_sample_delivery_fixed_target.sample_dehydration_prevention";
    assert!(
        long_name.len() > 75,
        "would have failed the old MAX_NAME_LEN=75"
    );
    let long_value = "A".repeat(20_000); // e.g. a one-line polymer sequence
    let cif = format!(
        "data_x\n{long_name}   yes\n_entity_poly.pdbx_seq_one_letter_code   {long_value}\n"
    );
    let block_doc = parse(&cif).unwrap();
    let block = block_doc.first_data_block().unwrap();
    let cat = block
        .category_by_name("pdbx_serial_crystallography_sample_delivery_fixed_target")
        .unwrap();
    assert_eq!(
        cat.column_by_name("sample_dehydration_prevention")
            .unwrap()
            .values(),
        [Value::Bare("yes")]
    );
    let seq = block
        .category_by_name("entity_poly")
        .unwrap()
        .column_by_name("pdbx_seq_one_letter_code")
        .unwrap();
    if let Value::Bare(s) = seq.values()[0] {
        assert_eq!(s.len(), 20_000);
    } else {
        panic!("expected a bare 20 KB value");
    }
}

#[test]
fn unterminated_quote() {
    assert!(matches!(
        lex_err("_a 'no close\n"),
        MmcifError::UnterminatedQuote { .. }
    ));
}

#[test]
fn unterminated_text_field() {
    assert!(matches!(
        lex_err("_a\n;open but never closed\n"),
        MmcifError::UnterminatedTextField { .. }
    ));
}

#[test]
fn empty_input_yields_no_tokens() {
    assert_eq!(toks(""), vec![]);
    assert_eq!(toks("   \n # only a comment\n  \n"), vec![]);
}

// ───────────────────── structural parser ─────────────────────

use crate::parse;

fn perr(s: &str) -> MmcifError {
    parse(s).unwrap_err()
}

#[test]
fn parse_key_value_pairs() {
    let doc = parse("data_x\n_entry.id  1CRN\n_cell.length_a  40.0\n").unwrap();
    let block = doc.first_data_block().unwrap();
    assert_eq!(block.header(), "x");
    let entry = block.category_by_name("entry").unwrap();
    assert_eq!(entry.name(), "entry");
    assert_eq!(entry.row_count(), 1);
    assert_eq!(
        entry.column_by_name("id").unwrap().values(),
        [Value::Bare("1CRN")]
    );
    assert_eq!(
        block
            .category_by_name("cell")
            .unwrap()
            .column_by_name("length_a")
            .unwrap()
            .values(),
        [Value::Bare("40.0")]
    );
}

#[test]
fn parse_loop_columns_and_rows() {
    // 2 tags, 4 values -> 2 rows, distributed column-major.
    let doc = parse("data_x\nloop_\n_a.p\n_a.q\n1 2 3 4\n").unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("a")
        .unwrap();
    assert_eq!(cat.row_count(), 2);
    assert_eq!(cat.columns().len(), 2);
    assert_eq!(
        cat.column_by_name("p").unwrap().values(),
        [Value::Bare("1"), Value::Bare("3")]
    );
    assert_eq!(
        cat.column_by_name("q").unwrap().values(),
        [Value::Bare("2"), Value::Bare("4")]
    );
}

#[test]
fn parse_presence_markers_kept_raw() {
    let doc = parse("data_x\nloop_\n_a.p\n_a.q\n. ?\n").unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("a")
        .unwrap();
    assert_eq!(
        cat.column_by_name("p").unwrap().values(),
        [Value::Inapplicable]
    );
    assert_eq!(cat.column_by_name("q").unwrap().values(), [Value::Unknown]);
}

#[test]
fn parse_quoted_and_text_values() {
    let doc = parse("data_x\n_a.b  'has space'\n").unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("a")
        .unwrap();
    assert_eq!(
        cat.column_by_name("b").unwrap().values(),
        [Value::Quoted("has space")]
    );
}

#[test]
fn parse_multiple_blocks() {
    let doc = parse("data_a\n_x.y 1\ndata_b\n_p.q 2\n").unwrap();
    assert_eq!(doc.data_blocks().len(), 2);
    assert_eq!(doc.data_block(0).unwrap().header(), "a");
    assert_eq!(doc.data_block(1).unwrap().header(), "b");
    assert!(doc.data_block(2).is_none());
}

#[test]
fn parse_absent_category_is_none() {
    let doc = parse("data_x\n_a.b 1\n").unwrap();
    assert!(
        doc.first_data_block()
            .unwrap()
            .category_by_name("nope")
            .is_none()
    );
}

#[test]
fn err_value_without_tag() {
    assert!(matches!(
        perr("data_x\nhello\n"),
        MmcifError::ValueWithoutTag { .. }
    ));
}

#[test]
fn err_missing_value_at_eof() {
    assert!(matches!(
        perr("data_x\n_a.b\n"),
        MmcifError::MissingValue { .. }
    ));
}

#[test]
fn err_missing_value_tag_follows_tag() {
    // A tag whose value position holds another tag.
    assert!(matches!(
        perr("data_x\n_a.b\n_c.d 1\n"),
        MmcifError::MissingValue { .. }
    ));
}

#[test]
fn err_empty_loop() {
    assert!(matches!(
        perr("data_x\nloop_\n1 2\n"),
        MmcifError::EmptyLoop { .. }
    ));
}

#[test]
fn err_loop_value_count_mismatch() {
    assert!(matches!(
        perr("data_x\nloop_\n_a.p\n_a.q\n1 2 3\n"),
        MmcifError::LoopValueCountMismatch { .. }
    ));
}

#[test]
fn err_tag_before_data_block() {
    assert!(matches!(
        perr("_a.b c\n"),
        MmcifError::DataOutsideBlock { .. }
    ));
}

#[test]
fn err_save_frame_rejected() {
    assert!(matches!(
        perr("data_x\nsave_foo\n"),
        MmcifError::SaveFramesUnsupported { .. }
    ));
}

// Duplicates are errors, compared ignoring ASCII case: a second loop_ or block, a
// repeated pair, and a pair naming a loop's category.

#[test]
fn err_duplicate_block() {
    assert_eq!(
        perr("data_x\n_a.b 1\ndata_X\n_a.b 2\n"),
        MmcifError::DuplicateBlock { line: 3 }
    );
}

#[test]
fn err_duplicate_tag() {
    // Two key-value pairs, and two tags in one loop_ header.
    assert_eq!(
        perr("data_x\n_a.b 1\n_A.B 2\n"),
        MmcifError::DuplicateTag { line: 3 }
    );
    assert!(matches!(
        perr("data_x\nloop_\n_a.x\n_a.X\n1 2\n"),
        MmcifError::DuplicateTag { .. }
    ));
}

#[test]
fn err_mixed_category_loop() {
    assert!(matches!(
        perr("data_x\nloop_\n_atom_site.id\n_other.type_symbol\nC N\n"),
        MmcifError::MixedCategoryLoop { first, other, .. }
            if first == "atom_site" && other == "other"
    ));
    // The same category in another case is one category.
    let doc = parse("data_x\nloop_\n_a.x\n_A.y\n1 2\n").unwrap();
    assert_eq!(doc.first_data_block().unwrap().categories().len(), 1);
    // DDL1 tags carry no `.`, so they name no category to compare.
    let doc = parse("data_x\nloop_\n_atom_site_label\n_atom_site_fract_x\nC1 0.5\n").unwrap();
    assert_eq!(doc.first_data_block().unwrap().categories().len(), 1);
}

#[test]
fn err_duplicate_category() {
    for cif in [
        "data_x\nloop_\n_a.x\n1\nloop_\n_A.y\n2\n", // two loops
        "data_x\nloop_\n_a.x\n1\n2\n_a.y 3\n",      // a loop, then a pair
        "data_x\n_a.y 3\nloop_\n_a.x\n1\n",         // a pair, then a loop
    ] {
        assert!(
            matches!(perr(cif), MmcifError::DuplicateCategory { .. }),
            "{cif}"
        );
    }
}

#[test]
fn same_names_allowed_where_not_duplicates() {
    // Pairs of one category may be interleaved with other items (CIF 1.1 §7), and
    // another block may reuse every name.
    let doc = parse("data_x\n_a.x 1\n_b.y 2\n_a.z 3\ndata_y\n_a.x 4\n").unwrap();
    let a = doc
        .first_data_block()
        .unwrap()
        .category_by_name("a")
        .unwrap();
    assert_eq!(a.columns().len(), 2);
    assert_eq!(a.row_count(), 1);
    assert_eq!(doc.data_blocks().len(), 2);
}

#[test]
fn lookups_ignore_case() {
    let doc = parse("data_x\nloop_\n_Atom_Site.Cartn_X\n1.0\n").unwrap();
    let block = doc.first_data_block().unwrap();
    let cat = block.category_by_name("atom_site").unwrap();
    assert_eq!(cat.column_by_name("cartn_x").unwrap().item(), "Cartn_X");
    assert!(block.category_by_name("ATOM_SITE").is_some());
}

// ─────────────────── _atom_site -> AtomArray bridge ───────────────────

use crate::atom_array;
use foldparse_model::RES_ID_NULL;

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

/// A one-loop `_atom_site` fixture: `tags` (item names, whitespace-separated) and
/// one line per row. Each mandatory item not in `tags` is added as a leading column
/// of `.`, so a fixture names only the items it is about.
fn atom_site(tags: &str, rows: &[&str]) -> String {
    let given: Vec<&str> = tags.split_whitespace().collect();
    let added: Vec<&str> = MANDATORY
        .iter()
        .copied()
        .filter(|m| !given.contains(m))
        .collect();
    let mut cif = String::from("data_x\nloop_\n");
    for item in added.iter().chain(&given) {
        cif.push_str("_atom_site.");
        cif.push_str(item);
        cif.push('\n');
    }
    for row in rows {
        for _ in &added {
            cif.push_str(". ");
        }
        cif.push_str(row);
        cif.push('\n');
    }
    cif
}

const ATOM_SITE_MINI: &str = "\
data_x
loop_
_atom_site.group_PDB
_atom_site.id
_atom_site.type_symbol
_atom_site.label_atom_id
_atom_site.label_alt_id
_atom_site.label_comp_id
_atom_site.label_asym_id
_atom_site.label_entity_id
_atom_site.label_seq_id
_atom_site.auth_asym_id
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
ATOM 1 n CA . ala A 1 1 A 1.0 2.0 3.0
HETATM 2 o O . HOH B 2 . B 4.0 5.0 6.0
";

#[test]
fn atom_array_from_loop() {
    let doc = parse(ATOM_SITE_MINI).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    let arr = atom_array(cat).unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr.coord_x(), &[1.0f64, 4.0]);
    assert_eq!(arr.coord_z(), &[3.0f64, 6.0]);
    // type_symbol and label_comp_id upper-cased: n -> N, o -> O, ala -> ALA.
    assert_eq!(arr.element().to_vec(), ["N", "O"]);
    assert_eq!(arr.res_name().to_vec(), ["ALA", "HOH"]);
    assert_eq!(arr.chain_id().to_vec(), ["A", "B"]);
    // group_PDB: ATOM -> false, HETATM -> true.
    assert_eq!(arr.hetero(), &[false, true]);
    // label_seq_id: 1 present; `.` -> NULL/absent.
    assert_eq!(arr.res_id(), &[1, RES_ID_NULL]);
    assert_eq!(arr.res_id_present(), &[true, false]);
    // occupancy absent -> AtomWorks default 1.0.
    assert_eq!(arr.occupancy(), &[1.0f64, 1.0]);
}

#[test]
fn bare_bracket_values_in_another_category_leave_atom_site_read() {
    // A two-line input, then the same lines beside an `_atom_site`, as a design
    // pipeline writes them.
    let doc = parse("data_t\n_x.remove_ccds   []\n").unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("x")
        .unwrap();
    assert_eq!(
        cat.column_by_name("remove_ccds").unwrap().values(),
        [Value::Bare("[]")]
    );
    let text = alloc::format!(
        "{ATOM_SITE_MINI}_mpnn_input.remove_ccds          []\n\
         _mpnn_input.undesired_res_names  []\n"
    );
    let doc = parse(&text).unwrap();
    let block = doc.first_data_block().unwrap();
    let arr = atom_array(block.category_by_name("atom_site").unwrap()).unwrap();
    assert_eq!(arr.len(), 2);
    let mpnn = block.category_by_name("mpnn_input").unwrap();
    assert_eq!(
        mpnn.column_by_name("undesired_res_names").unwrap().values(),
        [Value::Bare("[]")]
    );
}

/// `atom_array` on the first block's `_atom_site`, as a `Result`.
fn try_atoms(cif: &str) -> crate::Result<crate::AtomArray> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    atom_array(cat)
}

#[test]
fn a_charge_that_is_not_a_finite_number_reads_0() {
    let cif = atom_site(
        "Cartn_x Cartn_y Cartn_z pdbx_formal_charge",
        &["1 2 3 1", "1 2 3 nan", "1 2 3 inf", "1 2 3 x", "1 2 3 ?"],
    );
    assert_eq!(
        try_atoms(&cif).unwrap().charge(),
        &[1.0, 0.0, 0.0, 0.0, 0.0]
    );
}

#[test]
fn atom_array_missing_required_coord_errors() {
    let cif = atom_site("Cartn_y Cartn_z", &["2.0 3.0"]);
    assert!(matches!(
        try_atoms(&cif),
        Err(MmcifError::MissingColumn { column: "Cartn_x" })
    ));
}

#[test]
fn atom_array_unusable_coordinate_errors() {
    for bad in ["?", ".", "abc", "NaN", "inf", "1e999"] {
        for (column, cells) in [
            ("Cartn_x", format!("{bad} 2.0 3.0")),
            ("Cartn_y", format!("1.0 {bad} 3.0")),
            ("Cartn_z", format!("1.0 2.0 {bad}")),
        ] {
            let cif = atom_site("Cartn_x Cartn_y Cartn_z", &["1.0 2.0 3.0", &cells]);
            assert_eq!(
                try_atoms(&cif),
                Err(MmcifError::InvalidValue { column, row: 1 }),
                "{column} = {bad}"
            );
        }
    }
}

/// The tags of the numeric case table: x, y, z, occupancy, B.
const NUMBERS: &str = "Cartn_x Cartn_y Cartn_z occupancy B_iso_or_equiv";

#[test]
fn atom_array_null_occupancy_and_b_default_and_numbers_read_as_written() {
    for (row, occ, b) in [
        ("1 2 3 . ?", 1.0, 0.0),
        ("1 2 3 ? .", 1.0, 0.0),
        // A CIF 1.1 standard uncertainty is dropped.
        ("1 2 3 1.0(2) 20.5(13)", 1.0, 20.5),
        // Range is not checked.
        ("1 2 3 2.0 -5", 2.0, -5.0),
        ("1 2 3 -0.5 1e2", -0.5, 100.0),
    ] {
        let arr = try_atoms(&atom_site(NUMBERS, &[row])).unwrap();
        assert_eq!(arr.occupancy(), &[occ], "{row}");
        assert_eq!(arr.b_factor(), &[b], "{row}");
    }
    let arr = try_atoms(&atom_site(NUMBERS, &["1.5(2) 2 3(10) 1 1"])).unwrap();
    assert_eq!((arr.coord_x(), arr.coord_z()), (&[1.5][..], &[3.0][..]));
    // An absent occupancy or B column is its default.
    let arr = try_atoms(&atom_site("Cartn_x Cartn_y Cartn_z", &["1 2 3"])).unwrap();
    assert_eq!((arr.occupancy(), arr.b_factor()), (&[1.0][..], &[0.0][..]));
}

#[test]
fn atom_array_unresolved_atom_reads_with_nan_coordinates() {
    // An unresolved atom in AtomWorks' column order, after a resolved atom.
    let cif = "data_x\nloop_\n\
        _atom_site.group_PDB\n_atom_site.type_symbol\n_atom_site.label_atom_id\n\
        _atom_site.label_alt_id\n_atom_site.label_comp_id\n_atom_site.label_asym_id\n\
        _atom_site.label_entity_id\n_atom_site.label_seq_id\n_atom_site.pdbx_PDB_ins_code\n\
        _atom_site.auth_seq_id\n_atom_site.auth_comp_id\n_atom_site.auth_asym_id\n\
        _atom_site.auth_atom_id\n_atom_site.B_iso_or_equiv\n_atom_site.occupancy\n\
        _atom_site.pdbx_formal_charge\n_atom_site.mpnn_designed_residue_mask\n\
        _atom_site.mpnn_temperature\n_atom_site.Cartn_x\n_atom_site.Cartn_y\n\
        _atom_site.Cartn_z\n_atom_site.pdbx_PDB_model_num\n_atom_site.id\n\
        ATOM O O . GLN B 1 219 . 219 GLN B O 12.5 1.0 ? False 0.1 1.5 2.5 3.5 1 1864\n\
        ATOM O OXT . GLN B 1 219 . 219 GLN B OXT nan 0.0 ? False 0.1 nan nan nan 1 1865\n";
    let arr = try_atoms(cif).unwrap();
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let nan = f64::NAN.to_bits();
    assert_eq!(bits(arr.coord_x()), [1.5_f64.to_bits(), nan]);
    assert_eq!(bits(arr.coord_y()), [2.5_f64.to_bits(), nan]);
    assert_eq!(bits(arr.coord_z()), [3.5_f64.to_bits(), nan]);
    assert_eq!(bits(arr.b_factor()), [12.5_f64.to_bits(), nan]);
    assert_eq!(arr.occupancy(), &[1.0, 0.0]);

    // Any case of the token, any spelling of a zero occupancy, and a finite B. A quoted
    // number or token is read as the bare one is.
    for row in [
        "NaN NAN nan 0 7.5",
        "nan nan nan 0.00 nan",
        "Nan nan nan -0 nan",
        "'nan' \"nan\" nan '0' 'nan'",
    ] {
        let arr = try_atoms(&atom_site(NUMBERS, &["1 2 3 1 1", row])).unwrap();
        assert!(
            arr.coord_x()[1].is_nan() && arr.coord_z()[1].is_nan(),
            "{row}"
        );
        assert_eq!(bits(arr.coord_y())[1], nan, "{row}");
    }
}

/// Two chains as PDB-REDO writes them where a TLS group's refinement diverged (3r3j,
/// 7apr): every B of chain E is the token `NaN`, its coordinates and occupancy sound.
const NAN_B_CHAIN: &str = "data_3r3j_like\nloop_\n\
    _atom_site.group_PDB\n_atom_site.id\n_atom_site.type_symbol\n_atom_site.label_atom_id\n\
    _atom_site.label_alt_id\n_atom_site.label_comp_id\n_atom_site.label_asym_id\n\
    _atom_site.label_entity_id\n_atom_site.label_seq_id\n_atom_site.pdbx_PDB_ins_code\n\
    _atom_site.Cartn_x\n_atom_site.Cartn_y\n_atom_site.Cartn_z\n_atom_site.occupancy\n\
    _atom_site.B_iso_or_equiv\n_atom_site.pdbx_formal_charge\n_atom_site.auth_seq_id\n\
    _atom_site.auth_asym_id\n_atom_site.pdbx_PDB_model_num\n\
    ATOM 18391 C C . LYS D 4 212 ? 12.715 -4.208 31.880 1.00 88.42 ? 212 D 1\n\
    ATOM 18392 N N . MET E 5 1 ? 40.112 17.930 -6.204 1.00 NaN ? 1 E 1\n\
    ATOM 18393 C CA . MET E 5 1 ? 41.208 18.851 -6.611 1.00 NaN ? 1 E 1\n\
    ATOM 18394 C C . MET E 5 1 ? 42.497 18.072 -6.884 1.00 NaN ? 1 E 1\n\
    HETATM 18395 O O . HOH F 6 . ? 8.316 2.507 27.144 1.00 51.07 ? 301 D 1\n";

#[test]
fn atom_array_reads_a_nan_b_on_a_resolved_atom() {
    let nan = f64::NAN.to_bits();
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    let arr = try_atoms(NAN_B_CHAIN).unwrap();
    let (b1, b2) = (88.42_f64.to_bits(), 51.07_f64.to_bits());
    assert_eq!(bits(arr.b_factor()), [b1, nan, nan, nan, b2]);
    assert_eq!(arr.coord_x()[1].to_bits(), 40.112_f64.to_bits());
    assert_eq!(arr.occupancy(), &[1.0; 5]);
    // Any case of the token, quoted or bare, beside finite coordinates.
    for row in ["1 2 3 1 nan", "1 2 3 1 NaN", "1 2 3 0 NAN", "1 2 3 1 'nan'"] {
        let arr = try_atoms(&atom_site(NUMBERS, &["1 2 3 1 1", row])).unwrap();
        assert_eq!(bits(arr.b_factor()), [1.0_f64.to_bits(), nan], "{row}");
        assert_eq!(arr.coord_x(), &[1.0, 1.0], "{row}");
    }
    // The models read and the rows read, with a second model.
    let two = alloc::format!(
        "{NAN_B_CHAIN}ATOM 18396 N N . MET E 5 1 ? 40.101 17.925 -6.199 1.00 NaN ? 1 E 2\n"
    );
    let models = try_models(&two).unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(bits(models[0].atoms.b_factor()), bits(arr.b_factor()));
    assert_eq!(bits(models[1].atoms.b_factor()), [nan]);
    let rows = try_rows(&two).unwrap();
    assert_eq!(bits(rows.b_factor()), [b1, nan, nan, nan, b2, nan]);
}

#[test]
fn atom_array_number_it_cannot_use_names_column_and_row() {
    for (row, column) in [
        // A NaN that is not an unresolved atom.
        ("nan 2 3 0 1", "Cartn_x"),
        ("1 nan nan 0 1", "Cartn_y"),
        ("1 2 nan 0 1", "Cartn_z"),
        ("nan nan nan 0.5 1", "Cartn_x"),
        ("nan nan nan . 1", "Cartn_x"),
        ("nan nan nan ? 1", "Cartn_x"),
        ("nan nan nan -1 1", "Cartn_x"),
        ("nan nan nan nan nan", "occupancy"),
        ("1 2 3 nan 1", "occupancy"),
        // A NaN B makes no atom unresolved.
        ("nan 2 3 1 nan", "Cartn_x"),
        ("1 2 nan 0 nan", "Cartn_z"),
        // B takes the token only: signed or infinite is refused.
        ("1 2 3 1 -nan", "B_iso_or_equiv"),
        ("1 2 3 1 +NaN", "B_iso_or_equiv"),
        ("1 2 3 1 nan(1)", "B_iso_or_equiv"),
        ("1 2 3 1 inf", "B_iso_or_equiv"),
        // Not the token: signed, infinite or padded with a payload.
        ("-nan -nan -nan 0 1", "Cartn_x"),
        ("+nan nan nan 0 1", "Cartn_x"),
        ("nan(1) nan nan 0 1", "Cartn_x"),
        ("inf inf inf 0 1", "Cartn_x"),
        ("1 infinity 3 1 1", "Cartn_y"),
        // Garbage in occupancy or B.
        ("1 2 3 abc 1", "occupancy"),
        ("1 2 3 1,5 1", "occupancy"),
        ("1 2 3 inf 1", "occupancy"),
        ("1 2 3 1 abc", "B_iso_or_equiv"),
        ("1 2 3 1 -inf", "B_iso_or_equiv"),
        ("1 2 3 1 1e999", "B_iso_or_equiv"),
        // A quoted `.` or `?` is text, not a null.
        ("1 2 3 '.' 1", "occupancy"),
        ("1 2 3 1 \"?\"", "B_iso_or_equiv"),
        ("'.' 2 3 1 1", "Cartn_x"),
        // A standard uncertainty that is not one or more digits.
        ("1 2 3 1.0() 1", "occupancy"),
        ("1 2 3 1.0(a) 1", "occupancy"),
        ("1 2 3 (2) 1", "occupancy"),
        ("1 2 3 1 1.0(2", "B_iso_or_equiv"),
    ] {
        assert_eq!(
            try_atoms(&atom_site(NUMBERS, &["1 2 3 1 1", row])),
            Err(MmcifError::InvalidValue { column, row: 1 }),
            "{row}"
        );
    }
    // With no occupancy column, every row reads 1.0, so no atom is unresolved.
    assert_eq!(
        try_atoms(&atom_site("Cartn_x Cartn_y Cartn_z", &["nan nan nan"])),
        Err(MmcifError::InvalidValue {
            column: "Cartn_x",
            row: 0
        })
    );
}

#[test]
fn atom_array_missing_mandatory_item_errors() {
    // Each dictionary-mandatory item, left out in turn, is named by the error; the
    // full set with only `.` values reads.
    assert!(try_atoms(&atom_site("Cartn_x Cartn_y Cartn_z", &["1.0 2.0 3.0"])).is_ok());
    for missing in MANDATORY {
        let tags: Vec<&str> = MANDATORY
            .iter()
            .copied()
            .filter(|&m| m != missing)
            .collect();
        let mut cif = String::from("data_x\nloop_\n");
        for item in tags.iter().chain(&["Cartn_x", "Cartn_y", "Cartn_z"]) {
            cif.push_str("_atom_site.");
            cif.push_str(item);
            cif.push('\n');
        }
        cif.push_str(&". ".repeat(tags.len()));
        cif.push_str("1.0 2.0 3.0\n");
        assert_eq!(
            try_atoms(&cif),
            Err(MmcifError::MissingColumn { column: missing }),
            "{missing}"
        );
    }
}

#[test]
fn atom_array_comp_id_upper_cased_like_element() {
    // One case rule for both: label_comp_id and type_symbol upper-cased, and no other
    // identity string touched.
    let a = kat_atoms(&atom_site(
        "type_symbol label_comp_id label_atom_id label_asym_id Cartn_x Cartn_y Cartn_z",
        &["fe sep ca b 1.0 2.0 3.0"],
    ));
    assert_eq!(a.element().get(0), Some("FE"));
    assert_eq!(a.res_name().get(0), Some("SEP"));
    assert_eq!(a.atom_name().get(0), Some("ca"));
    assert_eq!(a.chain_id().get(0), Some("b"));
}

#[test]
fn atom_array_malformed_label_seq_id_errors() {
    // `.` and `?` are absent; a value that is not an i32, or is the reserved
    // RES_ID_NULL, is an error at its row.
    let read = |v: &str| {
        try_atoms(&atom_site(
            "label_seq_id Cartn_x Cartn_y Cartn_z",
            &["1 0.0 0.0 0.0", &alloc::format!("{v} 0.0 0.0 0.0")],
        ))
    };
    for absent in [".", "?"] {
        let a = read(absent).unwrap();
        assert_eq!(a.res_id(), &[1, RES_ID_NULL], "{absent}");
        assert_eq!(a.res_id_present(), &[true, false], "{absent}");
    }
    assert_eq!(read("+7").unwrap().res_id(), &[1, 7]);
    for bad in ["A", "1.5", "2147483648", "-2147483648", "'1 2'", "1A"] {
        assert_eq!(
            read(bad),
            Err(MmcifError::InvalidValue {
                column: "label_seq_id",
                row: 1
            }),
            "{bad}"
        );
    }
}

// ─────────────────── _atom_site -> one AtomArray per model ───────────────────

use crate::{MAX_MODELS, atom_array_models};

/// `atom_array_models` on the first block's `_atom_site`.
fn try_models(cif: &str) -> crate::Result<Vec<crate::Model>> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    atom_array_models(cat)
}

/// `atom_array_models_with_limits` on the first block's `_atom_site`.
fn try_models_with(cif: &str, limits: crate::Limits) -> crate::Result<Vec<crate::Model>> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    crate::atom_array_models_with_limits(cat, limits)
}

/// A fixture of one row per model number in `nums`, row `i` at x = `i`.
fn with_model_nums(nums: &[&str]) -> String {
    let rows: Vec<String> = nums
        .iter()
        .enumerate()
        .map(|(i, num)| alloc::format!("{num} {i}.0 0.0 0.0"))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    atom_site("pdbx_PDB_model_num Cartn_x Cartn_y Cartn_z", &rows)
}

/// Each model's number and the x of its rows.
/// `(number, row)` of a [`ModelError::NonContiguousModel`] refusal, which another crate
/// cannot build, so a test compares what it carries.
fn non_contiguous(error: &MmcifError) -> Option<(i32, usize)> {
    match error {
        MmcifError::Model(ModelError::NonContiguousModel { number, row, .. }) => {
            Some((*number, *row))
        }
        _ => None,
    }
}

fn model_xs(models: &[crate::Model]) -> Vec<(i32, Vec<f64>)> {
    models
        .iter()
        .map(|m| (m.number, m.atoms.coord_x().to_vec()))
        .collect()
}

#[test]
fn atom_array_models_groups_rows_by_number() {
    let read = |nums: &[&str]| model_xs(&try_models(&with_model_nums(nums)).unwrap());
    assert_eq!(
        read(&["1", "1", "2", "2"]),
        [(1, vec![0.0, 1.0]), (2, vec![2.0, 3.0])]
    );
    // A model is a maximal run: a number that comes back is refused, not merged.
    for (nums, number) in [(["1", "2", "1", "2"], 1), (["2", "1", "2", "1"], 2)] {
        assert_eq!(
            non_contiguous(&try_models(&with_model_nums(&nums)).unwrap_err()),
            Some((number, 2)),
            "{nums:?}"
        );
    }
    // Models in file order.
    assert_eq!(read(&["2", "1"]), [(2, vec![0.0]), (1, vec![1.0])]);
    // Any i32 is a model number.
    assert_eq!(
        read(&["-2147483648", "0", "+2147483647"]),
        [(i32::MIN, vec![0.0]), (0, vec![1.0]), (i32::MAX, vec![2.0])]
    );
}

#[test]
fn atom_array_models_refuses_a_bad_model_number() {
    for bad in [".", "?", "abc", "1.5", "2147483648", "-2147483649"] {
        assert_eq!(
            try_models(&with_model_nums(&["1", bad])),
            Err(MmcifError::InvalidValue {
                column: "pdbx_PDB_model_num",
                row: 1
            }),
            "{bad}"
        );
    }
}

#[test]
fn atom_array_models_one_model_is_atom_array() {
    // No model column, no rows, or one number: one model, as atom_array reads it.
    let absent = atom_site("Cartn_x Cartn_y Cartn_z", &["1.0 2.0 3.0", "4.0 5.0 6.0"]);
    let one = with_model_nums(&["7", "7", "7"]);
    let empty = with_model_nums(&[]);
    for (cif, num, assumed) in [(&absent, 1, true), (&one, 7, false), (&empty, 1, true)] {
        let flat = try_atoms(cif).unwrap();
        assert_eq!(
            try_models(cif).unwrap(),
            vec![crate::Model::new(num, assumed, flat)]
        );
    }
    assert_eq!(try_atoms(&empty).unwrap().len(), 0);
}

/// `model_column` on the first block's `_atom_site`.
fn try_model_column(cif: &str) -> Option<Vec<i32>> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    crate::model_column(cat).unwrap()
}

/// `atom_array_rows` on the first block's `_atom_site`, as a `Result`.
fn try_rows(cif: &str) -> crate::Result<crate::AtomArray> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    crate::atom_array_rows(cat)
}

#[test]
fn atom_array_refuses_an_ensemble_and_atom_array_rows_reads_every_row() {
    // Three models in runs, counted once each.
    let three = with_model_nums(&["1", "2", "2", "3", "3"]);
    assert_eq!(
        try_atoms(&three),
        Err(MmcifError::MultipleModels { models: 3 })
    );
    // A first model of one row: no later row repeats its number.
    assert_eq!(
        try_atoms(&with_model_nums(&["1", "2", "2"])),
        Err(MmcifError::MultipleModels { models: 2 })
    );
    let rows = try_rows(&three).unwrap();
    assert_eq!(rows.coord_x(), [0.0, 1.0, 2.0, 3.0, 4.0]);
    assert_eq!(
        try_models(&three).unwrap().len(),
        3,
        "atom_array_models still reads every model"
    );
    // A number that comes back is refused by atom_array, where the raw layer reads
    // every row with its number.
    let back = with_model_nums(&["1", "2", "1", "3", "2"]);
    assert_eq!(non_contiguous(&try_atoms(&back).unwrap_err()), Some((1, 2)));
    assert_eq!(
        try_rows(&back).unwrap().coord_x(),
        [0.0, 1.0, 2.0, 3.0, 4.0]
    );
    assert_eq!(try_model_column(&back), Some(vec![1, 2, 1, 3, 2]));
    assert_eq!(
        MmcifError::MultipleModels { models: 3 }.to_string(),
        "_atom_site holds 3 models: an ensemble, read one with atom_array_model, every \
         one with atom_array_models, or every row with atom_array_rows and model_column"
    );
    // A model number that is not one is refused by atom_array too, not ignored.
    for bad in [".", "?", "x", "1.5"] {
        assert_eq!(
            try_atoms(&with_model_nums(&["1", bad])),
            Err(MmcifError::InvalidValue {
                column: "pdbx_PDB_model_num",
                row: 1
            }),
            "{bad}"
        );
        assert!(try_rows(&with_model_nums(&["1", bad])).is_ok(), "{bad}");
    }
    // One number, however many rows, is one model, read whole.
    assert_eq!(
        try_atoms(&with_model_nums(&["4", "4"])).unwrap(),
        try_rows(&with_model_nums(&["4", "4"])).unwrap()
    );
}

#[test]
fn atom_array_models_copies_every_column() {
    let cif = atom_site(
        "group_PDB id type_symbol label_atom_id label_alt_id label_comp_id label_asym_id \
         label_entity_id label_seq_id auth_seq_id auth_asym_id pdbx_PDB_ins_code \
         Cartn_x Cartn_y Cartn_z occupancy B_iso_or_equiv pdbx_formal_charge \
         pdbx_PDB_model_num",
        &[
            "ATOM 1 N N A ALA A 1 1 10 B ? 1.0 2.0 3.0 0.5 9.0 1 1",
            "ATOM 3 C CA B GLY A 1 2 11 B ? 7.0 8.0 9.0 0.5 7.0 0 1",
            "HETATM 2 O O . HOH C 2 . 20 D X 4.0 5.0 6.0 1.0 8.0 -1 2",
        ],
    );
    let models = try_models(&cif).unwrap();
    let flat = try_rows(&cif).unwrap();
    assert_eq!(models.len(), 2);
    // Model 1 is rows 0 and 1, model 2 is row 2: each column at those rows.
    for (crate::Model { atoms: model, .. }, rows) in models.iter().zip([[0, 1].as_slice(), &[2]]) {
        let strings = |get: fn(&crate::AtomArray) -> &foldparse_model::StringColumn| {
            (
                get(model).to_vec(),
                rows.iter()
                    .map(|&i| String::from(get(&flat).get(i).unwrap()))
                    .collect::<Vec<_>>(),
            )
        };
        let floats = |get: fn(&crate::AtomArray) -> &[f64]| {
            (
                get(model).to_vec(),
                rows.iter().map(|&i| get(&flat)[i]).collect::<Vec<_>>(),
            )
        };
        for get in [
            crate::AtomArray::chain_id,
            crate::AtomArray::res_name,
            crate::AtomArray::atom_name,
            crate::AtomArray::element,
            crate::AtomArray::label_entity_id,
            crate::AtomArray::auth_seq_id,
            crate::AtomArray::atom_id,
            crate::AtomArray::ins_code,
            crate::AtomArray::alt_id,
            crate::AtomArray::auth_asym_id,
        ] {
            let (got, want) = strings(get);
            assert_eq!(got, want);
        }
        for get in [
            crate::AtomArray::coord_x,
            crate::AtomArray::coord_y,
            crate::AtomArray::coord_z,
            crate::AtomArray::b_factor,
            crate::AtomArray::occupancy,
            crate::AtomArray::charge,
        ] {
            let (got, want) = floats(get);
            assert_eq!(got, want);
        }
        let ids: Vec<i32> = rows.iter().map(|&i| flat.res_id()[i]).collect();
        assert_eq!(model.res_id(), ids.as_slice());
        let present: Vec<bool> = rows.iter().map(|&i| flat.res_id_present()[i]).collect();
        assert_eq!(model.res_id_present(), present.as_slice());
        let hetero: Vec<bool> = rows.iter().map(|&i| flat.hetero()[i]).collect();
        assert_eq!(model.hetero(), hetero.as_slice());
    }
}

#[test]
fn atom_array_models_caps_the_model_count() {
    // One atom per model costs a whole array per atom, so the count is capped.
    let nums: Vec<String> = (1..=MAX_MODELS + 1)
        .map(|i| alloc::format!("{i}"))
        .collect();
    let nums: Vec<&str> = nums.iter().map(String::as_str).collect();
    assert_eq!(
        try_models(&with_model_nums(&nums)),
        Err(MmcifError::TooManyModels { max: MAX_MODELS })
    );
    // The cap itself reads, and many rows of few models are not capped.
    assert_eq!(
        try_models(&with_model_nums(&nums[..MAX_MODELS]))
            .unwrap()
            .len(),
        MAX_MODELS
    );
    let few: Vec<&str> = (0..=MAX_MODELS)
        .map(|i| nums[usize::from(i > MAX_MODELS / 2)])
        .collect();
    assert_eq!(try_models(&with_model_nums(&few)).unwrap().len(), 2);
    // atom_array counts past the cap too: more than max_models is TooManyModels.
    assert_eq!(
        try_atoms(&with_model_nums(&nums)),
        Err(MmcifError::TooManyModels { max: MAX_MODELS })
    );
    // Raised by one, the limit reads what the default refused.
    let raised = crate::Limits {
        max_models: MAX_MODELS + 1,
        ..crate::Limits::default()
    };
    assert_eq!(
        try_models_with(&with_model_nums(&nums), raised)
            .unwrap()
            .len(),
        MAX_MODELS + 1
    );
}

#[test]
fn a_lowered_model_limit_refuses_what_the_default_reads() {
    let three = with_model_nums(&["1", "2", "3"]);
    assert_eq!(try_models(&three).unwrap().len(), 3);
    let limits = |max_models| crate::Limits {
        max_models,
        ..crate::Limits::default()
    };
    assert_eq!(try_models_with(&three, limits(3)).unwrap().len(), 3);
    assert_eq!(
        try_models_with(&three, limits(2)).unwrap_err().to_string(),
        "_atom_site reached 3 models, over max_models (2); not counted further"
    );
}

// ───────────────── _atom_site -> one model by selector ─────────────────

use crate::ModelSelector;
use core::num::NonZeroUsize;

fn nth(k: usize) -> ModelSelector {
    ModelSelector::Nth(NonZeroUsize::new(k).unwrap())
}

fn nth_from_last(k: usize) -> ModelSelector {
    ModelSelector::NthFromLast(NonZeroUsize::new(k).unwrap())
}

/// `atom_array_model` on the first block's `_atom_site`.
fn try_model(cif: &str, selector: ModelSelector) -> crate::Result<crate::Model> {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    crate::atom_array_model(cat, selector)
}

/// The number and the x of the rows of the model `selector` names in `nums`' fixture.
fn model_at(nums: &[&str], selector: ModelSelector) -> (i32, Vec<f64>) {
    let model = try_model(&with_model_nums(nums), selector).unwrap();
    (model.number, model.atoms.coord_x().to_vec())
}

fn not_found(selector: ModelSelector, present: &[i32]) -> MmcifError {
    MmcifError::ModelNotFound {
        selector,
        present: present.to_vec(),
    }
}

/// Every selector shape, for a file refused whichever model it is asked for.
fn every_selector() -> [ModelSelector; 6] {
    [
        ModelSelector::Only,
        ModelSelector::Number(1),
        ModelSelector::Number(2),
        nth(1),
        nth_from_last(1),
        nth(2),
    ]
}

#[test]
fn a_model_is_chosen_by_number_or_by_position() {
    // Model 30 is listed first: position and number differ.
    let nums = ["30", "1", "2", "3"];
    assert_eq!(model_at(&nums, nth(1)), (30, vec![0.0]));
    assert_eq!(model_at(&nums, nth(2)), (1, vec![1.0]));
    assert_eq!(model_at(&nums, ModelSelector::Number(1)), (1, vec![1.0]));
    assert_eq!(model_at(&nums, nth_from_last(1)), (3, vec![3.0]));
    assert_eq!(model_at(&nums, ModelSelector::Number(30)), (30, vec![0.0]));
}

#[test]
fn a_file_with_no_model_1_does_not_answer_number_1() {
    let cif = with_model_nums(&["21", "22", "23", "24"]);
    let selector = ModelSelector::Number(1);
    let err = try_model(&cif, selector).unwrap_err();
    assert_eq!(err, not_found(selector, &[21, 22, 23, 24]));
    assert_eq!(
        err.to_string(),
        "_atom_site has no model numbered 1; its models, in file order: 21..24"
    );
    assert_eq!(model_at(&["21", "22"], nth(1)), (21, vec![0.0]));
    assert_eq!(
        not_found(nth_from_last(2), &[30, 1, 2, 3]).to_string(),
        "_atom_site has no model at position 2 from the last; its models, in file order: \
         30, 1..3"
    );
}

#[test]
fn a_number_that_comes_back_is_refused_for_every_selector_and_read_raw() {
    let cif = with_model_nums(&["1", "2", "1"]);
    for selector in every_selector() {
        assert_eq!(
            non_contiguous(&try_model(&cif, selector).unwrap_err()),
            Some((1, 2)),
            "{selector:?}"
        );
    }
    assert_eq!(
        non_contiguous(&try_models(&cif).unwrap_err()),
        Some((1, 2)),
        "atom_array_models"
    );
    // The raw layer still reads every row, with its number.
    assert_eq!(try_rows(&cif).unwrap().coord_x(), [0.0, 1.0, 2.0]);
    assert_eq!(try_model_column(&cif), Some(vec![1, 2, 1]));
    // Interleaved, the same.
    let cif = with_model_nums(&["2", "1", "2"]);
    for selector in every_selector() {
        assert_eq!(
            non_contiguous(&try_model(&cif, selector).unwrap_err()),
            Some((2, 2)),
            "{selector:?}"
        );
    }
    assert_eq!(try_rows(&cif).unwrap().len(), 3);
    assert_eq!(try_model_column(&cif), Some(vec![2, 1, 2]));
}

#[test]
fn selector_boundaries_on_three_models() {
    let nums = ["1", "2", "3"];
    let cif = with_model_nums(&nums);
    assert_eq!(model_at(&nums, nth(1)), (1, vec![0.0]));
    assert_eq!(model_at(&nums, nth(3)), (3, vec![2.0]));
    assert_eq!(model_at(&nums, nth_from_last(1)), (3, vec![2.0]));
    assert_eq!(model_at(&nums, nth_from_last(3)), (1, vec![0.0]));
    for selector in [
        nth(4),
        nth_from_last(4),
        nth_from_last(usize::MAX),
        nth(usize::MAX),
        ModelSelector::Number(0),
        ModelSelector::Number(-1),
        ModelSelector::Number(i32::MIN),
        ModelSelector::Number(i32::MAX),
    ] {
        assert_eq!(
            try_model(&cif, selector),
            Err(not_found(selector, &[1, 2, 3])),
            "{selector:?}"
        );
    }
    // Only refuses an ensemble, and names its models in file order.
    assert_eq!(
        try_model(&cif, ModelSelector::Only),
        Err(MmcifError::MultipleModels { models: 3 })
    );
}

#[test]
fn models_numbered_0_and_minus_1_are_read_by_number() {
    let nums = ["0", "-1"];
    assert_eq!(model_at(&nums, ModelSelector::Number(0)), (0, vec![0.0]));
    assert_eq!(model_at(&nums, ModelSelector::Number(-1)), (-1, vec![1.0]));
    assert_eq!(
        try_model(&with_model_nums(&nums), ModelSelector::Number(1)),
        Err(not_found(ModelSelector::Number(1), &[0, -1]))
    );
}

#[test]
fn one_model_and_an_absent_column() {
    let one = with_model_nums(&["1"]);
    assert_eq!(
        try_model(&one, ModelSelector::Number(2)),
        Err(not_found(ModelSelector::Number(2), &[1]))
    );
    let absent = atom_site("Cartn_x Cartn_y Cartn_z", &["1.0 2.0 3.0", "4.0 5.0 6.0"]);
    let empty = with_model_nums(&[]);
    for cif in [&absent, &empty] {
        for selector in [ModelSelector::Only, ModelSelector::Number(1), nth(1)] {
            let model = try_model(cif, selector).unwrap();
            assert_eq!(model.number, 1, "{selector:?}");
            assert!(model.number_assumed, "{selector:?}");
            assert_eq!(model.atoms, try_atoms(cif).unwrap(), "{selector:?}");
        }
        assert_eq!(
            try_model(cif, ModelSelector::Number(2)),
            Err(not_found(ModelSelector::Number(2), &[1]))
        );
    }
    // A number the file gives is not assumed, whatever it is.
    for num in ["1", "7"] {
        let model = try_model(&with_model_nums(&[num, num]), ModelSelector::Only).unwrap();
        assert!(!model.number_assumed, "{num}");
    }
}

#[test]
fn each_selector_gives_the_atom_array_models_entry() {
    let nums = ["30", "1", "2"];
    let cif = with_model_nums(&nums);
    let models = try_models(&cif).unwrap();
    assert_eq!(models.len(), 3);
    for (i, want) in models.iter().enumerate() {
        let from_last = models.len().saturating_sub(i);
        for selector in [
            ModelSelector::Number(want.number),
            nth(i.saturating_add(1)),
            nth_from_last(from_last),
        ] {
            assert_eq!(&try_model(&cif, selector).unwrap(), want, "{selector:?}");
        }
    }
}

#[test]
fn max_models_bounds_a_model_read_as_it_bounds_models() {
    let limits = |max_models| crate::Limits {
        max_models,
        ..crate::Limits::default()
    };
    let read = |cif: &str, max_models| {
        let doc = parse(cif).unwrap();
        let cat = doc
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap();
        crate::atom_array_model_with_limits(cat, nth(1), limits(max_models)).map(|m| m.number)
    };
    assert_eq!(read(&with_model_nums(&["1", "2"]), 2), Ok(1));
    let three = with_model_nums(&["1", "2", "3"]);
    assert_eq!(read(&three, 2), Err(MmcifError::TooManyModels { max: 2 }));
    // Run 2 is over the limit before the number comes back.
    let back = with_model_nums(&["1", "2", "1"]);
    assert_eq!(read(&back, 1), Err(MmcifError::TooManyModels { max: 1 }));
    assert_eq!(non_contiguous(&read(&back, 2).unwrap_err()), Some((1, 2)));
    // One model is a model whether numbered or not: a limit of 0 refuses each.
    let absent = atom_site("Cartn_x Cartn_y Cartn_z", &["1.0 2.0 3.0"]);
    for cif in [with_model_nums(&["7"]), with_model_nums(&[]), absent] {
        assert_eq!(read(&cif, 0), Err(MmcifError::TooManyModels { max: 0 }));
        assert!(read(&cif, 1).is_ok());
        let doc = parse(&cif).unwrap();
        let cat = doc
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap();
        assert_eq!(
            crate::atom_array_models_with_limits(cat, limits(0)).map(|m| m.len()),
            Err(MmcifError::TooManyModels { max: 0 })
        );
    }
}

#[test]
fn the_raw_layer_is_the_grouped_models_end_to_end() {
    let cif = with_model_nums(&["5", "5", "2", "9", "9", "9"]);
    let models = try_models(&cif).unwrap();
    let flat = try_rows(&cif).unwrap();
    let x: Vec<f64> = models
        .iter()
        .flat_map(|m| m.atoms.coord_x().to_vec())
        .collect();
    assert_eq!(x, flat.coord_x());
    let numbers: Vec<i32> = models
        .iter()
        .flat_map(|m| core::iter::repeat_n(m.number, m.atoms.len()))
        .collect();
    assert_eq!(Some(numbers), try_model_column(&cif));
}

// ─────────────────────────── writer ───────────────────────────

use crate::to_mmcif;

#[test]
fn writer_round_trips_model_and_is_idempotent() {
    let arr = atom_array(
        parse(ATOM_SITE_MINI)
            .unwrap()
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap(),
    )
    .unwrap();
    let text = to_mmcif(&arr, "x").unwrap();
    // Modelled-category equality: parse(write(a)) == a.
    let arr2 = atom_array(
        parse(&text)
            .unwrap()
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(arr, arr2);
    // Byte-idempotence: write(parse(write(a))) == write(a).
    assert_eq!(text, to_mmcif(&arr2, "x").unwrap());
}

#[test]
fn writer_says_model_1_on_every_row() {
    // An AtomArray is one model and holds no number: the last item written is
    // pdbx_PDB_model_num, 1 on every row, and the text reads back as that one model.
    let arr = kat_atoms(ATOM_SITE_MINI);
    let text = to_mmcif(&arr, "x").unwrap();
    assert!(
        text.ends_with(
            "_atom_site.auth_asym_id\n\
             _atom_site.pdbx_PDB_model_num\n\
             ATOM 1 N CA . ALA A 1 1 . 1 2 3 1 0 0 . A 1\n\
             HETATM 2 O O . HOH B 2 . . 4 5 6 1 0 0 . B 1\n\
             #\n"
        ),
        "{text}"
    );
    let doc = parse(&text).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    let nums = cat.column_by_name("pdbx_PDB_model_num").unwrap();
    assert_eq!(nums.values(), [Value::Bare("1"), Value::Bare("1")]);
    assert_eq!(
        try_models(&text).unwrap(),
        vec![crate::Model::new(1, false, arr)]
    );
    // No rows: the item is declared and the file is still one model.
    let empty = kat_atoms(&with_model_nums(&[]));
    let text = to_mmcif(&empty, "x").unwrap();
    assert!(
        text.ends_with("_atom_site.pdbx_PDB_model_num\n#\n"),
        "{text}"
    );
    assert_eq!(
        try_models(&text).unwrap(),
        vec![crate::Model::new(1, true, empty)]
    );
}

#[test]
fn writer_quotes_spaced_values() {
    // A label_comp_id with a space must be quoted to survive the round-trip.
    let cif = atom_site(
        "label_comp_id Cartn_x Cartn_y Cartn_z",
        &["'A B' 1.0 2.0 3.0"],
    );
    let arr = atom_array(
        parse(&cif)
            .unwrap()
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(arr.res_name().get(0), Some("A B"));
    let text = to_mmcif(&arr, "x").unwrap();
    assert!(
        text.contains("'A B'"),
        "spaced value must be quoted:\n{text}"
    );
    let arr2 = atom_array(
        parse(&text)
            .unwrap()
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(arr, arr2);
}

/// One atom whose `label_atom_id` is `name` and whose `x` coordinate is `x`.
fn one_atom(name: &str, x: f64) -> crate::AtomArray {
    use foldparse_model::{AtomArrayBuilder, Hierarchy, StringColumn};
    let s = |v: &str| StringColumn::from_str_iter([v]).unwrap();
    AtomArrayBuilder {
        n: 1,
        chain_id: s("A"),
        res_id: vec![1],
        res_id_present: vec![true],
        res_name: s("ALA"),
        atom_name: s(name),
        element: s("C"),
        hetero: vec![false],
        coord_x: vec![x],
        coord_y: vec![2.0],
        coord_z: vec![3.0],
        b_factor: vec![0.0],
        occupancy: vec![1.0],
        charge: vec![0.0],
        label_entity_id: s("1"),
        auth_seq_id: s("1"),
        atom_id: s("1"),
        ins_code: s(""),
        alt_id: s(""),
        auth_asym_id: s("A"),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

#[test]
fn writer_refuses_an_unwritable_block_name() {
    use crate::MmcifWriteError;
    let arr = one_atom("CA", 1.0);
    for block in ["", "a b", "a\tb", "a\nb", "a\rb", "a\u{7}b", "caf\u{e9}"] {
        assert_eq!(
            to_mmcif(&arr, block),
            Err(MmcifWriteError::InvalidBlockName),
            "{block:?}"
        );
    }
    assert!(to_mmcif(&arr, &"x".repeat(crate::MAX_CODE_LEN)).is_ok());
    assert!(to_mmcif(&arr, &"x".repeat(crate::MAX_CODE_LEN + 1)).is_err());
}

#[test]
fn writer_refuses_values_it_cannot_carry() {
    use crate::MmcifWriteError;
    let forged = "x\n;\nHETATM 99 ZN ZN . ZN A . . 9 9 9 1 0 0 1 A\n;tail";
    for name in [
        forged,
        "a\nb",
        "\n",
        "a\rb",
        "a\u{7}b",
        "a\u{b}b",
        "caf\u{e9}",
        "a' b\" c",
    ] {
        assert_eq!(
            to_mmcif(&one_atom(name, 1.0), "x"),
            Err(MmcifWriteError::UnwritableValue {
                column: "label_atom_id",
                row: 0
            }),
            "{name:?}"
        );
    }
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            to_mmcif(&one_atom("CA", x), "x"),
            Err(MmcifWriteError::UnwritableValue {
                column: "Cartn_x",
                row: 0
            })
        );
    }
}

/// A resolved atom then one with coordinates `xyz`, occupancy `occ` and B `b`.
fn two_atoms(xyz: [f64; 3], occ: f64, b: f64) -> crate::AtomArray {
    charged_atoms(xyz, occ, b, 0.0)
}

/// [`two_atoms`], the second atom with charge `charge`.
fn charged_atoms(xyz: [f64; 3], occ: f64, b: f64, charge: f64) -> crate::AtomArray {
    use foldparse_model::{AtomArrayBuilder, Hierarchy, StringColumn};
    let s = |v: &str| StringColumn::from_str_iter([v, v]).unwrap();
    AtomArrayBuilder {
        n: 2,
        chain_id: s("A"),
        res_id: vec![1, 1],
        res_id_present: vec![true, true],
        res_name: s("GLN"),
        atom_name: StringColumn::from_str_iter(["O", "OXT"]).unwrap(),
        element: s("O"),
        hetero: vec![false, false],
        coord_x: vec![1.5, xyz[0]],
        coord_y: vec![2.5, xyz[1]],
        coord_z: vec![3.5, xyz[2]],
        b_factor: vec![12.5, b],
        occupancy: vec![1.0, occ],
        charge: vec![0.0, charge],
        label_entity_id: s("1"),
        auth_seq_id: s("219"),
        atom_id: StringColumn::from_str_iter(["1864", "1865"]).unwrap(),
        ins_code: s(""),
        alt_id: s(""),
        auth_asym_id: s("B"),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

#[test]
fn writer_writes_an_unresolved_atom_as_nan_and_reads_it_back() {
    let nan = f64::NAN;
    // Any NaN bits; the reader stores f64::NAN.
    let payload = f64::from_bits(0xfff8_0000_0000_0001);
    for (b, b_text) in [(nan, "nan"), (payload, "nan"), (7.5, "7.5")] {
        let arr = two_atoms([payload, nan, nan], 0.0, b);
        let text = to_mmcif(&arr, "x").unwrap();
        let row = text.lines().find(|l| l.contains(" OXT ")).unwrap();
        assert!(
            row.contains(&alloc::format!(" nan nan nan 0 {b_text} 0 ")),
            "{row}"
        );
        let back = kat_atoms(&text);
        assert_eq!(back, arr);
        for column in [back.coord_x(), back.coord_y(), back.coord_z()] {
            assert_eq!(column[1].to_bits(), nan.to_bits());
        }
        // Byte-idempotent.
        assert_eq!(to_mmcif(&back, "x").unwrap(), text);
    }
}

#[test]
fn writer_writes_a_nan_b_on_a_resolved_atom_as_nan_and_reads_it_back() {
    let read = kat_atoms(NAN_B_CHAIN);
    let text = to_mmcif(&read, "x").unwrap();
    let back = kat_atoms(&text);
    assert_eq!(back, read);
    let bits = |a: &crate::AtomArray| a.b_factor().iter().map(|b| b.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&back), bits(&read));
    assert_eq!(
        foldparse_model::fingerprint(&back),
        foldparse_model::fingerprint(&read)
    );
    assert_eq!(to_mmcif(&back, "x").unwrap(), text);
    let row = text.lines().find(|l| l.contains(" CA ")).unwrap();
    assert!(row.contains(" 1 nan 0 "), "{row}");
    // Any NaN bits; the reader stores f64::NAN.
    let payload = f64::from_bits(0xfff8_0000_0000_0001);
    let text = to_mmcif(&two_atoms([4.0, 5.0, 6.0], 1.0, payload), "x").unwrap();
    assert_eq!(kat_atoms(&text).b_factor()[1].to_bits(), f64::NAN.to_bits());
}

#[test]
fn writer_refuses_a_nan_that_is_not_an_unresolved_atom() {
    use crate::MmcifWriteError;
    let nan = f64::NAN;
    let inf = f64::INFINITY;
    for (xyz, occ, b, column) in [
        ([nan, 2.0, 3.0], 0.0, 1.0, "Cartn_x"),
        ([1.0, nan, nan], 0.0, 1.0, "Cartn_y"),
        ([nan, nan, nan], 0.5, 1.0, "Cartn_x"),
        ([nan, nan, nan], nan, 1.0, "Cartn_x"),
        ([nan, nan, inf], 0.0, 1.0, "Cartn_x"),
        ([nan, nan, nan], 0.0, inf, "B_iso_or_equiv"),
        ([1.0, 2.0, 3.0], 1.0, -inf, "B_iso_or_equiv"),
        ([nan, 2.0, 3.0], 1.0, nan, "Cartn_x"),
        ([1.0, 2.0, 3.0], nan, 1.0, "occupancy"),
        ([nan, nan, nan], -1.0, 1.0, "Cartn_x"),
    ] {
        assert_eq!(
            to_mmcif(&two_atoms(xyz, occ, b), "x"),
            Err(MmcifWriteError::UnwritableValue { column, row: 1 }),
            "{xyz:?} {occ} {b}"
        );
    }
    // An unresolved atom's charge is a number like any other.
    assert_eq!(
        to_mmcif(&charged_atoms([nan; 3], 0.0, nan, nan), "x"),
        Err(MmcifWriteError::UnwritableValue {
            column: "pdbx_formal_charge",
            row: 1
        })
    );
}

#[test]
fn writer_still_quotes_reserved_leading_chars() {
    // The reader takes a bare `[` or `]`; the writer keeps to CIF 1.1 and quotes them.
    for name in ["[x", "]x", "$x", "[]"] {
        let text = to_mmcif(&one_atom(name, 1.0), "x").unwrap();
        assert!(
            text.contains(&alloc::format!(" '{name}' ")),
            "{name:?}\n{text}"
        );
    }
}

#[test]
fn writer_quoting_cases_round_trip() {
    for name in [
        "O5'", "a'b\"c", "a'b\"c d", "a 'b\"c", "it's", "'", "\"", "a'", "' a", "_x", "#x", "a#b",
        "$x", "[x", "]x", ";x", "a;b", ".", "?", "..", "data_x", "DATA_", "loop_", "LOOP_",
        "save_x", "stop_", "global_", "GLOBAL_X", "a\tb", " ",
    ] {
        let arr = one_atom(name, 1.0);
        let text = to_mmcif(&arr, "x").unwrap();
        let back = kat_atoms(&text);
        assert_eq!(back.atom_name().get(0), Some(name), "{name:?}\n{text}");
        assert_eq!(back, arr, "{name:?}");
        assert_eq!(text, to_mmcif(&back, "x").unwrap(), "{name:?}");
    }
}

#[test]
fn writer_leaves_a_plain_value_bare_however_long() {
    // Nothing in `CA12345` needs a quote: no blank, no marker, no reserved leading
    // character, no reserved word. Shorter values are bare in every other test.
    let text = to_mmcif(&one_atom("CA12345", 1.0), "x").unwrap();
    assert!(text.contains(" CA12345 "), "{text}");
}

// ───────────────── T1–T4 edge-case KATs ─────────────────
// Authored golden vectors, not fetched. Each stresses a corner the corpus differential can't isolate.

/// Parse a bare `_atom_site` KAT and build the (owned) AtomArray.
fn kat_atoms(cif: &str) -> crate::AtomArray {
    let doc = parse(cif).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    atom_array(cat).unwrap()
}

#[test]
fn kat_t1_dual_auth_label_ids() {
    // Case 1/2: label_asym_id=A (internal key) vs auth_asym_id=H (author heavy chain);
    // label_seq_id=1 (polymer index) vs auth_seq_id=100 (author residue number).
    let a = kat_atoms(&atom_site(
        "label_asym_id auth_asym_id label_seq_id auth_seq_id Cartn_x Cartn_y Cartn_z",
        &["A H 1 100 1.0 2.0 3.0"],
    ));
    assert_eq!(a.chain_id().get(0), Some("A")); // label = the unique key
    assert_eq!(a.auth_asym_id().get(0), Some("H")); // auth = publication label
    assert_eq!(a.res_id(), &[1]); // label_seq_id
    assert_eq!(a.auth_seq_id().get(0), Some("100")); // auth_seq_id, kept distinct
}

#[test]
fn kat_t1_water_label_seq_null_keeps_auth() {
    // Case 2: water has label_seq_id=. (no polymer index) but a real auth_seq_id.
    let a = kat_atoms(&atom_site(
        "group_PDB label_comp_id label_seq_id auth_seq_id Cartn_x Cartn_y Cartn_z",
        &["ATOM ALA 1 10 1.0 1.0 1.0", "HETATM HOH . 500 2.0 2.0 2.0"],
    ));
    assert_eq!(a.res_id(), &[1, RES_ID_NULL]); // . -> null sentinel
    assert_eq!(a.res_id_present(), &[true, false]);
    assert_eq!(a.auth_seq_id().to_vec(), ["10", "500"]); // auth kept for the ligand
    assert_eq!(a.hetero(), &[false, true]);
}

#[test]
fn kat_t2_insertion_codes_distinct() {
    // Case 3: two residues at auth_seq_id 82 distinguished only by the ins code (82 / 82A).
    let a = kat_atoms(&atom_site(
        "auth_seq_id pdbx_PDB_ins_code Cartn_x Cartn_y Cartn_z",
        &["82 . 1.0 1.0 1.0", "82 A 2.0 2.0 2.0"],
    ));
    assert_eq!(a.auth_seq_id().to_vec(), ["82", "82"]);
    assert_eq!(a.ins_code().to_vec(), ["", "A"]); // . -> "", the code A preserved
}

#[test]
fn kat_t3_altloc_conformers_all_stored() {
    // Case 4: same residue+atom, two conformers (alt A/B), occupancy 0.6/0.4. The model
    // has no altloc column, but MUST store both rows (rule 1: never drop altloc variants).
    let a = kat_atoms(&atom_site(
        "label_atom_id label_comp_id label_seq_id label_alt_id occupancy Cartn_x Cartn_y Cartn_z",
        &["CA ALA 1 A 0.6 1.0 1.0 1.0", "CA ALA 1 B 0.4 1.5 1.0 1.0"],
    ));
    assert_eq!(a.len(), 2); // both conformers present, not merged
    assert_eq!(a.atom_name().to_vec(), ["CA", "CA"]);
    assert_eq!(a.occupancy(), &[0.6, 0.4]);
    assert_eq!(a.coord_x(), &[1.0, 1.5]); // physically distinct positions
}

#[test]
fn kat_t4_microheterogeneity_not_deduplicated() {
    // Case 5: one sequence position, two residue types (MET / MSE). Must not collapse.
    let a = kat_atoms(&atom_site(
        "label_comp_id label_seq_id label_atom_id Cartn_x Cartn_y Cartn_z",
        &["MET 1 SD 1.0 1.0 1.0", "MSE 1 SE 2.0 2.0 2.0"],
    ));
    assert_eq!(a.len(), 2);
    assert_eq!(a.res_id(), &[1, 1]); // same label_seq_id
    assert_eq!(a.res_name().to_vec(), ["MET", "MSE"]); // different comp_id
}

#[test]
fn kat_quoting_prime_atom_name_round_trips() {
    // cif11 §17: O5' (nucleic-acid atom) is a bare token — the trailing ' is not a
    // delimiter. It must parse and survive the writer round-trip bare.
    let a = kat_atoms(&atom_site(
        "label_atom_id label_comp_id Cartn_x Cartn_y Cartn_z",
        &["O5' G 1.0 2.0 3.0"],
    ));
    assert_eq!(a.atom_name().get(0), Some("O5'"));
    assert_eq!(a, kat_atoms(&to_mmcif(&a, "x").unwrap()));
}

#[test]
fn kat_quoting_apostrophe_in_spaced_value_round_trips() {
    // cif11 §15 golden vector: a dog's life — the space forces quoting, and the
    // internal apostrophe forces the writer to choose double-quotes.
    // label_atom_id, not label_comp_id: the comp id is upper-cased, the atom id kept.
    let a = kat_atoms(&atom_site(
        "label_atom_id Cartn_x Cartn_y Cartn_z",
        &["\"a dog's life\" 1.0 2.0 3.0"],
    ));
    assert_eq!(a.atom_name().get(0), Some("a dog's life"));
    let text = to_mmcif(&a, "x").unwrap();
    assert!(
        text.contains("\"a dog's life\""),
        "writer must double-quote it:\n{text}"
    );
    assert_eq!(a, kat_atoms(&text));
}

// ───────────────────── adversarial no-panic sweep (structure-aware) ─────────────────────
// A curated, threat-class-labelled malformed-mmCIF corpus. The contract: every input
// returns a typed `Err` (rejection) or a bounded `Ok` — it must NEVER panic, OOM, or hang.
// Reaching the end of each loop iteration is the no-panic assertion; the cap classes must
// additionally reject rather than allocate. It covers the text-format attack surface
// (quoting, `loop_` shape, size caps, reserved words).

#[test]
fn adversarial_mmcif_no_panic() {
    // C-* : size caps (DoS probes) — must Err before a large allocation.
    let over_line = alloc::format!("data_x\n_a.b {}\n", "x".repeat((1 << 20) + 8));
    let over_name = alloc::format!("data_x\n_{} 1\n", "a".repeat(300));
    let over_code = alloc::format!("data_{} \n", "z".repeat(300));
    let many_blocks = "data_x\n".repeat(20000);
    let many_rows = alloc::format!("data_x\nloop_\n_a.x\n{}", "1\n".repeat(50000));
    let deep_semis = alloc::format!("data_x\n_a.b\n{};\n", ";x\n".repeat(10000));

    let owned = [
        &over_line,
        &over_name,
        &over_code,
        &many_blocks,
        &many_rows,
        &deep_semis,
    ];
    for input in owned {
        drop(parse(input)); // returning at all == no panic
    }
    // The size caps must REJECT, not attempt the allocation.
    assert!(parse(&over_line).is_err(), "over-long line must Err");
    assert!(parse(&over_name).is_err(), "over-long name must Err");

    // Structure-aware malformations — each must parse-or-reject without panicking.
    let cases: &[&str] = &[
        "",                                        // empty
        "   \n\t\r\n",                             // whitespace only
        "data_",                                   // bare block header
        "data_\n",                                 // empty block
        "1 2 3\n",                                 // value before any block
        "data_x\n1\n",                             // value without a tag
        "data_x\n_a.b",                            // tag, no value, EOF
        "data_x\n_a.b 'unterminated",              // unterminated single quote
        "data_x\n_a.b \"unterminated",             // unterminated double quote
        "data_x\n_a.b\n;never closed\nmore lines", // unterminated `;` text field
        "data_x\nloop_\n1 2 3\n",                  // loop_ with no header tags
        "data_x\nloop_\n_a.x\n",                   // loop_ header, no rows
        "data_x\nloop_\n_a.x\n_a.y\n1 2 3\n",      // ragged loop (values % ncols != 0)
        "data_x\n_a.b stop_\n",                    // reserved word in value position
        "data_x\n_a.b global_\n",                  // another reserved word
        "data_x\n_a.b $x\n",                       // reserved leading `$`
        "data_x\nloop_\n_a.x\n[ ] [] ][\n",        // bare brackets in a loop
        "#\\#CIF_2.0\ndata_x\n_a.b [1 2]\n",       // a CIF 2.0 file
        "\u{feff}#\\#CIF_2.0",                     // its magic after a BOM, nothing else
        "data_x\nsave_f\n_a.b 1\nsave_\n",         // save frames (unsupported)
        "data_x\n_a.b \x01\x02\x03\n",             // control chars in a bare value
        "data_x\ndata_y\ndata_z\n_a.b 1\n",        // many empty blocks then data
        "data_x\n_a.b 'it''s'\n",                  // embedded-quote quirks
        "loop_\n_a.x\n1\n",                        // loop before any block
        "data_x\n_\n",                             // lone underscore tag
        "data_x\n_a.b .\n_c.d ?\n",                // inapplicable / unknown markers
    ];
    for input in cases {
        drop(parse(input));
    }

    // The full _atom_site bridge on structurally-valid-but-value-garbage columns:
    // non-numeric coords, `?`/`.`, a mismatched-length column — the bridge must not panic.
    // Each carries the mandatory items, so it reaches the value paths.
    let atom_cases = [
        atom_site("Cartn_x type_symbol", &["abc C"]),
        atom_site("Cartn_x Cartn_y Cartn_z", &["? . NaN"]),
        atom_site("Cartn_x Cartn_y Cartn_z type_symbol", &["1e999 0 0 C"]),
        atom_site(
            "label_seq_id type_symbol Cartn_x Cartn_y Cartn_z",
            &["-2147483648 C 0 0 0"],
        ),
    ];
    let mut reached = 0;
    for input in &atom_cases {
        if let Ok(doc) = parse(input)
            && let Some(cat) = doc
                .first_data_block()
                .and_then(|b| b.category_by_name("atom_site"))
        {
            drop(atom_array(cat)); // must not panic
            reached += 1;
        }
    }
    assert_eq!(reached, atom_cases.len(), "every case reaches the bridge");
}

#[test]
fn strict_read_errors_display_what_failed() {
    use alloc::string::ToString;
    let shown = [
        (
            MmcifError::DuplicateBlock { line: 4 },
            "line 4: data block code already used in this file",
        ),
        (
            MmcifError::DuplicateCategory { line: 5 },
            "line 5: category given twice in one data block",
        ),
        (
            MmcifError::DuplicateTag { line: 6 },
            "line 6: data name given twice in one data block",
        ),
        (
            MmcifError::MissingColumn {
                column: "auth_asym_id",
            },
            "_atom_site is missing the required column `auth_asym_id`",
        ),
        (
            MmcifError::InvalidValue {
                column: "label_seq_id",
                row: 2,
            },
            "_atom_site.label_seq_id, row 2 (0-based): not a valid value of its type",
        ),
        (
            MmcifError::InvalidValue {
                column: "Cartn_y",
                row: 2,
            },
            "_atom_site.Cartn_y, row 2 (0-based): not a valid value of its type; a number \
             must be finite, and nan is read only in B and in the coordinates of an \
             unresolved atom (all three nan, occupancy 0)",
        ),
        (
            MmcifError::TooManyModels { max: 10 },
            "_atom_site reached 11 models, over max_models (10); not counted further",
        ),
    ];
    for (error, text) in shown {
        assert_eq!(error.to_string(), text);
    }
}

/// A sink that fails its write number `at`, counted from 0, and takes every other one:
/// a writer that drops one error is not covered by the next write failing too.
struct FailingSink {
    at: usize,
    seen: usize,
}

impl core::fmt::Write for FailingSink {
    fn write_str(&mut self, _: &str) -> core::fmt::Result {
        let n = self.seen;
        self.seen = n.saturating_add(1);
        if n == self.at {
            return Err(core::fmt::Error);
        }
        Ok(())
    }
}

#[test]
fn write_atom_site_reports_a_failing_sink() {
    let arr = atom_array(
        parse(ATOM_SITE_MINI)
            .unwrap()
            .first_data_block()
            .unwrap()
            .category_by_name("atom_site")
            .unwrap(),
    )
    .unwrap();
    // The writes a whole block takes, counted by a sink that never fails.
    let mut counting = FailingSink {
        at: usize::MAX,
        seen: 0,
    };
    crate::write_atom_site(&mut counting, &arr, "x").unwrap();
    let writes = counting.seen;
    assert!(writes > 100, "{writes}");
    // A sink that fails any one of them, in the header or in a row, is reported.
    for at in 0..writes {
        assert!(
            matches!(
                crate::write_atom_site(&mut FailingSink { at, seen: 0 }, &arr, "x"),
                Err(crate::MmcifWriteError::Sink(_))
            ),
            "{at}"
        );
    }
}
