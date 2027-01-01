//! UID sets (`1,3:5,9`), kept as ranges so a hostile `1:4294967295` costs
//! one range, not four billion entries.

use std::fmt::Write as _;

use crate::codec::value::parse_nz_u32;
use crate::error::{ImapError, Result};

/// A set of UIDs as sorted, merged, inclusive ranges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UidSet {
    ranges: Vec<(u32, u32)>,
}

impl UidSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a set from individual UIDs (zero is ignored: it is never a
    /// valid UID).
    #[must_use]
    pub fn from_uids(uids: &[u32]) -> Self {
        let mut v: Vec<u32> = uids.iter().copied().filter(|&u| u != 0).collect();
        v.sort_unstable();
        v.dedup();
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for u in v {
            match ranges.last_mut() {
                Some((_, hi)) if hi.checked_add(1) == Some(u) => *hi = u,
                _ => ranges.push((u, u)),
            }
        }
        Self { ranges }
    }

    /// A single inclusive range.
    #[must_use]
    pub fn range(lo: u32, hi: u32) -> Self {
        let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        if hi == 0 {
            return Self::default();
        }
        Self {
            ranges: vec![(lo.max(1), hi)],
        }
    }

    /// Parses a server-sent `sequence-set` of UIDs. `*` is rejected (servers
    /// must send concrete UIDs), as are zero and more than `max_ranges`
    /// comma-separated items.
    pub(crate) fn parse(s: &[u8], max_ranges: usize) -> Result<Self> {
        let mut ranges = Vec::new();
        for item in s.split(|&b| b == b',') {
            if ranges.len() >= max_ranges {
                return Err(ImapError::Protocol("too many ranges in UID set"));
            }
            let mut parts = item.splitn(2, |&b| b == b':');
            let lo = parse_nz_u32(parts.next().unwrap_or(&[]))?;
            let hi = match parts.next() {
                Some(h) => parse_nz_u32(h)?,
                None => lo,
            };
            ranges.push(if lo <= hi { (lo, hi) } else { (hi, lo) });
        }
        Ok(Self::normalized(ranges))
    }

    fn normalized(mut ranges: Vec<(u32, u32)>) -> Self {
        ranges.sort_unstable();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
        for (lo, hi) in ranges {
            match out.last_mut() {
                Some((_, phi)) if lo <= phi.saturating_add(1) => *phi = (*phi).max(hi),
                _ => out.push((lo, hi)),
            }
        }
        Self { ranges: out }
    }

    /// Adds every UID of `other`, refusing to exceed `max_ranges` ranges.
    pub(crate) fn union(&mut self, other: &UidSet, max_ranges: usize) -> Result<()> {
        let mut all = std::mem::take(&mut self.ranges);
        all.extend_from_slice(&other.ranges);
        *self = Self::normalized(all);
        if self.ranges.len() > max_ranges {
            return Err(ImapError::Protocol("too many ranges in UID set"));
        }
        Ok(())
    }

    /// The UIDs strictly greater than `floor`.
    #[must_use]
    pub fn above(&self, floor: u32) -> Self {
        let ranges = self
            .ranges
            .iter()
            .filter(|&&(_, hi)| hi > floor)
            .map(|&(lo, hi)| (lo.max(floor.saturating_add(1)), hi))
            .collect();
        Self { ranges }
    }

    /// Splits into consecutive batches of at most `n` UIDs each (ascending).
    #[must_use]
    pub fn batches(&self, n: u32) -> Vec<UidSet> {
        let n = n.max(1);
        let mut out = Vec::new();
        let mut cur: Vec<(u32, u32)> = Vec::new();
        let mut cur_len: u32 = 0;
        for &(lo, hi) in &self.ranges {
            let mut start = lo;
            loop {
                let room = n - cur_len;
                let span_end = start.saturating_add(room - 1).min(hi);
                cur.push((start, span_end));
                cur_len += span_end - start + 1;
                if cur_len == n {
                    out.push(Self {
                        ranges: std::mem::take(&mut cur),
                    });
                    cur_len = 0;
                }
                if span_end == hi {
                    break;
                }
                start = span_end + 1;
            }
        }
        if !cur.is_empty() {
            out.push(Self { ranges: cur });
        }
        out
    }

    /// The UIDs of `self` not present in `sorted` (ascending UIDs). Runs in
    /// O(ranges + sorted.len()), never per UID of a range.
    #[must_use]
    pub fn minus_sorted(&self, sorted: &[u32]) -> Self {
        let mut out = Vec::new();
        let mut i = 0;
        for &(lo, hi) in &self.ranges {
            let mut start = lo;
            while let Some(&u) = sorted.get(i) {
                if u < start {
                    i += 1;
                    continue;
                }
                if u > hi {
                    break;
                }
                if u > start {
                    out.push((start, u - 1));
                }
                i += 1;
                if u == hi {
                    start = 0; // range exhausted
                    break;
                }
                start = u + 1;
            }
            if start != 0 && start <= hi {
                out.push((start, hi));
            }
        }
        Self { ranges: out }
    }

    /// The inclusive ranges, sorted and merged.
    #[must_use]
    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.ranges
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Whether `uid` is in the set.
    #[must_use]
    pub fn contains(&self, uid: u32) -> bool {
        self.ranges
            .binary_search_by(|&(lo, hi)| {
                if hi < uid {
                    std::cmp::Ordering::Less
                } else if lo > uid {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }

    /// Number of UIDs (saturating).
    #[must_use]
    pub fn len(&self) -> u64 {
        self.ranges
            .iter()
            .map(|&(lo, hi)| u64::from(hi - lo) + 1)
            .sum()
    }

    /// Splits into command-ready strings of at most `max_ranges` ranges each,
    /// so no command line grows without bound.
    pub(crate) fn to_command_chunks(&self, max_ranges: usize) -> Vec<String> {
        self.ranges
            .chunks(max_ranges.max(1))
            .map(|chunk| {
                let mut s = String::new();
                for (i, &(lo, hi)) in chunk.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    if lo == hi {
                        let _ = write!(s, "{lo}");
                    } else {
                        let _ = write!(s, "{lo}:{hi}");
                    }
                }
                s
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn parse_normalizes_and_merges() {
        let s = UidSet::parse(b"9,1:3,4,7:5", 100).unwrap();
        assert_eq!(s.ranges(), &[(1, 7), (9, 9)]);
        assert!(s.contains(6) && !s.contains(8));
        assert_eq!(s.len(), 8);
    }

    #[test]
    fn hostile_sets() {
        let all = UidSet::parse(b"1:4294967295", 100).unwrap();
        assert_eq!(all.len(), u64::from(u32::MAX));
        assert!(UidSet::parse(b"0:5", 100).is_err());
        assert!(UidSet::parse(b"1:*", 100).is_err());
        assert!(UidSet::parse(b"1:4294967296", 100).is_err());
        assert!(UidSet::parse(b"", 100).is_err());
        assert!(UidSet::parse(b"1,2,3,4", 3).is_err());
    }

    #[test]
    fn union_above_batches() {
        let mut a = UidSet::from_uids(&[1, 2, 10]);
        a.union(&UidSet::range(3, 5), 10).unwrap();
        assert_eq!(a.ranges(), &[(1, 5), (10, 10)]);
        assert!(a.union(&UidSet::from_uids(&[20, 30, 40]), 3).is_err());
        let s = UidSet::from_uids(&[1, 2, 3, 7, 8, 9, 10]);
        assert_eq!(s.above(2).ranges(), &[(3, 3), (7, 10)]);
        assert_eq!(s.above(10).ranges(), &[] as &[(u32, u32)]);
        let b = s.batches(3);
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].ranges(), &[(1, 3)]);
        assert_eq!(b[1].ranges(), &[(7, 9)]);
        assert_eq!(b[2].ranges(), &[(10, 10)]);
        let huge = UidSet::range(u32::MAX - 4, u32::MAX).batches(2);
        assert_eq!(huge.len(), 3);
        assert_eq!(huge[2].ranges(), &[(u32::MAX, u32::MAX)]);
    }

    #[test]
    fn minus_sorted_works_on_ranges() {
        let s = UidSet::parse(b"1:10,20:25,4294967290:4294967295", 10).unwrap();
        let d = s.minus_sorted(&[1, 5, 10, 11, 22, 4_294_967_295]);
        assert_eq!(
            d.ranges(),
            &[
                (2, 4),
                (6, 9),
                (20, 21),
                (23, 25),
                (4_294_967_290, 4_294_967_294)
            ]
        );
        assert!(UidSet::range(3, 3).minus_sorted(&[3]).is_empty());
        assert_eq!(
            UidSet::range(1, u32::MAX).minus_sorted(&[]).len(),
            u64::from(u32::MAX)
        );
    }

    #[test]
    fn from_uids_and_chunks() {
        let s = UidSet::from_uids(&[5, 1, 2, 3, 0, 9, 10, u32::MAX]);
        assert_eq!(s.ranges(), &[(1, 3), (5, 5), (9, 10), (u32::MAX, u32::MAX)]);
        assert_eq!(
            s.to_command_chunks(2),
            vec!["1:3,5".to_owned(), "9:10,4294967295".to_owned()]
        );
    }
}
