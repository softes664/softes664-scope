// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers shared by the unit tests of the crate.

/// One millisecond, ns.
pub(crate) const MS: i64 = 1_000_000;
/// One microsecond, ns.
pub(crate) const US: i64 = 1_000;
/// The allowed jitter of `tx_100`, ns.
pub(crate) const J: i64 = 196_960;

/// SN of frame `n` of a VL after the start of its End System: 0, then 1 to 255 and 1 again.
pub(crate) fn sn(n: impl TryInto<u64>) -> u8 {
    let n: u64 = n.try_into().ok().expect("a frame number from 0 on");
    u8::try_from(if n == 0 { 0 } else { (n - 1) % 255 + 1 }).unwrap()
}

/// A small generator of pseudo-random numbers (xorshift): one seed gives the same numbers in every
/// run, so a test that uses it holds for the runs of its seed, not for every possible one.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    /// A number in `lo..hi`.
    pub(crate) fn within(&mut self, lo: i64, hi: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + i64::try_from(self.0 % hi.abs_diff(lo)).unwrap()
    }
}

/// Whether frames with up to 150 us of jitter that come `by` ns later can be in time whole BAGs of
/// `bag` ns after their slots, so that they read as sent after slots left out.
pub(crate) fn near_whole_bags(by: i64, bag: i64) -> bool {
    let off = (by + bag / 2).rem_euclid(bag) - bag / 2;
    by > bag / 2 && off.abs() <= J + 150 * US
}
