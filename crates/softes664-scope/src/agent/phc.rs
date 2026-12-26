// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The hardware clocks (PHC) of the capture ports: how far each is from the first port's. They are
//! only read, never set or adjusted (`docs/agent-protocol.md`).
//!
//! They are read twice in a capture: by a thread of their own once every port has had a frame
//! ([`PortClocks::open`]), and after the streams have ended ([`PortClocks::into_offsets`]). A port
//! may set its clock anew when its link comes up; a frame shows that this is over. A clock that
//! cannot be read never fails a capture: the reason goes to stderr and the file has no offsets.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::num::ParseIntError;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use scope_core::text;
use scope_file::blocks::ClockOffsets;

use super::ports::{self, DEFAULT_SYSFS, Port};

/// Environment variable with made-up clock readings, for tests:
/// `<port>=<first reading>,<second reading>[;...]`, each in ns or `-` for a clock that cannot be
/// read then. A port that is not listed cannot be read at all. The further item `wait:PATH` makes
/// the first reading last until the file PATH exists.
pub const FAKE_ENV: &str = "SCOPE_FAKE_PHC";

/// Readings of one port's clock between two of the first port's when the clocks are read in turn.
const ROUNDS: usize = 32;

/// Readings of all clocks against the system clock before the clocks are read in turn instead.
const TRIES: usize = 3;

/// How long the end of a capture waits for a first reading that is still being made.
pub(super) const FIRST_LIMIT: Duration = Duration::from_secs(2);

/// The open clocks of a capture's ports.
struct Clocks {
    /// Port names in interface id order.
    names: Vec<String>,
    source: Source,
}

/// The clocks of a capture's ports, open from its start until after its stop.
pub struct PortClocks {
    clocks: Arc<Clocks>,
    /// The first reading, or why there is none.
    first: Receiver<Result<Reading, String>>,
}

impl PortClocks {
    /// Opens the clocks of `ports` (interface id order), found under the sysfs root `sysfs`, or
    /// takes the readings of `fake`, the value of [`FAKE_ENV`]. A thread reads the offsets and logs
    /// them once the index of every port was sent to the returned sender, each when the port has
    /// its first frame; it ends without a reading when every copy of the sender is dropped before.
    /// `None` for fewer than two ports, and when a clock cannot be opened or `fake` is malformed,
    /// with the reason on stderr.
    #[must_use]
    pub fn open(
        sysfs: &Path,
        ports: &[Port],
        fake: Option<&OsStr>,
    ) -> Option<(Self, Sender<usize>)> {
        if ports.len() < 2 {
            return None;
        }
        let names: Vec<String> = ports.iter().map(|p| p.name.clone()).collect();
        let source = match fake.filter(|f| !f.is_empty()) {
            Some(f) => Source::fake(&f.to_string_lossy(), &names),
            None => Source::devices(sysfs, &names),
        };
        let source = source.map_err(|why| not_recorded(&why)).ok()?;
        let clocks = Arc::new(Clocks { names, source });
        let (frame, frames) = mpsc::channel();
        let (made, first) = mpsc::channel();
        {
            let clocks = Arc::clone(&clocks);
            thread::spawn(move || made.send(clocks.first(&frames)));
        }
        Some((Self { clocks, first }, frame))
    }

    /// Reads the offsets after the streams of all ports have ended, logs them, and gives both
    /// readings for the capture file. `None` when a clock could not be read, a port had no frame,
    /// or the first reading is not made within [`FIRST_LIMIT`], with the reason on stderr.
    #[must_use]
    pub fn into_offsets(self) -> Option<ClockOffsets> {
        let first = match self.first.recv_timeout(FIRST_LIMIT) {
            Ok(first) => first,
            Err(RecvTimeoutError::Timeout) => Err("the first reading has not ended".into()),
            Err(RecvTimeoutError::Disconnected) => Err("the first reading failed".into()),
        };
        first
            .and_then(|first| Ok(file_offsets(first, self.clocks.offsets(Moment::Last)?)))
            .map_err(|why| not_recorded(&why))
            .ok()
    }
}

impl Clocks {
    /// The first reading, once every port's index has come from `frames`.
    fn first(&self, frames: &Receiver<usize>) -> Result<Reading, String> {
        let mut silent: Vec<usize> = (0..self.names.len()).collect();
        while let Some(&port) = silent.first() {
            let Ok(heard) = frames.recv() else {
                return Err(format!("port {}: no frame came", self.names[port]));
            };
            silent.retain(|p| *p != heard);
        }
        self.offsets(Moment::First)
    }

    /// One reading of the clocks, logged; the error names the port.
    fn offsets(&self, moment: Moment) -> Result<Reading, String> {
        let n = self.names.len();
        let reading = match &self.source {
            Source::Devices(devices) => {
                measure_devices(n, |i| samples(&devices[i]), |i| clock_ns(&devices[i]))
            }
            Source::Fake { clocks, gate } => {
                while moment == Moment::First && gate.as_ref().is_some_and(|g| !g.exists()) {
                    thread::sleep(Duration::from_millis(5));
                }
                measure(n, |i| clocks[i].at(moment))
            }
        };
        let reading = reading.map_err(|(port, why)| format!("port {}: {why}", self.names[port]))?;
        elog!("agent: {}", describe(moment, &self.names, &reading));
        Ok(reading)
    }
}

/// Says on stderr why the capture file gets no offsets.
fn not_recorded(why: &str) {
    elog!("agent: the offsets of the port clocks are not recorded: {why}");
}

/// When the clocks are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    /// Every port has had a frame.
    First,
    /// Every port's stream has ended.
    Last,
}

/// Where the readings come from.
enum Source {
    /// The ports' PTP devices, in interface id order.
    Devices(Vec<File>),
    /// Made-up readings.
    Fake {
        /// In interface id order.
        clocks: Vec<FakeClock>,
        /// The file that the first reading waits for.
        gate: Option<PathBuf>,
    },
}

impl Source {
    /// Opens the PTP devices of ports `names`; the error names the port.
    fn devices(sysfs: &Path, names: &[String]) -> Result<Self, String> {
        let open =
            |name: &String| open_device(sysfs, name).map_err(|why| format!("port {name}: {why}"));
        names
            .iter()
            .map(open)
            .collect::<Result<_, _>>()
            .map(Self::Devices)
    }

    /// The readings of ports `names` in `text`, a [`FAKE_ENV`] value.
    fn fake(text: &str, names: &[String]) -> Result<Self, String> {
        let (listed, gate) = parse_fake(text).map_err(|why| format!("{FAKE_ENV}: {why}"))?;
        let of = |name: &String| {
            let found = listed.iter().find(|(n, _)| n == name);
            found.map_or_else(FakeClock::default, |(_, clock)| *clock)
        };
        Ok(Self::Fake {
            clocks: names.iter().map(of).collect(),
            gate,
        })
    }
}

/// Readings of one port's clock in [`FAKE_ENV`]; `None` when it cannot be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FakeClock {
    first: Option<i64>,
    last: Option<i64>,
}

impl FakeClock {
    /// The reading at `moment`, ns.
    fn at(self, moment: Moment) -> io::Result<i64> {
        match moment {
            Moment::First => self.first,
            Moment::Last => self.last,
        }
        .ok_or_else(|| io::Error::other(format!("no clock reading in {FAKE_ENV}")))
    }
}

/// What a [`FAKE_ENV`] value holds: the ports with their readings, and the file of `wait:PATH`.
type Fake = (Vec<(String, FakeClock)>, Option<PathBuf>);

/// Reads a [`FAKE_ENV`] value.
fn parse_fake(text: &str) -> Result<Fake, String> {
    fn reading(text: &str) -> Result<Option<i64>, ParseIntError> {
        if text == "-" {
            Ok(None)
        } else {
            text.parse().map(Some)
        }
    }
    fn port(item: &str) -> Option<(String, FakeClock)> {
        let (name, readings) = item.split_once('=').filter(|(name, _)| !name.is_empty())?;
        let (first, last) = readings.split_once(',')?;
        let clock = FakeClock {
            first: reading(first).ok()?,
            last: reading(last).ok()?,
        };
        Some((name.to_string(), clock))
    }
    let mut ports: Vec<(String, FakeClock)> = Vec::new();
    let mut gate = None;
    for item in text.split(';') {
        if let Some(path) = item.strip_prefix("wait:") {
            gate = Some(PathBuf::from(path));
            continue;
        }
        let (name, clock) =
            port(item).ok_or_else(|| format!("{item:?} is not <port>=<ns or ->,<ns or ->"))?;
        if ports.iter().any(|(n, _)| *n == name) {
            return Err(format!("port {name} listed twice"));
        }
        ports.push((name, clock));
    }
    Ok((ports, gate))
}

/// Opens the clock of the port `name` under the sysfs root `sysfs` for reading and closes it.
///
/// # Errors
/// Why the port has no clock, or the device and why it cannot be opened.
pub fn check(sysfs: &Path, name: &str) -> Result<(), String> {
    open_device(sysfs, name).map(drop)
}

/// The open PTP device of port `name`.
fn open_device(sysfs: &Path, name: &str) -> Result<File, String> {
    let path = device_path(sysfs, name)?;
    File::open(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The folder of the devices: `/dev`, but for cards made of files, whose sysfs root is another one,
/// `dev` below that root.
fn devices_dir(sysfs: &Path) -> PathBuf {
    if sysfs == Path::new(DEFAULT_SYSFS) {
        "/dev".into()
    } else {
        sysfs.join("dev")
    }
}

/// The PTP device of port `name`: `ptpN` in [`devices_dir`] for the single `ptpN` under its sysfs entry.
fn device_path(sysfs: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = ports::dir(sysfs, name).join("device/ptp");
    let failed = |e: io::Error| format!("{}: {e}", dir.display());
    let mut device: Option<String> = None;
    for entry in fs::read_dir(&dir).map_err(failed)? {
        let entry = entry.map_err(failed)?.file_name();
        let entry = entry.to_string_lossy();
        let number = entry.strip_prefix("ptp").unwrap_or_default();
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if device.replace(entry.into_owned()).is_some() {
            return Err(format!("{}: more than one clock", dir.display()));
        }
    }
    let device = device.ok_or_else(|| format!("{}: no clock", dir.display()))?;
    Ok(devices_dir(sysfs).join(device))
}

/// One reading of all clocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Reading {
    /// Each clock minus the first one, ns, in interface id order (the first is 0).
    offsets: Vec<i64>,
    /// The largest error (either way) of an offset, ns.
    error_ns: u64,
    /// The devices were read in turn, because they could not be read against the system clock.
    fallback: bool,
}

/// The offsets for the capture file from the two readings; their error is the larger one.
fn file_offsets(first: Reading, last: Reading) -> ClockOffsets {
    ClockOffsets {
        start: first.offsets,
        stop: last.offsets,
        error_ns: first.error_ns.max(last.error_ns),
    }
}

/// Why a reading failed: the port's index and the reason.
type ReadFail = (usize, String);

/// A clock read between two readings of another one, all in ns: the other one before, the clock,
/// the other one after.
type Sample = [i64; 3];

/// The tightest of a clock's samples.
struct Tightest {
    /// Time between the two outer readings, ns.
    interval: u64,
    /// The clock minus the middle of the two, ns; half of `interval` is its error.
    offset: i64,
}

/// The tightest of `samples`; those whose other clock went back are left out.
fn tightest(samples: &[Sample]) -> Option<Tightest> {
    let intervals = samples.iter().map(|s| (s[2].saturating_sub(s[0]), s));
    let (interval, [before, clock, _]) = intervals
        .filter(|(interval, _)| *interval >= 0)
        .min_by_key(|(interval, _)| *interval)?;
    Some(Tightest {
        interval: interval.unsigned_abs(),
        offset: clock.saturating_sub(before + interval / 2),
    })
}

/// Measures the offsets of clocks 1 to `n` - 1 from clock 0 against the system clock (`samples`
/// gives a port's clock between two readings of it), or in turn with `read` ([`measure`]) when a
/// port refuses that or the system clock keeps stepping.
fn measure_devices(
    n: usize,
    samples: impl FnMut(usize) -> io::Result<Vec<Sample>>,
    read: impl FnMut(usize) -> io::Result<i64>,
) -> Result<Reading, ReadFail> {
    match measure_by_system_clock(n, samples) {
        Ok(Some(reading)) => Ok(reading),
        Err((i, e)) if !refused(&e) => Err((i, e.to_string())),
        Ok(None) | Err(_) => Ok(Reading {
            fallback: true,
            ..measure(n, read)?
        }),
    }
}

/// Whether `e` says that the driver or the kernel cannot read a clock together with the system
/// clock.
fn refused(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::EOPNOTSUPP | libc::ENOTTY | libc::EINVAL)
    )
}

/// The offsets of clocks 1 to `n` - 1 from clock 0, each clock's tightest sample against the
/// system clock less that of clock 0; `None` when the system clock was stepped in every one of
/// [`TRIES`] readings. The error holds for one step of the system clock during the reading, of any
/// size and at any time. An error comes with the port's index.
fn measure_by_system_clock(
    n: usize,
    mut samples: impl FnMut(usize) -> io::Result<Vec<Sample>>,
) -> Result<Option<Reading>, (usize, io::Error)> {
    let mut read = |i: usize| {
        let went_back = || io::Error::other("the system clock went back in every reading");
        samples(i)
            .and_then(|s| tightest(&s).ok_or_else(went_back))
            .map_err(|e| (i, e))
    };
    let error_ns = |a: &Tightest, b: &Tightest| a.interval.saturating_add(b.interval).div_ceil(2);
    for _ in 0..TRIES {
        let mut first = read(0)?;
        let others = (1..n).map(&mut read).collect::<Result<Vec<_>, _>>()?;
        let again = read(0)?;
        // Only a step shows here: a slew moves the system clock far less than the error meanwhile.
        let moved = again.offset.abs_diff(first.offset);
        if moved > error_ns(&first, &again) {
            continue;
        }
        // A smaller step, or one inside a sample, which makes its interval too short, does not show:
        // the error covers both readings, one of which is on the system clock of the other ports.
        let both = moved.saturating_mul(2).saturating_add(again.interval);
        first.interval = first.interval.max(both);
        let mut reading = Reading {
            offsets: vec![0],
            ..Reading::default()
        };
        for other in &others {
            let offset = other.offset.saturating_sub(first.offset);
            reading.offsets.push(offset);
            reading.error_ns = reading.error_ns.max(error_ns(&first, other));
        }
        return Ok(Some(reading));
    }
    Ok(None)
}

/// Measures the offsets of clocks 1 to `n` - 1 from clock 0; `read` gives the clock of a port, ns.
///
/// Each clock is read between two readings of clock 0, [`ROUNDS`] times, and the tightest round
/// counts: the clock was read somewhere between the two, so half their distance is the error.
fn measure(n: usize, mut read: impl FnMut(usize) -> io::Result<i64>) -> Result<Reading, ReadFail> {
    let mut read = |i: usize| read(i).map_err(|e| (i, e.to_string()));
    let mut reading = Reading {
        offsets: vec![0],
        ..Reading::default()
    };
    for i in 1..n {
        let rounds = (0..ROUNDS)
            .map(|_| Ok([read(0)?, read(i)?, read(0)?]))
            .collect::<Result<Vec<Sample>, ReadFail>>()?;
        let best = tightest(&rounds)
            .ok_or_else(|| (0, "the clock went back in every reading".to_string()))?;
        reading.offsets.push(best.offset);
        reading.error_ns = reading.error_ns.max(best.interval.div_ceil(2));
    }
    Ok(reading)
}

/// Log line of a reading: `port clocks after the first frames: pb 2000000 ns from pa, ± 0 ns`, and
/// the method when it was the fallback.
fn describe(moment: Moment, names: &[String], reading: &Reading) -> String {
    let when = match moment {
        Moment::First => "after the first frames",
        Moment::Last => "after the stop",
    };
    let offsets: Vec<String> = names
        .iter()
        .zip(&reading.offsets)
        .skip(1)
        .map(|(name, t)| format!("{name} {}{} ns", text::sign(*t < 0), t.unsigned_abs()))
        .collect();
    let method = if reading.fallback {
        " (fallback: clock_gettime)"
    } else {
        ""
    };
    format!(
        "port clocks {when}: {} from {}, ± {} ns{method}",
        offsets.join(", "),
        names[0],
        reading.error_ns
    )
}

/// The time of `s` seconds and `ns` nanoseconds, ns.
#[cfg(any(target_os = "linux", test))]
fn time_ns(s: i64, ns: i64) -> io::Result<i64> {
    s.checked_mul(1_000_000_000)
        .and_then(|s| s.checked_add(ns))
        .ok_or_else(|| io::Error::other("the clock is out of range"))
}

/// The clock of the open PTP device `device`, each time between two readings of the system clock.
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "libc FFI (ioctl), the block with its SAFETY comment"
)]
fn samples(device: &File) -> io::Result<Vec<Sample>> {
    use std::os::fd::AsRawFd;

    let zero = libc::ptp_clock_time {
        sec: 0,
        nsec: 0,
        reserved: 0,
    };
    let mut t = libc::ptp_sys_offset_extended {
        n_samples: libc::PTP_MAX_SAMPLES,
        clockid: libc::CLOCK_REALTIME,
        rsv: [0; 2],
        ts: [[zero; 3]; libc::PTP_MAX_SAMPLES as usize],
    };
    // SAFETY: PTP_SYS_OFFSET_EXTENDED reads and writes one ptp_sys_offset_extended at `t`, which
    // lives through the call; `device` keeps the descriptor open.
    if unsafe {
        libc::ioctl(
            device.as_raw_fd(),
            libc::PTP_SYS_OFFSET_EXTENDED,
            &raw mut t,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let ns = |t: libc::ptp_clock_time| time_ns(t.sec, t.nsec.into());
    t.ts.iter()
        .map(|&[before, clock, after]| Ok([ns(before)?, ns(clock)?, ns(after)?]))
        .collect()
}

/// The clock of the open PTP device `device`, ns.
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "libc FFI (clock_gettime), the block with its SAFETY comment"
)]
fn clock_ns(device: &File) -> io::Result<i64> {
    use std::os::fd::AsRawFd;

    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime(2) writes one timespec to `t`, which lives through the call; `device`
    // keeps the descriptor behind the clock id open.
    if unsafe { libc::clock_gettime(clock_id(device.as_raw_fd()), &raw mut t) } != 0 {
        return Err(io::Error::last_os_error());
    }
    time_ns(t.tv_sec, t.tv_nsec)
}

/// PTP devices are read on Linux only.
#[cfg(not(target_os = "linux"))]
fn samples(_: &File) -> io::Result<Vec<Sample>> {
    Err(not_linux())
}

/// PTP devices are read on Linux only.
#[cfg(not(target_os = "linux"))]
fn clock_ns(_: &File) -> io::Result<i64> {
    Err(not_linux())
}

/// The error of reading a PTP device elsewhere.
#[cfg(not(target_os = "linux"))]
fn not_linux() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "not supported on this system")
}

/// The id of the dynamic clock behind descriptor `fd` (the kernel's `FD_TO_CLOCKID`).
#[cfg(any(target_os = "linux", test))]
fn clock_id(fd: std::os::fd::RawFd) -> i32 {
    (!fd << 3) | 3
}

#[cfg(test)]
mod tests;
