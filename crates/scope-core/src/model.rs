// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The run model: channels with their frames and VL rows and the facts of the files, made once at
//! load by [`Run::build`]. Nothing is judged.
//!
//! Time origin (`t_ns = 0`): the first frame of all channels.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;

use crate::console::Console;
use crate::frame::{self, is_sent_by};
pub use crate::frame::{Frame, FrameKind, Net, Proto, Unparsed};
use crate::table::{PERIOD_NS, Table};
use crate::text::fmt_diff;

mod build;
mod facts;
mod work;

pub use facts::{Fact, FactKind};

/// Where the board's Lb values come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LbSource {
    /// Typed in by hand: read from a file that says so, written by nothing now.
    Manual,
    /// Read from the console log.
    Console,
}

/// A time the board gave of itself: its Lb or `late_max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardTime {
    /// Its value, ns.
    Ns(i64),
    /// The file has a value outside -[`MAX_LIMIT_NS`]..=[`MAX_LIMIT_NS`] (it is corrupt).
    Unknown,
}

impl BoardTime {
    fn of(ns: i64) -> Self {
        if (-MAX_LIMIT_NS..=MAX_LIMIT_NS).contains(&ns) {
            Self::Ns(ns)
        } else {
            Self::Unknown
        }
    }

    /// Its value, ns; `None` for one that is unknown.
    #[must_use]
    pub fn ns(self) -> Option<i64> {
        match self {
            Self::Ns(ns) => Some(ns),
            Self::Unknown => None,
        }
    }

    /// The value as `fmt` writes it, or `unknown`.
    #[must_use]
    pub fn text(self, fmt: impl Fn(i64) -> String) -> String {
        self.ns().map_or_else(|| "unknown".into(), fmt)
    }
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
    /// The board's Lb of network A as the file has it, ns; to show it, take [`Self::lb`].
    pub lb_a_ns: Option<i64>,
    /// The board's Lb of network B, ns.
    pub lb_b_ns: Option<i64>,
    /// Where the Lb values come from.
    pub lb_source: Option<LbSource>,
    /// The board's `late_max` of network A as the file has it, ns; to show it, take
    /// [`Self::late_max`].
    pub late_max_a_ns: Option<i64>,
    /// The board's `late_max` of network B, ns.
    pub late_max_b_ns: Option<i64>,
    /// Expected periods of the run.
    pub periods: Option<u32>,
    /// Link speed, Mb/s, as the agent's note, the console log or the file's metadata has it.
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

    /// The board's Lb of `net`; `None` when the file has none.
    #[must_use]
    pub fn lb(&self, net: Net) -> Option<BoardTime> {
        let ns = match net {
            Net::A => self.lb_a_ns,
            Net::B => self.lb_b_ns,
        };
        ns.map(BoardTime::of)
    }

    /// How Lb is named to the user: as the board's, or as typed in by hand.
    #[must_use]
    pub fn lb_name(&self) -> &'static str {
        match self.lb_source {
            Some(LbSource::Manual) => "Lb (manual)",
            Some(LbSource::Console) | None => "Lb (board)",
        }
    }

    /// The board's `late_max` of `net`; `None` when the file has none.
    #[must_use]
    pub fn late_max(&self, net: Net) -> Option<BoardTime> {
        let ns = match net {
            Net::A => self.late_max_a_ns,
            Net::B => self.late_max_b_ns,
        };
        ns.map(BoardTime::of)
    }
}

/// Largest plausible Lb or `late_max`, ns (either sign): one table period.
pub const MAX_LIMIT_NS: i64 = PERIOD_NS;

/// One VL of a channel and its frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VlRow {
    /// VL number.
    pub vl_id: u16,
    /// BAG, ns; `None` for a VL not in the table.
    pub bag_ns: Option<i64>,
    /// Lmax; `None` for a VL not in the table.
    pub lmax: Option<u16>,
    /// Indices of the channel's frames of this VL, in time order.
    pub frames: Vec<u32>,
}

/// One capture interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Network of the channel; `None` when neither its file nor a frame names one.
    pub net: Option<Net>,
    /// Capture interface name.
    pub iface: String,
    /// Sorted by `t_ns`.
    pub frames: Vec<Frame>,
    /// VL rows of the channel.
    pub vls: Vec<VlRow>,
    /// Bytes of all frames (`Frame.bytes` ranges into it).
    pub data: Vec<u8>,
    /// Where the link of the port was lost, in the order of the file; empty when the file marks none.
    pub link_losses: Vec<LinkLoss>,
    /// The recording the frames were read from; `None` for a file of another kind.
    pub file: Option<RecordingFile>,
}

impl Channel {
    /// The frames of other traffic (no VL frames) per protocol, in protocol order.
    #[must_use]
    pub fn other_counts(&self) -> Vec<(Proto, usize)> {
        let mut counts: BTreeMap<Proto, usize> = BTreeMap::new();
        for f in &self.frames {
            if let FrameKind::Other(p) = f.kind {
                *counts.entry(p).or_default() += 1;
            }
        }
        counts.into_iter().collect()
    }

    /// How many of the frames could not be parsed.
    #[must_use]
    pub fn unparsed_frames(&self) -> usize {
        let unparsed = |f: &&Frame| matches!(f.kind, FrameKind::Unparsed(_));
        self.frames.iter().filter(unparsed).count()
    }

    /// How many of the frames the capture host sent.
    #[must_use]
    pub fn host_frames(&self) -> usize {
        self.frames.iter().filter(|f| f.from_host).count()
    }
}

/// A recording that was read, as the results of the analyzer name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingFile {
    /// Its path.
    pub path: PathBuf,
    /// The network of its name; `None` for one named otherwise.
    pub net: Option<Net>,
    /// SHA-256 of all its bytes.
    pub sha256: [u8; 32],
}

/// Losses of a port's link between two frames of its channel that follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkLoss {
    /// Time of the last frame before them; `None` when they came before the first frame.
    pub from_ns: Option<i64>,
    /// Time of the first frame after them; `None` when no frame came any more.
    pub to_ns: Option<i64>,
    /// How many.
    pub n: u64,
}

/// Latest capture stamp a frame may have, ns (2^62: year 2116 on the UTC clock); later frames
/// are left out of the run ([`FactKind::StampsDropped`]). With [`MIN_STAMP_NS`] it keeps the
/// difference of any two stamps inside `i64`.
pub const MAX_STAMP_NS: i64 = 1 << 62;

/// Earliest capture stamp a frame may have, ns (-2^61); see [`MAX_STAMP_NS`].
pub const MIN_STAMP_NS: i64 = -(1 << 61);

fn is_possible_stamp(stamp: i64) -> bool {
    (MIN_STAMP_NS..=MAX_STAMP_NS).contains(&stamp)
}

/// The port's clock against interface 0's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockOffset {
    /// The port's clock minus interface 0's, ns.
    pub offset_ns: i64,
    /// Error of `offset_ns` (either way), ns; `None` when it is too large for a number.
    pub error_ns: Option<i64>,
}

/// The channels of A and B lie on one clock, by the offsets of the port clocks; `Display` gives
/// `aligned ± 120 ns`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aligned {
    /// The largest error of an offset, ns; `None` when it is too large for a number.
    pub error_ns: Option<i64>,
}

impl fmt::Display for Aligned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.error_ns {
            Some(ns) => write!(f, "aligned \u{b1} {}", fmt_diff(ns)),
            None => f.write_str("aligned, error unknown"),
        }
    }
}

/// Frames of one capture interface as read from a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawChannel {
    /// Capture interface name.
    pub iface: String,
    /// Network of the interface, as its file names it; [`Self::find_net`] looks for one in the frames.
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
    /// channel of the run has one that can be right.
    pub clock: Option<ClockOffset>,
    /// Link losses of the port, in the order of the file: the stamp of the first frame after them,
    /// as in `stamps` (`None`: no frame came any more), and how many.
    pub losses: Vec<(Option<i64>, u64)>,
    /// Number of each frame in its file, from 1 ([`Self::push`] counts).
    pub records: Vec<u32>,
    /// The original length of each frame that its capture cut, by its index in `stamps`
    /// ([`Self::push_cut`]).
    pub cut: BTreeMap<usize, u32>,
    /// The recording the frames were read from; `None` for a file of another kind.
    pub file: Option<RecordingFile>,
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
        self.records
            .push(idx32(self.records.len()).saturating_add(1));
    }

    /// Adds a frame of `original` bytes captured at `stamp_ns`, of which its capture kept `bytes`.
    pub fn push_cut(&mut self, stamp_ns: i64, bytes: &[u8], original: u32) {
        if original as usize > bytes.len() {
            self.cut.insert(self.stamps.len(), original);
        }
        self.push(stamp_ns, bytes);
    }

    /// Gives a channel without a network the one that most of its frames name in their source MAC, A on
    /// a tie; it stays without one when no frame names any. A frame with an impossible stamp, which no
    /// run shows, does not count.
    pub fn find_net(&mut self) {
        if self.net.is_some() {
            return;
        }
        let (mut a, mut b) = (0_usize, 0_usize);
        let stamped = self.ranges.iter().zip(&self.stamps);
        for (range, _) in stamped.filter(|(_, stamp)| is_possible_stamp(**stamp)) {
            let bytes = self.data.get(range.clone()).unwrap_or(&[]);
            match frame::parse(bytes, 0, None).net {
                Some(Net::A) => a += 1,
                Some(Net::B) => b += 1,
                None => {}
            }
        }
        self.net = match (a, b) {
            (0, 0) => None,
            _ if b > a => Some(Net::B),
            _ => Some(Net::A),
        };
    }

    /// The stamps on interface 0's clock by `clock`, the port's offset; `None` when it moves one to an
    /// impossible time, so that it cannot be right. Frames sent by the host keep theirs: they come from
    /// another clock.
    fn on_common_clock(&self, clock: ClockOffset) -> Option<Vec<i64>> {
        let moved = |(stamp, range): (&i64, &Range<usize>)| {
            let bytes = self.data.get(range.clone()).unwrap_or(&[]);
            if self.mac.is_some_and(|mac| is_sent_by(bytes, mac)) {
                return Some(*stamp);
            }
            let stamp = stamp.checked_sub(clock.offset_ns);
            stamp.filter(|s| is_possible_stamp(*s))
        };
        self.stamps.iter().zip(&self.ranges).map(moved).collect()
    }

    /// Puts `stamps`, those of [`Self::on_common_clock`] by `clock`, in the place of the present ones.
    fn move_to_common_clock(&mut self, stamps: Vec<i64>, clock: ClockOffset) {
        self.stamps = stamps;
        // only a recorder marks losses, and it records no frame of the host
        for stamp in self.losses.iter_mut().filter_map(|(at, _)| at.as_mut()) {
            *stamp = stamp.saturating_sub(clock.offset_ns);
        }
    }

    /// Leaves out the frames stamped outside [`MIN_STAMP_NS`]..=[`MAX_STAMP_NS`] (their bytes
    /// stay in `data`), with the marks of the link losses before them; returns how many.
    fn drop_implausible_stamps(&mut self) -> u64 {
        let ok = |s: &i64| is_possible_stamp(*s);
        if self.stamps.iter().all(ok) {
            return 0;
        }
        (self.losses).retain(|(at, _)| at.as_ref().is_none_or(ok));
        let n = self.stamps.len();
        let kept: Vec<bool> = self.stamps.iter().map(ok).collect();
        let mut keep = kept.iter();
        self.ranges.retain(|_| keep.next() == Some(&true));
        let mut keep = kept.iter();
        self.records.retain(|_| keep.next() == Some(&true));
        self.stamps.retain(ok);
        (n - self.stamps.len()) as u64
    }
}

/// Capture statistics of one interface (the `stats` block of our file, or the end of a recording).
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
    /// Losses of the link; `None` when the file does not say.
    pub link_losses: Option<u64>,
    /// Frames the card found damaged at those losses; `None` when the file does not say.
    pub damaged: Option<u64>,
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
    /// Capture drops per interface, `A 0<sep>B unknown` (an interface without a network by its
    /// name); `unknown` alone when those of none are known.
    #[must_use]
    pub fn drops_text(&self, sep: &str) -> String {
        self.per_iface(sep, |i| i.drops.map(|n| n.to_string()))
            .unwrap_or_else(|| "unknown".into())
    }

    /// Losses of the link per interface, `A 0<sep>B 2 (3 damaged frames)`, as [`Self::drops_text`];
    /// `None` when those of none are known.
    #[must_use]
    pub fn link_text(&self, sep: &str) -> Option<String> {
        self.per_iface(sep, |i| {
            let n = i.link_losses?;
            Some(match i.damaged.unwrap_or(0) {
                0 => n.to_string(),
                1 => format!("{n} (1 damaged frame)"),
                damaged => format!("{n} ({damaged} damaged frames)"),
            })
        })
    }

    /// `value` of each interface after its name, `unknown` where it has none; `None` when it has none
    /// for any.
    fn per_iface(
        &self,
        sep: &str,
        value: impl Fn(&IfaceStats) -> Option<String>,
    ) -> Option<String> {
        let values: Vec<Option<String>> = self.ifaces.iter().map(value).collect();
        values.iter().any(Option::is_some).then(|| {
            let part = |(i, value): (&IfaceStats, &Option<String>)| {
                let name: &str = match i.net {
                    Some(net) => net.name(),
                    None => &i.iface,
                };
                format!("{name} {}", value.as_deref().unwrap_or("unknown"))
            };
            let parts: Vec<String> = self.ifaces.iter().zip(&values).map(part).collect();
            parts.join(sep)
        })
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
    /// What the files say of themselves, those of reading them first ([`Self::shown_facts`]).
    pub facts: Vec<Fact>,
    /// How well A and B lie on one clock; `None` when no offset puts them there
    /// ([`FactKind::ClocksApart`]) and when only one network has frames.
    pub aligned: Option<Aligned>,
    /// Capture statistics of our file; `None` for a run from an old trio (none recorded).
    pub stats: Option<RunStats>,
    /// The file the table was read from (the table file beside a recording or of a trio, or
    /// our file with its `table` block); `None` without one.
    pub table_file: Option<PathBuf>,
    /// SHA-256 of the bytes of the table, also when they are no usable table; `None` without them.
    pub table_sha256: Option<[u8; 32]>,
}

/// Link speed, Mb/s: the meta's, which is that of the capture, else the table header's.
fn speed_of(table: Option<&Table>, meta: &Meta) -> Option<u32> {
    let known = |s: &u32| *s > 0;
    let of_table = || table.map(|t| t.speed_mbps).filter(known);
    meta.speed_mbps.filter(known).or_else(of_table)
}

impl Run {
    /// Link speed, Mb/s: that of the capture (the agent's note, console `run speed`, tag 13), else the
    /// table header's.
    #[must_use]
    pub fn speed_mbps(&self) -> Option<u32> {
        speed_of(self.table.as_ref(), &self.meta)
    }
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
