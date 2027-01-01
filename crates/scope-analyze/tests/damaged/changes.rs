// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The seeded random numbers of the damage and the change of a whole file.

/// splitmix64, arithmetic modulo 2^64.
pub struct SplitMix64(pub u64);

impl SplitMix64 {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `next()` modulo `n`, `n` at least 1.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// [`Self::below`] for a size or an offset.
    pub fn below_len(&mut self, n: usize) -> usize {
        usize::try_from(self.below(u64::try_from(n).unwrap())).unwrap()
    }

    /// [`Self::below`]`(256)` as a byte.
    pub fn byte(&mut self) -> u8 {
        u8::try_from(self.below(256)).unwrap()
    }
}

/// The table or the capture changed as seed `seed` gives, the kind of change `seed` mod 3: a byte
/// replaced, the file cut, 1 to 64 bytes inserted.
pub fn damage_file(base: &[u8], seed: u64) -> Vec<u8> {
    let mut r = SplitMix64(seed);
    let mut out = base.to_vec();
    let n = base.len();
    match seed % 3 {
        0 => {
            let o = r.below_len(n);
            out[o] = r.byte();
        }
        1 => out.truncate(r.below_len(n)),
        _ => {
            let k = 1 + r.below_len(64);
            let o = r.below_len(n + 1);
            let bytes: Vec<u8> = (0..k).map(|_| r.byte()).collect();
            out.splice(o..o, bytes);
        }
    }
    out
}
