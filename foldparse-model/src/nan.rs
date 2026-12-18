// SPDX-License-Identifier: BSD-3-Clause
//! The one rule for a NaN in an atom's numbers, which every reader applies.

/// The field of one atom that holds a NaN it may not hold, as an index into
/// `[x, y, z, occupancy]`, or `None` when every NaN it holds is allowed.
///
/// A NaN occupancy is never allowed. A NaN coordinate is allowed only on an unresolved
/// atom, AtomWorks' mark: all three coordinates NaN and an occupancy of exactly 0. B
/// takes no part: a NaN B is allowed on any atom, so it is not an argument. Where both
/// break the rule, occupancy is named before a coordinate.
///
/// ```
/// use foldparse_model::misplaced_nan;
///
/// let nan = f64::NAN;
/// assert_eq!(misplaced_nan([1.0, 2.0, 3.0], 1.0), None);
/// assert_eq!(misplaced_nan([nan, nan, nan], 0.0), None); // unresolved
/// assert_eq!(misplaced_nan([nan, nan, nan], 1.0), Some(0));
/// assert_eq!(misplaced_nan([1.0, nan, 3.0], 0.0), Some(1));
/// assert_eq!(misplaced_nan([nan, nan, nan], nan), Some(3));
/// ```
#[must_use]
pub fn misplaced_nan(coord: [f64; 3], occupancy: f64) -> Option<usize> {
    const OCCUPANCY: usize = 3;
    if occupancy.is_nan() {
        return Some(OCCUPANCY);
    }
    let unresolved = occupancy == 0.0 && coord.iter().all(|v| v.is_nan());
    if unresolved {
        return None;
    }
    coord.iter().position(|v| v.is_nan())
}

#[cfg(test)]
mod tests {
    use super::misplaced_nan;

    #[test]
    fn every_pattern_of_nan_coordinates_against_each_kind_of_occupancy() {
        let nan = f64::NAN;
        for mask in 0..8_u8 {
            let coord = [0, 1, 2].map(|axis| if mask >> axis & 1 == 1 { nan } else { 1.5 });
            let first = (0..3).find(|&axis| mask >> axis & 1 == 1);
            for occ in [0.0, -0.0, 1.0, 0.5, -1.0, f64::MIN_POSITIVE, nan] {
                let want = if occ.is_nan() {
                    Some(3)
                } else if mask == 0b111 && occ == 0.0 {
                    None
                } else {
                    first
                };
                assert_eq!(misplaced_nan(coord, occ), want, "{coord:?} {occ}");
            }
        }
    }
}
