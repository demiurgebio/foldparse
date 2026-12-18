// SPDX-License-Identifier: BSD-3-Clause
//! The mmCIF writer: an [`AtomArray`] back to mmCIF text — a single
//! `data_` block with the `_atom_site` loop. The round-trip is **semantic, not
//! byte**. Where `a`'s `res_name` and `element` are upper case, as the reader makes
//! them, `parse(to_mmcif(a))` yields an `AtomArray` equal to `a`, and the writer is
//! **byte-idempotent** (`to_mmcif(parse(to_mmcif(a))) == to_mmcif(a)`). Floats are
//! emitted as the shortest decimal that round-trips the `f64` (Rust's `Display`), so no
//! coordinate precision is lost. Values that would mis-lex — whitespace, empty, a bare `.`/`?`,
//! a reserved leading char/word — are CIF-quoted. A NaN B is written `nan` on any atom,
//! and an unresolved atom (all three coordinates NaN, occupancy 0) with `nan`
//! coordinates, as AtomWorks writes them. A value or block name the text cannot carry (a newline or
//! other control byte, non-ASCII, any other non-finite number) is an error, never
//! rewritten.

use crate::error::MmcifWriteError;
use crate::{AtomArray, MAX_CODE_LEN};
use alloc::string::String;
use core::fmt::Write;
use foldparse_model::RES_ID_NULL;

/// The `_atom_site` items emitted, in order — every column [`crate::atom_array`]
/// reads, so the model round-trips, then `pdbx_PDB_model_num`, which some readers
/// require. An [`AtomArray`] is one model and holds no model number, so every row
/// says model 1.
const TAGS: [&str; 19] = [
    "group_PDB",
    "id",
    "type_symbol",
    "label_atom_id",
    "label_alt_id",
    "label_comp_id",
    "label_asym_id",
    "label_entity_id",
    "label_seq_id",
    "pdbx_PDB_ins_code",
    "Cartn_x",
    "Cartn_y",
    "Cartn_z",
    "occupancy",
    "B_iso_or_equiv",
    "pdbx_formal_charge",
    "auth_seq_id",
    "auth_asym_id",
    "pdbx_PDB_model_num",
];

/// Serialize an [`AtomArray`] to mmCIF text: `data_<block>` plus the `_atom_site`
/// loop.
///
/// # Errors
/// [`MmcifWriteError::InvalidBlockName`] for an empty or unwritable `block`;
/// [`MmcifWriteError::UnwritableValue`] for a value the text cannot carry.
pub fn to_mmcif(arr: &AtomArray, block: &str) -> Result<String, MmcifWriteError> {
    let mut out = String::new();
    write_atom_site(&mut out, arr, block)?;
    Ok(out)
}

/// Stream the `data_` block + `_atom_site` loop into any [`Write`] sink. On an
/// error the sink may hold part of the block.
///
/// # Errors
/// The errors of [`to_mmcif`], and [`MmcifWriteError::Sink`] when the sink fails.
pub fn write_atom_site<W: Write>(
    out: &mut W,
    arr: &AtomArray,
    block: &str,
) -> Result<(), MmcifWriteError> {
    if block.is_empty()
        || block.len() > MAX_CODE_LEN
        || !block.bytes().all(|b| (0x21..=0x7e).contains(&b))
    {
        return Err(MmcifWriteError::InvalidBlockName);
    }
    writeln!(out, "data_{block}")?;
    out.write_str("#\nloop_\n")?;
    for tag in TAGS {
        writeln!(out, "_atom_site.{tag}")?;
    }

    for i in 0..arr.len() {
        write_row(out, arr, i)?;
    }
    out.write_str("#\n")?;
    Ok(())
}

/// Write row `i` of `arr` as one line of the `_atom_site` loop.
fn write_row<W: Write>(out: &mut W, arr: &AtomArray, i: usize) -> Result<(), MmcifWriteError> {
    let (res_id, present) = (arr.res_id(), arr.res_id_present());
    let group = if arr.hetero().get(i).copied().unwrap_or(false) {
        "HETATM"
    } else {
        "ATOM"
    };
    out.write_str(group)?;
    space_value(out, "id", i, arr.atom_id().get(i))?;
    space_value(out, "type_symbol", i, arr.element().get(i))?;
    space_value(out, "label_atom_id", i, arr.atom_name().get(i))?;
    space_value(out, "label_alt_id", i, arr.alt_id().get(i))?;
    space_value(out, "label_comp_id", i, arr.res_name().get(i))?;
    space_value(out, "label_asym_id", i, arr.chain_id().get(i))?;
    space_value(out, "label_entity_id", i, arr.label_entity_id().get(i))?;

    // label_seq_id: the integer if present, else the `.` inapplicable marker.
    out.write_char(' ')?;
    if present.get(i).copied().unwrap_or(false) {
        write!(out, "{}", res_id.get(i).copied().unwrap_or(RES_ID_NULL))?;
    } else {
        out.write_char('.')?;
    }

    space_value(out, "pdbx_PDB_ins_code", i, arr.ins_code().get(i))?;
    // A NaN is written `nan`, as AtomWorks writes it, in B on any atom and in the
    // coordinates of an unresolved atom (all three NaN, occupancy 0); no other may be.
    let nan = |column: &[f64]| column.get(i).is_some_and(|v| v.is_nan());
    let unresolved = nan(arr.coord_x())
        && nan(arr.coord_y())
        && nan(arr.coord_z())
        && arr.occupancy().get(i) == Some(&0.0);
    space_float(out, "Cartn_x", i, arr.coord_x(), unresolved)?;
    space_float(out, "Cartn_y", i, arr.coord_y(), unresolved)?;
    space_float(out, "Cartn_z", i, arr.coord_z(), unresolved)?;
    space_float(out, "occupancy", i, arr.occupancy(), false)?;
    space_float(out, "B_iso_or_equiv", i, arr.b_factor(), true)?;
    space_float(out, "pdbx_formal_charge", i, arr.charge(), false)?;
    space_value(out, "auth_seq_id", i, arr.auth_seq_id().get(i))?;
    space_value(out, "auth_asym_id", i, arr.auth_asym_id().get(i))?;
    // pdbx_PDB_model_num, then the end of the row.
    out.write_str(" 1\n")?;
    Ok(())
}

/// Write a leading space then row `row` of the float column `values` (`0.0` past its end):
/// a NaN as `nan` where `nan_ok`, and any other value that is not finite refused.
fn space_float<W: Write>(
    out: &mut W,
    column: &'static str,
    row: usize,
    values: &[f64],
    nan_ok: bool,
) -> Result<(), MmcifWriteError> {
    let v = values.get(row).copied().unwrap_or(0.0);
    if nan_ok && v.is_nan() {
        out.write_str(" nan")?;
        return Ok(());
    }
    if !v.is_finite() {
        return Err(MmcifWriteError::UnwritableValue { column, row });
    }
    write!(out, " {v}")?;
    Ok(())
}

/// Write a leading space then a CIF-quoted value.
fn space_value<W: Write>(
    out: &mut W,
    column: &'static str,
    row: usize,
    value: Option<&str>,
) -> Result<(), MmcifWriteError> {
    out.write_char(' ')?;
    let s = value.unwrap_or("");
    if s.is_empty() {
        return Ok(out.write_char('.')?);
    }
    let Some(q) = delimiter(s) else {
        return Err(MmcifWriteError::UnwritableValue { column, row });
    };
    write!(out, "{q}{s}{q}")?;
    Ok(())
}

/// The delimiter to write a non-empty value in: `""` for bare, else a quote mark;
/// `None` if no form of it lexes back to the same text. A delimiter closes a quoted
/// string where whitespace follows it, so it must not occur in the value before a
/// space or tab.
fn delimiter(s: &str) -> Option<&'static str> {
    if !s.bytes().all(|b| b == b'\t' || (0x20..=0x7e).contains(&b)) {
        return None;
    }
    if !needs_quote(s) {
        return Some("");
    }
    let order = if s.contains('\'') {
        ["\"", "'"]
    } else {
        ["'", "\""]
    };
    order.into_iter().find(|q| {
        !s.match_indices(q)
            .any(|(i, _)| matches!(s.as_bytes().get(i.saturating_add(1)), Some(b' ' | b'\t')))
    })
}

/// Would this value mis-lex if written bare? (whitespace, a bare `.`/`?` marker, a
/// reserved leading char, or a reserved word).
fn needs_quote(s: &str) -> bool {
    s == "."
        || s == "?"
        || s.bytes().any(|b| matches!(b, b' ' | b'\t'))
        || matches!(
            s.as_bytes().first(),
            Some(b'_' | b'#' | b'$' | b'[' | b']' | b';' | b'\'' | b'"')
        )
        || is_reserved_word(s)
}

/// A CIF reserved word in value position (`stop_`/`global_` and the block/frame/loop
/// keywords) — the lexer rejects these bare, so they must be quoted.
fn is_reserved_word(s: &str) -> bool {
    ["data_", "loop_", "save_", "stop_", "global_"]
        .iter()
        .any(|word| {
            s.len() >= word.len()
                && s.get(..word.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(word))
        })
}
