// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How many of the values with indexes in a stretch are below a bound, in a time that grows with
//! the logarithm of their number.
//!
//! The values stand by their rank among all of them. A level per bit of a rank, the highest first,
//! holds that bit of each value, and the next level has the values without the bit first, then
//! those with it, each in the order they had (a wavelet matrix). So a stretch of values stays one
//! stretch for each bit, and a level is asked twice for each question.

use std::ops::Range;

/// The number of values whose bits stand in one word.
const WORD: usize = 64;

/// Values that can be counted by stretch and bound; it holds about 21 bytes a value for 10^6 of
/// them, beside the values themselves.
#[derive(Debug, Clone)]
pub(super) struct Ranks {
    /// The values, the smallest first.
    sorted: Vec<i128>,
    /// A level per bit of the largest rank, the highest bit first.
    levels: Vec<Level>,
}

/// One bit of each rank, in the order the ranks have at this level.
#[derive(Debug, Clone)]
struct Level {
    /// The bit, alone.
    bit: u32,
    /// The bits by words of 64 ranks, then an empty word.
    words: Vec<Word>,
    /// The number of ranks without the bit: they stand before the others at the next level.
    zeros: usize,
}

/// The bits of 64 ranks.
#[derive(Debug, Clone, Copy)]
struct Word {
    /// The bits, the first rank in the lowest.
    bits: u64,
    /// The number of ranks with the bit in the words before.
    ones_before: u32,
}

impl Level {
    /// The level of `bit` for `ranks`, in their order here.
    fn new(bit: u32, ranks: &[u32]) -> Level {
        let mut ones = 0_u32;
        let mut words = Vec::with_capacity(ranks.len().div_ceil(WORD).saturating_add(1));
        for chunk in ranks.chunks(WORD).chain([&[][..]]) {
            let set = (0..).zip(chunk).filter(|&(_, rank)| rank & bit != 0);
            let bits = set.fold(0, |bits, (place, _)| bits | 1_u64.rotate_left(place));
            words.push(Word {
                bits,
                ones_before: ones,
            });
            // At most the number of ranks, which 32 bits hold: never saturates.
            ones = ones.saturating_add(bits.count_ones());
        }
        Level {
            bit,
            words,
            zeros: ranks.iter().filter(|&rank| rank & bit == 0).count(),
        }
    }

    /// How many of the ranks before `place` have the bit; `None` for a place behind the last one.
    fn ones_before(&self, place: usize) -> Option<usize> {
        let word = self.words.get(place / WORD)?;
        let inside = u32::try_from(place % WORD).ok()?;
        let before = u64::MAX.unbounded_shr(u64::BITS.saturating_sub(inside));
        let ones = (word.bits & before).count_ones();
        usize::try_from(word.ones_before.checked_add(ones)?).ok()
    }
}

impl Ranks {
    /// The ranks of `values`; `None` for more of them than 32 bits count.
    pub(super) fn new(values: &[i128]) -> Option<Ranks> {
        let count = u32::try_from(values.len()).ok()?;
        let mut pairs: Vec<(i128, u32)> = values.iter().copied().zip(0..count).collect();
        pairs.sort_unstable();
        // The rank of a value is the number of smaller ones, so equal values share theirs.
        let mut ranks = vec![0; values.len()];
        let (mut rank, mut last) = (0, None);
        for (smaller, &(value, index)) in (0..count).zip(&pairs) {
            if last != Some(value) {
                (rank, last) = (smaller, Some(value));
            }
            *ranks.get_mut(usize::try_from(index).ok()?)? = rank;
        }
        let sorted = pairs.into_iter().map(|(value, _)| value).collect();
        // The largest rank is that of the largest value, the last one given.
        let bits = u32::BITS.saturating_sub(rank.leading_zeros());
        let mut levels = Vec::new();
        for bit in (0..bits).rev().map(|place| 1_u32.rotate_left(place)) {
            levels.push(Level::new(bit, &ranks));
            let (ones, zeros): (Vec<u32>, Vec<u32>) =
                ranks.iter().partition(|&rank| rank & bit != 0);
            ranks = zeros;
            ranks.extend(ones);
        }
        Some(Ranks { sorted, levels })
    }

    /// How many of the values with an index in `stretch` are below `bound`; `None` for a stretch
    /// that ends before it begins or behind the last value.
    pub(super) fn count_below(&self, stretch: Range<usize>, bound: i128) -> Option<usize> {
        let Range { mut start, mut end } = stretch;
        if end > self.sorted.len() {
            return None;
        }
        let length = end.checked_sub(start)?;
        // A value is below the bound exactly when its rank is below the number of all such values.
        let all_below = self.sorted.partition_point(|&value| value < bound);
        if all_below == self.sorted.len() {
            return Some(length);
        }
        let limit = u32::try_from(all_below).ok()?;
        let mut count = 0_usize;
        for level in &self.levels {
            if start == end {
                break;
            }
            let (ones_start, ones_end) = (level.ones_before(start)?, level.ones_before(end)?);
            let (zeros_start, zeros_end) =
                (start.checked_sub(ones_start)?, end.checked_sub(ones_end)?);
            if limit & level.bit == 0 {
                (start, end) = (zeros_start, zeros_end);
            } else {
                // Same bits as the limit so far, and here none where the limit has one: below it.
                count = count.checked_add(zeros_end.checked_sub(zeros_start)?)?;
                start = level.zeros.checked_add(ones_start)?;
                end = level.zeros.checked_add(ones_end)?;
            }
        }
        Some(count)
    }
}
