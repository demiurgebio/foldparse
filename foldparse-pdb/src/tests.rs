// SPDX-License-Identifier: BSD-3-Clause
//! The record parser's tests. The hybrid-36 vectors are in `hybrid_36_vectors.rs`.

use crate::{Hybrid36Error, PdbError, decode_hybrid36 as decode};

/// The error types must satisfy `std::error::Error` so a caller can use `?` into
/// `Box<dyn Error>` / anyhow. Also exercises
/// the `source()` chain that `PdbError` wires to its wrapped codec error.
#[test]
fn errors_are_std_error_and_chain_source() {
    fn assert_error<E: core::error::Error>() {}
    assert_error::<Hybrid36Error>();
    assert_error::<PdbError>();

    // A record whose serial field is not valid hybrid-36 → PdbError::Hybrid36,
    // whose Display renders and whose source() is the underlying Hybrid36Error.
    let bad = "ATOM  ***** 3xyz malformed line that is far too short\n";
    let err = parse(bad).unwrap_err();
    let msg = ToString::to_string(&err);
    assert!(!msg.is_empty(), "Display must render");
    // Usable through the trait object, which is the whole point. The Hybrid36 and Model
    // arms wrap a codec/model error, so source() must resolve for them; the MODEL-record
    // arms wrap nothing.
    let dynerr: &dyn core::error::Error = &err;
    assert!(
        dynerr.source().is_some(),
        "a wrapping PdbError must expose its inner error via source()"
    );
    let unwrapped: &dyn core::error::Error = &PdbError::MultipleModels { models: 2 };
    assert!(unwrapped.source().is_none());
}

// ── MODEL / ENDMDL ensembles ─────────────────────────────────────────────────

/// A minimal `ATOM` line: serial `serial`, x = `x`.
fn atom_at(serial: u32, x: f64) -> String {
    format!("ATOM  {serial:>5}  CA  ALA A   1    {x:>8.3}   0.000   0.000  1.00  0.00           C")
}

/// A two-model ensemble, serials 1 and 2, one or two atoms each.
fn ensemble() -> String {
    [
        "MODEL        1".to_string(),
        atom_at(1, 1.0),
        atom_at(2, 2.0),
        "ENDMDL".to_string(),
        "MODEL        2".to_string(),
        atom_at(1, 10.0),
        "ENDMDL".to_string(),
        "END".to_string(),
    ]
    .join("\n")
}

#[test]
fn parse_refuses_an_ensemble() {
    assert_eq!(
        parse(&ensemble()),
        Err(PdbError::MultipleModels { models: 2 })
    );
}

#[test]
fn parse_models_reads_each_model_apart() {
    let models = crate::parse_models(&ensemble()).unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].number, 1);
    assert!(!models[0].number_assumed);
    assert_eq!(models[0].atoms.coord_x(), &[1.0, 2.0]);
    assert_eq!(models[1].number, 2);
    assert_eq!(models[1].atoms.coord_x(), &[10.0]);
}

#[test]
fn single_model_reads_alike_with_or_without_model_records() {
    let bare = [atom_at(1, 1.0), atom_at(2, 2.0)].join("\n");
    let wrapped = format!("MODEL        1\n{bare}\nENDMDL\n");
    let a = parse(&bare).unwrap();
    assert_eq!(parse(&wrapped).unwrap(), a);
    // No MODEL record: the number 1 is assumed; a MODEL record gives it.
    assert_eq!(
        crate::parse_models(&bare).unwrap(),
        vec![Model::new(1, true, a.clone())]
    );
    assert_eq!(
        crate::parse_models(&wrapped).unwrap(),
        vec![Model::new(1, false, a)]
    );
}

#[test]
fn model_serial_past_its_columns_and_missing_endmdl() {
    // A serial past 9999 overflows columns 11–14 and is read whole; a MODEL with no
    // ENDMDL ends at the next MODEL.
    let text = format!(
        "MODEL    10000\n{}\nMODEL    10001\n{}\n",
        atom_at(1, 1.0),
        atom_at(1, 2.0)
    );
    let models = crate::parse_models(&text).unwrap();
    let serials: Vec<i32> = models.iter().map(|m| m.number).collect();
    assert_eq!(serials, [10000, 10001]);
    assert_eq!(models[1].atoms.coord_x(), &[2.0]);
}

#[test]
fn atom_outside_every_model_is_an_error() {
    // Before the first MODEL, and between an ENDMDL and the next MODEL.
    let before = format!(
        "{}\nMODEL        1\n{}\nENDMDL\n",
        atom_at(1, 0.0),
        atom_at(2, 0.0)
    );
    let between = format!(
        "MODEL        1\n{}\nENDMDL\n{}\nMODEL        2\n{}\nENDMDL\n",
        atom_at(1, 0.0),
        atom_at(2, 0.0),
        atom_at(1, 0.0)
    );
    assert_eq!(
        crate::parse_models(&before),
        Err(PdbError::AtomOutsideModel { record: 1 })
    );
    assert_eq!(
        parse(&before),
        Err(PdbError::AtomOutsideModel { record: 1 })
    );
    assert_eq!(
        crate::parse_models(&between),
        Err(PdbError::AtomOutsideModel { record: 4 })
    );
}

#[test]
fn malformed_model_serial_is_an_error() {
    for bad in [
        "MODEL",
        "MODEL        x",
        "MODEL      1 2",
        "MODEL 2147483648",
    ] {
        let text = format!("{bad}\n{}\nENDMDL\n", atom_at(1, 0.0));
        assert_eq!(
            crate::parse_models(&text),
            Err(PdbError::InvalidModelSerial { record: 1 }),
            "{bad}"
        );
    }
}

#[test]
fn repeated_model_serial_is_an_error() {
    // Serials out of order are kept.
    let text = format!(
        "MODEL        2\n{}\nENDMDL\nMODEL        1\n{}\nENDMDL\nMODEL        2\n{}\nENDMDL\n",
        atom_at(1, 0.0),
        atom_at(1, 1.0),
        atom_at(1, 2.0)
    );
    assert_eq!(
        crate::parse_models(&text),
        Err(PdbError::DuplicateModelSerial { serial: 2 })
    );
    let reordered = text.replacen("MODEL        2", "MODEL        3", 1);
    let serials: Vec<i32> = crate::parse_models(&reordered)
        .unwrap()
        .iter()
        .map(|m| m.number)
        .collect();
    assert_eq!(serials, [3, 1, 2]);
}

#[test]
fn parse_models_caps_the_model_count() {
    // An empty MODEL span still costs a whole array, so the count is capped.
    let models = |n: usize| {
        (1..=n).fold(String::new(), |mut text, i| {
            core::fmt::Write::write_fmt(&mut text, format_args!("MODEL {i}\nENDMDL\n")).unwrap();
            text
        })
    };
    assert_eq!(
        crate::parse_models(&models(crate::MAX_MODELS + 1)),
        Err(PdbError::TooManyModels {
            max: crate::MAX_MODELS
        })
    );
    assert_eq!(
        crate::parse_models(&models(crate::MAX_MODELS))
            .unwrap()
            .len(),
        crate::MAX_MODELS
    );
    // Raised by one, the limit reads what the default refused.
    let limits = |max_models| crate::Limits { max_models };
    assert_eq!(crate::Limits::default(), limits(crate::MAX_MODELS));
    assert_eq!(
        crate::parse_models_with_limits(
            &models(crate::MAX_MODELS + 1),
            limits(crate::MAX_MODELS + 1)
        )
        .unwrap()
        .len(),
        crate::MAX_MODELS + 1
    );
    // Lowered, it refuses what the default reads, and names the value in force.
    assert_eq!(crate::parse_models(&models(3)).unwrap().len(), 3);
    assert_eq!(
        crate::parse_models_with_limits(&models(3), limits(3))
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        crate::parse_models_with_limits(&models(3), limits(2))
            .unwrap_err()
            .to_string(),
        "reached 3 MODEL records, over max_models (2)"
    );
}

// ── one model by selector ────────────────────────────────────────────────────

use crate::{Model, ModelSelector};
use core::num::NonZeroUsize;

fn nth(k: usize) -> ModelSelector {
    ModelSelector::Nth(NonZeroUsize::new(k).unwrap())
}

fn nth_from_last(k: usize) -> ModelSelector {
    ModelSelector::NthFromLast(NonZeroUsize::new(k).unwrap())
}

/// One `MODEL` span per serial in `serials`, one atom each, span `i` at x = `i`.
fn spans_of(serials: &[&str]) -> String {
    let mut text = String::new();
    for (i, serial) in serials.iter().enumerate() {
        let x = f64::from(u32::try_from(i).unwrap());
        core::fmt::Write::write_fmt(
            &mut text,
            format_args!("MODEL {serial}\n{}\nENDMDL\n", atom_at(1, x)),
        )
        .unwrap();
    }
    text
}

/// The number and the x of the atoms of the model `selector` names in `serials`' file.
fn model_at(serials: &[&str], selector: ModelSelector) -> (i32, Vec<f64>) {
    let model = crate::parse_model(&spans_of(serials), selector).unwrap();
    (model.number, model.atoms.coord_x().to_vec())
}

fn not_found(selector: ModelSelector, present: &[i32]) -> PdbError {
    PdbError::ModelNotFound {
        selector,
        present: present.to_vec(),
    }
}

/// Selector shapes, for a file refused whichever model it is asked for.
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
fn a_model_is_chosen_by_serial_or_by_position() {
    // Model 30 is listed first: position and serial differ.
    let serials = ["30", "1", "2", "3"];
    assert_eq!(model_at(&serials, nth(1)), (30, vec![0.0]));
    assert_eq!(model_at(&serials, nth(2)), (1, vec![1.0]));
    assert_eq!(model_at(&serials, ModelSelector::Number(1)), (1, vec![1.0]));
    assert_eq!(model_at(&serials, nth_from_last(1)), (3, vec![3.0]));
    assert_eq!(
        model_at(&serials, ModelSelector::Number(30)),
        (30, vec![0.0])
    );
}

#[test]
fn a_file_with_no_model_1_does_not_answer_number_1() {
    let text = spans_of(&["21", "22", "23", "24"]);
    let selector = ModelSelector::Number(1);
    let err = crate::parse_model(&text, selector).unwrap_err();
    assert_eq!(err, not_found(selector, &[21, 22, 23, 24]));
    assert_eq!(
        err.to_string(),
        "no model numbered 1; the file's models, in file order: 21..24"
    );
    assert_eq!(model_at(&["21", "22"], nth(1)), (21, vec![0.0]));
}

#[test]
fn a_serial_given_twice_is_refused_for_every_selector_and_read_raw() {
    let text = spans_of(&["1", "2", "1"]);
    let refused = PdbError::DuplicateModelSerial { serial: 1 };
    for selector in every_selector() {
        assert_eq!(
            crate::parse_model(&text, selector).unwrap_err(),
            refused,
            "{selector:?}"
        );
    }
    assert_eq!(crate::parse_models(&text).unwrap_err(), refused);
    assert_eq!(parse(&text).unwrap_err(), refused);
    // The raw layer reads every atom, with the serial of its span, and the spans.
    let rows = crate::parse_rows(&text).unwrap();
    assert_eq!(rows.atoms.coord_x(), &[0.0, 1.0, 2.0]);
    assert_eq!(rows.serials, [1, 2, 1]);
    assert_eq!(rows.spans, [(1, 1), (2, 1), (1, 1)]);
    // Adjacent spans with one serial are one too many.
    let adjacent = spans_of(&["1", "1"]);
    for selector in every_selector() {
        assert_eq!(
            crate::parse_model(&adjacent, selector).unwrap_err(),
            refused,
            "{selector:?}"
        );
    }
    assert_eq!(crate::parse_models(&adjacent).unwrap_err(), refused);
    assert_eq!(parse(&adjacent).unwrap_err(), refused);
    // The raw layer keeps them apart: two spans, one atom each.
    let rows = crate::parse_rows(&adjacent).unwrap();
    assert_eq!(
        (rows.serials, rows.spans),
        (vec![1, 1], vec![(1, 1), (1, 1)])
    );
}

#[test]
fn the_raw_spans_keep_what_the_serials_cannot_say() {
    let x = |rows: &crate::Rows| rows.atoms.coord_x().to_vec();
    // Adjacent spans with one serial: two spans, where the serials read as one run.
    let rows = crate::parse_rows(&spans_of(&["4", "4"])).unwrap();
    assert_eq!(rows.spans, [(4, 1), (4, 1)]);
    assert_eq!((x(&rows), rows.serials), (vec![0.0, 1.0], vec![4, 4]));
    // Empty spans, first, between and last, each with its serial and no atom.
    let text = format!(
        "MODEL        3\nENDMDL\nMODEL        1\n{}\nENDMDL\nMODEL        9\nENDMDL\n\
         MODEL        2\n{}\n{}\nENDMDL\nMODEL        8\nENDMDL\n",
        atom_at(1, 5.0),
        atom_at(1, 6.0),
        atom_at(2, 7.0)
    );
    let rows = crate::parse_rows(&text).unwrap();
    assert_eq!(rows.spans, [(3, 0), (1, 1), (9, 0), (2, 2), (8, 0)]);
    assert_eq!(
        (x(&rows), rows.serials),
        (vec![5.0, 6.0, 7.0], vec![1, 2, 2])
    );
    // An empty file of empty spans.
    let rows = crate::parse_rows("MODEL 1\nENDMDL\nMODEL 1\nENDMDL\n").unwrap();
    assert_eq!((rows.atoms.len(), rows.spans), (0, vec![(1, 0), (1, 0)]));
    // MD frames that repeat their serials: one span per frame, in file order.
    let frames = spans_of(&["1", "2", "1", "2", "1"]);
    let rows = crate::parse_rows(&frames).unwrap();
    assert_eq!(rows.spans, [(1, 1), (2, 1), (1, 1), (2, 1), (1, 1)]);
    assert_eq!(x(&rows), [0.0, 1.0, 2.0, 3.0, 4.0]);
    // A span runs to the next MODEL when its ENDMDL is missing.
    let open = format!(
        "MODEL 1\n{}\nMODEL 1\n{}\n",
        atom_at(1, 0.0),
        atom_at(1, 1.0)
    );
    assert_eq!(crate::parse_rows(&open).unwrap().spans, [(1, 1), (1, 1)]);
    // A missing ENDMDL beside an empty span: the empty one ends at the next MODEL.
    let open_empty = format!("MODEL 2\nMODEL 3\n{}\n", atom_at(1, 0.0));
    assert_eq!(
        crate::parse_rows(&open_empty).unwrap().spans,
        [(2, 0), (3, 1)]
    );
    // No MODEL record: no span, the number assumed; the grouping counts one model there.
    let bare = [atom_at(1, 1.0), atom_at(2, 2.0)].join("\n");
    let rows = crate::parse_rows(&bare).unwrap();
    assert_eq!((rows.serials, rows.spans), (vec![1, 1], vec![]));
    let grouped = |text| crate::model_spans(text, crate::Limits::default()).unwrap();
    assert_eq!(grouped(&bare), [(1, 2)]);
    assert_eq!(crate::parse_rows("").unwrap().spans, []);
    assert_eq!(grouped(""), [(1, 0)]);
}

#[test]
fn the_raw_spans_are_the_grouped_spans_where_the_grouping_reads() {
    let empty_first = format!(
        "MODEL        7\nENDMDL\nMODEL        2\n{}\n{}\nENDMDL\n",
        atom_at(1, 5.0),
        atom_at(2, 6.0)
    );
    for text in [
        spans_of(&["30", "1", "2"]),
        spans_of(&["5"]),
        empty_first,
        "MODEL 1\nENDMDL\n".to_string(),
    ] {
        let grouped = crate::model_spans(&text, crate::Limits::default()).unwrap();
        assert_eq!(crate::parse_rows(&text).unwrap().spans, grouped, "{text}");
        let models = crate::parse_models(&text).unwrap();
        let built: Vec<(i32, usize)> = models.iter().map(|m| (m.number, m.atoms.len())).collect();
        assert_eq!(built, grouped, "{text}");
    }
}

#[test]
fn selector_boundaries_on_three_models() {
    let serials = ["1", "2", "3"];
    let text = spans_of(&serials);
    assert_eq!(model_at(&serials, nth(1)), (1, vec![0.0]));
    assert_eq!(model_at(&serials, nth(3)), (3, vec![2.0]));
    assert_eq!(model_at(&serials, nth_from_last(1)), (3, vec![2.0]));
    assert_eq!(model_at(&serials, nth_from_last(3)), (1, vec![0.0]));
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
            crate::parse_model(&text, selector),
            Err(not_found(selector, &[1, 2, 3])),
            "{selector:?}"
        );
    }
    assert_eq!(
        crate::parse_model(&text, ModelSelector::Only),
        Err(PdbError::MultipleModels { models: 3 })
    );
}

#[test]
fn models_numbered_0_and_minus_1_are_read_by_number() {
    let serials = ["0", "-1"];
    assert_eq!(model_at(&serials, ModelSelector::Number(0)), (0, vec![0.0]));
    assert_eq!(
        model_at(&serials, ModelSelector::Number(-1)),
        (-1, vec![1.0])
    );
    assert_eq!(
        crate::parse_model(&spans_of(&serials), ModelSelector::Number(1)),
        Err(not_found(ModelSelector::Number(1), &[0, -1]))
    );
}

#[test]
fn one_model_and_a_file_with_no_model_record() {
    let one = spans_of(&["1"]);
    assert_eq!(
        crate::parse_model(&one, ModelSelector::Number(2)),
        Err(not_found(ModelSelector::Number(2), &[1]))
    );
    let bare = [atom_at(1, 1.0), atom_at(2, 2.0)].join("\n");
    for selector in [ModelSelector::Only, ModelSelector::Number(1), nth(1)] {
        let model = crate::parse_model(&bare, selector).unwrap();
        assert_eq!(model.number, 1, "{selector:?}");
        assert!(model.number_assumed, "{selector:?}");
        assert_eq!(model.atoms, parse(&bare).unwrap(), "{selector:?}");
    }
    assert_eq!(
        crate::parse_model(&bare, ModelSelector::Number(2)),
        Err(not_found(ModelSelector::Number(2), &[1]))
    );
    // A MODEL record gives the number, whatever it is.
    assert!(
        !crate::parse_model(&one, ModelSelector::Only)
            .unwrap()
            .number_assumed
    );
    // parse_rows: serial 1 on every atom when there is no MODEL record, and no span.
    let rows = crate::parse_rows(&bare).unwrap();
    assert_eq!((rows.serials, rows.spans), (vec![1, 1], vec![]));
}

#[test]
fn each_selector_gives_the_parse_models_entry() {
    let text = spans_of(&["30", "1", "2"]);
    let models = crate::parse_models(&text).unwrap();
    assert_eq!(models.len(), 3);
    for (i, want) in models.iter().enumerate() {
        let from_last = models.len().saturating_sub(i);
        for selector in [
            ModelSelector::Number(want.number),
            nth(i.saturating_add(1)),
            nth_from_last(from_last),
        ] {
            assert_eq!(
                &crate::parse_model(&text, selector).unwrap(),
                want,
                "{selector:?}"
            );
        }
    }
}

#[test]
fn max_models_bounds_a_model_read_as_it_bounds_models() {
    let read = |text: &str, max_models| {
        crate::parse_model_with_limits(text, nth(1), crate::Limits { max_models }).map(|m| m.number)
    };
    assert_eq!(read(&spans_of(&["1", "2"]), 2), Ok(1));
    assert_eq!(
        read(&spans_of(&["1", "2", "3"]), 2),
        Err(PdbError::TooManyModels { max: 2 })
    );
    // MODEL 2 is over the limit before the serial comes back.
    let back = spans_of(&["1", "2", "1"]);
    assert_eq!(read(&back, 1), Err(PdbError::TooManyModels { max: 1 }));
    assert_eq!(
        read(&back, 2),
        Err(PdbError::DuplicateModelSerial { serial: 1 })
    );
    // One model is a model whether a MODEL record numbers it or not: a limit of 0
    // refuses each, in every model reader.
    for text in [spans_of(&["7"]), atom_at(1, 0.0), String::new()] {
        let zero = crate::Limits { max_models: 0 };
        let over = Err(PdbError::TooManyModels { max: 0 });
        assert_eq!(read(&text, 0), over.clone().map(|_: Model| 0));
        assert_eq!(
            crate::parse_models_with_limits(&text, zero).map(|m| m.len()),
            over.clone().map(|_: Model| 0)
        );
        assert_eq!(
            crate::model_spans(&text, zero),
            over.map(|_: Model| Vec::new())
        );
        assert!(read(&text, 1).is_ok());
    }
}

#[test]
fn model_spans_is_the_models_without_their_atoms() {
    let text = format!(
        "MODEL        7\nENDMDL\nMODEL        2\n{}\n{}\nENDMDL\n",
        atom_at(1, 5.0),
        atom_at(2, 6.0)
    );
    let models = crate::parse_models(&text).unwrap();
    let spans: Vec<(i32, usize)> = models.iter().map(|m| (m.number, m.atoms.len())).collect();
    assert_eq!(spans, [(7, 0), (2, 2)]);
    assert_eq!(
        crate::model_spans(&text, crate::Limits::default()),
        Ok(spans)
    );
    // No MODEL record: one span numbered 1. A bad record is not its to find.
    assert_eq!(
        crate::model_spans(&atom_at(1, 0.0), crate::Limits::default()),
        Ok(vec![(1, 1)])
    );
    let bad = atom_at(1, 5.0).replacen("   5.000", "   x.000", 1);
    assert_eq!(
        crate::model_spans(&bad, crate::Limits::default()),
        Ok(vec![(1, 1)])
    );
    // It refuses what the grouping refuses.
    assert_eq!(
        crate::model_spans(&spans_of(&["1", "1"]), crate::Limits::default()),
        Err(PdbError::DuplicateModelSerial { serial: 1 })
    );
    let loose = format!("{}\n{}", atom_at(1, 0.0), spans_of(&["1"]));
    assert_eq!(
        crate::model_spans(&loose, crate::Limits::default()),
        Err(PdbError::AtomOutsideModel { record: 1 })
    );
}

#[test]
fn parse_reports_a_loose_atom_before_an_ensemble() {
    // The grouping finds the atom outside every span first; the parent reported the
    // ensemble. Both are errors; the order is the model readers'.
    let text = format!("{}\n{}", atom_at(1, 0.0), spans_of(&["1", "2"]));
    assert_eq!(parse(&text), Err(PdbError::AtomOutsideModel { record: 1 }));
}

#[test]
fn an_empty_span_is_a_model_and_adds_no_raw_atom() {
    let text = format!(
        "MODEL        1\nENDMDL\nMODEL        2\n{}\nENDMDL\n",
        atom_at(1, 5.0)
    );
    let first = crate::parse_model(&text, nth(1)).unwrap();
    assert_eq!((first.number, first.atoms.len()), (1, 0));
    let second = crate::parse_model(&text, nth(2)).unwrap();
    assert_eq!(second.number, 2);
    assert_eq!(second.atoms.coord_x(), &[5.0]);
    let rows = crate::parse_rows(&text).unwrap();
    assert_eq!(rows.atoms.coord_x(), &[5.0]);
    assert_eq!(rows.serials, [2]);
    // The spans keep the empty one.
    assert_eq!(rows.spans, [(1, 0), (2, 1)]);
}

#[test]
fn a_bad_record_in_another_model_refuses_every_selector() {
    // Model 2's x is no number: parse_models refuses the file, and so does a read of
    // model 1, which holds no atom of its own (found by the pdb_parse fuzz target).
    let bad = atom_at(1, 5.0).replacen("   5.000", "   x.000", 1);
    assert_ne!(bad, atom_at(1, 5.0));
    let text = format!("MODEL        1\nENDMDL\nMODEL        2\n{bad}\nENDMDL\n");
    let refused = crate::parse_models(&text).unwrap_err();
    assert!(
        matches!(refused, PdbError::InvalidValue { .. }),
        "{refused:?}"
    );
    for selector in [
        nth(1),
        nth(2),
        ModelSelector::Number(1),
        ModelSelector::Number(2),
        ModelSelector::NthFromLast(NonZeroUsize::MIN),
    ] {
        assert_eq!(
            crate::parse_model(&text, selector),
            Err(refused.clone()),
            "{selector}"
        );
    }
}

#[test]
fn an_atom_outside_a_model_still_refuses_the_raw_layer() {
    let text = format!("{}\nMODEL        1\nENDMDL\n", atom_at(1, 0.0));
    assert_eq!(
        crate::parse_rows(&text),
        Err(PdbError::AtomOutsideModel { record: 1 })
    );
}

#[test]
fn the_raw_layer_is_the_grouped_models_end_to_end() {
    let text = spans_of(&["5", "2", "9"]);
    let models = crate::parse_models(&text).unwrap();
    let rows = crate::parse_rows(&text).unwrap();
    let x: Vec<f64> = models
        .iter()
        .flat_map(|m: &Model| m.atoms.coord_x().to_vec())
        .collect();
    assert_eq!(x, rows.atoms.coord_x());
    let numbers: Vec<i32> = models
        .iter()
        .flat_map(|m| core::iter::repeat_n(m.number, m.atoms.len()))
        .collect();
    assert_eq!(numbers, rows.serials);
}

#[test]
fn model_errors_display_what_failed() {
    let shown = [
        (
            PdbError::MultipleModels { models: 3 },
            "3 MODEL records: an ensemble, read one with parse_model, every one with \
             parse_models, or every atom with parse_rows",
        ),
        (
            PdbError::AtomOutsideModel { record: 7 },
            "record 7: atom outside every MODEL/ENDMDL span",
        ),
        (
            PdbError::InvalidModelSerial { record: 2 },
            "record 2: MODEL serial is not a 32-bit integer",
        ),
        (
            PdbError::DuplicateModelSerial { serial: 4 },
            "two MODEL records carry serial 4, so its atoms are not one model; parse_rows \
             reads every atom with its serial",
        ),
        (
            PdbError::ModelNotFound {
                selector: ModelSelector::Number(1),
                present: vec![30, 1, 2, 3],
            },
            "no model numbered 1; the file's models, in file order: 30, 1..3",
        ),
        (
            PdbError::TooManyModels { max: 5 },
            "reached 6 MODEL records, over max_models (5)",
        ),
    ];
    for (error, text) in shown {
        assert_eq!(ToString::to_string(&error), text);
    }
}

#[test]
fn decode_rejects_mixed_case() {
    // First char sets the case; a later char of the other case is invalid.
    assert_eq!(decode(b"A00z"), Err(Hybrid36Error::InvalidLiteral));
    assert_eq!(decode(b"a00Z"), Err(Hybrid36Error::InvalidLiteral));
}

// ───────────────────── PDB record parser ─────────────────────

use crate::parse;

/// Assemble an exact 80-column record: `kind` at col 1, each `(start0, text)` placed
/// at its 0-based column. Unset columns stay spaces, except x/y/z, which read 0.000.
fn record(kind: &str, fields: &[(usize, &str)]) -> String {
    let mut buf = vec![b' '; 80];
    buf[30..54].copy_from_slice(b"   0.000   0.000   0.000");
    for (i, b) in kind.bytes().enumerate() {
        buf[i] = b;
    }
    for &(start, s) in fields {
        for (i, b) in s.bytes().enumerate() {
            buf[start + i] = b;
        }
    }
    String::from_utf8(buf).unwrap()
}

#[test]
fn parse_single_atom_all_fields() {
    let rec = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "CA"),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
            (30, "  11.100"),
            (38, "  22.200"),
            (46, "  33.300"),
            (54, "  1.00"),
            (60, " 42.05"),
            (77, "C"),
        ],
    );
    let a = parse(&rec).unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a.atom_name().get(0), Some("CA"));
    assert_eq!(a.res_name().get(0), Some("ALA"));
    assert_eq!(a.chain_id().get(0), Some("A"));
    assert_eq!(a.auth_asym_id().get(0), Some("A")); // label == auth in PDB
    assert_eq!(a.res_id(), &[1]);
    assert_eq!(a.res_id_present(), &[true]);
    assert_eq!(a.coord_x(), &[11.1f64]);
    assert_eq!(a.coord_y(), &[22.2f64]);
    assert_eq!(a.coord_z(), &[33.3f64]);
    assert_eq!(a.occupancy(), &[1.0f64]);
    assert_eq!(a.b_factor(), &[42.05f64]);
    assert_eq!(a.element().get(0), Some("C"));
    assert_eq!(a.atom_id().get(0), Some("1")); // serial rendered
    assert_eq!(a.hetero(), &[false]);
}

#[test]
fn parse_hybrid36_serial_and_resseq() {
    // serial A0000 = 100000, resSeq A000 = 10000 — beyond the decimal range.
    let rec = record(
        "ATOM",
        &[
            (6, "A0000"),
            (12, "N"),
            (17, "GLY"),
            (21, "B"),
            (22, "A000"),
            (30, "   0.000"),
            (38, "   0.000"),
            (46, "   0.000"),
            (77, "N"),
        ],
    );
    let a = parse(&rec).unwrap();
    assert_eq!(a.atom_id().get(0), Some("100000")); // hybrid-36 serial
    assert_eq!(a.res_id(), &[10000]); // hybrid-36 resSeq
    assert_eq!(a.auth_seq_id().get(0), Some("10000"));
}

#[test]
fn parse_hetatm_twochar_chain_and_charge() {
    let rec = record(
        "HETATM",
        &[
            (6, "    5"),
            (12, "FE"),
            (17, " FE"),
            (20, "AA"), // two-char chain, cols 21-22
            (22, "  10"),
            (30, "   1.000"),
            (38, "   2.000"),
            (46, "   3.000"),
            (76, "FE"),
            (78, "2+"), // charge cols 79-80
        ],
    );
    let a = parse(&rec).unwrap();
    assert_eq!(a.hetero(), &[true]);
    assert_eq!(a.chain_id().get(0), Some("AA"));
    assert_eq!(a.element().get(0), Some("FE"));
    assert_eq!(a.charge(), &[2.0f64]); // "2+" -> +2
}

#[test]
fn parse_insertion_code() {
    let rec = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "CA"),
            (17, "ALA"),
            (21, "A"),
            (22, "  82"),
            (26, "A"), // iCode col 27
            (30, "   0.000"),
            (38, "   0.000"),
            (46, "   0.000"),
        ],
    );
    let a = parse(&rec).unwrap();
    assert_eq!(a.res_id(), &[82]);
    assert_eq!(a.ins_code().get(0), Some("A"));
}

#[test]
fn parse_skips_non_atom_records() {
    let atom = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "CA"),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    let input = format!("HEADER    x\nSEQRES  y\n{atom}\nTER\nEND\n");
    let a = parse(&input).unwrap();
    assert_eq!(a.len(), 1); // only the ATOM record
    assert_eq!(a.atom_name().get(0), Some("CA"));
}

#[test]
fn parse_negative_charge_and_empty_are_zero() {
    let minus = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "O"),
            (17, "HOH"),
            (21, "A"),
            (22, "   1"),
            (78, "1-"),
        ],
    );
    assert_eq!(parse(&minus).unwrap().charge(), &[-1.0f64]);
    let blank = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "O"),
            (17, "HOH"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    assert_eq!(parse(&blank).unwrap().charge(), &[0.0f64]);
}

#[test]
fn parse_infers_blank_element_from_atom_name() {
    // defect 1: PDB-REDO leaves the element column (77-78) blank; the reader
    // infers it from the atom-name columns (13-14, the wwPDB element slot).
    // A water: atom name " O" (col 13 blank, O in col 14) -> element O.
    let water = record(
        "HETATM",
        &[
            (6, " 2260"),
            (13, "O"), // col 14 = 'O', col 13 blank
            (17, "HOH"),
            (21, "A"),
            (22, "  10"),
            (30, "  31.110"),
            (38, "  23.767"),
            (46, "   8.933"),
            // element column left blank
        ],
    );
    assert_eq!(parse(&water).unwrap().element().get(0), Some("O"));
    // The column position disambiguates: "CA" in cols 13-14 is calcium (Ca), while " CA"
    // (col 13 blank) is a C-alpha carbon (C) — both with a blank element column.
    let calcium = record(
        "HETATM",
        &[
            (6, "    1"),
            (12, "CA"),
            (17, " CA"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    assert_eq!(parse(&calcium).unwrap().element().get(0), Some("CA"));
    let c_alpha = record(
        "ATOM",
        &[
            (6, "    1"),
            (13, "CA"),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    assert_eq!(parse(&c_alpha).unwrap().element().get(0), Some("C"));
}

#[test]
fn parse_and_write_altloc() {
    // Two alternate conformations of the same atom (altLoc A / B in column 17).
    let a = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "CA"),
            (16, "A"),
            (17, "SER"),
            (21, "A"),
            (22, "   1"),
            (30, "   1.000"),
            (38, "   2.000"),
            (46, "   3.000"),
            (54, "  0.50"),
            (77, "C"),
        ],
    );
    let b = record(
        "ATOM",
        &[
            (6, "    2"),
            (12, "CA"),
            (16, "B"),
            (17, "SER"),
            (21, "A"),
            (22, "   1"),
            (30, "   1.100"),
            (38, "   2.100"),
            (46, "   3.100"),
            (54, "  0.50"),
            (77, "C"),
        ],
    );
    let input = format!("{a}\n{b}\n");
    let arr = parse(&input).unwrap();
    assert_eq!(arr.alt_id().get(0), Some("A"));
    assert_eq!(arr.alt_id().get(1), Some("B"));
    // The writer emits altLoc at column 17 and the round-trip preserves it.
    let text = crate::to_pdb(&arr).unwrap();
    let line0 = text.lines().next().unwrap();
    assert_eq!(line0.as_bytes()[16], b'A'); // col 17
    let reparsed = parse(&text).unwrap();
    assert_eq!(reparsed.alt_id().get(1), Some("B"));
    assert_eq!(reparsed, arr); // full round-trip incl. altloc
}

#[test]
fn parse_reseq_overflow_reads_shifted_coordinates() {
    // defect 2: a decimal resSeq 10001 overflows cols 23-26 into col 27, shifting
    // the coordinate block. The reader must re-read resSeq + coords from the whitespace tail
    // rather than read y = z = 0 from the misaligned fixed columns.
    let line = "HETATM 2260  O   HOH A10001      31.110  23.767   8.933  1.00 45.85\n";
    let a = parse(line).unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a.res_id(), &[10001]);
    assert_eq!(a.coord_x(), &[31.110f64]);
    assert_eq!(a.coord_y(), &[23.767f64]);
    assert_eq!(a.coord_z(), &[8.933f64]);
    assert_eq!(a.occupancy(), &[1.0f64]);
    assert_eq!(a.b_factor(), &[45.85f64]);
    assert_eq!(a.element().get(0), Some("O")); // blank element inferred (defect 1)
    assert_eq!(a.ins_code().get(0), Some(""));
}

// ── residue-name aliases (the tilde-hetnam extension) ────────────────────────

/// PDB-REDO entry 6q3o's own records: the `HET` and `HETNAM` records of the residue
/// A1IMX, written `~MX`, and the atom records where chain H enters it.
const ALIAS_HET: &str =
    "HET    ~MX  H   3      33     real CCD code: A1IMX                              \n";
const ALIAS_HETNAM: &str =
    "HETNAM     ~MX                                                         A1IMX    \n";
const ALIAS_ATOMS: &str = concat!(
    "HETATM 8858  CE1 QUJ H   2      10.947  -1.231  22.756  1.00 44.93           C  \n",
    "ANISOU 8858  CE1 QUJ H   2     6857   4713   5501   -605   -774  -1158       C  \n",
    "HETATM 8859  N35 ~MX H   3       5.701  -6.932   5.995  1.00 27.32           N  \n",
    "ANISOU 8859  N35 ~MX H   3     3562   3957   2860   -210   -820     20       N  \n",
    "HETATM 8860  C34 ~MX H   3       6.821  -7.835   6.066  1.00 25.74           C  \n",
);

fn res_names(input: &str) -> Vec<String> {
    let atoms = parse(input).unwrap();
    atoms.res_name().iter().map(String::from).collect()
}

#[test]
fn parse_reads_a_tilde_alias_as_the_name_its_hetnam_gives() {
    let file = [ALIAS_HET, ALIAS_HETNAM, ALIAS_ATOMS].concat();
    assert_eq!(res_names(&file), ["QUJ", "A1IMX", "A1IMX"]);
    // Nothing else about the atoms moves.
    let atoms = parse(&file).unwrap();
    assert_eq!(atoms.atom_name().get(1), Some("N35"));
    assert_eq!(atoms.res_id(), &[2, 3, 3]);
    assert_eq!(atoms.coord_x(), &[10.947f64, 5.701, 6.821]);

    // The record counts wherever it is, and whether the atom is ATOM or HETATM.
    assert_eq!(
        res_names(&[ALIAS_ATOMS, ALIAS_HETNAM].concat()),
        ["QUJ", "A1IMX", "A1IMX"]
    );
    let as_atom = ALIAS_ATOMS.replace("HETATM", "ATOM  ");
    assert_eq!(
        res_names(&[ALIAS_HETNAM, &as_atom].concat()),
        ["QUJ", "A1IMX", "A1IMX"]
    );
    // A record cut short after the name still names it.
    assert_eq!(
        res_names(&[ALIAS_HETNAM.trim_end(), "\n", ALIAS_ATOMS].concat()),
        ["QUJ", "A1IMX", "A1IMX"]
    );
}

#[test]
fn parse_models_reads_a_tilde_alias_in_every_model() {
    let file = [
        "MODEL        1\n",
        ALIAS_ATOMS,
        "ENDMDL\nMODEL        2\n",
        ALIAS_ATOMS,
        "ENDMDL\n",
        ALIAS_HETNAM,
    ]
    .concat();
    let models = crate::parse_models(&file).unwrap();
    assert_eq!(models.len(), 2);
    for model in &models {
        let names: Vec<&str> = model.atoms.res_name().iter().collect();
        assert_eq!(names, ["QUJ", "A1IMX", "A1IMX"]);
    }
}

#[test]
fn each_tilde_alias_of_a_file_reads_as_its_own_name() {
    // PDB-REDO entry 7h7u's own records: two long names, two aliases.
    let file = concat!(
        "HETNAM     ~QD                                                         A1AQD    \n",
        "HETNAM     ~QE                                                         A1AQE    \n",
        "HETATM 2790  C4  ~QD B 205      35.893  42.173  10.369  0.60 41.53           C  \n",
        "HETATM 4261  C4  ~QE C 304       5.290  22.882 -19.444  0.60 36.85           C  \n",
    );
    assert_eq!(res_names(file), ["A1AQD", "A1AQE"]);
    // The same with CRLF line ends, and with the records inside the one MODEL span.
    assert_eq!(res_names(&file.replace('\n', "\r\n")), ["A1AQD", "A1AQE"]);
    let in_model = ["MODEL        1\n", file, "ENDMDL\n"].concat();
    assert_eq!(res_names(&in_model), ["A1AQD", "A1AQE"]);
    // An alias shorter than its three columns, flush right like any residue name.
    let short = file.replace("~QD", " ~D");
    assert_eq!(res_names(&short), ["A1AQD", "A1AQE"]);
}

#[test]
fn only_the_name_columns_of_a_tilde_alias_hetnam_rename_a_residue() {
    let as_written = ["QUJ", "~MX", "~MX"];
    // No HETNAM record: the alias is all the file says. The HET record's remark is
    // free text and names nothing.
    assert_eq!(res_names(ALIAS_ATOMS), as_written);
    assert_eq!(res_names(&[ALIAS_HET, ALIAS_ATOMS].concat()), as_written);
    // Columns 72-79 blank, or filled with column 71 not blank (the name written one
    // column early, or the record's text running on into them).
    let blank = "HETNAM     ~MX SOME CHEMICAL NAME\n";
    assert_eq!(res_names(&[blank, ALIAS_ATOMS].concat()), as_written);
    let early = alloc::format!("{:<70}A1IMX\n", "HETNAM     ~MX");
    assert_eq!(res_names(&[&early, ALIAS_ATOMS].concat()), as_written);
    // Another alias's record.
    let other = ALIAS_HETNAM.replace("~MX", "~MY");
    assert_eq!(res_names(&[&other, ALIAS_ATOMS].concat()), as_written);

    // A residue that is not a tilde alias is never renamed, whatever those columns
    // hold: files of the format before 1996 carry the entry ID and a line number there.
    let old_format = alloc::format!("{:<72}4HHB 123\n", "HETNAM     QUJ PROTOPORPHYRIN IX");
    assert_eq!(res_names(&[&old_format, ALIAS_ATOMS].concat()), as_written);
}

#[test]
fn hetnam_name_columns_are_72_to_79() {
    // Text that fills column 70 leaves the name its own field; column 80 is outside it.
    let full = alloc::format!("HETNAM     ~MX {:N<55} A1IMXQRST\n", "");
    assert_eq!(
        res_names(&[&full, ALIAS_ATOMS].concat()),
        ["QUJ", "A1IMXQRS", "A1IMXQRS"]
    );
    let last = alloc::format!("{:<78}A\n", "HETNAM     ~MX");
    assert_eq!(res_names(&[&last, ALIAS_ATOMS].concat()), ["QUJ", "A", "A"]);
    let past = alloc::format!("{:<79}A\n", "HETNAM     ~MX");
    assert_eq!(
        res_names(&[&past, ALIAS_ATOMS].concat()),
        ["QUJ", "~MX", "~MX"]
    );
}

#[test]
fn a_tilde_alias_given_two_names_is_an_error() {
    // The same name twice is no conflict.
    let twice = [ALIAS_HETNAM, ALIAS_HETNAM, ALIAS_ATOMS].concat();
    assert_eq!(res_names(&twice), ["QUJ", "A1IMX", "A1IMX"]);

    let other = ALIAS_HETNAM.replace("A1IMX", "A1IMY");
    let file = [ALIAS_HET, ALIAS_HETNAM, ALIAS_ATOMS, &other].concat();
    let refused = PdbError::ConflictingAlias { record: 8 };
    assert_eq!(parse(&file), Err(refused.clone()));
    assert_eq!(crate::parse_models(&file), Err(refused.clone()));
    assert_eq!(
        refused.to_string(),
        "record 8: HETNAM gives a residue-name alias a second, different name"
    );
    assert!(core::error::Error::source(&refused).is_none());
}

#[test]
fn a_long_residue_name_read_from_an_alias_does_not_fit_to_pdb() {
    // The writer has no alias form: it refuses a name over three characters.
    let atoms = parse(&[ALIAS_HETNAM, ALIAS_ATOMS].concat()).unwrap();
    assert!(crate::to_pdb(&atoms).is_err());
    assert!(crate::to_pdb(&parse(ALIAS_ATOMS).unwrap()).is_ok());
}

// ───────────────────── adversarial no-panic sweep (fixed-column / hybrid-36) ─────────────
// Structure-aware malformed legacy-PDB: truncated records, bad hybrid-36 literals, garbage
// numeric fields, oversize lines, non-ASCII (byte-column splits), the resSeq-overflow path.
// Contract: parse-or-reject, never panic / OOB / overflow. Reaching each iteration is the
// no-panic assertion.
#[test]
fn adversarial_pdb_no_panic() {
    let huge = alloc::format!("ATOM  {}\n", "9".repeat(200_000)); // oversize record line
    let many = "ATOM      1  N   ALA A   1       0.000   0.000   0.000\n".repeat(50_000);
    let owned = [&huge, &many];
    for input in owned {
        drop(parse(input));
    }

    let cases: &[&str] = &[
        "",                                                     // empty
        "   \n\t\n",                                            // whitespace
        "ATOM",                                                 // truncated record name
        "ATOM  ",                                               // record name + spaces, no fields
        "ATOM      1",                                          // cut mid-serial
        "HETATM",                                               // truncated HETATM
        "ATOM  A=BC0  N   ALA A   1\n",                         // invalid hybrid-36 serial
        "ATOM      1  N   ALA AABCD\n",                         // invalid hybrid-36 resSeq region
        "ATOM      1  N   ALA A   1     abc   def   ghi\n",     // non-numeric coords
        "ATOM      1  N   ALA A   1       1e999   0.0   0.0\n", // overflowing float
        "ATOM      1  N   ALA A10001      1.0 2.0 3.0\n",       // resSeq overflow (col-27 digit)
        "HETATM 2260  O   HOH A100001     1.0\n",               // deeper resSeq overflow
        "ATOM      1 \u{00e9}\u{00e9}   ALA A   1\n",           // multibyte in the name column
        "ATOM      1  N   ALA A   1                  99+\n",    // stray charge-like field
        "ATOM      1  N   ALA A   1  X.YZ  bad  cols\n",        // garbage in fixed columns
        "END\n",                                                // terminator only
        "MODEL        1\nATOM\nENDMDL\n",                       // model wrapper + truncated atom
        "ATOM\nATOM\nATOM\n",                                   // repeated truncated records
        "\u{feff}ATOM      1  N   ALA A   1\n",                 // BOM prefix
        "HETNAM",                                               // truncated HETNAM
        "HETNAM     ~MX\nATOM      1  N   ~MX A   1\n",         // alias record with no name
        // multibyte across the alias columns, column 71 and the name columns
        "HETNAM    \u{00e9}~X\n",
        "HETNAM     ~MX                                                      \u{00e9}A1IMX\n",
        "HETNAM     ~MX                                                         A1IMX\u{00e9}\u{00e9}\n",
    ];
    for input in cases {
        drop(parse(input));
        drop(crate::parse_models(input));
    }
}

// ── record-parsing edge semantics ────────────────────────────────────────────
// `adversarial_pdb_no_panic` above proves these inputs do not panic; these pin
// what they must *mean*. A regression that silently changed a default, mislabelled
// an error field, or let a non-finite coordinate through would pass that test.

#[test]
fn parse_error_identifies_the_record_and_field() {
    let good = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, " N  "),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
        ],
    );

    // Bad hybrid-36 serial on the THIRD line.
    let bad_serial = record(
        "ATOM",
        &[
            (6, "A=BC0"),
            (12, " N  "),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    let input = alloc::format!("{good}\n{good}\n{bad_serial}\n");
    match parse(&input) {
        Err(PdbError::Hybrid36 { record, field, .. }) => {
            assert_eq!(record, 3, "1-based record number of the offending line");
            assert_eq!(field, "serial");
        }
        other => panic!("expected a Hybrid36 serial error, got {other:?}"),
    }

    // Bad resSeq on the FIRST line — the other labelled field.
    let bad_resseq = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, " N  "),
            (17, "ALA"),
            (21, "A"),
            (22, "=BC="),
        ],
    );
    match parse(&bad_resseq) {
        Err(PdbError::Hybrid36 { record, field, .. }) => {
            assert_eq!(record, 1);
            assert_eq!(field, "resSeq");
        }
        other => panic!("expected a Hybrid36 resSeq error, got {other:?}"),
    }
}

#[test]
fn parse_record_without_coordinates_is_an_error() {
    // A record cut off after resSeq has no x, y or z: an error, never 0.0.
    assert!(matches!(
        parse("ATOM      1  N   ALA A   1"),
        Err(PdbError::InvalidValue {
            record: 1,
            field: "x"
        })
    ));
}

#[test]
fn parse_record_without_occupancy_and_b_uses_documented_defaults() {
    // Occupancy and B absent or blank take their defaults — occupancy 1.0 is the
    // AtomWorks convention, NOT 0.0.
    let a = parse("ATOM      1  N   ALA A   1       1.000   2.000   3.000").unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a.coord_x(), &[1.0f64]);
    assert_eq!(a.occupancy(), &[1.0f64], "occupancy defaults to 1.0");
    assert_eq!(a.b_factor(), &[0.0f64], "B defaults to 0.0");
    assert_eq!(a.charge(), &[0.0f64]);
    assert_eq!(a.ins_code().iter().next(), Some(""));
}

/// An `ATOM` record with x, y, z, occupancy and B at their fixed columns, each field
/// right-justified in its width.
fn numbers_record(x: &str, y: &str, z: &str, occ: &str, b: &str) -> String {
    let (x, y, z) = (
        alloc::format!("{x:>8}"),
        alloc::format!("{y:>8}"),
        alloc::format!("{z:>8}"),
    );
    let (occ, b) = (alloc::format!("{occ:>6}"), alloc::format!("{b:>6}"));
    record(
        "ATOM",
        &[
            (6, "    1"),
            (12, " N  "),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
            (30, &x),
            (38, &y),
            (46, &z),
            (54, &occ),
            (60, &b),
        ],
    )
}

#[test]
fn parse_refuses_a_number_it_cannot_use_and_defaults_a_blank_occupancy_and_b() {
    for (fields, name) in [
        (["1e999", "2", "3", "0.5", "20"], "x"),
        (["nan", "2", "3", "0.5", "20"], "x"),
        (["1", "abcd", "3", "0.5", "20"], "y"),
        (["1", "2", "", "0.5", "20"], "z"),
        (["1", "2", "-nan", "0.5", "20"], "z"),
        (["1", "inf", "3", "0.5", "20"], "y"),
        (["1", "2", "3", "1e999", "20"], "occupancy"),
        (["1", "2", "3", "nan", "20"], "occupancy"),
        (["1", "2", "3", "junk", "20"], "occupancy"),
        (["1", "2", "3", "******", "20"], "occupancy"),
        // PDB has no standard uncertainty.
        (["1", "2", "3", "0.5(1)", "20"], "occupancy"),
        (["1", "2", "3", "0.5", "-inf"], "B"),
        (["1", "2", "3", "0.5", "-nan"], "B"),
        (["1", "2", "3", "0.5", "+NaN"], "B"),
        (["1", "2", "3", "0.5", "inf"], "B"),
        (["1", "2", "3", "0.5", "1,5"], "B"),
        // A NaN B makes no atom unresolved.
        (["nan", "2", "3", "1.00", "nan"], "x"),
        (["1", "2", "nan", "0.00", "nan"], "z"),
    ] {
        let [x, y, z, occ, b] = fields;
        match parse(&numbers_record(x, y, z, occ, b)) {
            Err(PdbError::InvalidValue { record: 1, field }) => {
                assert_eq!(field, name, "{fields:?}");
            }
            other => panic!("expected InvalidValue for {name} {fields:?}, got {other:?}"),
        }
    }
    for (occ, b, want) in [
        ("", "20", (1.0, 20.0)),
        ("0.5", "", (0.5, 0.0)),
        ("", "", (1.0, 0.0)),
        // Range is not checked.
        ("2.00", "-5.00", (2.0, -5.0)),
    ] {
        let a = parse(&numbers_record("1", "2", "3", occ, b)).unwrap();
        assert_eq!((a.occupancy()[0], a.b_factor()[0]), want, "{occ:?} {b:?}");
    }
}

#[test]
fn an_unusable_number_says_where_nan_is_read() {
    let shown = |field| PdbError::InvalidValue { record: 4, field }.to_string();
    assert_eq!(
        shown("occupancy"),
        "record 4: `occupancy` is missing or not a finite number; nan is read only in B and \
         in the coordinates of an unresolved atom (all three nan, occupancy 0)"
    );
    assert_eq!(
        shown("resSeq"),
        "record 4: `resSeq` is missing or not a finite number"
    );
}

#[test]
fn parse_reads_a_nan_b_on_a_resolved_atom() {
    let nan = f64::NAN.to_bits();
    for b in ["nan", "NaN", "NAN"] {
        let a = parse(&numbers_record("1.000", "2.000", "3.000", "1.00", b)).unwrap();
        assert_eq!(a.b_factor()[0].to_bits(), nan, "{b}");
        assert_eq!((a.coord_x(), a.occupancy()), (&[1.0][..], &[1.0][..]));
    }
    // The models read and the rows read: two models, a NaN B in the second.
    let atom = |b: &str| numbers_record("1.000", "2.000", "3.000", "1.00", b);
    let text = alloc::format!(
        "MODEL        1\n{}\nENDMDL\nMODEL        2\n{}\nENDMDL\nEND\n",
        atom("20.00"),
        atom("nan")
    );
    let models = crate::parse_models(&text).unwrap();
    let b = |m: &Model| m.atoms.b_factor()[0].to_bits();
    assert_eq!(
        models.iter().map(b).collect::<Vec<_>>(),
        [20.0_f64.to_bits(), nan]
    );
    let rows = crate::parse_rows(&text).unwrap();
    let bits: Vec<u64> = rows.atoms.b_factor().iter().map(|v| v.to_bits()).collect();
    assert_eq!(
        (bits, rows.serials),
        (vec![20.0_f64.to_bits(), nan], vec![1, 2])
    );
}

#[test]
fn parse_reads_an_unresolved_atom_with_nan_coordinates() {
    // A NaN coordinate as `%8.3f` writes it: `     nan`.
    for (x, occ, b, b_bits) in [
        ("nan", "0.00", "nan", f64::NAN.to_bits()),
        ("NaN", "0", "20.00", 20.0_f64.to_bits()),
        ("NAN", "-0.00", "", 0.0_f64.to_bits()),
    ] {
        let a = parse(&numbers_record(x, "nan", "nan", occ, b)).unwrap();
        for column in [a.coord_x(), a.coord_y(), a.coord_z()] {
            assert_eq!(column[0].to_bits(), f64::NAN.to_bits(), "{x} {occ} {b}");
        }
        assert_eq!(a.occupancy(), &[0.0]);
        assert_eq!(a.b_factor()[0].to_bits(), b_bits);
    }
    for (fields, name) in [
        (["nan", "nan", "nan", "0.50", "20"], "x"),
        (["nan", "nan", "nan", "", "20"], "x"),
        (["1", "nan", "nan", "0", "20"], "y"),
        (["nan", "nan", "inf", "0", "20"], "z"),
        (["nan", "nan", "nan", "nan", "20"], "occupancy"),
        // Occupancy exactly 0, not merely not positive; the token unsigned.
        (["nan", "nan", "nan", "-1.00", "20"], "x"),
        (["-nan", "-nan", "-nan", "0", "20"], "x"),
        (["nan", "nan", "nan", "0", "-nan"], "B"),
        (["nan", "nan", "nan", "nan", "nan"], "occupancy"),
    ] {
        let [x, y, z, occ, b] = fields;
        match parse(&numbers_record(x, y, z, occ, b)) {
            Err(PdbError::InvalidValue { record: 1, field }) => {
                assert_eq!(field, name, "{fields:?}");
            }
            other => panic!("expected InvalidValue for {name} {fields:?}, got {other:?}"),
        }
    }
}

#[test]
fn parse_refuses_a_number_field_cut_through_a_character() {
    // `é` is two bytes: a field edge inside it is not a blank field but garbage.
    let fixed =
        "ATOM      1  N   ALA A   1       1.000   2.000   3.000  1.0\u{e9}  0.00           N\n";
    let wide =
        "ATOM      1  N   ALA A10000       1.000   2.000   3.000  1.0\u{e9}  0.00           N\n";
    for line in [fixed, wide] {
        assert_eq!(
            parse(line),
            Err(PdbError::InvalidValue {
                record: 1,
                field: "occupancy"
            }),
            "{line}"
        );
    }
}

#[test]
fn parse_accepts_crlf_line_endings() {
    // Real archive files are frequently CRLF; the trailing \r must not leak into
    // the last column field (charge, 79-80) or split records.
    let rec = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, " N  "),
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
            (30, "   1.000"),
            (38, "   2.000"),
            (46, "   3.000"),
        ],
    );
    let crlf = alloc::format!("{rec}\r\n{rec}\r\n");
    let a = parse(&crlf).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a.coord_x(), &[1.0f64, 1.0f64]);
    assert_eq!(a.charge(), &[0.0f64, 0.0f64], "no \\r in the charge field");
    assert_eq!(a.chain_id().iter().next(), Some("A"));
}

#[test]
fn parse_resseq_overflow_with_unparseable_tail_is_an_error() {
    // Column 27 holds a digit, so the wide-resSeq dialect is detected; a tail that does
    // not parse is an error, not a re-read of the fixed columns.
    let fused =
        "ATOM      1  N   ALA A10000      -100.000-200.000-300.000  1.00 10.00           N\n";
    assert!(matches!(
        parse(fused),
        Err(PdbError::InvalidValue {
            record: 1,
            field: "x"
        })
    ));
    let short = "ATOM      1  N   ALA A   15      7.000";
    assert!(matches!(
        parse(short),
        Err(PdbError::InvalidValue { field: "y", .. })
    ));
}

#[test]
fn parse_resseq_overflow_reads_occupancy_and_b_from_their_fields_after_z() {
    // The block shifted one column right by resSeq 10000: occupancy and B are the two
    // six-column fields after z, so a blank occupancy stays blank.
    let line = |occ: &str, b: &str| {
        alloc::format!(
            "ATOM      1  N   ALA A10000       1.000   2.000   3.000{occ:>6}{b:>6}           N\n"
        )
    };
    for (occ, b, want) in [
        ("0.50", "10.00", (0.5, 10.0)),
        ("", "10.00", (1.0, 10.0)),
        ("0.50", "", (0.5, 0.0)),
        ("", "", (1.0, 0.0)),
        // B fills its field: one column off would cut a number in two.
        ("0.50", "-99.99", (0.5, -99.99)),
    ] {
        let a = parse(&line(occ, b)).unwrap();
        assert_eq!(a.coord_z(), &[3.0f64], "{occ:?} {b:?}");
        assert_eq!((a.occupancy()[0], a.b_factor()[0]), want, "{occ:?} {b:?}");
    }
    for (occ, b, name) in [
        ("nan", "10.00", "occupancy"),
        ("N", "", "occupancy"),
        ("0.50", "inf", "B"),
    ] {
        assert_eq!(
            parse(&line(occ, b)),
            Err(PdbError::InvalidValue {
                record: 1,
                field: name
            }),
            "{occ:?} {b:?}"
        );
    }
    // An unresolved atom in the shifted form.
    let a =
        parse("ATOM      1  N   ALA A10000         nan     nan     nan  0.00   nan           N\n")
            .unwrap();
    assert!(a.coord_x()[0].is_nan() && a.coord_z()[0].is_nan());
    assert_eq!(a.b_factor()[0].to_bits(), f64::NAN.to_bits());
}

#[test]
fn parse_infers_hydrogen_from_four_character_names() {
    for name in ["HD21", "HG11"] {
        let rec = record(
            "ATOM",
            &[
                (6, "    1"),
                (12, name),
                (17, "LEU"),
                (21, "A"),
                (22, "   1"),
            ],
        );
        let a = parse(&rec).unwrap();
        assert_eq!(a.element().iter().next(), Some("H"), "{name}");
    }
    // A two-character name in the same columns stays the element it spells.
    let mercury = record(
        "HETATM",
        &[
            (6, "    1"),
            (12, "HG  "),
            (17, " HG"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    assert_eq!(parse(&mercury).unwrap().element().iter().next(), Some("HG"));
}

#[test]
fn parse_infers_element_from_numeric_prefixed_atom_name() {
    // wwPDB right-justifies the element in columns 13-14; hydrogens are commonly
    // named "1HB"/"2HB", so the leading digit must be trimmed, not read as element.
    let rec = record(
        "ATOM",
        &[
            (6, "    1"),
            (12, "1HB "), // atom name with a numeric prefix, blank element column
            (17, "ALA"),
            (21, "A"),
            (22, "   1"),
        ],
    );
    let a = parse(&rec).unwrap();
    assert_eq!(
        a.element().iter().next(),
        Some("H"),
        "digit trimmed, element is H"
    );
}

#[test]
fn an_element_inferred_from_the_atom_name_is_an_element_or_empty() {
    // Blank element column; each row is columns 13-16 and the element read.
    let cases = [
        ("CA  ", "CA"), // a real two-letter symbol at column 13: calcium
        ("CD  ", "CD"), // cadmium
        ("OD1 ", ""),   // no element OD: empty, not a guess
        ("XQ  ", ""),   // no element XQ
        (" C  ", "C"),  // a space then a letter
        (" X  ", ""),   // a single letter that is no element
        ("1HB ", "H"),  // digit first
        ("HG11", "H"),  // four characters starting with H keep the hydrogen rule
        ("  CB", ""),   // letters only in columns 15-16
        ("ca  ", "CA"), // lower case is upper-cased
        (" d  ", "D"),  // deuterium
        ("    ", ""),   // no name
    ];
    for (name, want) in cases {
        let rec = record(
            "ATOM",
            &[
                (6, "    1"),
                (12, name),
                (17, "ALA"),
                (21, "A"),
                (22, "   1"),
            ],
        );
        let a = parse(&rec).unwrap();
        assert_eq!(a.element().iter().next(), Some(want), "atom name {name:?}");
    }
}

#[test]
fn the_inference_table_holds_118_elements_and_deuterium_once_each() {
    let mut seen = alloc::collections::BTreeSet::new();
    for e in crate::record::ELEMENTS {
        assert!(seen.insert(e), "{e} twice");
        assert!(e.bytes().all(|b| b.is_ascii_uppercase()), "{e}");
    }
    assert_eq!(seen.len(), 119);
    // The periodic table, a period a line, then deuterium.
    let table = "H He
        Li Be B C N O F Ne
        Na Mg Al Si P S Cl Ar
        K Ca Sc Ti V Cr Mn Fe Co Ni Cu Zn Ga Ge As Se Br Kr
        Rb Sr Y Zr Nb Mo Tc Ru Rh Pd Ag Cd In Sn Sb Te I Xe
        Cs Ba La Ce Pr Nd Pm Sm Eu Gd Tb Dy Ho Er Tm Yb Lu Hf Ta W Re Os Ir Pt Au Hg Tl Pb Bi Po
        At Rn
        Fr Ra Ac Th Pa U Np Pu Am Cm Bk Cf Es Fm Md No Lr Rf Db Sg Bh Hs Mt Ds Rg Cn Nh Fl Mc Lv
        Ts Og
        D";
    let want: alloc::collections::BTreeSet<String> = table
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect();
    let have: alloc::collections::BTreeSet<String> =
        seen.iter().map(|e| String::from(*e)).collect();
    assert_eq!(have, want);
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
fn write_pdb_reports_a_failing_sink() {
    let arr = parse(&atom_at(1, 1.0)).unwrap();
    // One atom is two writes, its record and the closing END; either may fail.
    for at in [0, 1] {
        assert!(
            matches!(
                crate::write_pdb(&mut FailingSink { at, seen: 0 }, &arr),
                Err(crate::PdbWriteError::Sink(_))
            ),
            "{at}"
        );
    }
    let mut counting = FailingSink { at: 2, seen: 0 };
    assert!(crate::write_pdb(&mut counting, &arr).is_ok());
    assert_eq!(counting.seen, 2);
}
