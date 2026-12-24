// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Checked reads of fixed-width integers from a byte slice.
//!
//! Each read returns `None` when the slice holds fewer bytes than the value needs at `at`.

/// The big-endian `u16` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// The big-endian `u32` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// The big-endian `u64` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// The little-endian `u16` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// The little-endian `u32` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// The little-endian `u64` at byte `at` of `b`, or `None` when `b` ends before it.
pub fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: [u8; 5] = [0x12, 0x34, 0x56, 0x78, 0x9A];

    #[test]
    fn reads_within_the_slice() {
        assert_eq!(be16(&B, 0), Some(0x1234));
        assert_eq!(be16(&B, 3), Some(0x789A));
        assert_eq!(be32(&B, 1), Some(0x3456_789A));
        assert_eq!(le16(&B, 0), Some(0x3412));
        assert_eq!(le32(&B, 1), Some(0x9A78_5634));
        let b = [0, 1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(be64(&b, 1), Some(0x0102_0304_0506_0708));
        assert_eq!(le64(&b, 1), Some(0x0807_0605_0403_0201));
    }

    #[test]
    fn reads_past_the_end_give_none() {
        assert_eq!(be16(&B, 4), None);
        assert_eq!(be16(&B, 5), None);
        assert_eq!(be32(&B, 2), None);
        assert_eq!(le16(&B, 4), None);
        assert_eq!(le32(&B, 2), None);
        assert_eq!(be64(&[0; 8], 1), None);
        assert_eq!(le64(&[0; 8], 1), None);
        assert_eq!(be32(&B, usize::MAX), None);
        assert_eq!(be16(&[], 0), None);
    }
}
