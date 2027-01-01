// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Made-up captures as the agent leaves them: the recording of each network by the recorder's own code, the
//! table and the agent's note. Tests and `gen_scenario` include this file by its path.

use std::fs;
use std::io;
use std::path::Path;

use scope_core::frame::Net;
use scope_file::capture::{
    self, Clocks, FORMAT, NOTE_SUFFIX, Note, Port, TABLE_SUFFIX, recording_suffix,
};
use scope_file::scenario::Planned;
use softes664_capture_agent::clock::Reading;
use softes664_capture_agent::ends::PROGRAM;
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};
use softes664_capture_agent::slots::SLOT_BYTES;

/// The stamp of a frame planned at 0, ns: 2026-12-26T10:15:00Z.
pub const START_NS: i64 = 1_798_280_100_000_000_000;
/// The time of day of [`START_NS`], ms.
const START_OF_DAY_MS: i64 = (10 * 60 + 15) * 60_000;
/// The latest planned time, ns: the capture ends on the day it began.
const LATEST_NS: i64 = 13 * 3_600_000_000_000;
/// Time between a reading of the clock and the frames beside it, ns.
const READING_NS: u64 = 1_000_000;

/// A capture of both networks, each on a port of its own.
pub struct Recorded<'a> {
    /// The frames that A and B carry. One with a wrong FCS is in no recording, and in no count but
    /// [`Self::card_drops`].
    pub frames: Vec<&'a Planned>,
    /// The configuration table.
    pub table: &'a [u8],
    /// The speed of the ports, Mb/s.
    pub speed_mbps: u32,
    /// The port of A gets the frames of B, that of B the frames of A.
    pub swap_ports: bool,
    /// How many frames the card dropped on the port of A and on that of B.
    pub card_drops: [u64; 2],
    /// From when to when the link of the port of A and of that of B was lost, by the schedule, ns.
    pub lost_link: [Option<(i64, i64)>; 2],
    /// The recordings have their last block.
    pub whole: bool,
}

impl<'a> Recorded<'a> {
    /// `frames` as sent by `table`, each on the port of its network, nothing lost.
    pub fn new(frames: Vec<&'a Planned>, table: &'a [u8], speed_mbps: u32) -> Self {
        Self {
            frames,
            table,
            speed_mbps,
            swap_ports: false,
            card_drops: [0; 2],
            lost_link: [None; 2],
            whole: true,
        }
    }

    /// The files of the capture `name`, also the name of its End System.
    ///
    /// # Errors
    /// `InvalidInput` for a frame longer than the recorder can take and for one planned before 0 or after
    /// the day of the capture.
    pub fn files(&self, name: &str) -> io::Result<Files> {
        let mut ports = [Net::A, Net::B].map(|net| self.received(net));
        if self.swap_ports {
            ports.reverse();
        }
        let recordings = [self.recording(0, &ports[0])?, self.recording(1, &ports[1])?];
        let last_ns = ports.iter().flatten().map(|p| p.t_ns).max();
        let note = self.note(name, last_ns.unwrap_or(0) / 1_000_000);
        Ok(Files {
            name: name.to_owned(),
            recordings,
            table: self.table.to_owned(),
            note: serde_json::to_vec_pretty(&note)?,
        })
    }

    /// The frames of `net` that a card takes, in the order of their times.
    fn received(&self, net: Net) -> Vec<&'a Planned> {
        let of_net = self.frames.iter().filter(|p| p.net == net && !p.bad_fcs);
        let mut frames: Vec<_> = of_net.copied().collect();
        frames.sort_by_key(|p| p.t_ns);
        frames
    }

    /// The recording of the port `port` (0 that of A, 1 that of B), which received `frames`; `None`
    /// without one.
    fn recording(&self, port: usize, frames: &[&Planned]) -> io::Result<Option<Vec<u8>>> {
        let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
            return Ok(None);
        };
        let config = "0".repeat(64);
        // The version that the first block names too, as the analyzer wants it.
        let (_, version) = PROGRAM.rsplit_once(' ').expect("the name and the version");
        let set_up = format!(
            "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=24420 \
             timebase_ppb=28939 evidence=engineering/20261225-i350 agent={version} \
             config_sha256={config}"
        );
        let section = Section {
            interface: INTERFACES[port],
            card: "8086:1521",
            system: "Linux 7.0",
            set_up: &set_up,
        };
        let mut file = first_blocks(&section).expect("the first blocks");
        file.extend(reading(stamp(first)? - READING_NS));
        // the frame that tells of the lost link is the first after it
        let back = self.lost_link[port].map(|(_, to)| to);
        let back = back.and_then(|to| frames.iter().position(|p| p.t_ns >= to));
        for (i, (number, planned)) in (1..).zip(frames).enumerate() {
            let bytes = planned.bytes.len();
            if bytes > SLOT_BYTES {
                return Err(invalid(format!("frame of {bytes} bytes")));
            }
            let packet = Packet {
                number,
                stamp_ns: stamp(planned)?,
                tag: None,
                data: &planned.bytes,
                losses: u32::from(back == Some(i)),
            };
            enhanced_packet(&packet, &mut file).expect("a frame");
        }
        let last = stamp(last)?;
        file.extend(reading(last + READING_NS));
        if self.whole {
            let totals = Totals {
                stamp_ns: last + 2 * READING_NS,
                card_drops: self.card_drops[port],
                socket_drops: 0,
                losses: u32::from(back.is_some()),
                damaged: 0,
            };
            file.extend(statistics(&totals).expect("the last block"));
        }
        Ok(Some(file))
    }

    /// The note of the agent: both ports begin and end around the frames, the last of them at `last_ms`, and
    /// their clocks are the same.
    fn note(&self, name: &str, last_ms: i64) -> Note {
        let port = |network, port: &str| Port {
            network,
            port: port.into(),
            started: utc(-700),
            ended: Some(utc(last_ms + 300)),
            failed: None,
        };
        Note {
            format: FORMAT,
            agent: env!("CARGO_PKG_VERSION").into(),
            end_system: name.into(),
            speed_mbps: self.speed_mbps,
            ports: vec![port(Net::A, INTERFACES[0]), port(Net::B, INTERFACES[1])],
            clocks: Some(Clocks {
                first: vec![0, 0],
                last: vec![0, 0],
                error_ns: 120,
            }),
            cards_set: utc(-900),
            cards_back: Some(utc(last_ms + 500)),
            reached_max_mb: None,
            agent_toml_sha256: "0".repeat(64),
        }
    }
}

/// The ports of A and of B.
const INTERFACES: [&str; 2] = ["cap0", "cap1"];

fn invalid(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// The stamp of the frame `p`.
fn stamp(p: &Planned) -> io::Result<u64> {
    if !(0..=LATEST_NS).contains(&p.t_ns) {
        return Err(invalid(format!("frame at {} ns", p.t_ns)));
    }
    Ok((START_NS + p.t_ns).cast_unsigned())
}

/// The time `ms` after [`START_NS`], on the same day.
fn utc(ms: i64) -> String {
    let ms = START_OF_DAY_MS + ms;
    let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    format!(
        "2026-12-26T{hour:02}:{minute:02}:{second:02}.{:03}Z",
        ms % 1000
    )
}

/// The clock block of a reading at `card_ns`, the clock of the host equal to that of the card.
fn reading(card_ns: u64) -> Vec<u8> {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").expect("a boot");
    let reading = Reading {
        card_ns,
        read_ns: card_ns,
        before_ns: card_ns - 1000,
        after_ns: card_ns + 1000,
    };
    let block = ClockBlock {
        reading,
        link_down: false,
        boot: &boot,
    };
    clock_block(&block).expect("a clock block")
}

/// The files of a capture, not yet written.
pub struct Files {
    name: String,
    /// The recordings of A and of B; `None` for a port that received no frame.
    pub recordings: [Option<Vec<u8>>; 2],
    table: Vec<u8>,
    note: Vec<u8>,
}

impl Files {
    /// Checks that no older recording in the folder `dir` would open as part of this capture: one of a
    /// network that has none here.
    ///
    /// # Errors
    /// `AlreadyExists`, naming the recording.
    pub fn check(&self, dir: &Path) -> io::Result<()> {
        let nets = [(Net::A, Net::B), (Net::B, Net::A)];
        for ((net, other), own) in nets.into_iter().zip(&self.recordings) {
            if own.is_some() {
                continue;
            }
            let beside = dir.join(format!("{}{}", self.name, recording_suffix(other)));
            let opened = capture::Files::of(&beside).recordings;
            if let Some((_, old)) = opened.iter().find(|(of, _)| *of == Some(net)) {
                let why = format!(
                    "{}: an older recording, but network {} has no frame now; take it away first",
                    old.display(),
                    net.name()
                );
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, why));
            }
        }
        Ok(())
    }

    /// Writes the files to the folder `dir`.
    ///
    /// # Errors
    /// Those of [`Self::check`], before anything is written; I/O errors, naming the file.
    pub fn write(&self, dir: &Path) -> io::Result<()> {
        self.check(dir)?;
        let [a, b] = &self.recordings;
        let files = [
            (recording_suffix(Net::A), a.as_ref()),
            (recording_suffix(Net::B), b.as_ref()),
            (TABLE_SUFFIX.to_owned(), Some(&self.table)),
            (NOTE_SUFFIX.to_owned(), Some(&self.note)),
        ];
        for (suffix, bytes) in files {
            let Some(bytes) = bytes else { continue };
            let path = dir.join(format!("{}{suffix}", self.name));
            fs::write(&path, bytes)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        }
        Ok(())
    }
}
