// SPDX-License-Identifier: BSD-3-Clause
//! The shared three-state presence model: [`Presence`] and [`CifValue`].
//!
//! BinaryCIF and mmCIF both map their `.`/`?` masks here — the
//! distinction is never collapsed. `0` = present, `1` = `.` (not applicable),
//! `2` = `?` (unknown).

use crate::error::{ModelError, Result};

/// Whether a row's value is present, not applicable (`.`), or unknown (`?`).
///
/// Exhaustive by choice, as is [`CifValue`]: CIF has exactly these three states,
/// so a caller may match every variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// A real value is present (mask code `0`).
    Present,
    /// `.` — not applicable / inapplicable (mask code `1`).
    NotSpecified,
    /// `?` — value is unknown / not given (mask code `2`).
    Unknown,
}

impl Presence {
    /// Map a raw mask code to a [`Presence`].
    ///
    /// # Errors
    /// [`ModelError::InvalidMaskCode`] for any code outside `{0, 1, 2}`.
    pub fn from_code(code: i64) -> Result<Self> {
        match code {
            0 => Ok(Self::Present),
            1 => Ok(Self::NotSpecified),
            2 => Ok(Self::Unknown),
            other => Err(ModelError::InvalidMaskCode(other)),
        }
    }

    /// The raw mask code for this presence — the inverse of [`Presence::from_code`]
    /// (`Present → 0`, `NotSpecified → 1`, `Unknown → 2`), for re-encoding a mask.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Present => 0,
            Self::NotSpecified => 1,
            Self::Unknown => 2,
        }
    }
}

/// One decoded CIF value: a present typed value, `.`, or `?`.
///
/// Not `Cell`: a structural biologist reads that as the unit cell (mmCIF's
/// `cell` category).
#[derive(Debug, Clone, PartialEq)]
pub enum CifValue<T> {
    /// A real value.
    Present(T),
    /// `.` — not applicable.
    NotSpecified,
    /// `?` — unknown.
    Unknown,
}

impl<T> CifValue<T> {
    /// `true` if a real value is present.
    #[must_use]
    pub fn is_present(&self) -> bool {
        matches!(self, Self::Present(_))
    }

    /// The value if present, else `None`.
    #[must_use]
    pub fn as_present(&self) -> Option<&T> {
        match self {
            Self::Present(v) => Some(v),
            Self::NotSpecified | Self::Unknown => None,
        }
    }

    /// Consume into the value if present, else `None`.
    #[must_use]
    pub fn present(self) -> Option<T> {
        match self {
            Self::Present(v) => Some(v),
            Self::NotSpecified | Self::Unknown => None,
        }
    }

    /// This value's [`Presence`] (dropping any value).
    #[must_use]
    pub fn presence(&self) -> Presence {
        match self {
            Self::Present(_) => Presence::Present,
            Self::NotSpecified => Presence::NotSpecified,
            Self::Unknown => Presence::Unknown,
        }
    }
}
