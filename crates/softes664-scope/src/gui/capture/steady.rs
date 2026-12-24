// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Steady`], a time that also runs while this computer sleeps, as it does on the capture machine.
//! `std::time::Instant` stands still meanwhile, on macOS and on Linux.

use std::ops::Add;
use std::time::Duration;

/// The clock that nobody sets and no sleep stops.
#[cfg(target_os = "macos")]
const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
#[cfg(target_os = "linux")]
const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;

/// A moment, as the time since some moment before the program began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Steady(Duration);

impl Steady {
    /// This moment.
    #[expect(
        unsafe_code,
        reason = "libc FFI (clock_gettime), with its SAFETY comment"
    )]
    pub fn now() -> Self {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime(2) writes one timespec to `t`, which lives through the call.
        let rc = unsafe { libc::clock_gettime(CLOCK, &raw mut t) };
        // it fails only for a clock the system does not have
        assert_eq!(rc, 0, "clock_gettime");
        let part = |n: i64| u64::try_from(n).expect("a time since the start of the computer");
        Self(Duration::from_secs(part(t.tv_sec)) + Duration::from_nanos(part(t.tv_nsec)))
    }

    /// The time from `earlier` to this moment; zero when that is not earlier.
    pub fn since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl Add<Duration> for Steady {
    type Output = Self;

    fn add(self, d: Duration) -> Self {
        Self(self.0 + d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_runs_with_the_time() {
        let (t0, began) = (Steady::now(), std::time::Instant::now());
        std::thread::sleep(Duration::from_millis(5));
        let (took, t1) = (began.elapsed(), Steady::now());
        assert!(t1.since(t0) >= took, "{t0:?} to {t1:?}, {took:?}");
        assert_eq!(t0.since(t1), Duration::ZERO);
        let second = Duration::from_secs(1);
        assert_eq!((t0 + second).since(t0), second);
    }
}
