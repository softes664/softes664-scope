// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! SHA-256 (FIPS 180-4) of a message in memory, for the identity of the configuration file in the
//! capture (TOR-CAPAG-013).
//!
//! Input: the bytes. Output: the digest, and its text of hex digits. The names of the standard are
//! kept: `K`, `H0`, the functions Ch, Maj, Σ0, Σ1, σ0, σ1 and the variables a to h. Every sum is
//! modulo 2^32, as the standard has it.

// RS-10: the single-letter names are those of the standard, against which this file is reviewed.
use std::fmt::Write as _;

/// The digest of a message.
pub type Digest = [u8; 32];

/// The bytes of a message block: 512 bits (5.2.1).
const BLOCK_BYTES: usize = 64;
/// Where the length of the message stands in the last block: its last 64 bits (5.1.1).
const LENGTH_AT_BYTES: usize = 56;

/// The constants of the 64 rounds (4.2.2).
const K: [u32; 64] = [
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

/// The hash value before the first block (5.3.3).
const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The SHA-256 of `message`.
///
/// Implements: TOR-CAPAG-013
#[must_use]
pub fn digest(message: &[u8]) -> Digest {
    let (blocks, rest) = message.as_chunks::<BLOCK_BYTES>();
    // The padding (5.1.1): a bit 1, zeros, the length of the message in bits. No message in memory
    // comes near 2^61 bytes, so the product does not saturate.
    let bits = u64::try_from(message.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(8);
    let mut last = rest.to_vec();
    last.push(0x80);
    while last.len() % BLOCK_BYTES != LENGTH_AT_BYTES {
        last.push(0);
    }
    last.extend(bits.to_be_bytes());
    let (last, _) = last.as_chunks::<BLOCK_BYTES>();

    let hash = blocks.iter().chain(last).fold(H0, next_hash);
    let mut digest = [0; 32];
    for (bytes, word) in digest
        .iter_mut()
        .zip(hash.iter().flat_map(|word| word.to_be_bytes()))
    {
        *bytes = word;
    }
    digest
}

/// The hash value after `block` (6.2.2).
///
/// Implements: TOR-CAPAG-013
fn next_hash(hash: [u32; 8], block: &[u8; BLOCK_BYTES]) -> [u32; 8] {
    // The message schedule, 16 words of it at a time: the first is that of the round.
    let mut words = [0_u32; 16];
    let (bytes, _) = block.as_chunks::<4>();
    for (word, bytes) in words.iter_mut().zip(bytes) {
        *word = u32::from_be_bytes(*bytes);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = hash;
    for k in K {
        let sum_1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(sum_1)
            .wrapping_add(ch)
            .wrapping_add(k)
            .wrapping_add(words[0]);
        let sum_0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = sum_0.wrapping_add(maj);
        (h, g, f, e) = (g, f, e, d.wrapping_add(t1));
        (d, c, b, a) = (c, b, a, t1.wrapping_add(t2));

        let sigma_0 = words[1].rotate_right(7) ^ words[1].rotate_right(18) ^ (words[1] >> 3);
        let sigma_1 = words[14].rotate_right(17) ^ words[14].rotate_right(19) ^ (words[14] >> 10);
        // The word 16 rounds later takes the place of the one used, then the next one is first.
        words[0] = words[0]
            .wrapping_add(sigma_0)
            .wrapping_add(words[9])
            .wrapping_add(sigma_1);
        words.rotate_left(1);
    }
    let mut next = hash;
    for (word, own) in next.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(own);
    }
    next
}

/// `digest` as 64 lower case hex digits.
///
/// Implements: TOR-CAPAG-013
#[must_use]
pub fn hex(digest: &Digest) -> String {
    digest.iter().fold(String::new(), |mut text, byte| {
        // Writing into a `String` cannot fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests;
