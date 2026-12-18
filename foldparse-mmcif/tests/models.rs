// SPDX-License-Identifier: BSD-3-Clause
//! One two-model ensemble written as legacy PDB, mmCIF and BinaryCIF splits into the
//! same models through `foldparse_pdb::parse_models` and the two `atom_array_models`,
//! and every single-structure read refuses it.
#![allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::large_stack_frames,
    reason = "the fixture and comparison helpers outside #[test] functions index and unwrap, and \
              the tests hold arrays of each format on the host stack; a bad fixture fails the test"
)]

use core::num::NonZeroUsize;
use foldparse_binarycif::{
    DataColumn, File, OwnedBlock, OwnedCategory, OwnedColumn, OwnedFile, serialize,
};
use foldparse_mmcif::{AtomArray, Model, ModelSelector, Value};

/// Two models of the same two atoms: an `ATOM` and a `HETATM`, x moved in model 2.
const PDB: &str = "\
MODEL        1
ATOM      1  N   ALA A   1       1.250   2.500  -3.125  0.50  5.00           N
HETATM    2  O   HOH B   2       4.000   5.000   6.000  1.00  7.25           O
ENDMDL
MODEL        2
ATOM      1  N   ALA A   1      11.250   2.500  -3.125  0.50  5.00           N
HETATM    2  O   HOH B   2      14.000   5.000   6.000  1.00  7.25           O
ENDMDL
END
";

/// The same atoms as mmCIF; `.` and `?` where PDB has no value.
const MMCIF: &str = "\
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
_atom_site.pdbx_PDB_ins_code
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.occupancy
_atom_site.B_iso_or_equiv
_atom_site.auth_seq_id
_atom_site.auth_asym_id
_atom_site.pdbx_PDB_model_num
ATOM 1 N N . ALA A . 1 ? 1.250 2.500 -3.125 0.50 5.00 1 A 1
HETATM 2 O O . HOH B . 2 ? 4.000 5.000 6.000 1.00 7.25 2 B 1
ATOM 1 N N . ALA A . 1 ? 11.250 2.500 -3.125 0.50 5.00 1 A 2
HETATM 2 O O . HOH B . 2 ? 14.000 5.000 6.000 1.00 7.25 2 B 2
";

/// An mmCIF `_atom_site` as BinaryCIF: every column a string column, `.` and `?` as
/// mask codes 1 and 2.
fn bcif(text: &str) -> Vec<u8> {
    let doc = foldparse_mmcif::parse(text).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    let columns = cat
        .columns()
        .iter()
        .map(|column| {
            let (values, mask): (Vec<String>, Vec<u8>) = column
                .values()
                .iter()
                .map(|value| match value {
                    Value::Bare(s) | Value::Quoted(s) | Value::Text(s) => (s.to_string(), 0),
                    Value::Inapplicable => (String::new(), 1),
                    Value::Unknown => (String::new(), 2),
                })
                .unzip();
            OwnedColumn {
                name: column.item().to_string(),
                data: DataColumn::Strings(values.try_into().unwrap()),
                mask: Some(mask),
            }
        })
        .collect();
    serialize(&OwnedFile {
        version: None,
        encoder: None,
        data_blocks: vec![OwnedBlock {
            header: None,
            categories: vec![OwnedCategory {
                name: "_atom_site".to_string(),
                row_count: cat.row_count(),
                columns,
            }],
        }],
    })
    .unwrap()
}

/// Every column of every atom, one line per atom.
fn table(atoms: &AtomArray) -> Vec<String> {
    (0..atoms.len())
        .map(|i| {
            let strings = [
                atoms.chain_id(),
                atoms.res_name(),
                atoms.atom_name(),
                atoms.element(),
                atoms.label_entity_id(),
                atoms.auth_seq_id(),
                atoms.atom_id(),
                atoms.ins_code(),
                atoms.alt_id(),
                atoms.auth_asym_id(),
            ]
            .map(|column| column.get(i).unwrap());
            let floats = [
                atoms.coord_x(),
                atoms.coord_y(),
                atoms.coord_z(),
                atoms.b_factor(),
                atoms.occupancy(),
                atoms.charge(),
            ]
            .map(|column| column[i]);
            format!(
                "{strings:?} {floats:?} {} {} {}",
                atoms.res_id()[i],
                atoms.res_id_present()[i],
                atoms.hetero()[i]
            )
        })
        .collect()
}

fn tables(models: &[Model]) -> Vec<(i32, Vec<String>)> {
    models.iter().map(|m| (m.number, table(&m.atoms))).collect()
}

/// Every column distinct from every other, and two models: rows 0 and 1, then row 2.
const MMCIF_DISTINCT: &str = "\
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
_atom_site.pdbx_PDB_ins_code
_atom_site.Cartn_x
_atom_site.Cartn_y
_atom_site.Cartn_z
_atom_site.occupancy
_atom_site.B_iso_or_equiv
_atom_site.pdbx_formal_charge
_atom_site.auth_seq_id
_atom_site.auth_asym_id
_atom_site.pdbx_PDB_model_num
ATOM 11 C CA A ALA B 3 5 X 1.5 2.5 3.5 0.25 9.5 1 21 C 1
ATOM 13 N NZ C GLY F 7 8 Z 7.5 8.5 9.5 0.5 7.25 2 23 G 1
HETATM 12 O OW B HOH D 4 . Y 4.5 5.5 6.5 0.75 8.5 -1 22 E 2
";

/// Each model's table, and the flat array's, read as mmCIF.
fn mmcif_split(text: &str) -> (Vec<(i32, Vec<String>)>, Vec<String>) {
    let doc = foldparse_mmcif::parse(text).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    (
        tables(&foldparse_mmcif::atom_array_models(cat).unwrap()),
        table(&foldparse_mmcif::atom_array_rows(cat).unwrap()),
    )
}

/// Each model's table, and the flat array's, read as BinaryCIF.
fn bcif_split(text: &str) -> (Vec<(i32, Vec<String>)>, Vec<String>) {
    let bytes = bcif(text);
    let file = File::from_bytes(&bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    (
        tables(&foldparse_binarycif::atom_array_models(atoms).unwrap()),
        table(&foldparse_binarycif::atom_array_rows(atoms).unwrap()),
    )
}

#[test]
fn one_ensemble_splits_alike_in_every_format() {
    let pdb = tables(&foldparse_pdb::parse_models(PDB).unwrap());
    assert_eq!(pdb.len(), 2);
    assert_eq!(pdb[1].0, 2);
    assert_eq!(pdb[1].1.len(), 2);
    assert!(pdb[1].1[1].contains("[14.0, 5.0, 6.0, 7.25, 1.0, 0.0] 2 true true"));
    assert_eq!(mmcif_split(MMCIF).0, pdb);
    assert_eq!(bcif_split(MMCIF).0, pdb);
}

#[test]
fn each_model_holds_its_rows_of_every_column() {
    for (models, flat) in [mmcif_split(MMCIF_DISTINCT), bcif_split(MMCIF_DISTINCT)] {
        let row = |i: usize| flat[i].clone();
        assert_eq!(models, [(1, vec![row(0), row(1)]), (2, vec![row(2)])]);
        assert!(flat[2].starts_with(
            r#"["D", "HOH", "OW", "O", "4", "22", "12", "Y", "B", "E"] [4.5, 5.5, 6.5, 8.5, 0.75, -1.0] -2147483648 false true"#
        ));
    }
}

#[test]
fn every_single_structure_read_refuses_the_ensemble() {
    let pdb_refused = foldparse_pdb::parse(PDB).err();
    assert!(
        matches!(
            pdb_refused,
            Some(foldparse_pdb::PdbError::MultipleModels { models: 2, .. })
        ),
        "{pdb_refused:?}"
    );
    let doc = foldparse_mmcif::parse(MMCIF).unwrap();
    let cat = doc
        .first_data_block()
        .unwrap()
        .category_by_name("atom_site")
        .unwrap();
    let mmcif_refused = foldparse_mmcif::atom_array(cat).err();
    assert!(
        matches!(
            mmcif_refused,
            Some(foldparse_mmcif::MmcifError::MultipleModels { models: 2, .. })
        ),
        "{mmcif_refused:?}"
    );
    let bytes = bcif(MMCIF);
    let file = File::from_bytes(&bytes).unwrap();
    let atoms = file
        .first_data_block()
        .unwrap()
        .category_by_name("_atom_site")
        .unwrap();
    let flat_refused = foldparse_binarycif::atom_array(atoms).err();
    let model_refused = foldparse_binarycif::atom_array_model(atoms, ModelSelector::Only).err();
    for refused in [flat_refused, model_refused] {
        assert!(
            matches!(
                refused,
                Some(foldparse_binarycif::BinarycifError::MultipleModels { models: 2, .. })
            ),
            "{refused:?}"
        );
    }
    // The model readers agree on each model by position.
    let pdb = foldparse_pdb::parse_models(PDB).unwrap();
    let nz = |k: usize| NonZeroUsize::new(k).unwrap();
    for (selector, want) in [
        (ModelSelector::Nth(nz(1)), &pdb[0]),
        (ModelSelector::Nth(nz(2)), &pdb[1]),
        (ModelSelector::NthFromLast(nz(1)), &pdb[1]),
        (ModelSelector::NthFromLast(nz(2)), &pdb[0]),
        (ModelSelector::Number(1), &pdb[0]),
        (ModelSelector::Number(2), &pdb[1]),
    ] {
        let model = foldparse_binarycif::atom_array_model(atoms, selector).unwrap();
        assert_eq!(
            tables(&[model]),
            tables(core::slice::from_ref(want)),
            "{selector:?}"
        );
    }
}
