// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock of a port, `/dev/ptpN`: its time, which is only read, and by how much it was told to run faster;
//! and the raw clock of the machine.

use std::fs::{self, File};
use std::io;
use std::mem;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};

use softes664_capture_agent::ends::OsError;

use super::failed;
use crate::host::ClockReading;
use crate::kernel;

/// How often a clock is read for one reading: the closest look at both counts.
const SAMPLES: usize = 9;
const SECOND_NS: i64 = 1_000_000_000;
const _: () = assert!(SAMPLES <= libc::PTP_MAX_SAMPLES as usize);

/// The rate of the clock that the card has in its folder `clocks` (`device/ptp`).
pub(super) fn rate(clocks: &Path) -> Result<i64, OsError> {
    let path = device(clocks)?;
    let read = || {
        let mut times = no_times();
        adjust(&open(&path)?, &mut times)?;
        Ok(times.freq)
    };
    read().map_err(|error| OsError::of_file("read of the clock rate of", &path, &error))
}

/// Sets that rate.
pub(super) fn set_rate(clocks: &Path, rate: i64) -> Result<(), OsError> {
    let path = device(clocks)?;
    let set = || {
        let mut times = no_times();
        times.modes = libc::ADJ_FREQUENCY;
        times.freq = rate;
        adjust(&open(&path)?, &mut times)
    };
    set().map_err(|error| OsError::of_file("set of the clock rate of", &path, &error))
}

/// Reads that clock beside `CLOCK_MONOTONIC_RAW`.
///
/// Implements: TOR-CAPAG-041
pub(super) fn read(clocks: &Path) -> Result<ClockReading, OsError> {
    let path = device(clocks)?;
    let read = || {
        let samples = samples(&File::open(&path)?).map_err(in_words)?;
        let ns = |time: &libc::ptp_clock_time| time.sec * SECOND_NS + i64::from(time.nsec);
        let samples = samples.map(|sample| [ns(&sample[0]), ns(&sample[1]), ns(&sample[2])]);
        kernel::tightest(&samples).ok_or_else(|| io::Error::other("no sample"))
    };
    read().map_err(|error| OsError::of_file("read of the clock", &path, &error))
}

/// The same `error` of [`samples`], in words when it is that of a kernel which knows no choice of the other
/// clock: it wants a 0 in its place.
fn in_words(error: io::Error) -> io::Error {
    if error.raw_os_error() != Some(libc::EINVAL) {
        return error;
    }
    let why =
        "the kernel does not read it beside CLOCK_MONOTONIC_RAW, which Linux 6.12 and later do";
    io::Error::other(why)
}

/// The clock `file` between two looks at `CLOCK_MONOTONIC_RAW`, several times (`linux/ptp_clock.h`).
#[expect(unsafe_code, reason = "libc FFI (ioctl), with its SAFETY comment")]
fn samples(file: &File) -> io::Result<[[libc::ptp_clock_time; 3]; SAMPLES]> {
    // SAFETY: an all-zero request is valid.
    let mut request: libc::ptp_sys_offset_extended = unsafe { mem::zeroed() };
    request.n_samples = SAMPLES as libc::c_uint;
    request.clockid = libc::CLOCK_MONOTONIC_RAW;
    let number = libc::PTP_SYS_OFFSET_EXTENDED;
    // SAFETY: the call reads and writes one structure of this type, which lives through it.
    if unsafe { libc::ioctl(file.as_raw_fd(), number, &raw mut request) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let samples = request.ts.first_chunk();
    samples
        .copied()
        .ok_or_else(|| io::Error::other("no samples"))
}

/// `CLOCK_MONOTONIC_RAW` in ns. Every Linux has this clock. Without it the time would be the last one there is,
/// for which every frame is too late.
#[expect(
    unsafe_code,
    reason = "libc FFI (clock_gettime), with its SAFETY comment"
)]
pub(super) fn raw_ns() -> i64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call writes one timespec, which lives through it.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &raw mut time) } < 0 {
        return i64::MAX;
    }
    time.tv_sec * SECOND_NS + time.tv_nsec
}

/// Opens the clock at `path` for [`adjust`]: for writing, because a kernel may ask for it also when the
/// rate is only read.
fn open(path: &Path) -> io::Result<File> {
    File::options().write(true).open(path)
}

/// The device of the one clock in the folder `clocks`.
fn device(clocks: &Path) -> Result<PathBuf, OsError> {
    let what = "look for the clock of the card in";
    let entries = fs::read_dir(clocks).and_then(Iterator::collect::<io::Result<Vec<_>>>);
    let entries = entries.map_err(|error| OsError::of_file(what, clocks, &error))?;
    match &entries[..] {
        [clock] => Ok(Path::new("/dev").join(clock.file_name())),
        _ => Err(failed(what, &format!("{} are there", entries.len()))),
    }
}

/// Changes what `times` names of the clock `file` and reads the rest (`clock_adjtime`(2)).
#[expect(
    unsafe_code,
    reason = "libc FFI (clock_adjtime), with its SAFETY comment"
)]
fn adjust(file: &File, times: &mut libc::timex) -> io::Result<()> {
    // The clock of a file: `FD_TO_CLOCKID` of the kernel.
    let clock = (!file.as_raw_fd() << 3) | 3;
    // SAFETY: the call reads and writes one timex, which lives through it.
    if unsafe { libc::clock_adjtime(clock, times) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A timex that changes nothing, all 0.
#[expect(
    unsafe_code,
    reason = "libc FFI (mem::zeroed), with its SAFETY comment"
)]
fn no_times() -> libc::timex {
    // SAFETY: an all-zero timex is valid.
    unsafe { mem::zeroed() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kernel_that_is_too_old_is_told_in_words() {
        let told = in_words(io::Error::from_raw_os_error(libc::EINVAL)).to_string();
        assert!(told.contains("6.12"), "{told}");
        let other = in_words(io::Error::from_raw_os_error(libc::EIO));
        assert_eq!(other.raw_os_error(), Some(libc::EIO));
    }
}
