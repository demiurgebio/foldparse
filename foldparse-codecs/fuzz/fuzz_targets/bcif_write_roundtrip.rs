// SPDX-License-Identifier: BSD-3-Clause
//! Property fuzz of the BinaryCIF serializer: an arbitrary `OwnedFile` -> `serialize`
//! -> `File::from_bytes` -> `decode_to_owned`. The file is an arbitrary `AtomArray`
//! laid out as an `_atom_site` category, then arbitrary categories of every column
//! type, masked or not. The serializer refuses the file, or the reader returns it:
//! every name, cell and mask code, numbers bit for bit; serializing what was read
//! gives the same bytes; and `atom_array` returns the atoms.
#![no_main]

use arbitrary::Arbitrary;
use foldparse_binarycif::{
    BinarycifError, DataColumn, File, OwnedBlock, OwnedCategory, OwnedColumn, OwnedFile,
    atom_array, atom_array_models, decode_to_owned, serialize,
};
use foldparse_codecs_fuzz::{Atom, Atoms, one_model, outcome, same_atoms, same_file};
use libfuzzer_sys::fuzz_target;

/// The cells of one column, of any type the wire has; cycled to the row count.
#[derive(Arbitrary, Debug)]
enum Cells {
    I8(Vec<i8>),
    I16(Vec<i16>),
    I32(Vec<i32>),
    U8(Vec<u8>),
    U16(Vec<u16>),
    U32(Vec<u32>),
    F32(Vec<f32>),
    F64(Vec<f64>),
    Strings(Vec<String>),
}

#[derive(Arbitrary, Debug)]
struct Column {
    name: String,
    cells: Cells,
    /// Presence codes, cycled to the row count and taken modulo 3.
    mask: Option<Vec<u8>>,
}

#[derive(Arbitrary, Debug)]
struct Category {
    name: String,
    rows: u8,
    columns: Vec<Column>,
}

#[derive(Arbitrary, Debug)]
struct Input {
    version: Option<String>,
    encoder: Option<String>,
    header: Option<String>,
    /// How each text column of `_atom_site` goes on the wire ([`text_column`]).
    wire: [u8; 11],
    categories: Vec<Category>,
    atoms: Atoms,
}

/// `values` repeated or cut to `rows` cells; the type's default with none to repeat.
fn cycled<T: Clone + Default>(values: &[T], rows: usize) -> Vec<T> {
    if values.is_empty() {
        return vec![T::default(); rows];
    }
    values.iter().cycle().take(rows).cloned().collect()
}

impl Column {
    fn owned(&self, rows: usize) -> Option<OwnedColumn> {
        let data = match &self.cells {
            Cells::I8(v) => DataColumn::I8(cycled(v, rows)),
            Cells::I16(v) => DataColumn::I16(cycled(v, rows)),
            Cells::I32(v) => DataColumn::I32(cycled(v, rows)),
            Cells::U8(v) => DataColumn::U8(cycled(v, rows)),
            Cells::U16(v) => DataColumn::U16(cycled(v, rows)),
            Cells::U32(v) => DataColumn::U32(cycled(v, rows)),
            Cells::F32(v) => DataColumn::F32(cycled(v, rows)),
            Cells::F64(v) => DataColumn::F64(cycled(v, rows)),
            Cells::Strings(v) => DataColumn::Strings(cycled(v, rows).try_into().ok()?),
        };
        let mask = self
            .mask
            .as_ref()
            .map(|codes| cycled(codes, rows).iter().map(|code| code % 3).collect());
        Some(OwnedColumn {
            name: self.name.clone(),
            data,
            mask,
        })
    }
}

/// A text column of `_atom_site`. By `wire`: strings with no mask; strings with the
/// empty rows masked `.` (1) or `?` (2); or, when every row that is not empty is an
/// `i32` as `Display` prints it, integers with the empty rows masked, which the
/// reader prints back.
fn text_column(name: &str, values: Vec<String>, wire: u8) -> Option<OwnedColumn> {
    let empty = wire / 4 % 2 + 1;
    let codes = |values: &[String]| {
        values
            .iter()
            .map(|s| if s.is_empty() { empty } else { 0 })
            .collect::<Vec<u8>>()
    };
    let numbers = || {
        values
            .iter()
            .map(|s| match s.parse::<i32>() {
                Ok(number) if number.to_string() == *s => Some(number),
                _ if s.is_empty() => Some(0),
                _ => None,
            })
            .collect::<Option<Vec<i32>>>()
    };
    let (data, mask) = match wire % 4 {
        0 => (None, None),
        3 => (numbers().map(DataColumn::I32), Some(codes(&values))),
        _ => (None, Some(codes(&values))),
    };
    let data = match data {
        Some(data) => data,
        None => DataColumn::Strings(values.try_into().ok()?),
    };
    Some(OwnedColumn {
        name: String::from(name),
        data,
        mask,
    })
}

/// The atoms as an `_atom_site` category: text columns by [`text_column`], numbers
/// as `f64`, `label_seq_id` as integers with the rows that have none masked.
fn atom_site(atoms: &[Atom], wire: [u8; 11]) -> Option<OwnedCategory> {
    let text = |name: &str, field: fn(&Atom) -> &String, wire: u8| {
        text_column(name, atoms.iter().map(field).cloned().collect(), wire)
    };
    let number = |name: &str, field: fn(&Atom) -> f64| OwnedColumn {
        name: String::from(name),
        data: DataColumn::F64(atoms.iter().map(field).collect()),
        mask: None,
    };
    let [w0, w1, w2, w3, w4, w5, w6, w7, w8, w9, w10] = wire;
    let groups = atoms
        .iter()
        .map(|atom| String::from(if atom.hetero { "HETATM" } else { "ATOM" }))
        .collect();
    Some(OwnedCategory {
        name: String::from("_atom_site"),
        row_count: atoms.len(),
        columns: vec![
            text_column("group_PDB", groups, 0)?,
            text("id", |a| &a.atom_id, w0)?,
            text("type_symbol", |a| &a.element, w1)?,
            text("label_atom_id", |a| &a.atom_name, w2)?,
            text("label_alt_id", |a| &a.alt_id, w3)?,
            text("label_comp_id", |a| &a.res_name, w4)?,
            text("label_asym_id", |a| &a.chain_id, w5)?,
            text("label_entity_id", |a| &a.label_entity_id, w6)?,
            OwnedColumn {
                name: String::from("label_seq_id"),
                data: DataColumn::I32(atoms.iter().map(|a| a.res_id.unwrap_or(0)).collect()),
                mask: Some(
                    atoms
                        .iter()
                        .map(|a| if a.res_id.is_some() { 0 } else { w10 % 2 + 1 })
                        .collect(),
                ),
            },
            text("pdbx_PDB_ins_code", |a| &a.ins_code, w7)?,
            number("Cartn_x", |a| a.coord[0]),
            number("Cartn_y", |a| a.coord[1]),
            number("Cartn_z", |a| a.coord[2]),
            number("occupancy", |a| a.occupancy),
            number("B_iso_or_equiv", |a| a.b_factor),
            number("pdbx_formal_charge", |a| a.charge),
            text("auth_seq_id", |a| &a.auth_seq_id, w8)?,
            text("auth_asym_id", |a| &a.auth_asym_id, w9)?,
        ],
    })
}

/// Whether `atom` is unresolved: all three coordinates NaN and occupancy 0.
fn unresolved(atom: &Atom) -> bool {
    atom.coord.iter().all(|x| x.is_nan()) && atom.occupancy == 0.0
}

/// Whether a B is one the reader takes: finite, or NaN on any atom.
fn b_usable(b: f64) -> bool {
    b.is_finite() || b.is_nan()
}

/// Whether the reader takes the numbers of `atom`: a coordinate, occupancy or B is a
/// finite number, except that a B may be NaN on any atom and an unresolved atom's
/// coordinates are NaN.
fn readable(atom: &Atom) -> bool {
    let usable = |x: f64| x.is_finite() || (x.is_nan() && unresolved(atom));
    atom.coord.iter().all(|&x| usable(x)) && atom.occupancy.is_finite() && b_usable(atom.b_factor)
}

/// `atom` as the reader returns it once each number it refuses is replaced by one it
/// takes: a coordinate or B by 0, an occupancy by 1. A charge that is not finite reads 0.
fn settled(atom: &Atom) -> Atom {
    let nan_ok = unresolved(atom);
    let keep = |x: f64, other: f64| {
        if x.is_finite() || (nan_ok && x.is_nan()) {
            x
        } else {
            other
        }
    };
    Atom {
        coord: atom.coord.map(|x| keep(x, 0.0)),
        occupancy: keep(atom.occupancy, 1.0),
        b_factor: if b_usable(atom.b_factor) {
            atom.b_factor
        } else {
            0.0
        },
        charge: if atom.charge.is_finite() {
            atom.charge
        } else {
            0.0
        },
        ..atom.clone()
    }
}

/// Asserts that `atom_array` and `atom_array_models` return `written` from the
/// `_atom_site` of `file`, `res_name` and `element` upper-cased as the reader does.
fn assert_atoms(file: &File<'_>, written: &Atoms) {
    let category = file
        .first_data_block()
        .and_then(|block| block.category_by_name("_atom_site"));
    assert!(category.is_ok(), "no _atom_site: {}", outcome(&category));
    let Ok(category) = category else {
        return;
    };
    let Some(expected) = written.upper_cased().array() else {
        return;
    };
    let atoms = atom_array(category);
    assert!(
        atoms
            .as_ref()
            .is_ok_and(|atoms| same_atoms(atoms, &expected)),
        "read {atoms:?}\nwrote {expected:?}"
    );
    let models = atom_array_models(category);
    assert!(
        models
            .as_ref()
            // The BinaryCIF writer writes no model column: model 1, assumed.
            .is_ok_and(|models| one_model(models, 1, true, &expected)),
        "models {models:?}\nwrote {expected:?}"
    );
}

fuzz_target!(|input: Input| {
    let Some(site) = atom_site(&input.atoms.0, input.wire) else {
        return;
    };
    let mut categories = vec![site];
    for category in &input.categories {
        // A second `_atom_site` is a file `category_by_name` refuses.
        if category.name.eq_ignore_ascii_case("_atom_site") {
            continue;
        }
        let rows = usize::from(category.rows);
        let Some(columns) = category.columns.iter().map(|c| c.owned(rows)).collect() else {
            return;
        };
        categories.push(OwnedCategory {
            name: category.name.clone(),
            row_count: rows,
            columns,
        });
    }
    let written = OwnedFile {
        version: input.version,
        encoder: input.encoder,
        data_blocks: vec![OwnedBlock {
            header: input.header,
            categories,
        }],
    };
    let Ok(bytes) = serialize(&written) else {
        return;
    };

    let file = File::from_bytes(&bytes);
    assert!(
        file.is_ok(),
        "the reader refuses the serializer's bytes: {}\nwrote {written:?}",
        outcome(&file)
    );
    let Ok(file) = file else {
        return;
    };
    let read = decode_to_owned(&file);
    assert!(
        read.as_ref().is_ok_and(|read| same_file(read, &written)),
        "read {read:?}\nwrote {written:?}"
    );
    assert_eq!(
        read.as_ref().map_err(Clone::clone).and_then(serialize),
        Ok(bytes.clone()),
        "serializing what was read gives other bytes"
    );

    // The reader takes every atom's numbers, or refuses the file.
    let usable = Atoms(input.atoms.0.iter().map(settled).collect());
    if input.atoms.0.iter().all(readable) {
        assert_atoms(&file, &usable);
        return;
    }
    let atoms = file
        .first_data_block()
        .and_then(|block| block.category_by_name("_atom_site"))
        .and_then(atom_array);
    assert!(
        matches!(atoms, Err(BinarycifError::InvalidValue { .. })),
        "a number the reader cannot use: {atoms:?}"
    );
    // The other columns are read back with those numbers replaced.
    let Some(site) = atom_site(&usable.0, input.wire) else {
        return;
    };
    let bytes = serialize(&OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![site],
        }],
    });
    assert!(bytes.is_ok(), "the serializer refuses: {bytes:?}");
    let Ok(bytes) = bytes else {
        return;
    };
    let file = File::from_bytes(&bytes);
    assert!(
        file.is_ok(),
        "the reader refuses the serializer's bytes: {}",
        outcome(&file)
    );
    if let Ok(file) = file {
        assert_atoms(&file, &usable);
    }
});
