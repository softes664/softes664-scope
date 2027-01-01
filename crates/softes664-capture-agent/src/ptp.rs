// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request for the clock of the card and its answer as bytes: `PTP_SYS_OFFSET_EXTENDED` of
//! `linux/ptp_clock.h` (TOR-CAPAG-021, 032).
//!
//! Input: the answer, as the kernel wrote it over the request. Output: the request; the samples,
//! each the clock of the card between two reads of `CLOCK_MONOTONIC_RAW`, which is never set.

use crate::ends::OsError;
use crate::native::{i64_at, time_ns, u32_at};
use crate::system::{CLOCK_SAMPLES, ClockSample};

/// The size of `struct ptp_sys_offset_extended`: its samples come last.
pub const BYTES: usize = SAMPLES_AT + SAMPLES_MAX * SAMPLE_BYTES;
/// The number of samples it has room for (`PTP_MAX_SAMPLES`).
const SAMPLES_MAX: usize = 25;
/// The place of the first sample in it.
const SAMPLES_AT: usize = 16;
/// The size of a sample: the host before, the card, the host after.
const SAMPLE_BYTES: usize = 3 * TIME_BYTES;
/// The size of `struct ptp_clock_time`.
const TIME_BYTES: usize = 16;
/// The place of `nsec` in it.
const NS_AT: usize = 8;
/// The number of samples asked for, `n_samples`: [`CLOCK_SAMPLES`] as the kernel takes it.
const SAMPLES: u32 = 5;
const _: () = assert!(SAMPLES as usize == CLOCK_SAMPLES && CLOCK_SAMPLES <= SAMPLES_MAX);
/// `CLOCK_MONOTONIC_RAW`, `clockid`. The kernel takes it from Linux 6.12 on.
const CLOCK_MONOTONIC_RAW: i32 = 4;

/// The request for the samples.
///
/// Implements: TOR-CAPAG-032
#[must_use]
pub fn request() -> [u8; BYTES] {
    let mut request = [0; BYTES];
    let head = SAMPLES
        .to_ne_bytes()
        .into_iter()
        .chain(CLOCK_MONOTONIC_RAW.to_ne_bytes());
    for (field, byte) in request.iter_mut().zip(head) {
        *field = byte;
    }
    request
}

/// An answer that holds no time where one has to be.
fn wrong(why: String) -> OsError {
    OsError {
        what: "answer of the clock of the card".to_owned(),
        why,
    }
}

/// The time at the place `at` in ns. Its ns count up from its seconds, also below 0.
///
/// Implements: TOR-CAPAG-032
fn time_at(answer: &[u8], at: usize) -> Result<i64, OsError> {
    let seconds = i64_at(answer, at);
    let ns = at.checked_add(NS_AT).and_then(|at| u32_at(answer, at));
    let (Some(seconds), Some(ns)) = (seconds, ns) else {
        return Err(wrong("it is cut short".to_owned()));
    };
    time_ns(seconds, ns).ok_or_else(|| wrong(format!("the time {seconds} s and {ns} ns")))
}

/// The samples of an answer.
///
/// # Errors
/// A time that is none: ns of a second or more, a clock below 0 or from 2^63 ns on.
///
/// Implements: TOR-CAPAG-021, TOR-CAPAG-032, TOR-CAPAG-035
pub fn samples(answer: &[u8; BYTES]) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
    let times = answer.get(SAMPLES_AT..).unwrap_or_default();
    let clock = |of: &str, sample: &[u8], at| {
        let ns = time_at(sample, at)?;
        u64::try_from(ns).map_err(|_| wrong(format!("the clock of the {of} at {ns} ns")))
    };
    let samples: Vec<ClockSample> = times
        .as_chunks::<SAMPLE_BYTES>()
        .0
        .iter()
        .take(CLOCK_SAMPLES)
        .map(|sample| {
            Ok(ClockSample {
                host_before_ns: clock("host", sample, 0)?,
                card_ns: clock("card", sample, TIME_BYTES)?,
                host_after_ns: clock("host", sample, 2 * TIME_BYTES)?,
            })
        })
        .collect::<Result<_, OsError>>()?;
    samples
        .try_into()
        .map_err(|_| wrong("fewer samples than asked for".to_owned()))
}

#[cfg(test)]
mod tests;
