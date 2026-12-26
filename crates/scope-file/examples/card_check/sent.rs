// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames sent: a schedule file (`docs/fault-scenarios.md`, "Schedule file") read together with
//! the log `txs` wrote for it. Of a frame only its [`Print`] is kept, so half an hour fits.

use std::fs::File;
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// A frame starting less than this from a neighbour in its schedule is part of a burst: the
/// sending card stamps one frame at a time, and may leave out the stamp of the next.
const BURST_NS: i64 = 500_000;

/// What tells a frame from any other: its length and a 128-bit hash of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Print {
    hash: u128,
    /// Hash of the addresses and the type, bytes 0 to 13.
    head: u32,
    len: u32,
}

impl Print {
    pub fn of(bytes: &[u8]) -> Self {
        let hash = |salt: u8, bytes: &[u8]| {
            let mut h = DefaultHasher::new();
            h.write_u8(salt);
            h.write(bytes);
            h.finish()
        };
        Self {
            hash: u128::from(hash(0, bytes)) << 64 | u128::from(hash(1, bytes)),
            head: hash(2, &bytes[..bytes.len().min(14)]) as u32,
            len: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        }
    }

    /// Whether a frame with this print may be `other` with some of its bytes changed.
    pub fn is_like(&self, other: &Self) -> bool {
        self.head == other.head || self.len == other.len
    }
}

/// A frame sent.
#[derive(Debug, Clone, Copy)]
pub struct Sent {
    pub print: Print,
    /// Its launch time in the clock of the sending port, which `txs` keeps at TAI, ns.
    pub launch_ns: i64,
    /// Its transmit stamp in the same clock, ns; `None` when the card gave none.
    pub stamp_ns: Option<i64>,
    /// Part of a burst.
    pub in_burst: bool,
}

/// Every frame sent, in the order of the launch times.
#[derive(Debug, Default)]
pub struct AllSent {
    pub frames: Vec<Sent>,
    /// Index in `frames` of the first frame of each sending.
    pub starts: Vec<usize>,
}

impl AllSent {
    /// Reads the sendings `files`: the schedule file and the log of each. The error names the file.
    pub fn read(files: &[(PathBuf, PathBuf)]) -> Result<Self, String> {
        let mut all = Self::default();
        for (schedule, log) in files {
            let start = all.frames.len();
            all.starts.push(start);
            all.add(schedule, log)?;
            if all.frames.len() == start {
                return Err(format!("{}: no frame in it", schedule.display()));
            }
            if start > 0 && all.frames[start].launch_ns <= all.frames[start - 1].launch_ns {
                return Err(format!(
                    "{}: launched before the sending given before it has ended",
                    log.display()
                ));
            }
            mark_bursts(&mut all.frames[start..]);
        }
        Ok(all)
    }

    /// Adds the frames of one sending.
    fn add(&mut self, schedule: &Path, log: &Path) -> Result<(), String> {
        let bad = |path: &Path, why: &dyn std::fmt::Display| format!("{}: {why}", path.display());
        let mut records = Schedule::open(schedule).map_err(|e| bad(schedule, &e))?;
        let file = File::open(log).map_err(|e| bad(log, &e))?;
        let mut lines = BufReader::new(file).lines();
        let mut t0 = None;
        for index in 0u64.. {
            let record = records.next().map_err(|e| bad(schedule, &e))?;
            let line = lines.next().transpose().map_err(|e| bad(log, &e))?;
            let (planned_ns, print, line) = match (record, line) {
                (None, None) => break,
                (Some((planned_ns, print)), Some(line)) => (planned_ns, print, line),
                _ => {
                    let why = format!("not a line per frame of {}", schedule.display());
                    return Err(bad(log, &why));
                }
            };
            let (launch_ns, stamp_ns) = log_line(&line, index)
                .ok_or_else(|| bad(log, &format!("line {}: {line:?}", index + 1)))?;
            // The launch times are the planned ones from one T0.
            if *t0.get_or_insert(launch_ns - planned_ns) != launch_ns - planned_ns {
                let why = format!("line {}: the launch time of another schedule", index + 1);
                return Err(bad(log, &why));
            }
            self.frames.push(Sent {
                print,
                launch_ns,
                stamp_ns,
                in_burst: false,
            });
        }
        Ok(())
    }
}

/// Marks the frames of a sending that are part of a burst.
fn mark_bursts(frames: &mut [Sent]) {
    for i in 1..frames.len() {
        if frames[i].launch_ns - frames[i - 1].launch_ns < BURST_NS {
            frames[i - 1].in_burst = true;
            frames[i].in_burst = true;
        }
    }
}

/// Launch time and stamp of the log line of frame `index`: `INDEX LAUNCH_NS STAMP`, the stamp `-`
/// where there is none.
fn log_line(line: &str, index: u64) -> Option<(i64, Option<i64>)> {
    let words: Vec<&str> = line.split(' ').collect();
    let [number, launch, stamp] = words[..] else {
        return None;
    };
    if number.parse() != Ok(index) {
        return None;
    }
    let ns = |s: &str| s.parse::<i64>().ok().filter(|&ns| ns > 0);
    let stamp = match stamp {
        "-" => None,
        s => Some(ns(s)?),
    };
    Some((ns(launch)?, stamp))
}

/// Reader of a schedule file, record by record.
struct Schedule {
    file: BufReader<File>,
    bytes: Vec<u8>,
}

impl Schedule {
    /// Opens the file and checks its header.
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        if &header[..10] != b"SCOPESCH\x01\x00" {
            return Err(io::Error::other("no schedule file of version 1"));
        }
        Ok(Self {
            file,
            bytes: Vec::new(),
        })
    }

    /// Planned time and print of the next frame; `None` at the end.
    fn next(&mut self) -> io::Result<Option<(i64, Print)>> {
        if self.file.fill_buf()?.is_empty() {
            return Ok(None);
        }
        let mut head = [0; 11];
        self.file.read_exact(&mut head)?;
        let [t0, t1, t2, t3, t4, t5, t6, t7, l0, l1, flags] = head;
        let planned = u64::from_le_bytes([t0, t1, t2, t3, t4, t5, t6, t7]);
        let planned = i64::try_from(planned).map_err(io::Error::other)?;
        if flags != 0 {
            return Err(io::Error::other(
                "a frame with an FCS of its own, which a receiving card drops",
            ));
        }
        self.bytes
            .resize(usize::from(u16::from_le_bytes([l0, l1])), 0);
        self.file.read_exact(&mut self.bytes)?;
        Ok(Some((planned, Print::of(&self.bytes))))
    }
}
