// SPDX-License-Identifier: BSD-3-Clause
//! Unit tests for the shared model: the builder's length validation, the CSR
//! partition validator, and the CifValue/Presence primitives.

use crate::{
    AtomArrayBuilder, CifValue, Hierarchy, ModelError, Presence, RES_ID_NULL, Range, StringColumn,
};
use alloc::string::{String, ToString};
use alloc::vec;

/// A builder with every column filled to length `n` and an empty hierarchy.
fn full_builder(n: usize) -> AtomArrayBuilder {
    let strs =
        || -> StringColumn { StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap() };
    AtomArrayBuilder {
        n,
        chain_id: strs(),
        res_id: vec![1; n],
        res_id_present: vec![true; n],
        res_name: strs(),
        atom_name: strs(),
        element: strs(),
        hetero: vec![false; n],
        coord_x: vec![0.0; n],
        coord_y: vec![0.0; n],
        coord_z: vec![0.0; n],
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: strs(),
        auth_seq_id: strs(),
        atom_id: strs(),
        ins_code: strs(),
        alt_id: strs(),
        auth_asym_id: strs(),
        hierarchy: Hierarchy::default(),
    }
}

#[test]
fn build_happy_path() {
    let array = full_builder(3).build().unwrap();
    assert_eq!(array.len(), 3);
    assert!(!array.is_empty());
    assert_eq!(array.coord_x().len(), 3);
    assert_eq!(array.chain_id().len(), 3);
    assert_eq!(array.res_id(), &[1, 1, 1]);
    assert_eq!(array.hierarchy().models, []);
}

#[test]
fn equality_takes_nan_as_equal_to_nan_and_compares_every_other_float_by_value() {
    let with = |x: f64, b: f64| {
        let mut builder = full_builder(2);
        builder.coord_x[1] = x;
        builder.b_factor[1] = b;
        builder.build().unwrap()
    };
    let unresolved = with(f64::NAN, f64::NAN);
    assert_eq!(unresolved, unresolved.clone());
    assert_eq!(
        unresolved,
        with(f64::from_bits(0xfff8_0000_0000_0001), f64::NAN)
    );
    assert_ne!(unresolved, with(0.0, f64::NAN));
    assert_ne!(unresolved, with(f64::NAN, 0.0));
    assert_eq!(with(0.0, 1.0), with(-0.0, 1.0));
    assert_ne!(with(1.0, 1.0), with(1.0, 2.0));
    // Every other column still counts.
    let mut builder = full_builder(2);
    builder.coord_x[1] = f64::NAN;
    builder.b_factor[1] = f64::NAN;
    builder.charge[0] = 1.0;
    assert_ne!(unresolved, builder.build().unwrap());
    assert_ne!(unresolved, full_builder(1).build().unwrap());
}

#[test]
fn build_empty_is_ok() {
    let array = full_builder(0).build().unwrap();
    assert_eq!(array.len(), 0);
    assert!(array.is_empty());
}

#[test]
fn build_column_length_mismatch_is_error() {
    let mut b = full_builder(3);
    b.coord_y.pop(); // now length 2
    assert_eq!(
        b.build(),
        Err(ModelError::ColumnLengthMismatch {
            column: "Cartn_y",
            expected: 3,
            actual: 2,
        })
    );
}

#[test]
fn build_string_column_mismatch_names_token() {
    let mut b = full_builder(2);
    b.ins_code = StringColumn::from_str_iter(core::iter::repeat_n("", 3)).unwrap(); // now length 3
    assert_eq!(
        b.build(),
        Err(ModelError::ColumnLengthMismatch {
            column: "pdbx_PDB_ins_code",
            expected: 2,
            actual: 3,
        })
    );
}

#[test]
fn build_rejects_unpartitioned_hierarchy() {
    let mut b = full_builder(4);
    // residues claim to cover atoms but leave a gap.
    b.hierarchy.residues = vec![Range { start: 0, len: 2 }, Range { start: 3, len: 1 }];
    assert_eq!(b.build(), Err(ModelError::NonContiguousPartition));
}

#[test]
fn build_accepts_valid_hierarchy() {
    let mut b = full_builder(4);
    b.hierarchy.models = vec![Range { start: 0, len: 1 }]; // 1 model over 1 chain
    b.hierarchy.chains = vec![Range { start: 0, len: 2 }]; // 1 chain over 2 residues
    b.hierarchy.residues = vec![Range { start: 0, len: 2 }, Range { start: 2, len: 2 }];
    let array = b.build().unwrap();
    assert_eq!(array.hierarchy().residues.len(), 2);
    assert_eq!(array.hierarchy().models, [Range { start: 0, len: 1 }]);
}

#[test]
fn checked_partition_cases() {
    let ok = [Range { start: 0, len: 2 }, Range { start: 2, len: 3 }];
    assert_eq!(Hierarchy::checked_partition(&ok, 5), Ok(()));

    // gap
    let gap = [Range { start: 0, len: 2 }, Range { start: 3, len: 2 }];
    assert_eq!(
        Hierarchy::checked_partition(&gap, 5),
        Err(ModelError::NonContiguousPartition)
    );
    // overlap
    let overlap = [Range { start: 0, len: 3 }, Range { start: 2, len: 2 }];
    assert_eq!(
        Hierarchy::checked_partition(&overlap, 4),
        Err(ModelError::NonContiguousPartition)
    );
    // under-coverage
    let short = [Range { start: 0, len: 2 }];
    assert_eq!(
        Hierarchy::checked_partition(&short, 5),
        Err(ModelError::IncompletePartition {
            covered: 2,
            parent_len: 5,
        })
    );
    // over the parent
    let over = [Range { start: 0, len: 9 }];
    assert_eq!(
        Hierarchy::checked_partition(&over, 5),
        Err(ModelError::RangeOutOfBounds {
            start: 0,
            len: 9,
            parent_len: 5,
        })
    );
    // usize overflow caught by checked_add (second range starts at the cursor,
    // then start + len wraps).
    let wrap = [
        Range { start: 0, len: 5 },
        Range {
            start: 5,
            len: usize::MAX,
        },
    ];
    assert_eq!(
        Hierarchy::checked_partition(&wrap, 10),
        Err(ModelError::RangeOutOfBounds {
            start: 5,
            len: usize::MAX,
            parent_len: 10,
        })
    );
    // empty + zero parent is fine; empty + nonzero is incomplete
    assert_eq!(Hierarchy::checked_partition(&[], 0), Ok(()));
    assert_eq!(
        Hierarchy::checked_partition(&[], 3),
        Err(ModelError::IncompletePartition {
            covered: 0,
            parent_len: 3,
        })
    );
}

#[test]
fn presence_from_code() {
    assert_eq!(Presence::from_code(0), Ok(Presence::Present));
    assert_eq!(Presence::from_code(1), Ok(Presence::NotSpecified));
    assert_eq!(Presence::from_code(2), Ok(Presence::Unknown));
    assert_eq!(Presence::from_code(3), Err(ModelError::InvalidMaskCode(3)));
    assert_eq!(
        Presence::from_code(-1),
        Err(ModelError::InvalidMaskCode(-1))
    );
    // The BinaryCIF mask codes, written back: 0 present, 1 `.`, 2 `?`.
    assert_eq!(Presence::Present.code(), 0);
    assert_eq!(Presence::NotSpecified.code(), 1);
    assert_eq!(Presence::Unknown.code(), 2);
}

#[test]
fn cell_accessors() {
    let p: CifValue<i32> = CifValue::Present(7);
    assert!(p.is_present());
    assert_eq!(p.as_present(), Some(&7));
    assert_eq!(p.presence(), Presence::Present);
    assert_eq!(p.clone().present(), Some(7));

    let n: CifValue<i32> = CifValue::NotSpecified;
    assert!(!n.is_present());
    assert_eq!(n.as_present(), None);
    assert_eq!(n.presence(), Presence::NotSpecified);

    let u: CifValue<i32> = CifValue::Unknown;
    assert_eq!(u.presence(), Presence::Unknown);
}

#[test]
fn string_column_mask_to_empty_blanks_the_masked_rows_and_no_other() {
    let column = StringColumn::from_str_iter(["a", "b", "c", "a"]).unwrap();
    assert!(!column.is_empty());
    let codes = [
        Presence::Present,
        Presence::NotSpecified,
        Presence::Unknown,
        Presence::Present,
    ];
    assert_eq!(column.mask_to_empty(&codes).to_vec(), ["a", "", "", "a"]);
    let no_rows = StringColumn::from_str_iter(core::iter::empty::<&str>()).unwrap();
    assert!(no_rows.is_empty());
}

#[test]
fn res_id_null_sentinel() {
    let mut b = full_builder(1);
    b.res_id = vec![RES_ID_NULL];
    b.res_id_present = vec![false];
    let array = b.build().unwrap();
    assert_eq!(array.res_id(), &[RES_ID_NULL]);
    assert_eq!(array.res_id_present(), &[false]);
}

#[test]
fn build_rejects_orphan_hierarchy_level() {
    // residues populated but chains empty: chains must still partition residues,
    // so a populated child cannot dangle under an empty parent.
    let mut b = full_builder(4);
    b.hierarchy.residues = vec![Range { start: 0, len: 2 }, Range { start: 2, len: 2 }];
    assert_eq!(
        b.build(),
        Err(ModelError::IncompletePartition {
            covered: 0,
            parent_len: 2,
        })
    );
}

#[test]
fn build_rejects_a_hierarchy_level_with_nothing_under_it() {
    // A range of a parent level must lie within the level below. With that level
    // empty, a one-item range reaches past its end.
    let past_nothing = Err(ModelError::RangeOutOfBounds {
        start: 0,
        len: 1,
        parent_len: 0,
    });
    let mut chains_only = full_builder(4);
    chains_only.hierarchy.chains = vec![Range { start: 0, len: 1 }];
    assert_eq!(chains_only.build(), past_nothing);
    let mut models_only = full_builder(4);
    models_only.hierarchy.models = vec![Range { start: 0, len: 1 }];
    assert_eq!(models_only.build(), past_nothing);
    // Residues and one chain over them, but no model over the chain.
    let mut no_models = full_builder(4);
    no_models.hierarchy.residues = vec![Range { start: 0, len: 4 }];
    no_models.hierarchy.chains = vec![Range { start: 0, len: 1 }];
    assert_eq!(
        no_models.build(),
        Err(ModelError::IncompletePartition {
            covered: 0,
            parent_len: 1,
        })
    );
}

#[test]
fn build_rejects_res_id_sentinel_conflict() {
    // present flag true but value is the NULL sentinel.
    let mut b = full_builder(1);
    b.res_id = vec![RES_ID_NULL];
    b.res_id_present = vec![true];
    assert_eq!(
        b.build(),
        Err(ModelError::ResIdSentinelMismatch { index: 0 })
    );
    // and the reverse: a real value flagged absent.
    let mut b2 = full_builder(1);
    b2.res_id = vec![5];
    b2.res_id_present = vec![false];
    assert_eq!(
        b2.build(),
        Err(ModelError::ResIdSentinelMismatch { index: 0 })
    );
}

// ── Assembly primitives: Transform algebra + oper_expression parser ──────────

use crate::{MAX_OPER_SEQUENCES, Transform, parse_oper_expression};

/// A 90° rotation about +z: (x, y, z) → (−y, x, z).
const ROT_Z90: Transform = Transform {
    rot: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
    trans: [0.0, 0.0, 0.0],
};

/// Pure translation by (1, 0, 0).
const TR_X1: Transform = Transform {
    rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    trans: [1.0, 0.0, 0.0],
};

#[test]
fn transform_identity_is_noop() {
    assert_eq!(Transform::IDENTITY.apply(3.0, -4.0, 5.0), (3.0, -4.0, 5.0));
}

#[test]
fn transform_compose_applies_inner_first() {
    // compose(outer, inner) = outer · inner ⇒ inner applied first.
    // inner = translate +x, outer = rot z90. Point (0,0,0):
    //   inner → (1,0,0); outer rot z90 → (0,1,0).
    let c = ROT_Z90.compose(&TR_X1);
    let (x, y, z) = c.apply(0.0, 0.0, 0.0);
    assert!((x - 0.0).abs() < 1e-12 && (y - 1.0).abs() < 1e-12 && (z - 0.0).abs() < 1e-12);
    // The opposite order differs — composition is non-commutative, so this pins
    // the M_left·M_right direction, not just "some" composition.
    let c2 = TR_X1.compose(&ROT_Z90);
    let (x2, y2, _) = c2.apply(0.0, 0.0, 0.0);
    assert!((x2 - 1.0).abs() < 1e-12 && (y2 - 0.0).abs() < 1e-12);
}

/// Two dense affine transforms with no zero entry and no two rows or columns
/// alike, so a swapped operator or index in `compose`/`apply` changes some output.
/// Integer entries keep every product exact in f64, so the checks below use `==`.
const DENSE_A: Transform = Transform {
    rot: [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]],
    trans: [1.0, -2.0, 3.0],
};
const DENSE_B: Transform = Transform {
    rot: [[2.0, -1.0, 3.0], [5.0, 4.0, -2.0], [-3.0, 6.0, 7.0]],
    trans: [-4.0, 5.0, 6.0],
};

#[test]
fn transform_apply_matches_hand_computed_values() {
    // rot · (1, -2, 3) + trans, worked by hand from DENSE_A.
    assert_eq!(DENSE_A.apply(1.0, -2.0, 3.0), (7.0, 10.0, 24.0));
    // And a point with no unit coordinate, where multiplying by a coordinate and
    // dividing by it differ in every term: 0.5 + 14 - 4.5 + 1, 2 + 35 - 9 - 2,
    // 3.5 + 56 - 15 + 3.
    assert_eq!(DENSE_A.apply(0.5, 7.0, -1.5), (11.0, 26.0, 47.5));
}

#[test]
fn transform_compose_is_the_affine_product() {
    // The oracle is the product worked independently of `compose`:
    // rot = A.rot · B.rot, trans = A.rot · B.trans + A.trans.
    let c = DENSE_A.compose(&DENSE_B);
    assert_eq!(
        c.rot,
        [[3.0, 25.0, 20.0], [15.0, 52.0, 44.0], [24.0, 85.0, 75.0]]
    );
    let [tx, ty, tz] = c.trans;
    assert_eq!((tx, ty, tz), (25.0, 43.0, 75.0));
    // And its meaning: composing then applying is applying inner, then outer.
    for (x, y, z) in [(1.0, -2.0, 3.0), (0.5, 7.0, -1.5), (-3.0, 0.25, 4.0)] {
        let (ix, iy, iz) = DENSE_B.apply(x, y, z);
        assert_eq!(c.apply(x, y, z), DENSE_A.apply(ix, iy, iz));
    }
}

/// The operator sequences `expr` denotes, owned.
fn seqs(expr: &str) -> Vec<Vec<String>> {
    parse_oper_expression(expr)
        .unwrap()
        .sequences()
        .map(|s| s.into_iter().map(String::from).collect())
        .collect()
}

#[test]
fn oper_expr_bare_single() {
    assert_eq!(seqs("1"), vec![vec!["1".to_string()]]);
}

#[test]
fn oper_expr_counts_and_keeps_groups() {
    let e = parse_oper_expression("(1-3)(P,Q)").unwrap();
    assert_eq!(e.count(), 6);
    assert_eq!(
        e.groups(),
        [
            vec!["1".to_string(), "2".to_string(), "3".to_string()],
            vec!["P".to_string(), "Q".to_string()]
        ]
    );
    assert_eq!(e.sequences().count(), 6);
    // 2^20 sequences are counted, not built.
    let e = parse_oper_expression("(1-1024)(1-1024)").unwrap();
    assert_eq!(e.count(), MAX_OPER_SEQUENCES);
    assert_eq!(e.sequences().nth(1025), Some(vec!["2", "2"]));
}

#[test]
fn oper_expr_group_count_is_capped() {
    assert_eq!(parse_oper_expression(&"(1)".repeat(16)).unwrap().count(), 1);
    assert_eq!(
        parse_oper_expression(&"(1)".repeat(17)),
        Err(ModelError::TooManyOperGroups { max: 16 })
    );
    // The K1 input: twenty `(1,2)` groups, which used to build 2^20 sequences.
    assert_eq!(
        parse_oper_expression(&"(1,2)".repeat(20)),
        Err(ModelError::TooManyOperGroups { max: 16 })
    );
}

#[test]
fn oper_expr_list() {
    assert_eq!(
        seqs("(1,2,5)"),
        vec![
            vec!["1".to_string()],
            vec!["2".to_string()],
            vec!["5".to_string()]
        ]
    );
}

#[test]
fn oper_expr_range() {
    assert_eq!(
        seqs("(1-4)"),
        vec![
            vec!["1".to_string()],
            vec!["2".to_string()],
            vec!["3".to_string()],
            vec!["4".to_string()]
        ]
    );
}

#[test]
fn oper_expr_product_is_cartesian_left_major() {
    // (1,2)(3,4) is FOUR copies, left group most-significant — not a flat list.
    assert_eq!(
        seqs("(1,2)(3,4)"),
        vec![
            vec!["1".to_string(), "3".to_string()],
            vec!["1".to_string(), "4".to_string()],
            vec!["2".to_string(), "3".to_string()],
            vec!["2".to_string(), "4".to_string()],
        ]
    );
}

#[test]
fn oper_expr_product_count_matches_group_product() {
    // The capsid-class case: (1-60)(61-88) = 60 × 28 = 1680 sequences.
    let seqs = seqs("(1-60)(61-88)");
    assert_eq!(seqs.len(), 1680);
    assert_eq!(seqs[0], vec!["1".to_string(), "61".to_string()]);
    assert_eq!(seqs[1679], vec!["60".to_string(), "88".to_string()]);
}

#[test]
fn oper_expr_product_with_singleton_group() {
    // (1,2)(3) = 2 copies (each composed with operator 3), NOT 3.
    let seqs = seqs("(1,2)(3)");
    assert_eq!(seqs.len(), 2);
    assert_eq!(seqs[0], vec!["1".to_string(), "3".to_string()]);
    assert_eq!(seqs[1], vec!["2".to_string(), "3".to_string()]);
}

#[test]
fn oper_expr_errors() {
    assert_eq!(
        parse_oper_expression(""),
        Err(ModelError::EmptyOperExpression)
    );
    assert_eq!(
        parse_oper_expression("   "),
        Err(ModelError::EmptyOperExpression)
    );
    assert_eq!(
        parse_oper_expression("(1"),
        Err(ModelError::OperExpressionSyntax)
    );
    assert_eq!(
        parse_oper_expression("1)"),
        Err(ModelError::OperExpressionSyntax)
    );
    assert_eq!(
        parse_oper_expression("()"),
        Err(ModelError::OperExpressionSyntax)
    );
    assert_eq!(
        parse_oper_expression("(1,,2)"),
        Err(ModelError::OperExpressionSyntax)
    );
    assert_eq!(
        parse_oper_expression("(4-1)"),
        Err(ModelError::OperExpressionSyntax)
    );
    assert_eq!(
        parse_oper_expression("(1-x)"),
        Err(ModelError::OperExpressionSyntax)
    );
}

#[test]
fn oper_expr_range_too_large_is_bounded() {
    // A single range past the cap is rejected before enumerating its ids.
    let huge = format!("(1-{})", MAX_OPER_SEQUENCES + 5);
    assert!(matches!(
        parse_oper_expression(&huge),
        Err(ModelError::AssemblyTooLarge { .. })
    ));
}

#[test]
fn oper_expr_product_too_large_is_bounded() {
    // Group sizes individually fine, product over the cap.
    let expr = "(1-2000)(1-2000)"; // 4_000_000 > 2^20
    assert!(matches!(
        parse_oper_expression(expr),
        Err(ModelError::AssemblyTooLarge { .. })
    ));
}

#[test]
fn charge_pins_the_cap_boundary() {
    // The cumulative cap is a DoS control; pin the exact threshold so `>` cannot
    // silently become `>=`/`==`. Pure arithmetic — no allocation, so testing at
    // the cap itself is free. (Mutation-tested: kills the boundary mutants that
    // the far-from-cap KAT below leaves alive.)
    use crate::assembly::charge;
    let max = MAX_OPER_SEQUENCES;
    assert_eq!(charge(max - 1, 1, max), Ok(max)); // exactly at cap: Ok
    assert!(matches!(
        charge(max, 1, max), // one past: rejected
        Err(ModelError::AssemblyTooLarge { .. })
    ));
}

#[test]
fn the_operator_sequence_limit_is_the_callers() {
    use crate::parse_oper_expression_with_limit;
    // 1,049,600 sequences: refused at the default, counted once the limit is raised.
    let over_default = "(1-1024)(1-1025)";
    assert_eq!(
        parse_oper_expression(over_default),
        Err(ModelError::AssemblyTooLarge {
            count: MAX_OPER_SEQUENCES + 1,
            cap: MAX_OPER_SEQUENCES,
            limit: "max_oper_sequences",
        })
    );
    let raised = parse_oper_expression_with_limit(over_default, 1 << 21).unwrap();
    assert_eq!(raised.count(), 1024 * 1025);
    // Lowered, it refuses what the default reads, and names the limit in force: the
    // product (4 > 3), and the ids held across the groups (5 > 4).
    assert_eq!(parse_oper_expression("(1,2)(3,4)").unwrap().count(), 4);
    assert_eq!(
        parse_oper_expression_with_limit("(1,2)(3,4)", 4)
            .unwrap()
            .count(),
        4
    );
    assert_eq!(
        parse_oper_expression_with_limit("(1,2)(3,4)", 3)
            .unwrap_err()
            .to_string(),
        "assembly too large: at least 4, over max_oper_sequences (3)"
    );
    assert_eq!(
        parse_oper_expression_with_limit("(1-4)(5)", 4),
        Err(ModelError::AssemblyTooLarge {
            count: 5,
            cap: 4,
            limit: "max_oper_sequences",
        })
    );
    // The same limit on a generation row built from transforms.
    let groups = || {
        vec![
            vec![Transform::IDENTITY; 1024],
            vec![Transform::IDENTITY; 1025],
        ]
    };
    assert!(matches!(
        AssemblyGen::new(groups(), vec![]),
        Err(ModelError::AssemblyTooLarge {
            cap: MAX_OPER_SEQUENCES,
            ..
        })
    ));
    assert_eq!(
        AssemblyGen::with_limit(groups(), vec![], 1 << 21)
            .unwrap()
            .copies(),
        1024 * 1025
    );
    assert_eq!(
        AssemblyGen::with_limit(vec![vec![Transform::IDENTITY; 4]], vec![], 3),
        Err(ModelError::AssemblyTooLarge {
            count: 4,
            cap: 3,
            limit: "max_oper_sequences",
        })
    );
}

#[test]
fn oper_expr_cumulative_materialization_is_bounded() {
    // Groups whose PRODUCT is within the cap but whose CUMULATIVE
    // id count is not. `(1-1048576)` is 2^20 ids (== MAX_OPER_SEQUENCES, accepted
    // as a lone group); the trailing `(1)` pushes the cross-group total to 2^20+1.
    let expr = "(1-1048576)(1)";
    assert!(matches!(
        parse_oper_expression(expr),
        Err(ModelError::AssemblyTooLarge { .. })
    ));
}

// ── Assembly expansion: build_assembly ───────────────────────────────────────

use crate::{AssemblyGen, build_assembly};

/// A 2-atom asym unit: atom 0 in chain "A" at (1,0,0), atom 1 in chain "B" at (0,1,0).
fn two_chain_asym() -> AtomArray {
    AtomArrayBuilder {
        n: 2,
        chain_id: vec!["A".to_string(), "B".to_string()].try_into().unwrap(),
        res_id: vec![1, 1],
        res_id_present: vec![true, true],
        res_name: vec!["ALA".to_string(), "GLY".to_string()]
            .try_into()
            .unwrap(),
        atom_name: vec!["CA".to_string(), "CA".to_string()].try_into().unwrap(),
        element: vec!["C".to_string(), "C".to_string()].try_into().unwrap(),
        hetero: vec![false, false],
        coord_x: vec![1.0, 0.0],
        coord_y: vec![0.0, 1.0],
        coord_z: vec![0.0, 0.0],
        b_factor: vec![0.0, 0.0],
        occupancy: vec![1.0, 1.0],
        charge: vec![0.0, 0.0],
        label_entity_id: vec!["1".to_string(), "1".to_string()].try_into().unwrap(),
        auth_seq_id: vec!["1".to_string(), "1".to_string()].try_into().unwrap(),
        atom_id: vec!["1".to_string(), "2".to_string()].try_into().unwrap(),
        ins_code: vec![String::new(), String::new()].try_into().unwrap(),
        alt_id: vec![String::new(), String::new()].try_into().unwrap(),
        auth_asym_id: vec!["A".to_string(), "B".to_string()].try_into().unwrap(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

#[test]
fn build_assembly_replicates_only_listed_chains() {
    let asym = two_chain_asym();
    // Two transforms (identity + translate +x by 10), replicating chain "A" only.
    let translate = Transform {
        rot: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        trans: [10.0, 0.0, 0.0],
    };
    let ag = AssemblyGen::new(
        vec![vec![Transform::IDENTITY, translate]],
        vec!["A".to_string()],
    )
    .unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    // 2 transforms × 1 matching atom (chain A) = 2 atoms; chain B not replicated.
    assert_eq!(out.len(), 2);
    // Copy 1 (identity) keeps (1,0,0); copy 2 (translate) → (11,0,0).
    assert_eq!(out.coord_x(), &[1.0, 11.0]);
    assert_eq!(out.coord_y(), &[0.0, 0.0]);
    // Unique chain ids per copy.
    assert_eq!(
        out.chain_id().to_vec(),
        vec!["A-1".to_string(), "A-2".to_string()]
    );
    assert_eq!(
        out.auth_asym_id().to_vec(),
        vec!["A-1".to_string(), "A-2".to_string()]
    );
    // Identity columns copied from the source atom.
    assert_eq!(
        out.res_name().to_vec(),
        vec!["ALA".to_string(), "ALA".to_string()]
    );
}

#[test]
fn build_assembly_copy_index_is_global_and_unique() {
    let asym = two_chain_asym();
    // Two generations, each one identity transform, replicating both chains.
    let g = || {
        AssemblyGen::new(
            vec![vec![Transform::IDENTITY]],
            vec!["A".to_string(), "B".to_string()],
        )
        .unwrap()
    };
    let out = build_assembly(&asym, &[g(), g()], 1 << 20).unwrap();
    assert_eq!(out.len(), 4); // 2 gens × 1 transform × 2 chains
    // copy index runs 1,2 across generations ⇒ all chain ids distinct.
    let mut chains = out.chain_id().to_vec();
    chains.sort();
    chains.dedup();
    assert_eq!(chains.len(), 4);
    assert_eq!(
        out.chain_id().to_vec(),
        vec![
            "A-1".to_string(),
            "B-1".to_string(),
            "A-2".to_string(),
            "B-2".to_string()
        ]
    );
}

#[test]
fn build_assembly_bounded_by_max_atoms() {
    let asym = two_chain_asym();
    let ag = AssemblyGen::new(
        vec![vec![Transform::IDENTITY, Transform::IDENTITY]],
        vec!["A".to_string(), "B".to_string()],
    )
    .unwrap();
    // Would generate 2×2 = 4 atoms; cap at 3 ⇒ rejected before allocating.
    assert!(matches!(
        build_assembly(&asym, &[ag], 3),
        Err(ModelError::AssemblyTooLarge { cap: 3, .. })
    ));
    // 2^20 copies of one atom against a cap of 1000: refused before any is composed.
    let many = AssemblyGen::new(
        vec![
            vec![Transform::IDENTITY; 1024],
            vec![Transform::IDENTITY; 1024],
        ],
        vec!["A".to_string()],
    )
    .unwrap();
    assert_eq!(many.copies(), MAX_OPER_SEQUENCES);
    assert!(matches!(
        build_assembly(&asym, &[many], 1000),
        Err(ModelError::AssemblyTooLarge { cap: 1000, .. })
    ));
}

#[test]
fn build_assembly_empty_when_no_chains_match() {
    let asym = two_chain_asym();
    let ag = AssemblyGen::new(
        vec![vec![Transform::IDENTITY]],
        vec!["Z".to_string()], // no such chain
    )
    .unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    assert_eq!(out.len(), 0);
    assert!(out.is_empty());
}

#[test]
fn assembly_gen_new_checks_its_groups() {
    let a = || vec!["A".to_string()];
    let id = Transform::IDENTITY;
    assert_eq!(
        AssemblyGen::new(vec![], a()),
        Err(ModelError::EmptyOperExpression)
    );
    assert_eq!(
        AssemblyGen::new(vec![vec![id], vec![]], a()),
        Err(ModelError::EmptyOperExpression)
    );
    assert_eq!(
        AssemblyGen::new(vec![vec![id]; 17], a()),
        Err(ModelError::TooManyOperGroups { max: 16 })
    );
    // Sixteen groups are the most a row may have, and are taken.
    assert_eq!(
        AssemblyGen::new(vec![vec![id]; 16], a()).map(|g| g.copies()),
        Ok(1)
    );
    assert!(matches!(
        AssemblyGen::new(vec![vec![id; 1025], vec![id; 1024]], a()),
        Err(ModelError::AssemblyTooLarge { .. })
    ));
    let g = AssemblyGen::new(vec![vec![id, id], vec![id; 3]], a()).unwrap();
    assert_eq!(g.copies(), 6);
    assert_eq!(g.operators().len(), 2);
    assert_eq!(g.asym_ids(), ["A".to_string()]);
}

#[test]
fn build_assembly_composes_each_sequence_left_to_right() {
    // (R,T)(T,R): each copy is IDENTITY · left · right, the same arithmetic as
    // folding the sequence, in Cartesian order with the right group fastest.
    let asym = two_chain_asym();
    let groups = vec![vec![ROT_Z90, TR_X1], vec![TR_X1, ROT_Z90]];
    let ag = AssemblyGen::new(groups.clone(), vec!["A".to_string()]).unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    assert_eq!(out.len(), 4);
    let mut k = 0;
    for left in &groups[0] {
        for right in &groups[1] {
            let xf = Transform::IDENTITY.compose(left).compose(right);
            let (x, y, z) = xf.apply(1.0, 0.0, 0.0);
            assert_eq!(
                (out.coord_x()[k], out.coord_y()[k], out.coord_z()[k]),
                (x, y, z)
            );
            k += 1;
        }
    }
    assert_eq!(out.chain_id().get(3), Some("A-4"));
}

#[test]
fn build_assembly_composes_three_groups_from_the_shared_prefix() {
    // Three groups of 2, 3 and 2 non-commuting operators: a prefix kept past the
    // group that changed, or recomposed from the wrong group, moves some copy.
    const ROT_X90: Transform = Transform {
        rot: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        trans: [0.0, 0.0, 0.0],
    };
    let asym = two_chain_asym();
    let groups = vec![
        vec![ROT_Z90, TR_X1],
        vec![TR_X1, ROT_Z90, ROT_X90],
        vec![ROT_X90, TR_X1],
    ];
    let ag = AssemblyGen::new(groups.clone(), vec!["A".to_string()]).unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    assert_eq!(out.len(), 12);
    let mut k = 0;
    for a in &groups[0] {
        for b in &groups[1] {
            for c in &groups[2] {
                let xf = Transform::IDENTITY.compose(a).compose(b).compose(c);
                assert_eq!(
                    (out.coord_x()[k], out.coord_y()[k], out.coord_z()[k]),
                    xf.apply(1.0, 0.0, 0.0),
                    "copy {k}"
                );
                k += 1;
            }
        }
    }
}

#[test]
fn build_assembly_numbers_copies_of_a_generation_that_places_nothing() {
    // The first generation names no chain present; its two copies still take
    // numbers 1 and 2, so the second generation's copy is 3, as before.
    let asym = two_chain_asym();
    let none = AssemblyGen::new(vec![vec![Transform::IDENTITY; 2]], vec!["Z".to_string()]).unwrap();
    let one = AssemblyGen::new(vec![vec![Transform::IDENTITY]], vec!["A".to_string()]).unwrap();
    let out = build_assembly(&asym, &[none, one], 1 << 20).unwrap();
    assert_eq!(out.chain_id().to_vec(), vec!["A-3".to_string()]);
}

/// A 5-atom array whose string columns come from dictionaries with an entry no row
/// uses and an entry repeated: label chains A, "", B, A, A with author chains P, Q,
/// R, S, P.
fn odd_dictionary_asym() -> AtomArray {
    let parts = |data: &str, bounds: &[u32], idx: &[u32]| {
        StringColumn::from_parts(String::from(data), bounds.to_vec(), idx.to_vec()).unwrap()
    };
    let column = |rows: [&str; 5]| StringColumn::from_str_iter(rows).unwrap();
    AtomArrayBuilder {
        // "A" twice in the dictionary (entries 1 and 3), "Z" unused.
        chain_id: parts("AZAB", &[0, 0, 1, 2, 3, 4], &[1, 0, 4, 3, 1]),
        res_name: parts("GLYALA", &[0, 0, 3, 6], &[2, 2, 1, 2, 0]),
        atom_name: column(["N", "CA", "C", "O", "CB"]),
        element: column(["N", "C", "C", "O", "C"]),
        label_entity_id: column(["1", "", "2", "1", "1"]),
        auth_seq_id: column(["10", "11", "12", "13", "14"]),
        atom_id: column(["1", "2", "3", "4", "5"]),
        alt_id: column(["", "B", "", "", "A"]),
        auth_asym_id: column(["P", "Q", "R", "S", "P"]),
        coord_x: vec![1.0, 2.0, 3.0, 4.0, 5.0],
        b_factor: vec![0.5, 1.5, 2.5, 3.5, 4.5],
        ..full_builder(5)
    }
    .build()
    .unwrap()
}

#[test]
fn build_assembly_matches_a_row_by_row_expansion() {
    let asym = odd_dictionary_asym();
    let shift = |x: f64| Transform {
        trans: [x, 0.0, 0.0],
        ..Transform::IDENTITY
    };
    let gens = [
        AssemblyGen::new(
            vec![vec![shift(0.0), shift(10.0)]],
            vec!["A".to_string(), String::new()],
        )
        .unwrap(),
        AssemblyGen::new(vec![vec![shift(100.0); 3]], vec!["B".to_string()]).unwrap(),
    ];
    let out = build_assembly(&asym, &gens, 1 << 20).unwrap();

    // Each generation's copies, each over its chains' rows in atom order.
    let mut rows: Vec<(usize, usize, f64)> = Vec::new();
    for (copy, x) in [(1, 0.0), (2, 10.0)] {
        rows.extend([0, 1, 3, 4].map(|i| (i, copy, x)));
    }
    for copy in 3..=5 {
        rows.push((2, copy, 100.0));
    }
    assert_eq!(out.len(), rows.len());
    let ids = |column: &StringColumn| -> Vec<String> {
        rows.iter()
            .map(|&(i, copy, _)| alloc::format!("{}-{copy}", column.get(i).unwrap()))
            .collect()
    };
    assert_eq!(out.chain_id().to_vec(), ids(asym.chain_id()));
    assert_eq!(out.auth_asym_id().to_vec(), ids(asym.auth_asym_id()));
    assert_eq!(out.chain_id().get(1), Some("-1"));
    let strings = |out: &StringColumn, src: &StringColumn| {
        let want: Vec<&str> = rows.iter().map(|&(i, _, _)| src.get(i).unwrap()).collect();
        assert_eq!(out.iter().collect::<Vec<_>>(), want);
    };
    strings(out.res_name(), asym.res_name());
    strings(out.atom_name(), asym.atom_name());
    strings(out.element(), asym.element());
    strings(out.label_entity_id(), asym.label_entity_id());
    strings(out.auth_seq_id(), asym.auth_seq_id());
    strings(out.atom_id(), asym.atom_id());
    strings(out.ins_code(), asym.ins_code());
    strings(out.alt_id(), asym.alt_id());
    let want_x: Vec<f64> = rows
        .iter()
        .map(|&(i, _, x)| asym.coord_x()[i] + x)
        .collect();
    assert_eq!(out.coord_x(), want_x.as_slice());
    let want_b: Vec<f64> = rows.iter().map(|&(i, _, _)| asym.b_factor()[i]).collect();
    assert_eq!(out.b_factor(), want_b.as_slice());
}

#[test]
fn assembly_chain_id_bytes_is_what_build_assembly_makes() {
    use crate::assembly_chain_id_bytes;
    let asym = odd_dictionary_asym();
    let id = Transform::IDENTITY;
    let agen = |copies: usize, chains: &[&str]| {
        let chains = chains.iter().copied().map(String::from).collect();
        AssemblyGen::new(vec![vec![id; copies]], chains).unwrap()
    };
    let made = |gens: &[AssemblyGen]| {
        let out = build_assembly(&asym, gens, 1 << 20).unwrap();
        out.chain_id().dictionary_bytes() + out.auth_asym_id().dictionary_bytes()
    };
    // Two copies of chains "A" and "": the two dictionary entries that both read "A"
    // each make an id, with "" three of 3 + 2 + 3 bytes, beside the author ids P, Q
    // and S. Then three copies of "B" and its author id R.
    let gens = [agen(2, &["A", ""]), agen(3, &["B"])];
    assert_eq!(
        assembly_chain_id_bytes(&asym, &gens, 1 << 20),
        Ok(2 * (8 + 9) + 3 * (3 + 3))
    );
    assert_eq!(made(&gens), 52);
    // Room is made for every copy at the width of the last copy's number.
    let twelve = [agen(12, &["B"])];
    assert_eq!(assembly_chain_id_bytes(&asym, &twelve, 1 << 20), Ok(12 * 8));
    assert_eq!(made(&twelve), 9 * 6 + 3 * 8);
    // A generation that places nothing still takes its copies' numbers.
    let numbered = [agen(9, &["Z"]), agen(1, &["B"])];
    assert_eq!(assembly_chain_id_bytes(&asym, &numbered, 1 << 20), Ok(8));
    assert_eq!(made(&numbered), 8);
    // The atom limit comes first, as in `build_assembly`.
    assert_eq!(
        assembly_chain_id_bytes(&asym, &gens, 10),
        build_assembly(&asym, &gens, 10).map(|_| 0)
    );
    assert_eq!(assembly_chain_id_bytes(&asym, &gens, 11), Ok(52));
}

#[test]
fn build_assembly_refuses_chain_ids_past_4_gib_before_allocating() {
    // One atom whose chain id is 1 MiB, in 4160 copies: over 4 GiB of generated ids,
    // past the column's u32 offsets. Refused before the ids are built.
    let long = "A".repeat(1 << 20);
    let asym = AtomArrayBuilder {
        chain_id: StringColumn::from_str_iter([long.as_str()]).unwrap(),
        ..full_builder(1)
    }
    .build()
    .unwrap();
    let id = Transform::IDENTITY;
    let ag = AssemblyGen::new(vec![vec![id; 64], vec![id; 65]], vec![long.clone()]).unwrap();
    assert_eq!(
        build_assembly(&asym, &[ag], 1 << 20),
        Err(ModelError::StringColumnTooLarge)
    );
    let ag = AssemblyGen::new(vec![vec![id; 64]], vec![long]).unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    assert_eq!(out.len(), 64);
    assert_eq!(out.chain_id().get(63).map(str::len), Some((1 << 20) + 3));
}

// ── Selecting rows: AtomArray::select_rows ───────────────────────────────────

#[test]
fn select_rows_takes_rows_in_the_given_order() {
    let asym = odd_dictionary_asym();
    // Rows repeated and out of order, so each dictionary is tabled; then fewer rows
    // than some dictionaries hold, so those are mapped; then none.
    for rows in [&[4usize, 1, 1, 0, 2][..], &[3], &[]] {
        let out = asym.select_rows(rows).unwrap();
        assert_eq!(out.len(), rows.len());
        let strings = |out: &StringColumn, src: &StringColumn| {
            let want: Vec<&str> = rows.iter().map(|&i| src.get(i).unwrap()).collect();
            assert_eq!(out.iter().collect::<Vec<_>>(), want);
        };
        strings(out.chain_id(), asym.chain_id());
        strings(out.res_name(), asym.res_name());
        strings(out.atom_name(), asym.atom_name());
        strings(out.element(), asym.element());
        strings(out.label_entity_id(), asym.label_entity_id());
        strings(out.auth_seq_id(), asym.auth_seq_id());
        strings(out.atom_id(), asym.atom_id());
        strings(out.ins_code(), asym.ins_code());
        strings(out.alt_id(), asym.alt_id());
        strings(out.auth_asym_id(), asym.auth_asym_id());
        let want: Vec<f64> = rows.iter().map(|&i| asym.coord_x()[i]).collect();
        assert_eq!(out.coord_x(), want.as_slice());
        let want: Vec<f64> = rows.iter().map(|&i| asym.b_factor()[i]).collect();
        assert_eq!(out.b_factor(), want.as_slice());
    }
}

#[test]
fn select_rows_refuses_a_row_past_the_array() {
    let asym = odd_dictionary_asym();
    assert_eq!(
        asym.select_rows(&[0, 5]),
        Err(ModelError::RangeOutOfBounds {
            start: 5,
            len: 1,
            parent_len: 5
        })
    );
}

#[test]
fn selected_string_bytes_counts_each_groups_entries() {
    let asym = odd_dictionary_asym();
    let bytes = |groups: &[&[usize]]| asym.selected_string_bytes(groups);
    // Per column, the entries each group uses: chain_id 1 + 3 (its two "A" entries are
    // two entries), res_name 3 + 6, atom_name 3 + 4, element 2 + 2, label_entity_id
    // 1 + 2, auth_seq_id 4 + 6, atom_id 2 + 3, ins_code 0, alt_id 1 + 1, auth_asym_id
    // 2 + 3.
    assert_eq!(bytes(&[&[0, 1], &[2, 3, 4]]), 49);
    // One group of every row: each entry in use, once.
    assert_eq!(bytes(&[&[0, 1, 2, 3, 4]]), 42);
    // The same rows as five groups of one: an entry counts in each group that uses it.
    assert_eq!(bytes(&[&[0], &[1], &[2], &[3], &[4]]), 54);
    assert_eq!(bytes(&[]), 0);
    assert_eq!(bytes(&[&[], &[9]]), 0);
}

// ── Selecting a run of rows: AtomArray::select_range ─────────────────────────

/// The rows `start..start + len`, as a list.
fn rows_of(range: Range) -> Vec<usize> {
    (range.start..range.start + range.len).collect()
}

#[test]
fn select_range_is_select_rows_of_the_range() {
    let asym = odd_dictionary_asym();
    for (start, len) in [(0, 5), (0, 2), (2, 3), (4, 1), (3, 0), (5, 0), (0, 0)] {
        let range = Range { start, len };
        let rows = rows_of(range);
        assert_eq!(
            asym.select_range(range).unwrap(),
            asym.select_rows(&rows).unwrap(),
            "{start}+{len}"
        );
    }
}

#[test]
fn select_range_refuses_a_range_past_the_array() {
    let asym = odd_dictionary_asym();
    for (start, len) in [(0, 6), (5, 1), (6, 0), (1, usize::MAX), (usize::MAX, 1)] {
        assert_eq!(
            asym.select_range(Range { start, len }),
            Err(ModelError::RangeOutOfBounds {
                start,
                len,
                parent_len: 5
            }),
            "{start}+{len}"
        );
    }
}

#[test]
fn range_string_bytes_is_selected_string_bytes_of_the_ranges() {
    let asym = odd_dictionary_asym();
    let splits: [&[(usize, usize)]; 5] = [
        &[(0, 2), (2, 3)],
        &[(0, 5)],
        &[(0, 1), (1, 1), (2, 1), (3, 1), (4, 1)],
        &[],
        &[(3, 0), (1, 2)],
    ];
    for split in splits {
        let ranges: Vec<Range> = split
            .iter()
            .map(|&(start, len)| Range { start, len })
            .collect();
        let lists: Vec<Vec<usize>> = ranges.iter().copied().map(rows_of).collect();
        let groups: Vec<&[usize]> = lists.iter().map(Vec::as_slice).collect();
        assert_eq!(
            asym.range_string_bytes(&ranges),
            asym.selected_string_bytes(&groups),
            "{split:?}"
        );
    }
    // A range past the array, or one that overflows, counts only its rows in the array.
    let past = [
        Range { start: 3, len: 9 },
        Range {
            start: 4,
            len: usize::MAX,
        },
    ];
    assert_eq!(
        asym.range_string_bytes(&past),
        asym.selected_string_bytes(&[&[3, 4], &[4]])
    );
}

// ── Models: model_runs, select_model, ModelNumbers ───────────────────────────

use crate::{ModelNumbers, ModelSelector, model_runs, select_model};
use core::num::NonZeroUsize;

/// `(number, start, len)` of each run.
fn runs(numbers: &[i32], max_models: usize) -> Result<Vec<(i32, usize, usize)>, ModelError> {
    model_runs(numbers, max_models).map(|runs| {
        runs.into_iter()
            .map(|(number, rows)| (number, rows.start, rows.len))
            .collect()
    })
}

#[test]
fn model_runs_groups_maximal_runs_in_file_order() {
    assert_eq!(runs(&[], 10), Ok(vec![]));
    assert_eq!(runs(&[7], 10), Ok(vec![(7, 0, 1)]));
    assert_eq!(runs(&[1, 1, 2, 2, 2], 10), Ok(vec![(1, 0, 2), (2, 2, 3)]));
    // File order, whatever the numbers.
    assert_eq!(
        runs(&[30, 1, 1, 2], 10),
        Ok(vec![(30, 0, 1), (1, 1, 2), (2, 3, 1)])
    );
    assert_eq!(
        runs(&[i32::MIN, 0, i32::MAX, -1], 10),
        Ok(vec![
            (i32::MIN, 0, 1),
            (0, 1, 1),
            (i32::MAX, 2, 1),
            (-1, 3, 1)
        ])
    );
}

#[test]
fn model_runs_refuses_a_number_that_comes_back() {
    for (numbers, number, row) in [
        (&[1, 2, 1][..], 1, 2),
        (&[1, 2, 1, 2], 1, 2),
        (&[1, 1, 2, 3, 3, 2], 2, 5),
        (&[5, 6, 7, 5], 5, 3),
    ] {
        assert_eq!(
            runs(numbers, 10),
            Err(ModelError::NonContiguousModel { number, row }),
            "{numbers:?}"
        );
    }
    let message = ModelError::non_contiguous_model(1, 2).to_string();
    assert!(message.contains("model 1 comes back at row 2"), "{message}");
    assert!(
        message.contains("atom_array_rows and model_column"),
        "{message}"
    );
}

#[test]
fn model_runs_caps_the_runs_and_reports_the_first_refusal_in_file_order() {
    // At the cap, then one over.
    assert_eq!(runs(&[1, 2, 3], 3).map(|r| r.len()), Ok(3));
    assert_eq!(
        runs(&[1, 2, 3], 2),
        Err(ModelError::TooManyModels { max: 2 })
    );
    assert_eq!(runs(&[1, 1, 1], 1).map(|r| r.len()), Ok(1));
    assert_eq!(runs(&[1], 0), Err(ModelError::TooManyModels { max: 0 }));
    assert_eq!(runs(&[], 0), Ok(vec![]));
    // [1, 2, 1]: its third run repeats 1 and is the third; the repeat is met first
    // under a cap of 2, the cap first under a cap of 1.
    assert_eq!(
        runs(&[1, 2, 1], 2),
        Err(ModelError::NonContiguousModel { number: 1, row: 2 })
    );
    assert_eq!(
        runs(&[1, 2, 1], 1),
        Err(ModelError::TooManyModels { max: 1 })
    );
    assert_eq!(
        ModelError::TooManyModels { max: 2 }.to_string(),
        "reached 3 models, over max_models (2); not counted further"
    );
}

#[test]
fn select_model_names_one_model_by_number_or_position() {
    let nth = |k| ModelSelector::Nth(NonZeroUsize::new(k).unwrap());
    let back = |k| ModelSelector::NthFromLast(NonZeroUsize::new(k).unwrap());
    let numbers = [30, 1, 2];
    let pick = |selector| select_model(numbers.iter().copied(), selector);
    assert_eq!(pick(nth(1)), Some(0));
    assert_eq!(pick(nth(3)), Some(2));
    assert_eq!(pick(nth(4)), None);
    assert_eq!(pick(nth(usize::MAX)), None);
    assert_eq!(pick(back(1)), Some(2));
    assert_eq!(pick(back(3)), Some(0));
    assert_eq!(pick(back(4)), None);
    assert_eq!(pick(back(usize::MAX)), None);
    assert_eq!(pick(ModelSelector::Number(30)), Some(0));
    assert_eq!(pick(ModelSelector::Number(1)), Some(1));
    for absent in [0, -1, 3, i32::MIN, i32::MAX] {
        assert_eq!(pick(ModelSelector::Number(absent)), None, "{absent}");
    }
    // Only names the one model of a file of one, and none of an ensemble.
    assert_eq!(pick(ModelSelector::Only), None);
    assert_eq!(select_model([7], ModelSelector::Only), Some(0));
    assert_eq!(select_model([], ModelSelector::Only), None);
    assert_eq!(select_model([], nth(1)), None);
    assert_eq!(select_model([], back(1)), None);
}

#[test]
fn a_selector_and_a_list_of_numbers_read_as_an_error_message_gives_them() {
    let nth = |k| ModelSelector::Nth(NonZeroUsize::new(k).unwrap());
    let back = |k| ModelSelector::NthFromLast(NonZeroUsize::new(k).unwrap());
    assert_eq!(ModelSelector::Only.to_string(), "the only model");
    assert_eq!(ModelSelector::Number(-3).to_string(), "numbered -3");
    assert_eq!(nth(2).to_string(), "at position 2");
    assert_eq!(back(1).to_string(), "at position 1 from the last");
    let shown = |numbers: &[i32]| ModelNumbers(numbers).to_string();
    assert_eq!(shown(&[]), "");
    assert_eq!(shown(&[5]), "5");
    assert_eq!(shown(&[21, 22, 23, 24]), "21..24");
    assert_eq!(shown(&[30, 1, 2, 3]), "30, 1..3");
    assert_eq!(shown(&[1, 3, 4, 2]), "1, 3..4, 2");
    assert_eq!(shown(&[-1, 0, 1]), "-1..1");
    // No run across the ends of i32.
    assert_eq!(shown(&[i32::MAX, i32::MIN]), "2147483647, -2147483648");
    // Ten items, then how many numbers are left.
    let alternate: Vec<i32> = (0..30).map(|i| i * 2).collect();
    assert_eq!(
        shown(&alternate),
        "0, 2, 4, 6, 8, 10, 12, 14, 16, 18, and 20 more"
    );
    let ranges: Vec<i32> = (0..12).flat_map(|i| [i * 10, i * 10 + 1]).collect();
    assert_eq!(
        shown(&ranges),
        "0..1, 10..11, 20..21, 30..31, 40..41, 50..51, 60..61, 70..71, 80..81, 90..91, \
         and 4 more"
    );
    let many: Vec<i32> = (1..=10_000).collect();
    assert_eq!(shown(&many), "1..10000");
}

#[test]
fn a_model_is_its_number_flag_and_atoms() {
    let atoms = odd_dictionary_asym();
    let model = crate::Model::new(30, false, atoms.clone());
    assert_eq!((model.number, model.number_assumed), (30, false));
    assert_eq!(model.clone().into_parts(), (30, false, atoms));
}

// ─────────────────────────── atom37 projection ───────────────────────────

use crate::{Atom37, AtomArray};

/// The projections with the row cap lifted: these tests exercise the slot logic, not the cap.
fn atom37(a: &AtomArray) -> Atom37 {
    crate::atom37(a, usize::MAX).unwrap()
}

/// Build an AtomArray from `(chain, res_id, res_name, atom_name, [x,y,z])` rows.
fn atoms_from(rows: &[(&str, i32, &str, &str, [f64; 3])]) -> AtomArray {
    let n = rows.len();
    let empties = || StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap();
    AtomArrayBuilder {
        n,
        chain_id: StringColumn::from_str_iter(rows.iter().map(|r| r.0)).unwrap(),
        res_id: rows.iter().map(|r| r.1).collect(),
        res_id_present: vec![true; n],
        res_name: StringColumn::from_str_iter(rows.iter().map(|r| r.2)).unwrap(),
        atom_name: StringColumn::from_str_iter(rows.iter().map(|r| r.3)).unwrap(),
        element: empties(),
        hetero: vec![false; n],
        coord_x: rows.iter().map(|r| r.4[0]).collect(),
        coord_y: rows.iter().map(|r| r.4[1]).collect(),
        coord_z: rows.iter().map(|r| r.4[2]).collect(),
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: empties(),
        auth_seq_id: empties(),
        atom_id: empties(),
        ins_code: empties(),
        alt_id: empties(),
        auth_asym_id: empties(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

#[test]
fn atom37_refuses_rows_past_the_cap() {
    let a = atoms_from(&[
        ("A", 1, "ALA", "N", [1.0, 0.0, 0.0]),
        ("A", 2, "ALA", "N", [2.0, 0.0, 0.0]),
        ("A", 3, "ALA", "N", [3.0, 0.0, 0.0]),
    ]);
    let too_many = Err(ModelError::TooManyResidues { cap: 2 });
    assert_eq!(crate::atom37(&a, 2), too_many);
    assert_eq!(crate::na_atom37(&a, 2), too_many);
    assert_eq!(crate::unified_atom37(&a, 2), too_many);
    assert_eq!(crate::atom37(&a, 3).map(|p| p.n_res()), Ok(3));
    assert_eq!(crate::atom37(&atoms_from(&[]), 0).map(|p| p.n_res()), Ok(0));
}

#[test]
fn atom37_places_atoms_at_named_slots() {
    // ATOM_TYPES order: N=0, CA=1, C=2, CB=3, O=4, CG=5, ...
    let a = atoms_from(&[
        ("A", 1, "ALA", "N", [1.0, 0.0, 0.0]),
        ("A", 1, "ALA", "CA", [2.0, 0.0, 0.0]),
        ("A", 1, "ALA", "C", [3.0, 0.0, 0.0]),
        ("A", 1, "ALA", "O", [4.0, 0.0, 0.0]),
        ("A", 1, "ALA", "CB", [5.0, 0.0, 0.0]),
    ]);
    let p = atom37(&a);
    assert_eq!(p.n_res(), 1);
    let r = p.residue(0).unwrap();
    assert_eq!(&r[0..3], &[1.0, 0.0, 0.0]); // N   slot 0
    assert_eq!(&r[3..6], &[2.0, 0.0, 0.0]); // CA  slot 1
    assert_eq!(&r[6..9], &[3.0, 0.0, 0.0]); // C   slot 2
    assert_eq!(&r[9..12], &[5.0, 0.0, 0.0]); // CB  slot 3
    assert_eq!(&r[12..15], &[4.0, 0.0, 0.0]); // O   slot 4
    assert!(p.mask()[0] && p.mask()[1] && p.mask()[2] && p.mask()[3] && p.mask()[4]);
    assert!(!p.mask()[5]); // CG absent
    assert!(r[15].is_nan()); // slot 5 (CG) empty → NaN
}

#[test]
fn atom37_groups_residues_and_excludes_water() {
    let a = atoms_from(&[
        ("A", 1, "GLY", "N", [0.0, 0.0, 0.0]),
        ("A", 1, "GLY", "CA", [1.0, 0.0, 0.0]),
        ("A", 2, "ALA", "CA", [2.0, 0.0, 0.0]),
        // Water: atom name O collides with slot 4, but HOH is not a standard AA → excluded.
        ("B", 1, "HOH", "O", [9.0, 9.0, 9.0]),
    ]);
    let p = atom37(&a);
    assert_eq!(p.n_res(), 3); // GLY, ALA, HOH are three residue groups
    assert_eq!(p.res_name(2), Some("HOH"));
    let water = p.residue(2).unwrap();
    assert!(water.iter().all(|v| v.is_nan())); // nothing placed for water
    assert!(p.mask()[2 * 37..3 * 37].iter().all(|&m| !m));
}

#[test]
fn atom37_oxt_terminal_oxygen_slot_36() {
    let a = atoms_from(&[
        ("A", 1, "ALA", "CA", [0.0, 0.0, 0.0]),
        ("A", 1, "ALA", "OXT", [7.0, 0.0, 0.0]), // OXT on an amino acid → slot 36
    ]);
    let p = atom37(&a);
    let r = p.residue(0).unwrap();
    assert_eq!(&r[36 * 3..36 * 3 + 3], &[7.0, 0.0, 0.0]);
    assert!(p.mask()[36]);
}

/// The atom37 names in slot order and, for each standard amino acid, the slots its
/// heavy atoms fill: AlphaFold's `residue_constants` in OpenFold's copy of it
/// (`atom_types`, and `residue_atoms` marked against it), printed by running that
/// module out of process. Nothing here is read from the tables under test.
const AF2_ATOM_ORDER: [&str; 37] = [
    "N", "CA", "C", "CB", "O", "CG", "CG1", "CG2", "OG", "OG1", "SG", "CD", "CD1", "CD2", "ND1",
    "ND2", "OD1", "OD2", "SD", "CE", "CE1", "CE2", "CE3", "NE", "NE1", "NE2", "OE1", "OE2", "CH2",
    "NH1", "NH2", "OH", "CZ", "CZ2", "CZ3", "NZ", "OXT",
];
const AF2_RESIDUE_SLOTS: [(&str, &str); 20] = [
    ("ALA", "1111100000000000000000000000000000000"),
    ("ARG", "1111110000010000000000010000011010000"),
    ("ASN", "1111110000000001100000000000000000000"),
    ("ASP", "1111110000000000110000000000000000000"),
    ("CYS", "1111100000100000000000000000000000000"),
    ("GLN", "1111110000010000000000000110000000000"),
    ("GLU", "1111110000010000000000000011000000000"),
    ("GLY", "1110100000000000000000000000000000000"),
    ("HIS", "1111110000000110000010000100000000000"),
    ("ILE", "1111101100001000000000000000000000000"),
    ("LEU", "1111110000001100000000000000000000000"),
    ("LYS", "1111110000010000000100000000000000010"),
    ("MET", "1111110000000000001100000000000000000"),
    ("PHE", "1111110000001100000011000000000010000"),
    ("PRO", "1111110000010000000000000000000000000"),
    ("SER", "1111100010000000000000000000000000000"),
    ("THR", "1111100101000000000000000000000000000"),
    ("TRP", "1111110000001100000001101000100001100"),
    ("TYR", "1111110000001100000011000000000110000"),
    ("VAL", "1111101100000000000000000000000000000"),
];

#[test]
fn atom37_fills_the_published_slots_of_every_amino_acid() {
    for (res, slots) in AF2_RESIDUE_SLOTS {
        // One residue offered every atom37 name but OXT, the atom of slot k at x = k + 1.
        let rows: Vec<_> = AF2_ATOM_ORDER
            .iter()
            .zip(1u8..=36)
            .map(|(&name, x)| ("A", 1, res, name, [f64::from(x), 0.0, 0.0]))
            .collect();
        let p = atom37(&atoms_from(&rows));
        let filled: String = p
            .mask()
            .iter()
            .map(|&m| if m { '1' } else { '0' })
            .collect();
        assert_eq!(filled, slots, "{res}");
        // A filled slot holds the atom of that slot's name, an empty one NaN.
        let want = slots.chars().zip(1u8..).map(|(c, x)| match c {
            '1' => f64::from(x).to_bits(),
            _ => f64::NAN.to_bits(),
        });
        let got = p.residue(0).unwrap().iter().step_by(3).map(|x| x.to_bits());
        assert!(got.eq(want), "{res}");
    }
}

// ─────────────────────── NA atom37 projection ───────────────────────

fn na_atom37(a: &AtomArray) -> Atom37 {
    crate::na_atom37(a, usize::MAX).unwrap()
}

#[test]
fn na_atom37_rna_backbone_base_and_o2prime() {
    // RNA adenosine: P@0, C1'@1, O2'@3 (RNA), N9@12 (purine base).
    let a = atoms_from(&[
        ("A", 1, "A", "P", [0.0, 0.0, 0.0]),
        ("A", 1, "A", "C1'", [1.0, 0.0, 0.0]),
        ("A", 1, "A", "O2'", [3.0, 0.0, 0.0]),
        ("A", 1, "A", "N9", [12.0, 0.0, 0.0]),
    ]);
    let p = na_atom37(&a);
    assert_eq!(p.n_res(), 1);
    let r = p.residue(0).unwrap();
    assert_eq!(&r[0..3], &[0.0, 0.0, 0.0]); // P    slot 0
    assert_eq!(&r[3..6], &[1.0, 0.0, 0.0]); // C1'  slot 1 (center)
    assert_eq!(&r[9..12], &[3.0, 0.0, 0.0]); // O2'  slot 3 (RNA)
    assert_eq!(&r[36..39], &[12.0, 0.0, 0.0]); // N9  slot 12
    assert!(p.mask()[0] && p.mask()[1] && p.mask()[3] && p.mask()[12]);
    assert!(!p.mask()[2]); // C2' absent
}

#[test]
fn na_atom37_dna_has_no_o2prime() {
    // DNA has no O2' — slot 3 is empty in the DA layout, so an O2' atom is dropped.
    let a = atoms_from(&[
        ("A", 1, "DA", "P", [0.0, 0.0, 0.0]),
        ("A", 1, "DA", "C1'", [1.0, 0.0, 0.0]),
        ("A", 1, "DA", "O2'", [9.0, 0.0, 0.0]),
    ]);
    let p = na_atom37(&a);
    assert!(p.mask()[0] && p.mask()[1]);
    assert!(!p.mask()[3]); // O2' slot never filled for DNA
    // the stray O2' landed nowhere.
    assert_eq!(p.mask().iter().filter(|&&m| m).count(), 2);
}

#[test]
fn na_atom37_pyrimidine_base_slot() {
    // Cytidine base N1 is at slot 24 (pyrimidine base block).
    let a = atoms_from(&[("A", 1, "C", "N1", [24.0, 0.0, 0.0])]);
    let p = na_atom37(&a);
    assert!(p.mask()[24]);
    assert_eq!(&p.residue(0).unwrap()[72..75], &[24.0, 0.0, 0.0]);
}

#[test]
fn na_atom37_and_af2_are_disjoint() {
    // A protein residue yields no NA slots; a nucleotide yields no AF2 slots.
    let prot = atoms_from(&[("A", 1, "ALA", "CA", [0.0, 0.0, 0.0])]);
    assert!(
        na_atom37(&prot)
            .residue(0)
            .unwrap()
            .iter()
            .all(|v| v.is_nan())
    );
    let nuc = atoms_from(&[("A", 1, "A", "P", [0.0, 0.0, 0.0])]);
    assert!(atom37(&nuc).residue(0).unwrap().iter().all(|v| v.is_nan()));
}

// ───────────────────── UNIFIED atom37 projection ─────────────────────

fn unified_atom37(a: &AtomArray) -> Atom37 {
    crate::unified_atom37(a, usize::MAX).unwrap()
}

#[test]
fn unified_atom37_covers_protein_and_nucleic_acid() {
    // One projection over a mixed structure: an amino acid AND an RNA nucleotide.
    let a = atoms_from(&[
        ("A", 1, "ALA", "CA", [1.0, 0.0, 0.0]), // AA  -> AF2 slot 1 (CA)
        ("B", 1, "A", "P", [2.0, 0.0, 0.0]),    // RNA -> NA slot 0 (P)
    ]);
    let p = unified_atom37(&a);
    assert_eq!(p.n_res(), 2);
    // residue 0 (ALA): CA at slot 1 via the AF2 layout.
    assert_eq!(&p.residue(0).unwrap()[3..6], &[1.0, 0.0, 0.0]);
    assert!(p.mask()[1]);
    // residue 1 (A): P at slot 0 via the NA layout (mask index 1*37 + 0).
    assert_eq!(&p.residue(1).unwrap()[0..3], &[2.0, 0.0, 0.0]);
    assert!(p.mask()[37]);
    // unified agrees with the single-domain projections per residue (compare masks —
    // the coord slices carry NaN in empty slots, and NaN != NaN).
    assert_eq!(&atom37(&a).mask()[0..37], &p.mask()[0..37]); // ALA row: AF2 == unified
    assert_eq!(&na_atom37(&a).mask()[37..74], &p.mask()[37..74]); // A row: NA == unified
}

// The element-symbol path: from_str_iter_ascii_uppercase must hold the same rows as the
// naive per-row upper-case + from_str_iter. Covers mixed case, post-upper-case duplicates
// (Fe/FE/fe collapse to one "FE"), the "" sentinel, and repeats.
#[test]
fn string_column_ascii_uppercase_matches_naive() {
    let rows = ["Fe", "FE", "", "C", "c", "Fe", "n", "N", ""];
    let naive = StringColumn::from_str_iter(rows.iter().map(|s| {
        let mut owned = String::from(*s);
        owned.make_ascii_uppercase();
        owned
    }))
    .unwrap();
    let fast = StringColumn::from_str_iter_ascii_uppercase(rows.iter().copied()).unwrap();
    assert_eq!(fast, naive);
    let got: Vec<&str> = fast.iter().collect();
    assert_eq!(got, ["FE", "FE", "", "C", "C", "FE", "N", "N", ""]);
}

#[test]
fn string_column_equality_compares_rows_not_dictionary() {
    let rows = ["CA", "", "N", "CA", "N"];
    let first_seen = StringColumn::from_str_iter(rows).unwrap();
    // The same rows over a dictionary in another order ("N" before "CA"), with an
    // entry no row uses.
    let reordered = StringColumn::from_parts(
        String::from("NCAO"),
        alloc::vec![0, 0, 1, 3, 4],
        alloc::vec![2, 0, 1, 2, 1],
    )
    .unwrap();
    assert_eq!(first_seen, reordered);
    // From the numeric path, with its run dedup, against the string path.
    assert_eq!(
        StringColumn::from_display_values([Some(1), Some(1), None, Some(2)]).unwrap(),
        StringColumn::from_str_iter(["1", "1", "", "2"]).unwrap()
    );
    // A different row, or a different length, is unequal.
    assert_ne!(
        first_seen,
        StringColumn::from_str_iter(["CA", "", "N", "CA", "O"]).unwrap()
    );
    assert_ne!(
        first_seen,
        StringColumn::from_str_iter(["CA", "", "N", "CA"]).unwrap()
    );
    assert_ne!(
        StringColumn::from_str_iter([""]).unwrap(),
        StringColumn::default()
    );
}

#[test]
fn string_column_from_parts_checks_its_parts() {
    let parts = |data: &str, bounds: &[u32], idx: &[u32]| {
        StringColumn::from_parts(String::from(data), bounds.to_vec(), idx.to_vec())
    };
    let good = parts("abé", &[0, 0, 2, 4], &[1, 0, 2]).unwrap();
    assert_eq!(good.iter().collect::<Vec<_>>(), ["ab", "", "é"]);
    assert_eq!(good, StringColumn::from_str_iter(["ab", "", "é"]).unwrap());

    let bad = Err(ModelError::InvalidStringColumn);
    // Entry 0 must be the empty row.
    assert_eq!(parts("ab", &[0, 2], &[0]), bad);
    assert_eq!(parts("ab", &[0], &[]), bad);
    assert_eq!(parts("ab", &[], &[]), bad);
    // Decreasing, short of the data, or past it.
    assert_eq!(parts("ab", &[0, 0, 2, 1], &[]), bad);
    assert_eq!(parts("ab", &[0, 0, 1], &[]), bad);
    assert_eq!(parts("ab", &[0, 0, 3], &[]), bad);
    // Inside a character.
    assert_eq!(parts("é", &[0, 0, 1, 2], &[]), bad);
    // An index past the dictionary.
    assert_eq!(parts("ab", &[0, 0, 2], &[2]), bad);
    assert_eq!(parts("ab", &[0, 0, 2], &[u32::MAX]), bad);
}

/// Alternate conformations of a residue share `(chain_id, res_id, ins_code)`, so they
/// land in the same 37-slot entry. The projection must be deterministic: in each slot
/// the FIRST resolved conformer wins. Without the guard the last conformer would
/// overwrite the first, making the tensor depend on file order.
#[test]
fn atom37_altloc_takes_the_first_conformer_not_the_last() {
    let n = 4;
    let empties = || StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap();
    // Residue 1 of chain A, with conformers A and B for CA (and for N).
    let a = AtomArrayBuilder {
        n,
        chain_id: StringColumn::from_str_iter(["A", "A", "A", "A"]).unwrap(),
        res_id: vec![1, 1, 1, 1],
        res_id_present: vec![true; n],
        res_name: StringColumn::from_str_iter(["SER", "SER", "SER", "SER"]).unwrap(),
        atom_name: StringColumn::from_str_iter(["N", "N", "CA", "CA"]).unwrap(),
        element: empties(),
        hetero: vec![false; n],
        coord_x: vec![1.0, 111.0, 2.0, 222.0],
        coord_y: vec![0.0, 0.0, 0.0, 0.0],
        coord_z: vec![0.0, 0.0, 0.0, 0.0],
        b_factor: vec![0.0; n],
        occupancy: vec![0.6, 0.4, 0.6, 0.4],
        charge: vec![0.0; n],
        label_entity_id: empties(),
        auth_seq_id: empties(),
        atom_id: empties(),
        ins_code: empties(),
        alt_id: StringColumn::from_str_iter(["A", "B", "A", "B"]).unwrap(),
        auth_asym_id: empties(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap();

    let p = atom37(&a);
    let r = p.residue(0).unwrap();
    // Conformer A's coordinates, not B's (111.0 / 222.0 must not appear).
    assert_eq!(&r[0..3], &[1.0, 0.0, 0.0], "N: first conformer wins");
    assert_eq!(&r[3..6], &[2.0, 0.0, 0.0], "CA: first conformer wins");
    // All four atoms are one residue — conformers do not split it.
    assert_eq!(p.n_res(), 1, "altloc must not create a second residue");
}

/// A coordinate on the 0.001 Å grid survives a `float32` narrowing only when it is a multiple
/// of 0.125 Å, across the whole range the PDB's `%8.3f` columns hold (−999.999 to 9999.999),
/// and the narrowing moves no value by 5e-4 Å or more. INTEGRATION.md states
/// the first; this is the check behind both. Every reader forms the same `f64`, the
/// correctly rounded `k / 1000`: the text readers by parsing the decimal, the BinaryCIF
/// FixedPoint decode by dividing by the factor.
#[test]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the f64 -> f32 narrowing is what is under test"
)]
fn f32_narrowing_keeps_only_the_eighth_angstrom_grid() {
    let mut worst = 0.0_f64;
    for k in -999_999_i32..=9_999_999 {
        let x = f64::from(k) / 1000.0;
        let narrowed = f64::from(x as f32);
        let kept = narrowed.to_bits() == x.to_bits();
        assert_eq!(kept, k % 125 == 0, "k = {k}, x = {x}");
        worst = worst.max((narrowed - x).abs());
    }
    assert!(worst < 5e-4, "worst narrowing error {worst}");
}

// ─────────────────── atom37: unresolved atoms fill no slot ───────────────────

/// Build an AtomArray from `(res_name, atom_name, alt_id, occupancy, [x,y,z])` rows, all
/// in residue 1 of chain A.
fn atoms_occ(rows: &[(&str, &str, &str, f64, [f64; 3])]) -> AtomArray {
    let n = rows.len();
    let empties = || StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap();
    AtomArrayBuilder {
        n,
        chain_id: StringColumn::from_str_iter(core::iter::repeat_n("A", n)).unwrap(),
        res_id: vec![1; n],
        res_id_present: vec![true; n],
        res_name: StringColumn::from_str_iter(rows.iter().map(|r| r.0)).unwrap(),
        atom_name: StringColumn::from_str_iter(rows.iter().map(|r| r.1)).unwrap(),
        element: empties(),
        hetero: vec![false; n],
        coord_x: rows.iter().map(|r| r.4[0]).collect(),
        coord_y: rows.iter().map(|r| r.4[1]).collect(),
        coord_z: rows.iter().map(|r| r.4[2]).collect(),
        b_factor: vec![0.0; n],
        occupancy: rows.iter().map(|r| r.3).collect(),
        charge: vec![0.0; n],
        label_entity_id: empties(),
        auth_seq_id: empties(),
        atom_id: empties(),
        ins_code: empties(),
        alt_id: StringColumn::from_str_iter(rows.iter().map(|r| r.2)).unwrap(),
        auth_asym_id: empties(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

/// `mask = true` must come with three finite coordinates, in every projection.
fn assert_mask_implies_finite(p: &Atom37) {
    for (k, &m) in p.mask().iter().enumerate() {
        if m {
            let c = &p.coords()[k * 3..k * 3 + 3];
            assert!(
                c.iter().all(|v| v.is_finite()),
                "slot {k} masked with {c:?}"
            );
        }
    }
}

#[test]
fn atom37_occupancy_zero_atom_is_not_masked() {
    // The contract's unresolved atom: occupancy 0.0 with NaN coordinates.
    let a = atoms_occ(&[
        ("ALA", "N", "", 1.0, [1.0, 0.0, 0.0]),
        ("ALA", "CA", "", 0.0, [f64::NAN; 3]),
        ("ALA", "CB", "", 0.0, [5.0, 0.0, 0.0]), // occupancy 0 with finite coordinates
    ]);
    let p = atom37(&a);
    assert!(p.mask()[0], "N is resolved");
    assert!(!p.mask()[1], "occupancy-0 CA must not be masked");
    assert!(
        !p.mask()[3],
        "occupancy-0 CB must not be masked, even with coordinates"
    );
    let r = p.residue(0).unwrap();
    assert!(r[3..6].iter().chain(&r[9..12]).all(|v| v.is_nan()));
    assert_mask_implies_finite(&p);
}

#[test]
fn atom37_occupancy_zero_conformer_leaves_the_slot_to_the_next() {
    // Conformer A is unresolved (occupancy 0); B is the one that is there.
    let a = atoms_occ(&[
        ("SER", "CA", "A", 0.0, [111.0, 0.0, 0.0]),
        ("SER", "CA", "B", 1.0, [2.0, 0.0, 0.0]),
    ]);
    let p = atom37(&a);
    assert!(p.mask()[1]);
    assert_eq!(
        &p.residue(0).unwrap()[3..6],
        &[2.0, 0.0, 0.0],
        "B takes the slot"
    );
}

#[test]
fn atom37_non_finite_or_non_positive_input_is_not_masked() {
    let a = atoms_occ(&[
        ("ALA", "N", "", 1.0, [f64::NAN, 0.0, 0.0]),
        ("ALA", "CA", "", 1.0, [0.0, f64::INFINITY, 0.0]),
        ("ALA", "C", "", -0.5, [3.0, 0.0, 0.0]),
        ("ALA", "O", "", f64::NAN, [4.0, 0.0, 0.0]),
        ("ALA", "CB", "", -0.0, [5.0, 0.0, 0.0]),
        ("ALA", "OXT", "", 1.0, [6.0, 0.0, f64::NAN]),
    ]);
    for p in [atom37(&a), unified_atom37(&a)] {
        assert!(p.mask().iter().all(|&m| !m), "nothing here is resolved");
        assert_mask_implies_finite(&p);
    }
}

#[test]
fn atom37_slot_stays_empty_when_every_conformer_is_unresolved() {
    let a = atoms_occ(&[
        ("SER", "CA", "A", 0.0, [1.0, 0.0, 0.0]),
        ("SER", "CA", "B", 0.5, [f64::NAN, 0.0, 0.0]),
        ("SER", "CB", "A", 0.0, [3.0, 0.0, 0.0]),
        ("SER", "CB", "B", 0.0, [4.0, 0.0, 0.0]),
        ("SER", "CB", "C", 1.0, [5.0, 0.0, 0.0]), // the third conformer is the resolved one
    ]);
    let p = atom37(&a);
    assert!(!p.mask()[1], "no CA conformer is resolved");
    assert!(p.residue(0).unwrap()[3..6].iter().all(|v| v.is_nan()));
    assert!(p.mask()[3]);
    assert_eq!(
        &p.residue(0).unwrap()[9..12],
        &[5.0, 0.0, 0.0],
        "CB from conformer C"
    );
}

/// The documented gap: alternate locations are chosen per slot, so where conformer A's
/// CA is unresolved, a row takes N from A and CA from B.
#[test]
fn atom37_conformers_can_mix_within_a_row() {
    let a = atoms_occ(&[
        ("SER", "N", "A", 0.5, [1.0, 0.0, 0.0]),
        ("SER", "N", "B", 0.5, [11.0, 0.0, 0.0]),
        ("SER", "CA", "A", 0.0, [2.0, 0.0, 0.0]),
        ("SER", "CA", "B", 0.5, [22.0, 0.0, 0.0]),
    ]);
    let r = atom37(&a).residue(0).unwrap().to_vec();
    assert_eq!(&r[0..3], &[1.0, 0.0, 0.0], "N from A");
    assert_eq!(&r[3..6], &[22.0, 0.0, 0.0], "CA from B");
}

#[test]
fn na_atom37_occupancy_zero_atom_is_not_masked() {
    let a = atoms_occ(&[
        ("A", "P", "", 0.0, [f64::NAN; 3]),
        ("A", "C1'", "", 1.0, [1.0, 0.0, 0.0]),
    ]);
    for p in [na_atom37(&a), unified_atom37(&a)] {
        assert!(!p.mask()[0], "occupancy-0 P must not be masked");
        assert!(p.mask()[1]);
        assert_mask_implies_finite(&p);
    }
}

// ─────────────────── atom37: selenomethionine projects as MET ───────────────────

#[test]
fn atom37_mse_projects_as_met_with_se_in_sd_slot() {
    let mse = atoms_occ(&[
        ("MSE", "N", "", 1.0, [1.0, 0.0, 0.0]),
        ("MSE", "CA", "", 1.0, [2.0, 0.0, 0.0]),
        ("MSE", "C", "", 1.0, [3.0, 0.0, 0.0]),
        ("MSE", "O", "", 1.0, [4.0, 0.0, 0.0]),
        ("MSE", "CB", "", 1.0, [5.0, 0.0, 0.0]),
        ("MSE", "CG", "", 1.0, [6.0, 0.0, 0.0]),
        ("MSE", "SE", "", 1.0, [7.0, 0.0, 0.0]),
        ("MSE", "CE", "", 1.0, [8.0, 0.0, 0.0]),
    ]);
    let met = atoms_occ(&[
        ("MET", "N", "", 1.0, [1.0, 0.0, 0.0]),
        ("MET", "CA", "", 1.0, [2.0, 0.0, 0.0]),
        ("MET", "C", "", 1.0, [3.0, 0.0, 0.0]),
        ("MET", "O", "", 1.0, [4.0, 0.0, 0.0]),
        ("MET", "CB", "", 1.0, [5.0, 0.0, 0.0]),
        ("MET", "CG", "", 1.0, [6.0, 0.0, 0.0]),
        ("MET", "SD", "", 1.0, [7.0, 0.0, 0.0]),
        ("MET", "CE", "", 1.0, [8.0, 0.0, 0.0]),
    ]);
    for (p, q) in [
        (atom37(&mse), atom37(&met)),
        (unified_atom37(&mse), unified_atom37(&met)),
    ] {
        // SD is slot 18; the selenium lands there.
        assert!(p.mask()[18], "SE fills SD's slot");
        assert_eq!(&p.residue(0).unwrap()[54..57], &[7.0, 0.0, 0.0]);
        assert_eq!(p.mask(), q.mask(), "MSE fills the slots MET does");
        // Every slot holds the same coordinates as MET's (bit-compared, so NaN == NaN).
        let bits = |x: &Atom37| x.coords().iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&p), bits(&q), "MSE places each atom where MET does");
        assert_eq!(p.coords().iter().filter(|v| v.is_finite()).count(), 24);
        assert_eq!(p.res_name(0), Some("MSE"), "the residue keeps its own name");
    }
}

#[test]
fn atom37_mse_takes_no_atom_named_sd() {
    // MSE has no SD: an atom so named is not part of the residue, and does not
    // displace the selenium from the slot.
    let a = atoms_occ(&[
        ("MSE", "SD", "", 1.0, [99.0, 0.0, 0.0]),
        ("MSE", "SE", "", 1.0, [7.0, 0.0, 0.0]),
    ]);
    let p = atom37(&a);
    assert_eq!(&p.residue(0).unwrap()[54..57], &[7.0, 0.0, 0.0]);
    assert_eq!(p.mask().iter().filter(|&&m| m).count(), 1);
}

// ─────────────────── atom37: OXT only on an amino acid ───────────────────

#[test]
fn atom37_oxt_is_placed_only_on_an_amino_acid() {
    // One residue each: a ligand, a water, an RNA nucleotide, then MSE and ALA.
    let a = atoms_from(&[
        ("A", 1, "LIG", "OXT", [1.0, 0.0, 0.0]),
        ("A", 2, "HOH", "OXT", [2.0, 0.0, 0.0]),
        ("A", 3, "A", "OXT", [3.0, 0.0, 0.0]),
        ("A", 4, "MSE", "OXT", [4.0, 0.0, 0.0]),
        ("A", 5, "ALA", "OXT", [5.0, 0.0, 0.0]),
    ]);
    for p in [atom37(&a), unified_atom37(&a)] {
        assert_eq!(p.n_res(), 5);
        let row = |i: usize| &p.mask()[i * 37..(i + 1) * 37];
        for i in 0..3 {
            assert!(row(i).iter().all(|&m| !m), "row {i}: OXT is not placed");
        }
        assert!(row(3)[36] && row(4)[36], "OXT on MSE and ALA is slot 36");
        assert_eq!(&p.residue(3).unwrap()[108..111], &[4.0, 0.0, 0.0]);
        assert_eq!(&p.residue(4).unwrap()[108..111], &[5.0, 0.0, 0.0]);
    }
}

// ─────────────── atom37: the documented gaps, pinned ───────────────

#[test]
fn atom37_unk_and_other_modified_residues_project_as_empty_rows() {
    let a = atoms_from(&[
        ("A", 1, "UNK", "CA", [1.0, 0.0, 0.0]),
        ("A", 2, "SEP", "CA", [2.0, 0.0, 0.0]),
        ("B", 1, "PSU", "P", [3.0, 0.0, 0.0]),
    ]);
    for p in [atom37(&a), na_atom37(&a), unified_atom37(&a)] {
        assert_eq!(p.n_res(), 3);
        assert!(
            p.mask().iter().all(|&m| !m),
            "no parent mapping is implemented"
        );
    }
}

#[test]
fn atom37_non_polymers_with_null_res_id_share_one_row() {
    // Two waters of one label_asym_id, read from mmCIF: label_seq_id is null for both.
    let n = 2;
    let empties = || StringColumn::from_str_iter(core::iter::repeat_n("", n)).unwrap();
    let a = AtomArrayBuilder {
        n,
        chain_id: StringColumn::from_str_iter(["W", "W"]).unwrap(),
        res_id: vec![RES_ID_NULL; n],
        res_id_present: vec![false; n],
        res_name: StringColumn::from_str_iter(["HOH", "HOH"]).unwrap(),
        atom_name: StringColumn::from_str_iter(["O", "O"]).unwrap(),
        element: empties(),
        hetero: vec![true; n],
        coord_x: vec![1.0, 2.0],
        coord_y: vec![0.0; n],
        coord_z: vec![0.0; n],
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: empties(),
        auth_seq_id: StringColumn::from_str_iter(["101", "102"]).unwrap(),
        atom_id: empties(),
        ins_code: empties(),
        alt_id: empties(),
        auth_asym_id: empties(),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap();
    assert_eq!(atom37(&a).n_res(), 1, "the gap the module doc states");
}

#[test]
fn build_assembly_many_rows_naming_absent_chain_is_cheap() {
    let n = 20_000;
    let s = |v: &str| StringColumn::try_from(vec![v.to_string(); n]).unwrap();
    let asym = AtomArrayBuilder {
        n,
        chain_id: s("A"),
        res_id: vec![1; n],
        res_id_present: vec![true; n],
        res_name: s("ALA"),
        atom_name: s("CA"),
        element: s("C"),
        hetero: vec![false; n],
        coord_x: vec![0.0; n],
        coord_y: vec![0.0; n],
        coord_z: vec![0.0; n],
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: s("1"),
        auth_seq_id: s("1"),
        atom_id: s("1"),
        ins_code: s(""),
        alt_id: s(""),
        auth_asym_id: s("A"),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap();
    let rows: Vec<AssemblyGen> = (0..n)
        .map(|_| AssemblyGen::new(vec![vec![Transform::IDENTITY]], vec!["Z".to_string()]).unwrap())
        .collect();
    let start = std::time::Instant::now();
    let out = build_assembly(&asym, &rows, 1 << 20).unwrap();
    assert_eq!(out.len(), 0);
    assert!(start.elapsed() < core::time::Duration::from_secs(10));
}

#[test]
fn build_assembly_keeps_atom_order_whatever_the_asym_id_order() {
    let asym = two_chain_asym();
    let ag = AssemblyGen::new(
        vec![vec![Transform::IDENTITY]],
        vec!["B".to_string(), "A".to_string(), "B".to_string()],
    )
    .unwrap();
    let out = build_assembly(&asym, &[ag], 1 << 20).unwrap();
    assert_eq!(
        out.chain_id().to_vec(),
        vec!["A-1".to_string(), "B-1".to_string()]
    );
}

#[test]
fn limit_errors_name_the_limit_and_what_crossed_it() {
    assert_eq!(
        parse_oper_expression(&"(1)".repeat(17))
            .unwrap_err()
            .to_string(),
        "oper_expression has more than MAX_OPER_GROUPS (16) groups"
    );
    assert_eq!(
        parse_oper_expression("(1-1048577)")
            .unwrap_err()
            .to_string(),
        "assembly too large: at least 1048577, over max_oper_sequences (1048576)"
    );
    assert_eq!(
        ModelError::AssemblyTooLarge {
            count: 4,
            cap: 3,
            limit: "max_atoms"
        }
        .to_string(),
        "assembly too large: at least 4, over max_atoms (3)"
    );
    assert_eq!(
        ModelError::TooManyResidues { cap: 2 }.to_string(),
        "reached 3 residues, over the residue limit (2); not counted further"
    );
    assert_eq!(
        ModelError::StringColumnTooLarge.to_string(),
        "string column's distinct strings are over 4 GiB (its u32 offsets)"
    );
}

// ── A string the column holds once is compared once, however many rows name it ──

use crate::string_column::visits;

/// `n` nitrogen atoms of one alanine numbered 1, with the given chain ids and
/// insertion codes.
fn atoms_of(chain_id: StringColumn, ins_code: StringColumn) -> AtomArray {
    let n = chain_id.len();
    let all = |s: &'static str| StringColumn::from_str_iter(core::iter::repeat_n(s, n)).unwrap();
    AtomArrayBuilder {
        n,
        chain_id,
        res_id: vec![1; n],
        res_id_present: vec![true; n],
        res_name: all("ALA"),
        atom_name: all("N"),
        element: all("N"),
        hetero: vec![false; n],
        coord_x: vec![0.0; n],
        coord_y: vec![0.0; n],
        coord_z: vec![0.0; n],
        b_factor: vec![0.0; n],
        occupancy: vec![1.0; n],
        charge: vec![0.0; n],
        label_entity_id: all(""),
        auth_seq_id: all(""),
        atom_id: all(""),
        ins_code,
        alt_id: all(""),
        auth_asym_id: all(""),
        hierarchy: Hierarchy::default(),
    }
    .build()
    .unwrap()
}

/// 3000 rows over a dictionary that holds "A" twice and "B" once: rows A B A A B A ….
fn chains_a_b_a() -> StringColumn {
    StringColumn::from_parts(
        String::from("ABA"),
        vec![0, 0, 1, 2, 3],
        (0..3000).map(|i| [1u32, 2, 3][i % 3]).collect(),
    )
    .unwrap()
}

#[test]
fn build_assembly_reads_a_chain_id_once_for_each_dictionary_entry() {
    let asym = atoms_of(
        chains_a_b_a(),
        StringColumn::from_str_iter(core::iter::repeat_n("", 3000)).unwrap(),
    );
    let ag = AssemblyGen::new(vec![vec![Transform::IDENTITY]], vec!["A".to_string()]).unwrap();
    let (out, read) = visits::during(|| build_assembly(&asym, &[ag], 1 << 20).unwrap());
    // Three entries for 3000 atoms, and both entries that spell "A" are the chain.
    assert_eq!(read, 3);
    assert_eq!(out.len(), 2000);
    assert!(out.chain_id().iter().all(|id| id == "A-1"));
}

#[test]
fn atom37_tells_residues_apart_with_each_dictionary_entry_read_once() {
    // One chain spelled by two entries; the insertion code changes half way, where
    // an unused entry and two entries in use stand in the dictionary.
    let ins_code = StringColumn::from_parts(
        String::from("xyunused"),
        vec![0, 0, 1, 2, 8],
        (0..3000).map(|i| if i < 1500 { 1 } else { 2 }).collect(),
    )
    .unwrap();
    let chain_id = StringColumn::from_parts(
        String::from("AA"),
        vec![0, 0, 1, 2],
        (0..3000).map(|i| [1u32, 2][i % 2]).collect(),
    )
    .unwrap();
    let atoms = atoms_of(chain_id, ins_code);
    let (projected, read) = visits::during(|| atom37(&atoms));
    // Two chain entries and two insertion codes, for 3000 atoms.
    assert_eq!(read, 4);
    assert_eq!(projected.n_res(), 2);
}

use crate::Altloc;

/// One row of an altloc fixture: chain, `res_id` (`None` absent), `auth_seq_id`,
/// insertion code, residue name, atom name, altloc id, occupancy.
type AltRow = (
    &'static str,
    Option<i32>,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    f64,
);

fn altloc_atoms(rows: &[AltRow]) -> AtomArray {
    let col =
        |f: fn(&AltRow) -> &'static str| StringColumn::from_str_iter(rows.iter().map(f)).unwrap();
    AtomArrayBuilder {
        chain_id: col(|r| r.0),
        res_id: rows.iter().map(|r| r.1.unwrap_or(RES_ID_NULL)).collect(),
        res_id_present: rows.iter().map(|r| r.1.is_some()).collect(),
        auth_seq_id: col(|r| r.2),
        ins_code: col(|r| r.3),
        res_name: col(|r| r.4),
        atom_name: col(|r| r.5),
        alt_id: col(|r| r.6),
        occupancy: rows.iter().map(|r| r.7).collect(),
        ..full_builder(rows.len())
    }
    .build()
    .unwrap()
}

/// 1EJG's sequence position 22 in miniature: a blank N, proline under A (0.57), serine
/// under B (0.21) and C (0.22). Each policy keeps one residue type there.
const MICRO: [AltRow; 7] = [
    ("A", Some(22), "22", "", "PRO", "N", "", 1.0),
    ("A", Some(22), "22", "", "PRO", "CA", "A", 0.57),
    ("A", Some(22), "22", "", "PRO", "CB", "A", 0.57),
    ("A", Some(22), "22", "", "SER", "CA", "B", 0.21),
    ("A", Some(22), "22", "", "SER", "CA", "C", 0.22),
    ("A", Some(22), "22", "", "SER", "CB", "B", 0.21),
    ("A", Some(22), "22", "", "SER", "CB", "C", 0.22),
];

#[test]
fn altloc_keeps_one_residue_type_at_a_microheterogeneous_position() {
    let atoms = altloc_atoms(&MICRO);
    assert_eq!(atoms.altloc_rows(Altloc::All), (0..7).collect::<Vec<_>>());
    assert_eq!(atoms.altloc_rows(Altloc::First), [0, 1, 2]);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [0, 1, 2]);
    // With serine the more occupied, its best conformer wins, whole.
    let mut rows = MICRO;
    for row in &mut rows[1..3] {
        row.7 = 0.1;
    }
    let atoms = altloc_atoms(&rows);
    assert_eq!(atoms.altloc_rows(Altloc::First), [0, 1, 2]);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [0, 4, 6]);
    let kept = atoms.select_altloc(Altloc::Occupancy).unwrap();
    assert_eq!(kept.res_name().to_vec(), ["PRO", "SER", "SER"]);
    assert_eq!(kept.alt_id().to_vec(), ["", "C", "C"]);
}

#[test]
fn altloc_sites_are_chain_seq_auth_seq_and_insertion_code_and_need_not_be_contiguous() {
    let rows: [AltRow; 9] = [
        // Two waters share the absent res_id; auth_seq_id tells them apart.
        ("W", None, "101", "", "HOH", "O", "B", 0.5),
        ("W", None, "102", "", "HOH", "O", "A", 0.4),
        ("W", None, "102", "", "HOH", "O", "B", 0.6),
        // An insertion code is its own site.
        ("A", Some(5), "5", "", "ALA", "CB", "B", 0.5),
        ("A", Some(5), "5", "A", "GLY", "CA", "A", 0.5),
        // Back to residue 5 after another site: one site still.
        ("A", Some(5), "5", "", "ALA", "CB", "A", 0.5),
        // Ids are compared as written: a digit is an id, and case is kept.
        ("A", Some(6), "6", "", "SER", "OG", "1", 0.3),
        ("A", Some(6), "6", "", "SER", "OG", "a", 0.3),
        ("A", Some(6), "6", "", "SER", "OG", "A", 0.4),
    ];
    let atoms = altloc_atoms(&rows);
    assert_eq!(atoms.altloc_rows(Altloc::First), [0, 1, 3, 4, 6]);
    // A tie (residue 5) goes to the id met first.
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [0, 2, 3, 4, 8]);
}

#[test]
fn altloc_sites_differ_by_chain_alone_and_by_res_id_alone() {
    // Residue 5 of a homodimer: chain B's only conformer is B, whatever chain A keeps.
    // Then two sites that share auth_seq_id 9 and differ in res_id.
    let rows: [AltRow; 5] = [
        ("A", Some(5), "5", "", "SER", "OG", "A", 0.6),
        ("A", Some(5), "5", "", "SER", "OG", "B", 0.4),
        ("B", Some(5), "5", "", "SER", "OG", "B", 0.4),
        ("A", Some(9), "9", "", "THR", "OG1", "A", 0.5),
        ("A", Some(10), "9", "", "THR", "OG1", "B", 0.5),
    ];
    let atoms = altloc_atoms(&rows);
    assert_eq!(atoms.altloc_rows(Altloc::First), [0, 2, 3, 4]);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [0, 2, 3, 4]);
}

#[test]
fn altloc_keeps_a_conformer_whole_and_ranks_a_nan_occupancy_lowest() {
    let rows: [AltRow; 5] = [
        ("A", Some(1), "1", "", "LYS", "CB", "A", f64::NAN),
        ("A", Some(1), "1", "", "LYS", "CB", "B", 0.0),
        // Only B has CG: under A the residue keeps no CG.
        ("A", Some(1), "1", "", "LYS", "CG", "B", 0.0),
        ("A", Some(1), "1", "", "LYS", "CA", "", 1.0),
        // An id's occupancy is its rows' largest.
        ("A", Some(1), "1", "", "LYS", "CD", "A", 0.7),
    ];
    let atoms = altloc_atoms(&rows);
    assert_eq!(atoms.altloc_rows(Altloc::First), [0, 3, 4]);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [0, 3, 4]);
    let mut rows = rows;
    rows[4].7 = f64::NAN;
    let atoms = altloc_atoms(&rows);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [1, 2, 3]);
}

#[test]
fn altloc_names_and_the_all_policy() {
    assert_eq!(Altloc::from_name("all"), Some(Altloc::All));
    assert_eq!(Altloc::from_name("first"), Some(Altloc::First));
    assert_eq!(Altloc::from_name("occupancy"), Some(Altloc::Occupancy));
    for bad in ["", "First", "A", "highest"] {
        assert_eq!(Altloc::from_name(bad), None, "{bad}");
    }
    assert_eq!(Altloc::default(), Altloc::All);
    let atoms = altloc_atoms(&MICRO);
    assert_eq!(atoms.select_altloc(Altloc::All).unwrap(), atoms);
    let empty = altloc_atoms(&[]);
    assert_eq!(empty.altloc_rows(Altloc::First), []);
}

#[test]
fn altloc_one_site_of_many_ids_is_read_in_n_log_n() {
    // 30,000 distinct ids at one site: a scan of the site's ids per row would compare
    // 4.5e8 strings here; the map compares about 30,000 * 15.
    let n = 30_000;
    let ids: Vec<String> = (0..n).map(|i| alloc::format!("{i}")).collect();
    let atoms = AtomArrayBuilder {
        alt_id: StringColumn::from_str_iter(ids.iter().map(String::as_str)).unwrap(),
        occupancy: (0..n).map(|i| if i == 777 { 0.9 } else { 0.5 }).collect(),
        ..full_builder(n)
    }
    .build()
    .unwrap();
    assert_eq!(atoms.altloc_rows(Altloc::First), [0]);
    assert_eq!(atoms.altloc_rows(Altloc::Occupancy), [777]);
}
