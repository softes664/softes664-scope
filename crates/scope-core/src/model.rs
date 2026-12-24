// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The run model: channels with their frames, VL rows with slots, the clock fit and the
//! warnings, computed once at load by [`Run::build`].
//!
//! Time origin (`t_ns = 0`): the displayed slot time of the run's first slot on the reference
//! channel (A when it has a schedule, else B; the stamps of two ports never order the channels,
//! and without [`RawChannel::clock`] they are not comparable at all); the run starts at the
//! reference channel's first frame, or earlier at the first frame of the other network's channel
//! when that one reaches an earlier schedule position by its SN-phased line; without a fit, the
//! first frame of the first channel ([`Run::origin_channel`] says which). A slot's `t_ns` is the
//! fitted line and the channel's reference in force there ([`crate::fit::Zero`]); for every matched
//! frame `frame.t_ns - slot.t_ns == late_ns`.

use std::ops::Range;
use std::path::PathBuf;

use crate::console::Console;
use crate::fit;
use crate::frame::is_sent_by;
pub use crate::frame::{Frame, FrameKind, Net, Proto, Unparsed};
use crate::jitter;
use crate::table::{Table, TableError};

mod build;
mod checks;
mod ends;
mod other;
mod parts;
mod schedule;
mod skew;
mod sn;
mod warning_key;
mod work;

pub use checks::field_bytes;
pub use ends::{End, Ends, Span};
pub use other::{other_counts, other_list};
pub use scope_decode::frame::{MIN_IP_TOTAL, MIN_WIRE_FRAME};
pub use skew::{COPY_WINDOW_NS, CopySkew, MAX_CLOCK_ERROR_NS, MAX_COPY_SKEW_NS};

/// Where the board's Lb values come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LbSource {
    /// Typed in by hand: read from a file that says so, written by nothing now.
    Manual,
    /// Read from the console log.
    Console,
}

/// Run values (the `meta` block of our file; from the console log for a trio).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    /// Start time, UTC ns.
    pub start_utc_ns: Option<i64>,
    /// Board name.
    pub board: Option<String>,
    /// Free note.
    pub note: Option<String>,
    /// Timer ticks per ms.
    pub tpm: Option<u32>,
    /// The board's Lb of network A, ns. Shown only: frames are judged against
    /// [`Run::allowed_jitter_ns`].
    pub lb_a_ns: Option<i64>,
    /// The board's Lb of network B, ns.
    pub lb_b_ns: Option<i64>,
    /// Where the Lb values come from.
    pub lb_source: Option<LbSource>,
    /// The board's `late_max` of network A, ns.
    pub late_max_a_ns: Option<i64>,
    /// The board's `late_max` of network B, ns.
    pub late_max_b_ns: Option<i64>,
    /// Expected periods of the run.
    pub periods: Option<u32>,
    /// Link speed, Mb/s (used when there is no table).
    pub speed_mbps: Option<u32>,
    /// The run came from an old trio (read directly, or packed into our file): it has no
    /// capture statistics, so drops are not shown at all.
    pub from_trio: bool,
}

impl Meta {
    /// Run values of a console log (Lb source: console).
    #[must_use]
    pub fn from_console(c: &Console) -> Self {
        Self {
            tpm: c.tpm,
            lb_a_ns: c.a.lb_ns,
            lb_b_ns: c.b.lb_ns,
            lb_source: Some(LbSource::Console),
            late_max_a_ns: c.a.late_max_ns,
            late_max_b_ns: c.b.late_max_ns,
            periods: c.periods,
            speed_mbps: c.speed_mbps,
            ..Self::default()
        }
    }

    /// The board's Lb of `net`, ns.
    #[must_use]
    pub fn lb_ns(&self, net: Net) -> Option<i64> {
        match net {
            Net::A => self.lb_a_ns,
            Net::B => self.lb_b_ns,
        }
    }

    /// How Lb is named to the user: as the board's, or as typed in by hand.
    #[must_use]
    pub fn lb_name(&self) -> &'static str {
        match self.lb_source {
            Some(LbSource::Manual) => "Lb (manual)",
            Some(LbSource::Console) | None => "Lb (board)",
        }
    }

    /// The board's `late_max` of `net`, ns.
    #[must_use]
    pub fn late_max_ns(&self, net: Net) -> Option<i64> {
        match net {
            Net::A => self.late_max_a_ns,
            Net::B => self.late_max_b_ns,
        }
    }

    /// Sets each Lb and `late_max` outside -[`MAX_LIMIT_NS`]..=[`MAX_LIMIT_NS`] (a corrupt
    /// `meta` block or console line) to unknown; returns whether any was.
    fn drop_implausible_limits(&mut self) -> bool {
        let mut dropped = false;
        for v in [
            &mut self.lb_a_ns,
            &mut self.lb_b_ns,
            &mut self.late_max_a_ns,
            &mut self.late_max_b_ns,
        ] {
            if v.is_some_and(|ns| !(-MAX_LIMIT_NS..=MAX_LIMIT_NS).contains(&ns)) {
                *v = None;
                dropped = true;
            }
        }
        dropped
    }
}

/// Largest plausible Lb or `late_max`, ns (either sign): one table period. Larger values (a
/// corrupt file) are taken as unknown ([`WarningKind::LimitsImplausible`]); they would push
/// the run's end out of any time range.
pub const MAX_LIMIT_NS: i64 = fit::PERIOD_NS;

/// The clock fit of a channel. After a restart of the End System, offset, drift and entry are those
/// of the first part of the channel with a fit, and the spread is the widest of all its parts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Stamp of the displayed slot time of table time 0 (period 0, 0 us) on the channel's own
    /// port clock, ns. Two channels' values are comparable only through [`RawChannel::clock`].
    pub offset_ns: i64,
    /// `(b - 1) * 1e6`.
    pub drift_ppm: f64,
    /// Widest range of the frames that keep one reference of the channel, ns: late and early frames
    /// are left out.
    pub spread_ns: i64,
    /// Table entry of the channel's first matched frame (the anchor on the reference channel).
    pub entry: u16,
}

/// A schedule slot of one VL row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// Displayed (shifted) fitted time, ns.
    pub t_ns: i64,
    /// Period of the slot, from 0.
    pub period: u32,
    /// Index of the table entry.
    pub entry: u16,
    /// Index of the matched frame in the channel.
    pub frame: Option<u32>,
    /// An empty slot outside the channel's traffic: not drawn, no warning; kept so indices stay.
    pub outside: bool,
}

/// One VL of a channel: its slots (table VLs on this network) and its frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VlRow {
    /// VL number.
    pub vl_id: u16,
    /// BAG, ns (0 for a VL not in the table).
    pub bag_ns: i64,
    /// Lmax (0 for a VL not in the table).
    pub lmax: u16,
    /// Slots of the VL on this network, in time order.
    pub slots: Vec<Slot>,
    /// Indices of the channel's frames of this VL, in time order.
    pub frames: Vec<u32>,
}

/// One capture interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Network of the channel.
    pub net: Net,
    /// Capture interface name.
    pub iface: String,
    /// `None` with fewer than 2 matched frames (or without a table).
    pub fit: Option<Fit>,
    /// Sorted by `t_ns`.
    pub frames: Vec<Frame>,
    /// VL rows of the channel.
    pub vls: Vec<VlRow>,
    /// Bytes of all frames (`Frame.bytes` ranges into it).
    pub data: Vec<u8>,
    /// The channel on the other network that `Frame.twin` indexes into; `None` when no twins
    /// were computed (one network captured, same network, no table, phase ambiguous).
    pub twins: Option<usize>,
    /// When the channel received frames, and what its ends leave without a warning.
    pub ends: Ends,
}

/// The caveat on host frames: their stamps may come from another clock than the capture's.
pub const HOST_CAVEAT: &str = "stamps may use another clock";

/// What a warning is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningKind {
    /// A source MAC named no network; the interface network was used (once per run).
    NetworkFromInterface,
    /// Frames whose source MAC names the other network than the rest of their port's: on the
    /// first of them (once per channel).
    NetworksMixed {
        /// Frames of the other network on the port.
        frames: u32,
    },
    /// A port set as one network in the capture whose frames name the other: cables or ports
    /// swapped (once per channel; the channel takes the frames' network).
    PortNetworkDiffers {
        /// The network the capture set for the port.
        port: Net,
    },
    /// A message cut by a new offset 0, open at the end or without its first fragment; not one
    /// that an end of the channel's recording cut ([`Ends::cut`]).
    IncompleteMessage,
    /// No link speed: frames drawn 2 px wide.
    SpeedUnknown,
    /// Console log without a `run` line or with `tpm` 0.
    ConsoleUnusable,
    /// Fewer than 2 matched frames on a channel: no clock fit.
    NoFit,
    /// A channel phased by SN identity with the reference channel (A when it has a schedule,
    /// else B; stamps never order the channels) paired no frame with it within half an SN
    /// cycle, or its pairs disagree (a slope far from 1): own anchor, no twins.
    PhaseAmbiguous,
    /// A slot filled on the other network and empty on this one (VL on both networks); not one
    /// beyond an end of this channel ([`Ends::slots`]).
    CopyMissing,
    /// The two copies of a frame are more than [`MAX_COPY_SKEW_NS`] apart; on the later copy.
    CopySkew,
    /// The two copies of a frame, paired by VL, IPv4 identification and fragment offset, carry
    /// different SNs: redundancy management (ARINC 664 P7-1, 3.2.6.2.2), which tells copies by
    /// their SN, takes them for two frames. One per stretch of such pairs of a VL, on the copy of
    /// its first pair without an SN warning of its own; on the later copy when both or neither
    /// have one (on A when they are at the same time).
    CopySnDiffers,
    /// A frame that the receiver's integrity checking (ARINC 664 P7-1, 3.2.6.2.1) discards: its
    /// SN is not 0 and not one or two after `psn`, the SN of the previous frame of its VL on its
    /// channel.
    SnRejected {
        /// SN of the previous frame of the VL on the channel.
        psn: u8,
    },
    /// A frame with SN 0 that is not the first of its VL on its channel: the sender restarted
    /// (P7-1, 3.2.6.1), or wrapped to 0 instead of 1.
    SnRestart,
    /// A frame under [`MIN_WIRE_FRAME`] bytes with its FCS, which a switch discards (P7-1,
    /// 4.1.1.2 and 4.2.1).
    FrameShort,
    /// A frame longer with its FCS than the Lmax of its VL in the table, which a switch discards
    /// (P7-1, 3.3.3.1, 4.1.1.2 and 4.2.1).
    FrameLong {
        /// Lmax of the VL, bytes.
        lmax: u16,
    },
    /// A constant field of the source MAC is wrong (P7-1, 3.2.5.2): its first three bytes are
    /// not `02:00:00`, or one of the low five bits of its last byte is set.
    SourceMac {
        /// The source MAC.
        mac: [u8; 6],
    },
    /// The IPv4 header checksum is wrong (RFC 791, 3.1; P7-1, Table 2-3).
    IpChecksum {
        /// The checksum in the header.
        found: u16,
        /// The checksum the header should have.
        expected: u16,
    },
    /// The IPv4 total length does not match the frame: under [`MIN_IP_TOTAL`] (P7-1,
    /// 3.3.3.2.1), or not the bytes up to the SN; a smaller one is right only in a frame of
    /// [`MIN_WIRE_FRAME`] bytes, which may be padded.
    IpLength {
        /// The total length in the header.
        total: u16,
        /// Bytes of the frame from the IPv4 header up to the SN.
        room: u32,
    },
    /// The IPv4 destination is that of no transmit port of the VL in the table (P7-1, 3.4.1.4.2
    /// and 3.4.1.5.1); held against the ports the frame's UDP ports fit, or against all of the VL
    /// when they fit none.
    IpDestination {
        /// The IPv4 destination.
        addr: [u8; 4],
    },
    /// The UDP source and destination ports together are those of no transmit port of the VL in
    /// the table (P7-1, 3.4.1.5.1); of a SAP port only the source port is compared, as the
    /// partition gives the destination (3.4.1.5.2).
    UdpPorts,
    /// A slot without a frame.
    Missing,
    /// A frame without a slot.
    Unmatched,
    /// Lateness above the allowed jitter of the network ([`Run::allowed_jitter_ns`]).
    Late,
    /// A frame that could not be parsed.
    Unparsed,
    /// A frame that is not VL traffic (ARP, other IPv4, TFTP, ...): one per frame, named by
    /// its protocol in the summary; [`other_counts`] gives the totals.
    Other,
    /// A frame sent by the capturing host (its port's MAC as source): one per frame; its stamps
    /// may come from another clock than the board's.
    HostFrame,
    /// No table: channels only, no slots.
    NoTable,
    /// The table cannot be read ([`Run::table_file`] names its file): channels only, no slots.
    TableUnusable(TableError),
    /// No console log: the board's Lb and `late_max` unknown.
    NoConsole,
    /// The expected period count (console `periods`, `meta` tag 12) is more than the run can be
    /// given slots for ([`fit::period_limit`]: `limit`): not used, the slots cover the capture
    /// only and slots after the last frame are not shown as missing.
    PeriodsDropped {
        /// Expected period count.
        periods: u32,
        /// Most periods the run can be given slots for.
        limit: u32,
    },
    /// The file ends inside a record or block; `frames` were read.
    FileTruncated {
        /// Frames read before the cut.
        frames: u64,
    },
    /// The capture dropped `n` frames on the warning's network (`stats` block); about the
    /// whole run, red.
    Drops {
        /// Frames dropped.
        n: u64,
    },
    /// The file does not say how many frames the capture dropped, so nobody can tell whether any
    /// was lost: no check was done. About the whole file, or one per port without a count, on the
    /// port's network when that is known.
    DropsUnknown {
        /// Other ports of the file have a count.
        partly: bool,
    },
    /// `n` frames stamped outside [`MIN_STAMP_NS`]..=[`MAX_STAMP_NS`] (a corrupt file) were
    /// left out of the run: their slot times would overflow.
    StampsDropped {
        /// Frames left out.
        n: u64,
    },
    /// The offsets of the port clocks recorded in the file are not used: the error of one is above
    /// [`MAX_CLOCK_ERROR_NS`]. The stamps stay on each port's own clock.
    ClockOffsetUnusable {
        /// The largest error of an offset, ns.
        error_ns: i64,
    },
    /// The time between the copies on A and B was not checked against [`MAX_COPY_SKEW_NS`]: the
    /// file holds no offset between the port clocks ([`Run::lacks_clocks`]). Not beside
    /// [`Self::ClockOffsetUnusable`], which says the same.
    CopySkewUnchecked,
    /// An Lb or `late_max` beyond [`MAX_LIMIT_NS`] (a corrupt `meta` block or console line): taken
    /// as unknown.
    LimitsImplausible,
    /// No frame on any channel: no time base, so no slots (none are invented); `periods` is the
    /// expected period count when known. About the whole run, red.
    NoFrames {
        /// Expected period count, when known.
        periods: Option<u32>,
    },
}

impl WarningKind {
    /// Short text of the kind (`late`, `table unusable: …`), the same in the CLI and the GUI.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::NetworkFromInterface => "network from the interface".into(),
            Self::NetworksMixed { frames } => {
                format!("{frames} frames of the other network on the port")
            }
            Self::PortNetworkDiffers { port } => {
                let other = if port == Net::A { Net::B } else { Net::A };
                format!(
                    "port set as network {}, frames name {}",
                    port.name(),
                    other.name()
                )
            }
            Self::IncompleteMessage => "incomplete message".into(),
            Self::SpeedUnknown => "link speed unknown".into(),
            Self::ConsoleUnusable => "console log unusable".into(),
            Self::NoFit => "no clock fit".into(),
            Self::PhaseAmbiguous => "phase ambiguous".into(),
            Self::CopyMissing => "copy missing".into(),
            Self::CopySkew => "copies too far apart".into(),
            Self::CopySnDiffers => "copies with different SNs".into(),
            Self::SnRejected { .. } => "SN outside the receiver's window".into(),
            Self::SnRestart => "SN restarted at 0".into(),
            Self::FrameShort => format!("frame under {MIN_WIRE_FRAME} bytes"),
            Self::FrameLong { .. } => "frame over Lmax".into(),
            Self::SourceMac { .. } => "wrong constant field in the source MAC".into(),
            Self::IpChecksum { .. } => "wrong IPv4 header checksum".into(),
            Self::IpLength { .. } => "IPv4 total length does not match the frame".into(),
            Self::IpDestination { .. } => "IPv4 destination not in the table".into(),
            Self::UdpPorts => "UDP ports not in the table".into(),
            Self::Missing => "missing".into(),
            Self::Unmatched => "unmatched".into(),
            Self::Late => "late".into(),
            Self::Unparsed => "unparsed".into(),
            Self::Other => "other traffic".into(),
            Self::HostFrame => format!("sent by the capture host ({HOST_CAVEAT})"),
            Self::NoTable => "no table".into(),
            Self::TableUnusable(e) => format!("table unusable: {e}"),
            Self::NoConsole => "no console log".into(),
            Self::PeriodsDropped { periods, limit } => {
                format!(
                    "expected {periods} periods not used (limit {limit}): slots up to the last frame"
                )
            }
            Self::FileTruncated { frames } => format!("file truncated after {frames} frames"),
            Self::Drops { n } => format!("dropped {n} frames"),
            Self::DropsUnknown { partly: false } => {
                "lost frames unknown: the file has no counts".into()
            }
            Self::DropsUnknown { partly: true } => {
                "lost frames unknown: no count for this port".into()
            }
            Self::StampsDropped { n } => format!("{n} frames with implausible stamps left out"),
            Self::ClockOffsetUnusable { error_ns } => {
                format!(
                    "port clock offset not usable (error {}.{:03} us)",
                    error_ns / 1_000,
                    error_ns % 1_000
                )
            }
            Self::CopySkewUnchecked => {
                "A/B skew not checked: no offset between the port clocks".into()
            }
            Self::LimitsImplausible => "implausible Lb or late_max: unknown".into(),
            Self::NoFrames { periods: None } => "no frames captured".into(),
            Self::NoFrames { periods: Some(p) } => {
                format!("no frames captured ({p} periods expected)")
            }
        }
    }
}

/// A warning of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Warning {
    /// What the warning is about.
    pub kind: WarningKind,
    /// `None` for a warning about the whole run.
    pub net: Option<Net>,
    /// Index of the channel in [`Run::channels`]; `None` for a warning about the whole run or
    /// a network without a channel (`Drops`, `DropsUnknown`).
    pub channel: Option<usize>,
    /// Time on the axis, ns (0 for a warning about the whole run or channel).
    pub t_ns: i64,
    /// Index of the frame in its channel.
    pub frame: Option<u32>,
    /// `(VL row, slot index)` of the empty slot of `Missing` and `CopyMissing`.
    pub slot: Option<(u16, u32)>,
    /// `(channel, frame)` on the other network: for `CopyMissing` the frame whose copy is missing
    /// here, for `CopySkew` the earlier copy.
    pub other: Option<(usize, u32)>,
}

impl Warning {
    /// A warning about the whole run.
    #[must_use]
    pub fn run(kind: WarningKind) -> Self {
        Self {
            kind,
            net: None,
            channel: None,
            t_ns: 0,
            frame: None,
            slot: None,
            other: None,
        }
    }

    /// A warning about network `net` (no channel, no time): `Drops`, `DropsUnknown`.
    #[must_use]
    pub fn net(kind: WarningKind, net: Option<Net>) -> Self {
        Self {
            net,
            ..Self::run(kind)
        }
    }

    /// A warning on channel `c` (on `net`) at `t_ns`, about `frame` when given.
    #[must_use]
    pub fn at(kind: WarningKind, net: Net, c: usize, t_ns: i64, frame: Option<u32>) -> Self {
        Self {
            net: Some(net),
            channel: Some(c),
            t_ns,
            frame,
            ..Self::run(kind)
        }
    }

    /// `ConsoleUnusable` when the console log has no usable `run` line.
    #[must_use]
    pub fn console(c: &Console) -> Option<Self> {
        c.unusable.then(|| Self::run(WarningKind::ConsoleUnusable))
    }
}

/// Latest capture stamp a frame may have, ns (2^62: year 2116 on the UTC clock); later frames
/// are left out of the run ([`WarningKind::StampsDropped`]). With [`MIN_STAMP_NS`] it keeps the
/// difference of any two stamps, and slot times over [`fit::MAX_PERIODS`], inside `i64`.
pub const MAX_STAMP_NS: i64 = 1 << 62;

/// Earliest capture stamp a frame may have, ns (-2^61); see [`MAX_STAMP_NS`].
pub const MIN_STAMP_NS: i64 = -(1 << 61);

/// The port's clock against interface 0's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockOffset {
    /// The port's clock minus interface 0's, ns.
    pub offset_ns: i64,
    /// Error of `offset_ns` (either way), ns.
    pub error_ns: i64,
}

/// Frames of one capture interface as read from a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawChannel {
    /// Capture interface name.
    pub iface: String,
    /// Network of the interface, used when a source MAC names none.
    pub net: Option<Net>,
    /// Capture stamp of each frame, ns.
    pub stamps: Vec<i64>,
    /// Range of each frame in `data` (`usize`: a channel's payload may pass 4 GiB).
    pub ranges: Vec<Range<usize>>,
    /// Bytes of all frames.
    pub data: Vec<u8>,
    /// MAC of the capturing port (`if_MACaddr`); frames sourced from it were sent by the host.
    pub mac: Option<[u8; 6]>,
    /// The port's clock against interface 0's; `None` when not known. Used only when every
    /// channel of the run has one.
    pub clock: Option<ClockOffset>,
}

impl RawChannel {
    /// An empty channel of interface `iface` on network `net`; add frames with [`Self::push`].
    #[must_use]
    pub fn new(iface: &str, net: Option<Net>) -> Self {
        Self {
            iface: iface.to_owned(),
            net,
            ..Self::default()
        }
    }

    /// Adds a frame captured at `stamp_ns` (capture clock).
    pub fn push(&mut self, stamp_ns: i64, bytes: &[u8]) {
        let start = self.data.len();
        self.data.extend_from_slice(bytes);
        let end = self.data.len();
        self.stamps.push(stamp_ns);
        self.ranges.push(start..end);
    }

    /// Puts the stamps on interface 0's clock by `clock`, the port's offset. Frames sent by the
    /// host keep theirs: they come from another clock. Saturating: a stamp that a corrupt offset
    /// moves out of range is left out by [`Self::drop_implausible_stamps`].
    fn move_to_common_clock(&mut self, clock: ClockOffset) {
        for (stamp, range) in self.stamps.iter_mut().zip(&self.ranges) {
            let bytes = self.data.get(range.clone()).unwrap_or(&[]);
            if !self.mac.is_some_and(|mac| is_sent_by(bytes, mac)) {
                *stamp = stamp.saturating_sub(clock.offset_ns);
            }
        }
    }

    /// Leaves out the frames stamped outside [`MIN_STAMP_NS`]..=[`MAX_STAMP_NS`] (their bytes
    /// stay in `data`); returns how many.
    fn drop_implausible_stamps(&mut self) -> u64 {
        let ok = |s: &i64| (MIN_STAMP_NS..=MAX_STAMP_NS).contains(s);
        if self.stamps.iter().all(ok) {
            return 0;
        }
        let n = self.stamps.len();
        let (stamps, ranges): (Vec<i64>, Vec<Range<usize>>) = self
            .stamps
            .iter()
            .zip(&self.ranges)
            .filter(|(s, _)| ok(s))
            .map(|(&s, r)| (s, r.clone()))
            .unzip();
        self.stamps = stamps;
        self.ranges = ranges;
        (n - self.stamps.len()) as u64
    }
}

/// Capture statistics of one interface (the `stats` block of our file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfaceStats {
    /// Capture interface name.
    pub iface: String,
    /// Network of the interface; `None` when unknown.
    pub net: Option<Net>,
    /// Frames written; `None` when unknown.
    pub frames: Option<u64>,
    /// Frames dropped by the capture; `None` when unknown.
    pub drops: Option<u64>,
}

/// Capture statistics of a run, per interface in interface id order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunStats {
    /// Statistics of each interface.
    pub ifaces: Vec<IfaceStats>,
    /// Stop time, UTC ns.
    pub stop_utc_ns: Option<i64>,
}

impl RunStats {
    /// Drops per interface: `(network, n)`; `None` when the drops of any interface are unknown.
    #[must_use]
    pub fn drops(&self) -> Option<Vec<(Option<Net>, u64)>> {
        self.ifaces
            .iter()
            .map(|i| Some((i.net, i.drops?)))
            .collect()
    }

    /// Capture drops per interface, `A 0<sep>B 5` (an interface without a network by its
    /// name), or `unknown` when the drops of any interface are unknown.
    #[must_use]
    pub fn drops_text(&self, sep: &str) -> String {
        let parts: Option<Vec<String>> = self
            .ifaces
            .iter()
            .map(|i| {
                let n = i.drops?;
                let name: &str = match i.net {
                    Some(net) => net.name(),
                    None => &i.iface,
                };
                Some(format!("{name} {n}"))
            })
            .collect();
        match parts {
            Some(p) if !p.is_empty() => p.join(sep),
            _ => "unknown".into(),
        }
    }
}

/// A loaded run.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Run values.
    pub meta: Meta,
    /// The configuration table; `None` without a usable one.
    pub table: Option<Table>,
    /// The first channel is A when present.
    pub channels: Vec<Channel>,
    /// Warnings of the run.
    pub warnings: Vec<Warning>,
    /// Capture statistics of our file; `None` for a run from an old trio (none recorded).
    pub stats: Option<RunStats>,
    /// The file the table was read from (a trio's table file, or our file with its `table`
    /// block); `None` without one.
    pub table_file: Option<PathBuf>,
    /// The channel whose first slot is time 0 (the reference channel, with a fit); `None`:
    /// time 0 is the first frame of the first channel with frames.
    pub origin_channel: Option<usize>,
    /// Time between the copies of the frames sent on both networks.
    pub copy_skew: CopySkew,
    /// The number of periods is known and used: it says what should be there, so what is missing is
    /// reported up to the ends of the run.
    pub periods_used: bool,
}

/// Link speed, Mb/s: the table header's, else the meta's.
fn speed_of(table: Option<&Table>, meta: &Meta) -> Option<u32> {
    table
        .map(|t| t.speed_mbps)
        .filter(|&s| s > 0)
        .or(meta.speed_mbps)
}

impl Run {
    /// Link speed, Mb/s: the table header's, else the meta's (console `run speed`, tag 13).
    #[must_use]
    pub fn speed_mbps(&self) -> Option<u32> {
        speed_of(self.table.as_ref(), &self.meta)
    }

    /// The allowed jitter on `net`, ns ([`crate::jitter`]): a frame that starts later than this
    /// after its slot is late, and the window drawn after a slot is this wide. `None` without a
    /// table and when the table gives no speed.
    #[must_use]
    pub fn allowed_jitter_ns(&self, net: Net) -> Option<i64> {
        self.table
            .as_ref()
            .and_then(|t| jitter::allowed_jitter_ns(t, net))
    }

    /// Number of warnings of `kind`.
    #[must_use]
    pub fn count(&self, kind: WarningKind) -> usize {
        self.warnings.iter().filter(|w| w.kind == kind).count()
    }

    /// Whether frames were received on both networks and the table sends a VL on both, but the
    /// clocks of the ports cannot be compared, so that the time between the copies is not checked.
    #[must_use]
    pub fn lacks_clocks(&self) -> bool {
        let received = |net: Net| {
            let mut of_net = self.channels.iter().filter(|c| c.net == net);
            of_net.any(|c| c.frames.iter().any(|f| !f.from_host))
        };
        self.copy_skew == CopySkew::NoClocks && received(Net::A) && received(Net::B)
    }

    /// Frames sent by the capturing host over all channels ([`Frame::from_host`]); the
    /// `HostFrame` warning is one per channel, its count is this.
    #[must_use]
    pub fn host_frames(&self) -> usize {
        self.channels
            .iter()
            .map(|c| c.frames.iter().filter(|f| f.from_host).count())
            .sum()
    }
}

/// `f64` ns rounded to `i64`.
#[allow(clippy::cast_possible_truncation)]
fn round(v: f64) -> i64 {
    v.round() as i64
}

/// A count or index as the `u32` of the model's indices (saturating: a run that big is not real).
#[must_use]
pub fn idx32(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

fn idx16(i: usize) -> u16 {
    u16::try_from(i).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests;
