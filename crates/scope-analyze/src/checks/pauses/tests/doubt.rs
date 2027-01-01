// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The pauses in doubt by hand and the bound of the search for them; `grid.rs` and `search.rs` hold
//! them against the text on random captures.

use super::super::search::{REMEMBERED_BYTES, Remembered};
use super::super::{PlacementError, Seen, Tolerances};
use super::kit::{counted, doubt_of, equal_stamps, every_ms, limit, search_with, stamped};

/// 257 frames of [`every_ms`] 7781 ns apart, then `pauses` segments of 128 frames of one stamp,
/// 999 900 ns after the segment before, those that `is_certain` names 999 820: one entry of 1 ms
/// fewer is in reach of the step over the pause before it, so its size is 0 alone. Ls is 20 ns
/// below 1 ms.
pub(super) fn in_steps(pauses: i64, is_certain: impl Fn(i64) -> bool) -> (Vec<Seen>, Tolerances) {
    let mut segments = vec![(0..257).map(|i| 7781 * i).collect()];
    let mut at_ns = 7781 * 256;
    for j in 0..pauses {
        at_ns += if is_certain(j) { 999_820 } else { 999_900 };
        segments.push(vec![at_ns; 128]);
    }
    (stamped(&segments), limit(999_980, 249_990))
}

/// Verifies TOR-TXCAP-099 and 159: every pause has two sizes that fit, or all but one.
#[test]
fn a_pause_of_one_size_is_not_in_doubt() {
    for certain in [None, Some(0), Some(3), Some(7)] {
        let (frames, tolerances) = in_steps(8, |j| certain == Some(j));
        let want: Vec<usize> = (0..8)
            .filter(|&j| certain != i64::try_from(j).ok())
            .collect();
        for most_bytes in [REMEMBERED_BYTES, 0] {
            let (doubt, _) = doubt_of(&every_ms(), &frames, &tolerances, most_bytes);
            assert_eq!(doubt.pauses, want);
            let segments = want[0] + 1;
            let before = 257 + 128 * (segments - 1);
            assert_eq!(doubt.certain.places.len(), before);
        }
    }
}

/// The search for the pauses in doubt runs once more per pause at most, and none of these runs is
/// dearer than a search that finds no fit. Where each ends at a fit it looks at a region a place at
/// most: before segment j + 1 lie j pauses of the size 0 or 1, so the last frame has j + 1
/// positions. Where the last pause alone is certain its run goes through all sizes of the others.
#[test]
fn tor_txcap_012_a_pause_costs_one_search_at_most() {
    let schedule = every_ms();
    for (pauses, certain) in [
        (8, None),
        (8, Some(7)),
        (16, None),
        (16, Some(15)),
        (40, None),
        (40, Some(0)),
    ] {
        let (frames, tolerances) = in_steps(pauses, |j| certain == Some(j));
        let (doubt, all) = doubt_of(&schedule, &frames, &tolerances, REMEMBERED_BYTES);
        let count = u64::try_from(pauses).unwrap();
        let in_doubt = count - u64::from(certain.is_some());
        assert_eq!(u64::try_from(doubt.pauses.len()).unwrap(), in_doubt);
        let further = all.counts.searches - 1;
        assert!(further <= count, "{pauses} {certain:?}: {further}");
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        let found = search_with(&schedule, &frames, &tolerances, &mut remembered);
        assert_eq!(found, Err(PlacementError::NotUnique));
        let searched = all.counts.searched - remembered.counts.searched;
        let most = if certain == Some(pauses - 1) {
            let (found, none) = counted(&schedule, &equal_stamps(pauses), REMEMBERED_BYTES);
            assert_eq!(found, None);
            none.counts.searched
        } else {
            count * (count + 1) / 2
        };
        assert!(
            searched <= further * most,
            "{pauses} {certain:?}: {searched} in {further} of {most}"
        );
    }
}
