// SPDX-License-Identifier: BSD-3-Clause
//! hybrid-36 — the PDB fixed-column integer codec (Grosse-Kunstleve 2007,
//! `cci.lbl.gov/hybrid_36`), written from the format's published definition.
//!
//! A PDB `ATOM`/`HETATM` record reserves a fixed width for the atom serial (5 cols)
//! and residue sequence number (4 cols). Decimal alone caps at 99999 / 9999;
//! hybrid-36 extends each width past that with two disjoint base-36 ranges —
//! upper-case letters first, then lower-case — so files stay byte-compatible until
//! the decimal range is actually exhausted. For width `w`:
//! `[1-10^(w-1), 10^w)` is right-justified decimal, then `A…`/… is upper base-36,
//! then `a…`/… is lower base-36. Width-5 serial max 87,440,031; width-4 resSeq
//! max 2,436,111.
//!
//! **Proved tier.** Pure integer/slice math — no heap, no UTF-8 — so this is the one
//! `foldparse-pdb` component that reaches Kani (bounded no-panic + round-trip). Every arithmetic op is checked; the field is
//! addressed with `.get`, never indexed.

/// Base-36 digit sets. Index `0..=35` → the character; the arrays are the inverse of
/// [`digit_value`].
const DIGITS_UPPER: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS_LOWER: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// An error from a hybrid-36 encode or decode. Never panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Hybrid36Error {
    /// The field width was `0`, or so wide that its `10^w`/`36^(w-1)` constants
    /// overflow the codec's `i64` intermediate range.
    BadWidth,
    /// The value is outside the width's representable hybrid-36 range.
    OutOfRange,
    /// The field bytes are not a valid hybrid-36 literal.
    InvalidLiteral,
}

impl core::fmt::Display for Hybrid36Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadWidth => f.write_str("hybrid-36 field width is zero or too wide"),
            Self::OutOfRange => f.write_str("value is outside the hybrid-36 range for its width"),
            Self::InvalidLiteral => f.write_str("field is not a valid hybrid-36 literal"),
        }
    }
}

impl core::error::Error for Hybrid36Error {}

/// `base^exp` as `i64`, or `None` on overflow / an out-of-range exponent.
fn pow(base: i64, exp: usize) -> Option<i64> {
    base.checked_pow(u32::try_from(exp).ok()?)
}

/// The width-`w` constants shared by encode and decode: `10^w`, `10^(w-1)`,
/// `36^(w-1)`. Errors ([`Hybrid36Error::BadWidth`]) on `w == 0` or overflow.
fn constants(w: usize) -> Result<(i64, i64, i64), Hybrid36Error> {
    let w1 = w.checked_sub(1).ok_or(Hybrid36Error::BadWidth)?;
    let p10w = pow(10, w).ok_or(Hybrid36Error::BadWidth)?;
    let p10w1 = pow(10, w1).ok_or(Hybrid36Error::BadWidth)?;
    let p36w1 = pow(36, w1).ok_or(Hybrid36Error::BadWidth)?;
    Ok((p10w, p10w1, p36w1))
}

/// Encode `value` as a hybrid-36 field, one byte per column, into `out`; the field
/// width is `out.len()` (PDB uses 4 for the residue sequence number, 5 for the atom
/// serial). On success `out` is fully written.
///
/// # Errors
/// [`Hybrid36Error::BadWidth`] for an empty/over-wide field; [`Hybrid36Error::OutOfRange`]
/// if `value` does not fit the width's hybrid-36 range.
pub fn encode_hybrid36(value: i32, out: &mut [u8]) -> Result<(), Hybrid36Error> {
    let w = out.len();
    let (p10w, p10w1, p36w1) = constants(w)?;
    let span = p36w1.checked_mul(26).ok_or(Hybrid36Error::BadWidth)?;
    let bias = p36w1.checked_mul(10).ok_or(Hybrid36Error::BadWidth)?;
    let lo = 1_i64.checked_sub(p10w1).ok_or(Hybrid36Error::BadWidth)?;

    let i = i64::from(value);
    if i >= lo {
        if i < p10w {
            return write_decimal(out, i);
        }
        // Upper-case base-36 range.
        let mut j = i.checked_sub(p10w).ok_or(Hybrid36Error::OutOfRange)?;
        if j < span {
            j = j.checked_add(bias).ok_or(Hybrid36Error::OutOfRange)?;
            return fill_base36(out, DIGITS_UPPER, j);
        }
        // Lower-case base-36 range.
        j = j.checked_sub(span).ok_or(Hybrid36Error::OutOfRange)?;
        if j < span {
            j = j.checked_add(bias).ok_or(Hybrid36Error::OutOfRange)?;
            return fill_base36(out, DIGITS_LOWER, j);
        }
    }
    Err(Hybrid36Error::OutOfRange)
}

/// Right-justify `value` (which fits `w` columns including any sign) into `out`,
/// space-padded on the left.
fn write_decimal(out: &mut [u8], value: i64) -> Result<(), Hybrid36Error> {
    for byte in out.iter_mut() {
        *byte = b' ';
    }
    let mut v = value.unsigned_abs();
    let mut pos = out.len();
    loop {
        pos = pos.checked_sub(1).ok_or(Hybrid36Error::OutOfRange)?;
        let rem = v.checked_rem(10).ok_or(Hybrid36Error::OutOfRange)?;
        let digit = u8::try_from(rem).map_err(|_out_of_range| Hybrid36Error::OutOfRange)?;
        *out.get_mut(pos).ok_or(Hybrid36Error::OutOfRange)? =
            b'0'.checked_add(digit).ok_or(Hybrid36Error::OutOfRange)?;
        v = v.checked_div(10).ok_or(Hybrid36Error::OutOfRange)?;
        if v == 0 {
            break;
        }
    }
    if value < 0 {
        pos = pos.checked_sub(1).ok_or(Hybrid36Error::OutOfRange)?;
        *out.get_mut(pos).ok_or(Hybrid36Error::OutOfRange)? = b'-';
    }
    Ok(())
}

/// Fill `out` (exactly `w` columns) with `value` in base-36 using `digits`; `value`
/// is in `[10·36^(w-1), 36^w)`, so the leading column is always a letter.
fn fill_base36(out: &mut [u8], digits: &[u8; 36], value: i64) -> Result<(), Hybrid36Error> {
    let mut v = value;
    let mut pos = out.len();
    while pos > 0 {
        pos = pos.checked_sub(1).ok_or(Hybrid36Error::OutOfRange)?;
        let d = usize::try_from(v.checked_rem(36).ok_or(Hybrid36Error::OutOfRange)?)
            .map_err(|_out_of_range| Hybrid36Error::OutOfRange)?;
        *out.get_mut(pos).ok_or(Hybrid36Error::OutOfRange)? =
            *digits.get(d).ok_or(Hybrid36Error::OutOfRange)?;
        v = v.checked_div(36).ok_or(Hybrid36Error::OutOfRange)?;
    }
    if v != 0 {
        return Err(Hybrid36Error::OutOfRange);
    }
    Ok(())
}

/// Decode a hybrid-36 `field` (one byte per column) to its integer value; the width
/// is `field.len()`.
///
/// # Errors
/// [`Hybrid36Error::BadWidth`] for an empty/over-wide field; [`Hybrid36Error::InvalidLiteral`]
/// for bytes that are not a hybrid-36 literal; [`Hybrid36Error::OutOfRange`] if the
/// decoded value overflows `i32`.
pub fn decode_hybrid36(field: &[u8]) -> Result<i32, Hybrid36Error> {
    let (p10w, _p10w1, p36w1) = constants(field.len())?;
    let first = *field.first().ok_or(Hybrid36Error::BadWidth)?;

    if first == b'-' || first == b' ' || first.is_ascii_digit() {
        return decode_decimal(field);
    }
    if first.is_ascii_uppercase() {
        // value = decode_base36(field) - 10·36^(w-1) + 10^w
        let v = decode_pure(field, DIGITS_UPPER).ok_or(Hybrid36Error::InvalidLiteral)?;
        let bias = p36w1.checked_mul(10).ok_or(Hybrid36Error::OutOfRange)?;
        let value = v
            .checked_sub(bias)
            .and_then(|x| x.checked_add(p10w))
            .ok_or(Hybrid36Error::OutOfRange)?;
        return i32::try_from(value).map_err(|_out_of_range| Hybrid36Error::OutOfRange);
    }
    if first.is_ascii_lowercase() {
        // value = decode_base36(field) + 16·36^(w-1) + 10^w
        let v = decode_pure(field, DIGITS_LOWER).ok_or(Hybrid36Error::InvalidLiteral)?;
        let bias = p36w1.checked_mul(16).ok_or(Hybrid36Error::OutOfRange)?;
        let value = v
            .checked_add(bias)
            .and_then(|x| x.checked_add(p10w))
            .ok_or(Hybrid36Error::OutOfRange)?;
        return i32::try_from(value).map_err(|_out_of_range| Hybrid36Error::OutOfRange);
    }
    Err(Hybrid36Error::InvalidLiteral)
}

/// Parse a right-justified decimal field: leading spaces, an optional `-`, then
/// digits. An all-spaces field is `0`.
fn decode_decimal(field: &[u8]) -> Result<i32, Hybrid36Error> {
    let mut idx = 0;
    while field.get(idx) == Some(&b' ') {
        idx = idx.checked_add(1).ok_or(Hybrid36Error::OutOfRange)?;
    }
    if idx == field.len() {
        return Ok(0); // all spaces
    }
    let negative = field.get(idx) == Some(&b'-');
    if negative {
        idx = idx.checked_add(1).ok_or(Hybrid36Error::OutOfRange)?;
    }
    let mut value: i64 = 0;
    let mut any_digit = false;
    while let Some(&b) = field.get(idx) {
        if !b.is_ascii_digit() {
            return Err(Hybrid36Error::InvalidLiteral);
        }
        let d = i64::from(b).wrapping_sub(i64::from(b'0'));
        value = value
            .checked_mul(10)
            .and_then(|x| x.checked_add(d))
            .ok_or(Hybrid36Error::OutOfRange)?;
        any_digit = true;
        idx = idx.checked_add(1).ok_or(Hybrid36Error::OutOfRange)?;
    }
    if !any_digit {
        return Err(Hybrid36Error::InvalidLiteral); // e.g. a lone "-"
    }
    let signed = if negative {
        value.checked_neg().ok_or(Hybrid36Error::OutOfRange)?
    } else {
        value
    };
    i32::try_from(signed).map_err(|_out_of_range| Hybrid36Error::OutOfRange)
}

/// Interpret every byte of `field` as a base-36 digit in `digits`; `None` if any
/// byte is not in the set (mixed case, punctuation) or the total overflows.
fn decode_pure(field: &[u8], digits: &[u8; 36]) -> Option<i64> {
    let mut result: i64 = 0;
    for &b in field {
        let v = digit_value(b, digits)?;
        result = result.checked_mul(36)?.checked_add(i64::from(v))?;
    }
    Some(result)
}

/// The `0..=35` value of byte `b` in `digits`, or `None` if absent.
fn digit_value(b: u8, digits: &[u8; 36]) -> Option<u8> {
    digits
        .iter()
        .position(|&d| d == b)
        .and_then(|p| u8::try_from(p).ok())
}
