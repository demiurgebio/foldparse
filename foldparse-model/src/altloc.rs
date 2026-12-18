// SPDX-License-Identifier: BSD-3-Clause
//! [`Altloc`]: which alternate locations of a structure a read keeps, and the rule
//! that chooses them ([`AtomArray::altloc_rows`]).
//!
//! **The rule.** A row's altloc id is its `alt_id`. The empty string is no id: the
//! readers read `.`, `?`, an absent `label_alt_id` and a blank PDB altLoc field as
//! empty. Any other string is an id, compared byte for byte, so case is kept and a
//! digit is an id like a letter. A *site* is the rows that share `chain_id`,
//! `res_id`, `auth_seq_id` and `ins_code`, wherever they are in the array. The
//! residue name is not part of a site, so two residue types at one sequence position
//! (microheterogeneity) are one site, and `auth_seq_id` tells apart the non-polymer
//! rows of one chain, which share the absent `res_id`. A row with no id is always
//! kept. In each site that has ids, one id is chosen and its rows kept:
//!
//! - [`Altloc::First`]: the id of the site's first row that has one.
//! - [`Altloc::Occupancy`]: the id whose rows reach the highest occupancy, an id's
//!   occupancy in a site being the largest of its rows' there; a tie goes to the id
//!   met first, and a NaN occupancy counts lowest.
//!
//! So a site keeps one conformer whole, and an atom that conformer lacks is not
//! taken from another.

use crate::array::AtomArray;
use crate::error::Result;
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Which alternate locations a read keeps. The module docs give the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Altloc {
    /// Every row, each alternate location included: nothing is chosen.
    #[default]
    All,
    /// In each site, the first altloc id met, and every row with no id.
    First,
    /// In each site, the altloc id of highest occupancy, and every row with no id.
    Occupancy,
}

impl Altloc {
    /// The policy a name gives: `"all"`, `"first"` or `"occupancy"`, as the Python
    /// readers spell it. `None` for any other name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "all" => Some(Self::All),
            "first" => Some(Self::First),
            "occupancy" => Some(Self::Occupancy),
            _ => None,
        }
    }
}

/// A site: `chain_id`, `res_id`, `auth_seq_id`, `ins_code`.
type Site<'a> = (&'a str, i32, &'a str, &'a str);

/// An occupancy as it ranks: NaN lowest, so every comparison is between numbers.
fn rank(occupancy: f64) -> f64 {
    if occupancy.is_nan() {
        f64::NEG_INFINITY
    } else {
        occupancy
    }
}

impl AtomArray {
    /// The rows `altloc` keeps, in row order (the module docs give the rule).
    /// [`Altloc::All`] keeps every row.
    #[must_use]
    pub fn altloc_rows(&self, altloc: Altloc) -> Vec<usize> {
        if altloc == Altloc::All {
            return (0..self.len()).collect();
        }
        let rows = || {
            self.chain_id()
                .iter()
                .zip(self.res_id())
                .zip(self.auth_seq_id().iter())
                .zip(self.ins_code().iter())
                .map(|(((chain, &res), auth), ins)| (chain, res, auth, ins))
                .zip(self.alt_id().iter().zip(self.occupancy()))
                .enumerate()
        };
        // Each id of each site, with the row it is first met at and its highest occupancy.
        let mut ids: BTreeMap<(Site<'_>, &str), (usize, f64)> = BTreeMap::new();
        for (row, (site, (id, &occupancy))) in rows() {
            if !id.is_empty() {
                ids.entry((site, id))
                    .and_modify(|(_, best)| *best = best.max(rank(occupancy)))
                    .or_insert((row, rank(occupancy)));
            }
        }
        // The id each site keeps: the first met, or the one of highest occupancy and the
        // first met of those.
        let mut chosen: BTreeMap<Site<'_>, (&str, usize, f64)> = BTreeMap::new();
        for ((site, id), (first, occupancy)) in ids {
            let better = |&(_, kept_first, kept): &(&str, usize, f64)| match altloc {
                Altloc::Occupancy => match occupancy.partial_cmp(&kept) {
                    Some(Ordering::Greater) => true,
                    Some(Ordering::Equal) => first < kept_first,
                    _ => false,
                },
                Altloc::All | Altloc::First => first < kept_first,
            };
            match chosen.entry(site) {
                Entry::Vacant(slot) => {
                    slot.insert((id, first, occupancy));
                }
                Entry::Occupied(mut slot) => {
                    if better(slot.get()) {
                        slot.insert((id, first, occupancy));
                    }
                }
            }
        }
        rows()
            .filter(|(_, (site, (id, _)))| {
                id.is_empty() || chosen.get(site).is_some_and(|(pick, ..)| pick == id)
            })
            .map(|(row, _)| row)
            .collect()
    }

    /// The array of the rows `altloc` keeps ([`altloc_rows`](Self::altloc_rows)).
    ///
    /// # Errors
    /// As [`select_rows`](Self::select_rows).
    pub fn select_altloc(&self, altloc: Altloc) -> Result<Self> {
        if altloc == Altloc::All {
            return Ok(self.clone());
        }
        self.select_rows(&self.altloc_rows(altloc))
    }
}
