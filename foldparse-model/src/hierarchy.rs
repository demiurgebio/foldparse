// SPDX-License-Identifier: BSD-3-Clause
//! CSR hierarchy: model → chain → residue → atom as `(start, len)` index ranges.
//!
//! The readers produce an empty (flat) hierarchy. [`AtomArray`] only accepts a
//! hierarchy whose populated levels pass [`Hierarchy::checked_partition`].
//!
//! [`AtomArray`]: crate::AtomArray

use crate::error::{ModelError, Result};
use alloc::vec::Vec;

/// A half-open index range `[start, start + len)` into a parent level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    /// First index.
    pub start: usize,
    /// Number of indices.
    pub len: usize,
}

impl Range {
    /// One-past-the-end index, or `None` on `usize` overflow — attacker-controlled
    /// `start + len` must never wrap.
    #[must_use]
    pub fn end(self) -> Option<usize> {
        self.start.checked_add(self.len)
    }
}

/// The `(start, len)` ranges of each hierarchy level: `models` index into
/// `chains`, `chains` into `residues`, `residues` into the atoms. Empty = flat.
///
/// `#[non_exhaustive]`: start from [`Hierarchy::default`] and set its fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Hierarchy {
    /// Ranges of chains per model.
    pub models: Vec<Range>,
    /// Ranges of residues per chain.
    pub chains: Vec<Range>,
    /// Ranges of atoms per residue.
    pub residues: Vec<Range>,
}

impl Hierarchy {
    /// Validate that `ranges` partition `[0, parent_len)` contiguously: each range
    /// starts where the previous ended (no gap, no overlap), none overflows or
    /// exceeds `parent_len`, and together they cover exactly `parent_len`. An
    /// empty `ranges` is valid iff `parent_len == 0`.
    ///
    /// # Errors
    /// [`ModelError::NonContiguousPartition`] (a gap or overlap),
    /// [`ModelError::RangeOutOfBounds`] (overflow or past the parent), or
    /// [`ModelError::IncompletePartition`] (under-coverage).
    pub fn checked_partition(ranges: &[Range], parent_len: usize) -> Result<()> {
        let mut cursor = 0usize;
        for r in ranges {
            if r.start != cursor {
                return Err(ModelError::NonContiguousPartition);
            }
            let end = r.end().ok_or(ModelError::RangeOutOfBounds {
                start: r.start,
                len: r.len,
                parent_len,
            })?;
            if end > parent_len {
                return Err(ModelError::RangeOutOfBounds {
                    start: r.start,
                    len: r.len,
                    parent_len,
                });
            }
            cursor = end;
        }
        if cursor != parent_len {
            return Err(ModelError::IncompletePartition {
                covered: cursor,
                parent_len,
            });
        }
        Ok(())
    }
}
