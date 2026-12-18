// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the PDB writer: an arbitrary `AtomArray` -> `to_pdb` -> `parse`.
//! The writer refuses the array (always, for a digit insertion code), or it writes
//! one 80-column record per atom with
//! each field in its columns ([`assert_columns`]), which the reader reads back as
//! what the format carries of that atom ([`carried`]); writing what was read gives
//! the same text, where `pdb_text_settles`; and what was read is owed what
//! `assert_pdb_settled` asserts. `write_pdb` writes what `to_pdb` returns, and
//! returns the refusal of a sink that refuses any one of its writes.
#![no_main]

use arbitrary::Arbitrary;
use foldparse_codecs_fuzz::{
    Atom, Atoms, FailingSink, assert_pdb_settled, one_model, pdb_text_settles, same_atoms,
};
use foldparse_pdb::{PdbWriteError, parse, parse_models, to_pdb, write_pdb};
use libfuzzer_sys::fuzz_target;

#[derive(Arbitrary, Debug)]
struct Input {
    /// Which write the sink refuses, modulo the writes there are.
    fail_at: u16,
    atoms: Atoms,
}

/// `value` as the text holds it, at `decimals` places.
fn fixed(value: f64, decimals: usize) -> f64 {
    format!("{value:.decimals$}").parse().unwrap_or(f64::NAN)
}

/// The serial of atom `index`: its `atom_id` where that is a number, else its place
/// in the array, from 1. The writer's documented rule, as is [`res_seq`].
fn serial(index: usize, atom: &Atom) -> i32 {
    atom.atom_id
        .parse::<i32>()
        .unwrap_or_else(|_not_a_number| i32::try_from(index.saturating_add(1)).unwrap_or(i32::MAX))
}

/// The residue number written for `atom`: `auth_seq_id` where that is a number, else
/// `res_id`, else 0.
fn res_seq(atom: &Atom) -> i32 {
    atom.auth_seq_id
        .parse::<i32>()
        .ok()
        .or(atom.res_id)
        .unwrap_or(0)
}

/// The charge a record carries: one digit, the magnitude rounded, or none. A half
/// rounds to even, to no charge.
fn charge(charge: f64) -> f64 {
    let size = charge.abs().round_ties_even();
    if (1.0..=9.0).contains(&size) {
        size.copysign(charge)
    } else {
        0.0
    }
}

/// Asserts that `record`, written for atom `index`, has each field in the columns the
/// format gives it (wwPDB 3.3, ATOM), justified as the format says, and blanks
/// between: text without the spaces at its ends, the element in upper case. The
/// reader trims and so does not see where a field stands. A number past its decimal
/// columns is in hybrid-36 and left to the reader.
fn assert_columns(record: &str, index: usize, atom: &Atom) {
    let columns = |from: usize, to: usize, expected: &str, field: &str| {
        // 1-based and inclusive, as the format numbers them.
        assert_eq!(
            record.get(from.saturating_sub(1)..to),
            Some(expected),
            "{field}, columns {from} to {to} of\n{record}"
        );
    };
    columns(
        1,
        6,
        if atom.hetero { "HETATM" } else { "ATOM  " },
        "record",
    );
    let serial = serial(index, atom);
    if (-9999..=99_999).contains(&serial) {
        columns(7, 11, &format!("{serial:>5}"), "serial");
    }
    columns(12, 12, " ", "blank");
    // A name of four characters, or of an element of two, starts in column 13; any
    // other in column 14.
    let [atom_name, element, alt, res_name, chain, code] = [
        &atom.atom_name,
        &atom.element,
        &atom.alt_id,
        &atom.res_name,
        &atom.auth_asym_id,
        &atom.ins_code,
    ]
    .map(|s| s.trim_ascii());
    let name = if atom_name.len() == 4 || element.len() == 2 {
        format!("{atom_name:<4}")
    } else {
        format!(" {atom_name:<3}")
    };
    columns(13, 16, &name, "name");
    columns(17, 17, &format!("{alt:>1}"), "altLoc");
    columns(18, 20, &format!("{res_name:>3}"), "resName");
    columns(21, 22, &format!("{chain:>2}"), "chainID");
    let res_seq = res_seq(atom);
    if (-999..=9999).contains(&res_seq) {
        columns(23, 26, &format!("{res_seq:>4}"), "resSeq");
    }
    columns(27, 27, &format!("{code:>1}"), "iCode");
    columns(28, 30, "   ", "blank");
    let [x, y, z] = atom.coord;
    columns(31, 38, &format!("{x:8.3}"), "x");
    columns(39, 46, &format!("{y:8.3}"), "y");
    columns(47, 54, &format!("{z:8.3}"), "z");
    columns(55, 60, &format!("{:6.2}", atom.occupancy), "occupancy");
    columns(61, 66, &format!("{:6.2}", atom.b_factor), "B");
    columns(67, 76, "          ", "blank");
    let element = element.to_ascii_uppercase();
    columns(77, 78, &format!("{element:>2}"), "element");
    let digit = charge(atom.charge);
    let sign = if digit < 0.0 { '-' } else { '+' };
    let expected = if digit.abs() >= 1.0 {
        format!("{:.0}{sign}", digit.abs())
    } else {
        String::from("  ")
    };
    columns(79, 80, &expected, "charge");
}

/// What a PDB record carries of atom `index`: the author chain and residue number
/// (PDB has no label ids), the serial, text without the padding around it, numbers
/// at the format's precision, a charge of one digit, an upper-case element. `read`
/// is the element the reader gave, which stands where the atom has none: the reader
/// then infers one from the atom name, and nothing here says which.
fn carried(index: usize, atom: &Atom, read: Option<&str>) -> Atom {
    let res_seq = res_seq(atom);
    let trimmed = |s: &str| String::from(s.trim_ascii());
    let element = trimmed(&atom.element).to_ascii_uppercase();
    Atom {
        chain_id: trimmed(&atom.auth_asym_id),
        res_id: Some(res_seq),
        res_name: trimmed(&atom.res_name),
        atom_name: trimmed(&atom.atom_name),
        element: if element.is_empty() {
            String::from(read.unwrap_or_default())
        } else {
            element
        },
        hetero: atom.hetero,
        coord: atom.coord.map(|x| fixed(x, 3)),
        b_factor: fixed(atom.b_factor, 2),
        occupancy: fixed(atom.occupancy, 2),
        charge: charge(atom.charge),
        label_entity_id: String::new(),
        auth_seq_id: res_seq.to_string(),
        atom_id: serial(index, atom).to_string(),
        ins_code: trimmed(&atom.ins_code),
        alt_id: trimmed(&atom.alt_id),
        auth_asym_id: trimmed(&atom.auth_asym_id),
    }
}

/// Whether the insertion code of `atom` has a digit. The reader takes a digit in
/// that column for a residue number past its columns, so the writer refuses it.
fn digit_code(atom: &Atom) -> bool {
    atom.ins_code.bytes().any(|b| b.is_ascii_digit())
}

fn check(atoms: &Atoms, fail_at: u16) {
    let Some(written) = atoms.array() else {
        return;
    };
    let result = to_pdb(&written);

    let mut sink = FailingSink::new(usize::MAX);
    let streamed = write_pdb(&mut sink, &written);
    let writes = sink.writes();
    assert_eq!(
        streamed.map(|()| sink.text),
        result,
        "write_pdb writes what to_pdb returns"
    );
    if let Some(fail_at) = usize::from(fail_at).checked_rem(writes) {
        let mut sink = FailingSink::new(fail_at);
        let streamed = write_pdb(&mut sink, &written);
        assert!(
            sink.failed && matches!(streamed, Err(PdbWriteError::Sink(_))),
            "write {fail_at} of {writes} refused: {streamed:?}"
        );
    }

    if atoms.0.iter().any(digit_code) {
        assert!(
            result.is_err(),
            "a digit insertion code written: {result:?}"
        );
        return;
    }
    let Ok(text) = result else {
        return;
    };
    let mut records = text.lines();
    assert_eq!(records.next_back(), Some("END"), "{text}");
    assert_eq!(records.clone().count(), written.len(), "{text}");
    for (index, (record, atom)) in records.zip(&atoms.0).enumerate() {
        assert_eq!(record.len(), 80, "{text}");
        assert_columns(record, index, atom);
    }

    let read = parse(&text);
    assert!(
        read.is_ok(),
        "the reader refuses the writer's text: {read:?}\n{text}"
    );
    let Ok(read) = read else {
        return;
    };
    let expected = Atoms(
        atoms
            .0
            .iter()
            .enumerate()
            .map(|(i, atom)| carried(i, atom, read.element().get(i)))
            .collect(),
    );
    let Some(expected) = expected.array() else {
        return;
    };
    assert!(
        same_atoms(&read, &expected),
        "read {read:?}\nwrote {expected:?}\n{text}"
    );
    let models = parse_models(&text);
    assert!(
        models
            .as_ref()
            .is_ok_and(|models| one_model(models, 1, true, &read)),
        "models {models:?}\n{text}"
    );
    if pdb_text_settles(&written) {
        assert_eq!(
            to_pdb(&read).as_ref(),
            Ok(&text),
            "writing what was read gives other text"
        );
    }
    assert_pdb_settled(&read);
}

fuzz_target!(|input: Input| check(&input.atoms, input.fail_at));
