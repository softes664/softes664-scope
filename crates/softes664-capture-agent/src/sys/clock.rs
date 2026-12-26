// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clocks: that of the program, which times its reads (TOR-CAPAG-019, 027, 028, 032) and its
//! waits (TOR-CAPAG-020, 023), and that of the card (TOR-CAPAG-032).

use std::fs::File;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use super::ioctl;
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
