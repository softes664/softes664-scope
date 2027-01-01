// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! SHA-256 (FIPS 180-4) of an input file, which binds a result file to what was judged.

use std::fmt;

/// The bytes of a block.
const BLOCK: usize = 64;
/// The bytes of the length of the message, at the end of the last block.
const LENGTH: usize = 8;

/// The initial hash value (FIPS 180-4, 5.3.3).
const START: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The constants of the 64 rounds (FIPS 180-4, 4.2.2).
const ROUNDS: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// The digest of a message, shown as 64 lower-case hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest([u32; 8]);

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|word| write!(f, "{word:08x}"))
    }
}

/// The digest of `message`.
///
/// Implements: TOR-TXCAP-137
#[must_use]
pub fn digest(message: &[u8]) -> Digest {
    let (blocks, rest) = message.as_chunks::<BLOCK>();
    let mut state = blocks.iter().fold(START, compress);
    // The end of the message, a bit 1, zeros, and the length in bits, which ends a block.
    let mut end = rest.to_vec();
    end.push(0x80);
    while end.len().wrapping_rem(BLOCK) != BLOCK.wrapping_sub(LENGTH) {
        end.push(0);
    }
    // A message in memory has below 2^61 bytes.
    let bits = u64::try_from(message.len()).unwrap_or(u64::MAX);
    end.extend(bits.wrapping_mul(8).to_be_bytes());
    state = end.as_chunks::<BLOCK>().0.iter().fold(state, compress);
    Digest(state)
}

/// The hash value after `block` (FIPS 180-4, 6.2.2).
fn compress(state: [u32; 8], block: &[u8; BLOCK]) -> [u32; 8] {
    let mut schedule = [0; 16];
    for (word, bytes) in schedule.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    let mut now = state;
    for (group, constants) in ROUNDS.as_chunks::<16>().0.iter().enumerate() {
        if group > 0 {
            schedule = expanded(schedule);
        }
        for (constant, word) in constants.iter().zip(schedule) {
            now = round(now, constant.wrapping_add(word));
        }
    }
    let mut out = state;
    for (word, new) in out.iter_mut().zip(now) {
        *word = word.wrapping_add(new);
    }
    out
}

/// The working variables after a round whose constant and message word have the sum `added`.
fn round([a, b, c, d, e, f, g, h]: [u32; 8], added: u32) -> [u32; 8] {
    let sum_e = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
    let choice = (e & f) ^ (!e & g);
    let first = (h.wrapping_add(sum_e).wrapping_add(choice)).wrapping_add(added);
    let sum_a = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
    let majority = (a & b) ^ (a & c) ^ (b & c);
    let second = sum_a.wrapping_add(majority);
    let (new_a, new_e) = (first.wrapping_add(second), d.wrapping_add(first));
    [new_a, a, b, c, new_e, e, f, g]
}

/// The 16 words of the message schedule after the 16 of `schedule`.
fn expanded(schedule: [u32; 16]) -> [u32; 16] {
    let next = |back_16: u32, back_15: u32, back_7: u32, back_2: u32| {
        let small_0 = back_15.rotate_right(7) ^ back_15.rotate_right(18) ^ (back_15 >> 3);
        let small_1 = back_2.rotate_right(17) ^ back_2.rotate_right(19) ^ (back_2 >> 10);
        (back_16.wrapping_add(small_0).wrapping_add(back_7)).wrapping_add(small_1)
    };
    let [
        w0,
        w1,
        w2,
        w3,
        w4,
        w5,
        w6,
        w7,
        w8,
        w9,
        w10,
        w11,
        w12,
        w13,
        w14,
        w15,
    ] = schedule;
    let n0 = next(w0, w1, w9, w14);
    let n1 = next(w1, w2, w10, w15);
    let n2 = next(w2, w3, w11, n0);
    let n3 = next(w3, w4, w12, n1);
    let n4 = next(w4, w5, w13, n2);
    let n5 = next(w5, w6, w14, n3);
    let n6 = next(w6, w7, w15, n4);
    let n7 = next(w7, w8, n0, n5);
    let n8 = next(w8, w9, n1, n6);
    let n9 = next(w9, w10, n2, n7);
    let n10 = next(w10, w11, n3, n8);
    let n11 = next(w11, w12, n4, n9);
    let n12 = next(w12, w13, n5, n10);
    let n13 = next(w13, w14, n6, n11);
    let n14 = next(w14, w15, n7, n12);
    let n15 = next(w15, n0, n8, n13);
    [
        n0, n1, n2, n3, n4, n5, n6, n7, n8, n9, n10, n11, n12, n13, n14, n15,
    ]
}

#[cfg(test)]
mod tests;
