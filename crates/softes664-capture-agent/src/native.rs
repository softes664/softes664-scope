// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Fields of the structures the kernel answers with, at their offsets, in the byte order of the
//! host. A field that does not lie whole within the bytes is `None`, so that an answer cut short is
//! an error of its reader (TOR-CAPAG-003, 021).

/// The `N` bytes at `at`.
fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

/// The 16-bit number at `at`.
pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes_at(bytes, at).map(u16::from_ne_bytes)
}

/// The 32-bit number at `at`.
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes_at(bytes, at).map(u32::from_ne_bytes)
}

/// The 32-bit number with a sign at `at`.
pub(crate) fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    bytes_at(bytes, at).map(i32::from_ne_bytes)
}

/// The 64-bit number at `at`.
pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    bytes_at(bytes, at).map(u64::from_ne_bytes)
}

/// The 64-bit number with a sign at `at`.
pub(crate) fn i64_at(bytes: &[u8], at: usize) -> Option<i64> {
    bytes_at(bytes, at).map(i64::from_ne_bytes)
}

/// Nanoseconds in a second.
const NS_PER_S: i64 = 1_000_000_000;

/// The time that the kernel gives as `seconds` and `ns`, which count up from them also below 0;
/// `None` when `ns` make a second or more or the time does not fit in 64 bits.
pub(crate) fn time_ns(seconds: i64, ns: u32) -> Option<i64> {
    let ns = i64::from(ns);
    let whole_ns = seconds.checked_mul(NS_PER_S)?;
    (ns < NS_PER_S).then(|| whole_ns.checked_add(ns)).flatten()
}

/// The text in the `room` bytes at `at`: up to the first zero, whole without one. A byte that is no
/// UTF-8 becomes U+FFFD.
pub(crate) fn text_at(bytes: &[u8], at: usize, room: usize) -> Option<String> {
    let field = bytes.get(at..)?.get(..room)?;
    let text = field.split(|&byte| byte == 0).next()?;
    Some(String::from_utf8_lossy(text).into_owned())
}
