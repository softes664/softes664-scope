// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clocks: that of the program, which times its reads (TOR-CAPAG-019, 027, 028, 032) and its
//! waits (TOR-CAPAG-020, 023), that of the card (TOR-CAPAG-032) and the raw clock of the host, in
//! which the card is read (TOR-CAPAG-036).

use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use super::{done, ioctl};
use crate::ends::OsError;
use crate::ptp;
use crate::system::{CLOCK_SAMPLES, ClockSample};

/// `CLOCK_MONOTONIC`, counted from when this was made.
#[derive(Debug)]
pub(super) struct ProgramClock {
    begin: Instant,
}

impl ProgramClock {
    /// Begins to count.
    pub(super) fn begin() -> ProgramClock {
        ProgramClock {
            begin: Instant::now(),
        }
    }

    /// The time now.
    ///
    /// Implements: TOR-CAPAG-019, TOR-CAPAG-027, TOR-CAPAG-028, TOR-CAPAG-032
    pub(super) fn now_ns(&self) -> u64 {
        // 64 bits hold 584 years.
        u64::try_from(self.begin.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}

/// `CLOCK_MONOTONIC_RAW`.
///
/// Implements: TOR-CAPAG-036
pub(super) fn raw_ns() -> Result<u64, OsError> {
    let failed = |why: String| OsError {
        what: "read of the raw clock of the host".to_owned(),
        why,
    };
    let time = raw_time().map_err(|error| failed(error.to_string()))?;
    let whole = || {
        let seconds = u64::try_from(time.tv_sec).ok()?;
        let rest_ns = u64::try_from(time.tv_nsec).ok()?;
        seconds.checked_mul(1_000_000_000)?.checked_add(rest_ns)
    };
    whole().ok_or_else(|| failed(format!("{} s and {} ns", time.tv_sec, time.tv_nsec)))
}

/// `CLOCK_MONOTONIC_RAW` as the kernel gives it.
///
/// Implements: TOR-CAPAG-036
#[expect(unsafe_code, reason = "std does not offer this clock")]
fn raw_time() -> io::Result<libc::timespec> {
    let mut time = MaybeUninit::uninit();
    // SAFETY: the call writes a whole time to the place, which lives through it.
    done(unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, time.as_mut_ptr()) })?;
    // SAFETY: the call has done so, else the line above has returned.
    Ok(unsafe { time.assume_init() })
}

/// Waits for `ns`.
///
/// Implements: TOR-CAPAG-020, TOR-CAPAG-023
pub(super) fn sleep_ns(ns: u64) {
    thread::sleep(Duration::from_nanos(ns));
}

/// The clock of the card, open.
#[derive(Debug)]
pub(super) struct ClockDevice {
    file: File,
    path: PathBuf,
}

impl ClockDevice {
    /// Opens the clock `index`, to read only.
    ///
    /// Implements: TOR-CAPAG-032
    pub(super) fn open(index: u32) -> Result<ClockDevice, OsError> {
        let path = PathBuf::from(format!("/dev/ptp{index}"));
        match File::open(&path) {
            Ok(file) => Ok(ClockDevice { file, path }),
            Err(error) => Err(OsError::of_file(
                "open of the clock of the card",
                &path,
                &error,
            )),
        }
    }

    /// Reads it between two reads of `CLOCK_MONOTONIC_RAW`, several times.
    ///
    /// Implements: TOR-CAPAG-032
    pub(super) fn read(&self) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        let mut bytes = ptp::request();
        ioctl::ask_clock(&self.file, &mut bytes).map_err(|error| {
            OsError::of_file("read of the clock of the card", &self.path, &error)
        })?;
        ptp::samples(&bytes)
    }
}
