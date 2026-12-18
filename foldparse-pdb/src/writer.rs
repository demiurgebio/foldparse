// SPDX-License-Identifier: BSD-3-Clause
//! The legacy PDB writer (tested tier): an [`AtomArray`] back to fixed 80-column
//! `ATOM`/`HETATM` records — the inverse of [`crate::parse`], and the fourth serializer
//! alongside BinaryCIF and mmCIF.
//!
//! **Precision, stated honestly.** The PDB format's coordinate field is `%8.3f` (three
//! decimals) and occupancy / B-factor are `%6.2f`; PDB is therefore a **lossy** target.
//! **The bit-exact, fully-reproducible path is mmCIF / BinaryCIF (`f64`,
//! shortest-round-trip), never PDB.** Text is written as the reader reads it: no spaces
//! at a field's ends, the element in upper case. `to_pdb(parse(to_pdb(a))) == to_pdb(a)`
//! where every atom of `a` has an element; the reader infers one where a record has none.
//!
//! Columns (1-based, wwPDB v3.30) mirror [`crate::parse`]: record 1–6, serial 7–11
//! (hybrid-36), name 13–16 (element-justified), altLoc 17, resName 18–20, chainID 21–22,
//! resSeq 23–26 (hybrid-36), iCode 27, x/y/z 31–54, occupancy 55–60, B 61–66, element
//! 77–78, charge 79–80. Column 21 is an extension: v3.30 gives the chain ID column 22
//! alone, so a strict reader keeps the second character of a two-character chain ID. The
//! chain is `auth_asym_id`; resSeq is `auth_seq_id` when it
//! parses as an integer, else `res_id` where present, else 0. Column slicing + float formatting → **tested**, never proved.

use alloc::string::String;
use core::fmt::{self, Write};
use core::ops::{Bound, RangeBounds};

use foldparse_model::AtomArray;

use crate::hybrid_36;

/// An error writing PDB text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PdbWriteError {
    /// A number on atom `atom` (1-based) is not finite or does not fit its column.
    #[non_exhaustive]
    Value {
        /// The 1-based atom (row) number.
        atom: usize,
        /// Which field, e.g. `"x"` or `"occupancy"`.
        field: &'static str,
    },
    /// A text field on atom `atom` (1-based) holds a character its column cannot carry:
    /// a non-ASCII or control character, or a digit as the insertion code, which the
    /// reader takes for a residue number past its columns.
    #[non_exhaustive]
    Character {
        /// The 1-based atom (row) number.
        atom: usize,
        /// Which field, e.g. `"altLoc"`.
        field: &'static str,
    },
    /// A text field on atom `atom` (1-based) is wider than its column.
    #[non_exhaustive]
    TooWide {
        /// The 1-based atom (row) number.
        atom: usize,
        /// Which field, e.g. `"chainID"`.
        field: &'static str,
    },
    /// The sink refused a write.
    Sink(fmt::Error),
}

impl fmt::Display for PdbWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value { atom, field } => write!(
                f,
                "atom {atom}: `{field}` is not finite or does not fit its column"
            ),
            Self::Character { atom, field } => write!(
                f,
                "atom {atom}: `{field}` has a character its column cannot carry"
            ),
            Self::TooWide { atom, field } => {
                write!(f, "atom {atom}: `{field}` is wider than its column")
            }
            Self::Sink(e) => write!(f, "the sink refused a write: {e}"),
        }
    }
}

impl core::error::Error for PdbWriteError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Sink(e) => Some(e),
            Self::Value { .. } | Self::Character { .. } | Self::TooWide { .. } => None,
        }
    }
}

impl From<fmt::Error> for PdbWriteError {
    fn from(e: fmt::Error) -> Self {
        Self::Sink(e)
    }
}

/// Serialize an [`AtomArray`] to legacy PDB text: one `ATOM`/`HETATM` record per atom,
/// terminated by `END`. Lossy at the PDB fixed precision (see the module docs).
///
/// # Errors
/// [`PdbWriteError::Value`] for a coordinate, occupancy, B, serial or resSeq that is not
/// finite or does not fit its column, so an unresolved atom (NaN coordinates) and a NaN
/// B, which the format cannot mark, are refused, never written `0.00`;
/// [`PdbWriteError::Character`] for a non-ASCII or
/// control character in a text field, or a digit as the insertion code;
/// [`PdbWriteError::TooWide`] for a text field wider than its column.
pub fn to_pdb(arr: &AtomArray) -> Result<String, PdbWriteError> {
    let mut out = String::new();
    write_pdb(&mut out, arr)?;
    Ok(out)
}

/// Stream the `ATOM`/`HETATM` records + a final `END` into any [`fmt::Write`] sink. A
/// record is written whole or not at all; on an error the records before it have been
/// written.
///
/// # Errors
/// The errors of [`to_pdb`], and [`PdbWriteError::Sink`] if the sink fails.
pub fn write_pdb<W: Write>(out: &mut W, arr: &AtomArray) -> Result<(), PdbWriteError> {
    let mut line = String::with_capacity(81);
    for i in 0..arr.len() {
        line.clear();
        write_record(&mut line, arr, i)?;
        out.write_str(&line)?;
    }
    out.write_str("END\n")?;
    Ok(())
}

/// One `ATOM`/`HETATM` record for row `i`, newline included.
fn write_record(line: &mut String, arr: &AtomArray, i: usize) -> Result<(), PdbWriteError> {
    let atom = i.saturating_add(1);
    let hetero = arr.hetero().get(i).copied().unwrap_or(false);
    // Record name (cols 1–6). "ATOM  " is padded to the full 6-column field.
    line.push_str(if hetero { "HETATM" } else { "ATOM  " });

    // Serial 7–11 (hybrid-36) + the single space at col 12.
    write_hy36(line, serial_of(arr, i), 5, atom, "serial")?;
    line.push(' ');

    // Atom name 13–16 (element-justified), altLoc 17.
    let atom_name = text(arr.atom_name().get(i), 4, atom, "name")?;
    let element = text(arr.element().get(i), 2, atom, "element")?;
    write_atom_name(line, atom_name, element);
    let alt = text(arr.alt_id().get(i), 1, atom, "altLoc")?;
    write!(line, "{alt:>1}")?;

    // resName 18–20 (right-justified 3), chainID 21–22 (right-justified 2).
    let res_name = text(arr.res_name().get(i), 3, atom, "resName")?;
    write!(line, "{res_name:>3}")?;
    let chain = text(arr.auth_asym_id().get(i), 2, atom, "chainID")?;
    write!(line, "{chain:>2}")?;

    // resSeq 23–26 (hybrid-36), iCode 27, then the 3-space gap (cols 28–30).
    let res_seq = arr
        .auth_seq_id()
        .get(i)
        .and_then(|s| s.parse::<i32>().ok())
        .or_else(|| {
            arr.res_id_present()
                .get(i)
                .copied()
                .unwrap_or(false)
                .then(|| arr.res_id().get(i).copied())
                .flatten()
        })
        .unwrap_or(0);
    write_hy36(line, res_seq, 4, atom, "resSeq")?;
    let ins = text(arr.ins_code().get(i), 1, atom, "iCode")?;
    if ins.bytes().any(|b| b.is_ascii_digit()) {
        return Err(PdbWriteError::Character {
            atom,
            field: "iCode",
        });
    }
    write!(line, "{ins:>1}")?;
    line.push_str("   ");

    // Coordinates 31–54 (%8.3f each) — PDB's 3-decimal precision (lossy) — then
    // occupancy 55–60 and B 61–66 (%6.2f each).
    write_fixed(line, at(arr.coord_x(), i), 8, 3, atom, "x")?;
    write_fixed(line, at(arr.coord_y(), i), 8, 3, atom, "y")?;
    write_fixed(line, at(arr.coord_z(), i), 8, 3, atom, "z")?;
    write_fixed(line, at(arr.occupancy(), i), 6, 2, atom, "occupancy")?;
    write_fixed(line, at(arr.b_factor(), i), 6, 2, atom, "B")?;

    // Cols 67–76 blank (segID etc.), element 77–78 (right-justified 2, upper case, as the
    // reader reads it), charge 79–80.
    line.push_str("          ");
    for _ in element.len()..2 {
        line.push(' ');
    }
    line.extend(element.chars().map(|c| c.to_ascii_uppercase()));
    write_charge(line, at(arr.charge(), i))?;

    line.push('\n');
    Ok(())
}

/// The `f64` at `i`, or `0.0` past the end (unreachable — every column is length `n`).
fn at(values: &[f64], i: usize) -> f64 {
    values.get(i).copied().unwrap_or(0.0)
}

/// The text field `s` (empty when absent) without the spaces at its ends, which the
/// reader drops, if every character is printable ASCII, so its byte length is its
/// column count, and it fits in `width` columns.
fn text<'a>(
    s: Option<&'a str>,
    width: usize,
    atom: usize,
    field: &'static str,
) -> Result<&'a str, PdbWriteError> {
    let s = s.unwrap_or("");
    if !s.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        return Err(PdbWriteError::Character { atom, field });
    }
    let s = s.trim_ascii();
    if s.len() > width {
        Err(PdbWriteError::TooWide { atom, field })
    } else {
        Ok(s)
    }
}

/// The atom serial for row `i`: the stored `atom_id` parsed back to an integer, else a
/// 1-based fallback so a non-PDB-origin array still writes valid serials.
fn serial_of(arr: &AtomArray, i: usize) -> i32 {
    arr.atom_id()
        .get(i)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or_else(|| i32::try_from(i.saturating_add(1)).unwrap_or(i32::MAX))
}

/// Append `value` as `{width}.{prec}` fixed point, or fail if it is not finite or the
/// text is wider than `width`, which would shift every later column.
fn write_fixed(
    line: &mut String,
    value: f64,
    width: usize,
    prec: usize,
    atom: usize,
    field: &'static str,
) -> Result<(), PdbWriteError> {
    let start = line.len();
    if value.is_finite() {
        write!(line, "{value:width$.prec$}")?;
    }
    if line.len().saturating_sub(start) == width {
        Ok(())
    } else {
        Err(PdbWriteError::Value { atom, field })
    }
}

/// Append a hybrid-36 field of exactly `width` columns (right-justified), or fail if the
/// value does not fit.
fn write_hy36(
    line: &mut String,
    value: i32,
    width: usize,
    atom: usize,
    field: &'static str,
) -> Result<(), PdbWriteError> {
    let mut buf = [b' '; 5];
    if let Some(cols) = buf.get_mut(..width)
        && hybrid_36::encode_hybrid36(value, cols).is_ok()
        && let Ok(text) = core::str::from_utf8(cols)
    {
        line.push_str(text);
        return Ok(());
    }
    Err(PdbWriteError::Value { atom, field })
}

/// Append the 4-column atom-name field with wwPDB element justification: a name of 4
/// characters (or a two-character element, e.g. `FE`) starts in column 13; a normal
/// single-character-element name is indented one column (` CA `). Trimmed by the reader,
/// so this alignment is cosmetic to the round-trip but matches deposited files.
fn write_atom_name(line: &mut String, name: &str, element: &str) {
    let indent = usize::from(name.len() < 4 && element.len() < 2);
    for _ in 0..indent {
        line.push(' ');
    }
    line.push_str(name);
    let written = indent.saturating_add(name.len());
    for _ in written..4 {
        line.push(' ');
    }
}

/// Append the 2-column charge field: the magnitude digit followed by its sign (`"2+"`,
/// `"1-"`), or two spaces when the charge is zero or outside the representable single
/// digit. Formatting (`{:.0}`) rounds without float arithmetic, keeping the floor.
fn write_charge(line: &mut String, charge: f64) -> fmt::Result {
    let mag = charge.abs();
    // Blank unless the magnitude rounds to a single non-zero digit (PDB's field). A
    // half rounds to even, to 0, so it is blank too.
    if !(Bound::Excluded(0.5), Bound::Excluded(9.5)).contains(&mag) {
        return line.write_str("  ");
    }
    let sign = if charge < 0.0 { '-' } else { '+' };
    write!(line, "{mag:.0}{sign}")
}

#[cfg(test)]
mod tests {
    use super::{PdbWriteError, to_pdb};
    use crate::parse;
    use alloc::string::ToString;
    use alloc::vec;
    use foldparse_model::{AtomArray, AtomArrayBuilder, Hierarchy, StringColumn};

    /// A builder for `n` identical atoms with every column filled; tests overwrite the
    /// columns they care about.
    fn builder(n: usize) -> AtomArrayBuilder {
        let strs =
            |s: &'static str| StringColumn::from_str_iter(core::iter::repeat_n(s, n)).unwrap();
        AtomArrayBuilder {
            n,
            chain_id: strs("A"),
            res_id: vec![1; n],
            res_id_present: vec![true; n],
            res_name: strs("ALA"),
            atom_name: strs("N"),
            element: strs("N"),
            hetero: vec![false; n],
            coord_x: vec![1.0; n],
            coord_y: vec![2.0; n],
            coord_z: vec![3.0; n],
            b_factor: vec![10.0; n],
            occupancy: vec![1.0; n],
            charge: vec![0.0; n],
            label_entity_id: strs(""),
            auth_seq_id: strs("1"),
            atom_id: strs("1"),
            ins_code: strs(""),
            alt_id: strs(""),
            auth_asym_id: strs("A"),
            hierarchy: Hierarchy::default(),
        }
    }

    fn array(b: AtomArrayBuilder) -> AtomArray {
        b.build().unwrap()
    }

    #[test]
    fn res_seq_is_the_author_number() {
        // A polymer atom (label 1, auth 101) and two waters with no label_seq_id
        // (auth 301, 302), in author chain X.
        let mut b = builder(3);
        b.chain_id = StringColumn::from_str_iter(["B", "C", "C"]).unwrap();
        b.auth_asym_id = StringColumn::from_str_iter(["X", "X", "X"]).unwrap();
        b.res_id = vec![1, i32::MIN, i32::MIN];
        b.res_id_present = vec![true, false, false];
        b.auth_seq_id = StringColumn::from_str_iter(["101", "301", "302"]).unwrap();
        b.hetero = vec![false, true, true];
        let text = to_pdb(&array(b)).unwrap();
        let seqs: Vec<&str> = text.lines().take(3).map(|l| &l[22..26]).collect();
        assert_eq!(seqs, [" 101", " 301", " 302"]);
        assert!(text.lines().all(|l| l.len() < 22 || &l[20..22] != " B"));
        assert_eq!(&text.lines().next().unwrap()[20..22], " X");
    }

    #[test]
    fn res_seq_falls_back_to_the_label_number_then_zero() {
        let mut b = builder(3);
        b.res_id = vec![7, i32::MIN, 9];
        b.res_id_present = vec![true, false, true];
        b.auth_seq_id = StringColumn::from_str_iter(["", "", "x"]).unwrap();
        let text = to_pdb(&array(b)).unwrap();
        let seqs: Vec<&str> = text.lines().take(3).map(|l| &l[22..26]).collect();
        assert_eq!(seqs, ["   7", "   0", "   9"]);
    }

    // A small ATOM/HETATM sample: two-char element (FE), a HETATM ion, an insertion code,
    // and a formal charge — coordinates already at PDB's 3-decimal precision.
    const SAMPLE: &str = "\
ATOM      1  N   ALA A  10       1.000   2.000   3.000  1.00 10.00           N
ATOM      2  CA  ALA A  10       4.500   5.500   6.500  0.50 20.00           C
HETATM    3 FE   HEM A  11      -7.250   8.125  -9.000  1.00 30.00          FE2+
ATOM      4  N   GLY A  12A      0.000  -1.500   2.250  1.00  5.00           N
";

    #[test]
    fn round_trips_through_the_reader() {
        let original = parse(SAMPLE).unwrap();
        let text = to_pdb(&original).unwrap();
        let reparsed = parse(&text).unwrap();
        // Semantic round-trip: the modelled AtomArray is preserved (coords already at
        // PDB precision, so this is exact).
        assert_eq!(original, reparsed);
    }

    #[test]
    fn writer_is_byte_idempotent() {
        let text = to_pdb(&parse(SAMPLE).unwrap()).unwrap();
        let text2 = to_pdb(&parse(&text).unwrap()).unwrap();
        assert_eq!(text, text2);
    }

    #[test]
    fn record_columns_are_exact() {
        let text = to_pdb(&parse(SAMPLE).unwrap()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // First record: ATOM, serial 1, name " N  " (single-char element indented),
        // resName ALA, chain A (col 22), resSeq 10.
        let first = lines.first().copied().unwrap();
        assert!(
            first.starts_with("ATOM      1  N   ALA A  10 "),
            "{first:?}"
        );
        assert_eq!(&first[30..54], "   1.000   2.000   3.000"); // x/y/z
        assert_eq!(&first[54..66], "  1.00 10.00"); // occ + B
        assert_eq!(first.len(), 80);
        // HETATM record: two-char element FE starts col 13, charge "2+" at 79–80.
        let het = lines.get(2).copied().unwrap();
        assert!(het.starts_with("HETATM    3 FE  "), "{het:?}");
        assert_eq!(&het[76..80], "FE2+");
        // Insertion code 'A' at column 27 (index 26) of the GLY record.
        let gly = lines.get(3).copied().unwrap();
        assert_eq!(gly.as_bytes()[26], b'A');
        // Terminated by END.
        assert_eq!(lines.last().copied(), Some("END"));
    }

    #[test]
    fn a_four_character_atom_name_fills_columns_13_to_16() {
        // The format gives the atom name columns 13 to 16; a name that needs all
        // four starts in column 13 whatever its element, and resName follows in 18.
        let mut b = builder(1);
        b.atom_name = StringColumn::from_str_iter(["HD11"]).unwrap();
        b.element = StringColumn::from_str_iter(["H"]).unwrap();
        b.res_name = StringColumn::from_str_iter(["LEU"]).unwrap();
        let text = to_pdb(&array(b)).unwrap();
        let line = text.lines().next().unwrap();
        assert!(line.starts_with("ATOM      1 HD11 LEU A   1 "), "{line:?}");
        assert_eq!(line.len(), 80);
    }

    #[test]
    fn negative_charge_and_missing_fields() {
        // A minimal record with a negative charge round-trips the sign.
        let cif =
            "HETATM    1 CL   CL  A   1       0.000   0.000   0.000  1.00  0.00          CL1-\n";
        let text = to_pdb(&parse(cif).unwrap()).unwrap();
        let line = text.lines().next().unwrap();
        assert_eq!(&line[76..80], "CL1-");
        // And it survives the reader (charge sign preserved).
        let arr = parse(&text).unwrap();
        assert_eq!(arr.charge().first().copied(), Some(-1.0));
    }

    fn write_error(b: AtomArrayBuilder) -> PdbWriteError {
        to_pdb(&array(b)).unwrap_err()
    }

    #[test]
    fn a_number_that_does_not_fit_its_column_is_an_error() {
        let wide = |field| PdbWriteError::Value { atom: 1, field };
        let mut b = builder(1);
        b.occupancy = vec![1234.5];
        assert_eq!(write_error(b), wide("occupancy"));
        let mut b = builder(1);
        b.b_factor = vec![1234.56];
        assert_eq!(write_error(b), wide("B"));
        let mut b = builder(1);
        b.coord_x = vec![12_345_678.5];
        assert_eq!(write_error(b), wide("x"));
        let mut b = builder(1);
        b.coord_y = vec![-1000.123];
        assert_eq!(write_error(b), wide("y"));
        // Rounding widens 9999.9996 to 10000.000.
        let mut b = builder(1);
        b.coord_z = vec![9999.9996];
        assert_eq!(write_error(b), wide("z"));
        // Hybrid-36 holds no negative number wider than its column.
        let mut b = builder(1);
        b.atom_id = StringColumn::from_str_iter(["-99999"]).unwrap();
        assert_eq!(write_error(b), wide("serial"));
        let mut b = builder(1);
        b.auth_seq_id = StringColumn::from_str_iter(["-1000"]).unwrap();
        assert_eq!(write_error(b), wide("resSeq"));
        // The widest values that fit are written.
        let mut b = builder(1);
        b.coord_x = vec![-999.999];
        b.occupancy = vec![999.99];
        let text = to_pdb(&array(b)).unwrap();
        assert_eq!(text.lines().next().unwrap().len(), 80);
    }

    #[test]
    fn a_non_finite_number_is_an_error() {
        for (i, value) in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY]
            .into_iter()
            .enumerate()
        {
            let mut b = builder(2);
            b.coord_x = vec![1.0, 1.0];
            b.coord_x[1] = value;
            assert_eq!(
                write_error(b),
                PdbWriteError::Value {
                    atom: 2,
                    field: "x"
                },
                "{i}"
            );
        }
        let mut b = builder(1);
        b.occupancy = vec![f64::NAN];
        assert_eq!(
            write_error(b),
            PdbWriteError::Value {
                atom: 1,
                field: "occupancy"
            }
        );
        // A NaN B on a resolved atom, as the readers read one: refused, not `0.00`.
        let mut b = builder(2);
        b.b_factor = vec![10.0, f64::NAN];
        assert_eq!(
            write_error(b),
            PdbWriteError::Value {
                atom: 2,
                field: "B"
            }
        );
        // An unresolved atom too: the writer has no `nan` form.
        let mut b = builder(1);
        b.coord_x = vec![f64::NAN];
        b.coord_y = vec![f64::NAN];
        b.coord_z = vec![f64::NAN];
        b.occupancy = vec![0.0];
        assert_eq!(
            write_error(b),
            PdbWriteError::Value {
                atom: 1,
                field: "x"
            }
        );
    }

    #[test]
    fn a_non_ascii_or_control_character_is_an_error() {
        let bad = |field| PdbWriteError::Character { atom: 1, field };
        let mut b = builder(1);
        b.alt_id = StringColumn::from_str_iter(["\n"]).unwrap();
        assert_eq!(write_error(b), bad("altLoc"));
        let mut b = builder(1);
        b.atom_name = StringColumn::from_str_iter(["C\u{e9}"]).unwrap();
        assert_eq!(write_error(b), bad("name"));
        let mut b = builder(1);
        b.auth_asym_id = StringColumn::from_str_iter(["\u{e9}"]).unwrap();
        assert_eq!(write_error(b), bad("chainID"));
        let mut b = builder(1);
        b.res_name = StringColumn::from_str_iter(["A\tA"]).unwrap();
        assert_eq!(write_error(b), bad("resName"));
    }

    #[test]
    fn a_text_field_wider_than_its_column_is_an_error() {
        let wide = |field| PdbWriteError::TooWide { atom: 1, field };
        let one = |s: &str| StringColumn::from_str_iter([s]).unwrap();
        let mut b = builder(1);
        b.atom_name = one("CA123");
        assert_eq!(write_error(b), wide("name"));
        let mut b = builder(1);
        b.element = one("ABC");
        assert_eq!(write_error(b), wide("element"));
        let mut b = builder(1);
        b.alt_id = one("AB");
        assert_eq!(write_error(b), wide("altLoc"));
        let mut b = builder(1);
        b.res_name = one("ABCD");
        assert_eq!(write_error(b), wide("resName"));
        let mut b = builder(1);
        b.auth_asym_id = one("ABC");
        assert_eq!(write_error(b), wide("chainID"));
        let mut b = builder(1);
        b.ins_code = one("AB");
        assert_eq!(write_error(b), wide("iCode"));
        // Spaces at the ends do not count, and an inner one does.
        let mut b = builder(1);
        b.res_name = one(" AB CD ");
        assert_eq!(write_error(b), wide("resName"));
        // The widest values that fit are written whole.
        let mut b = builder(1);
        b.atom_name = one("HD21");
        b.element = one("FE");
        b.alt_id = one("B");
        b.res_name = one("HEM");
        b.auth_asym_id = one("AB");
        b.ins_code = one("C");
        let text = to_pdb(&array(b)).unwrap();
        let line = text.lines().next().unwrap();
        assert_eq!(&line[12..27], "HD21BHEMAB   1C", "{line:?}");
        assert_eq!(&line[76..78], "FE");
    }

    /// The text written from what the reader read of `to_pdb(a)`.
    fn second_text(b: AtomArrayBuilder) -> (String, String) {
        let first = to_pdb(&array(b)).unwrap();
        let second = to_pdb(&parse(&first).unwrap()).unwrap();
        (first, second)
    }

    #[test]
    fn a_digit_insertion_code_is_refused() {
        // The reader takes a digit in column 27 for a residue number past columns
        // 23 to 26 (the PDB-REDO wide form): it would read residue 11 with no code.
        for code in ["1", "0", " 9 "] {
            let mut b = builder(1);
            b.ins_code = StringColumn::from_str_iter([code]).unwrap();
            assert_eq!(
                write_error(b),
                PdbWriteError::Character {
                    atom: 1,
                    field: "iCode"
                },
                "{code:?}"
            );
        }
        let mut b = builder(1);
        b.ins_code = StringColumn::from_str_iter(["A"]).unwrap();
        let (first, second) = second_text(b);
        assert_eq!(&first[22..27], "   1A");
        assert_eq!(first, second);
    }

    #[test]
    fn a_charge_of_a_half_is_written_blank() {
        // `{:.0}` rounds a half to even, to 0: `0+` reads as no charge.
        for (charge, field) in [
            (0.5, "  "),
            (-0.5, "  "),
            (0.499, "  "),
            (0.501, "1+"),
            (1.5, "2+"),
            (-2.5, "2-"),
            (9.49, "9+"),
            (9.5, "  "),
        ] {
            let mut b = builder(1);
            b.charge = vec![charge];
            let (first, second) = second_text(b);
            assert_eq!(&first[78..80], field, "{charge}");
            assert_eq!(first, second, "{charge}");
        }
    }

    #[test]
    fn the_element_is_written_in_upper_case() {
        for (element, field) in [("c", " C"), ("fe", "FE"), ("Fe", "FE"), ("n", " N")] {
            let mut b = builder(1);
            b.element = StringColumn::from_str_iter([element]).unwrap();
            let (first, second) = second_text(b);
            assert_eq!(&first[76..78], field, "{element}");
            assert_eq!(first, second, "{element}");
        }
    }

    #[test]
    fn spaces_at_the_ends_of_a_text_field_are_not_written() {
        let one = |s: &str| StringColumn::from_str_iter([s]).unwrap();
        let mut tidy = builder(1);
        tidy.atom_name = one("CA");
        tidy.element = one("C");
        tidy.alt_id = one("B");
        tidy.ins_code = one("C");
        tidy.auth_asym_id = one("AB");
        let expected = to_pdb(&array(tidy)).unwrap();
        let mut b = builder(1);
        b.atom_name = one(" CA  ");
        b.element = one("C ");
        b.alt_id = one(" B");
        b.res_name = one(" ALA ");
        b.ins_code = one("C  ");
        b.auth_asym_id = one(" AB ");
        let (first, second) = second_text(b);
        assert_eq!(first, expected);
        assert_eq!(first, second);
        // A field of spaces only is blank.
        let mut b = builder(1);
        b.alt_id = one("   ");
        b.ins_code = one("  ");
        let (first, second) = second_text(b);
        assert_eq!(&first[16..17], " ");
        assert_eq!(&first[26..27], " ");
        assert_eq!(first, second);
    }

    #[test]
    fn an_atom_with_no_element_is_written_again_with_the_one_read() {
        // The condition the docs give: the reader infers an element from the atom
        // name where a record has none, so the second text carries it.
        let mut b = builder(1);
        b.atom_name = StringColumn::from_str_iter(["CA"]).unwrap();
        b.element = StringColumn::from_str_iter([""]).unwrap();
        let (first, second) = second_text(b);
        assert_eq!(&first[76..78], "  ");
        assert_eq!(&second[76..78], " C");
    }

    #[test]
    fn what_the_reader_returns_is_written_as_it_was_read() {
        // Records with each field the writer now writes another way: a lower-case
        // element, a digit in column 27 (the wide residue number), padding the reader
        // drops, and a charge field of `.5`, which reads as a half.
        let input = "\
ATOM      1  CA  ALA A   1       1.000   2.000   3.000  1.00  0.00           c
ATOM      2  CB  ALA A10000      4.000   5.000   6.000  1.00  0.00           C
ATOM      3  N   GLYB    2A      7.000   8.000   9.000  1.00  0.00           N
ATOM      4 FE   HEM A   3       0.000   0.000   0.000  1.00  0.00          fe.5
";
        let read = parse(input).unwrap();
        assert_eq!(
            read.element().iter().collect::<Vec<_>>(),
            ["C", "C", "N", "FE"]
        );
        assert_eq!(
            read.ins_code().iter().collect::<Vec<_>>(),
            ["", "", "A", ""]
        );
        assert_eq!(read.alt_id().iter().collect::<Vec<_>>(), ["", "", "", ""]);
        assert_eq!(read.auth_asym_id().get(2), Some("B"));
        assert_eq!(read.charge(), [0.0, 0.0, 0.0, 0.5]);
        let first = to_pdb(&read).unwrap();
        let reread = parse(&first).unwrap();
        assert_eq!(to_pdb(&reread).unwrap(), first);
        // Only the half changes on the way: it was written `0+`, and is now blank.
        assert_eq!(&first.lines().nth(3).unwrap()[76..80], "FE  ");
        assert_eq!(reread.charge(), [0.0; 4]);
    }

    #[test]
    fn a_write_error_displays_and_is_an_error() {
        fn assert_error<E: core::error::Error>() {}
        assert_error::<PdbWriteError>();
        let text = PdbWriteError::Value {
            atom: 3,
            field: "x",
        }
        .to_string();
        assert!(text.contains("atom 3") && text.contains('x'), "{text}");
        let text = PdbWriteError::Character {
            atom: 2,
            field: "iCode",
        }
        .to_string();
        assert_eq!(
            text,
            "atom 2: `iCode` has a character its column cannot carry"
        );
    }
}
