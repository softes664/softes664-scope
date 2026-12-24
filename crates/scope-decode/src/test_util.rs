// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the unit tests.

use crate::crc::crc32;

/// Writes the CRC-32 of the table bytes `b` (offset 12) again, over bytes 16 to
/// `min(total_size, length) - 1` (HLR-CFG-009), so an edit of them raises only its own diagnostic.
/// The offsets are written out, not the decoder's constants.
pub(crate) fn renew_crc(b: &mut [u8]) {
    let total = u32::from_be_bytes(b[8..12].try_into().unwrap()) as usize;
    let crc = crc32(&b[16..total.clamp(16, b.len())]);
    b[12..16].copy_from_slice(&crc.to_be_bytes());
}
