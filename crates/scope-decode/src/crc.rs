// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The CRC-32 of IEEE 802.3, the Ethernet frame check sequence, which the configuration table's
//! CRC field also uses.

/// The reflected generator polynomial of IEEE 802.3, `0x04C11DB7` with its bits reversed.
const POLY: u32 = 0xEDB8_8320;

/// The byte-wise lookup table of [`POLY`].
const TABLE: [u32; 256] = table();

#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "evaluated only at compile time, where an overflow or a bad index fails the build"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the index is below 256, so it fits in a u32 (`u32::from` is no const fn for usize)"
)]
const fn table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { (c >> 1) ^ POLY } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

/// The CRC-32 of IEEE 802.3 over `b`: reflected input and output, initial value and final XOR
/// `0xFFFF_FFFF`. The value of the ASCII bytes `123456789` is `0xCBF4_3926`.
pub fn crc32(b: &[u8]) -> u32 {
    !b.iter().fold(u32::MAX, |crc, &byte| {
        let [low, ..] = crc.to_le_bytes();
        let i = low ^ byte;
        #[expect(
            clippy::indexing_slicing,
            reason = "a u8 index is always below the table's 256 entries"
        )]
        let entry = TABLE[usize::from(i)];
        entry ^ (crc >> 8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_value_of_ieee_802_3() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn empty_input_is_zero() {
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn known_values() {
        // Values of the same CRC from other implementations (zlib's `crc32`).
        assert_eq!(crc32(b"a"), 0xE8B7_BE43);
        assert_eq!(crc32(&[0u8; 32]), 0x190A_55AD);
    }
}
