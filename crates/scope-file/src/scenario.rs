// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Fault scenarios: a base schedule built from a configuration table with faults applied, as the
//! frames each network carries ([`Scenario::frames`]). The same frames make the sender's schedule
//! files and the recordings of the tests.
//!
//! The base schedule sends every TX entry of the table once per period for `periods` periods,
//! one frame per entry on each network the VL is on, the SN counting per VL and network from 0
//! (then 1 to 255, 255 wrapping to 1). Planned times count from T0, the start of the first
//! period.
//!
//! A scenario file (`scenarios.toml`, [`load`]) lists scenarios by ID and version, each with its
//! faults and what the analyzer is expected to find ([`Expected`]).
//!
//! The traffic generator's own scenario file, one scenario for the table given with it, is
//! [`Changes`]; [`generate`] makes its frames.

use std::fmt;
use std::ops::Range;

use scope_core::frame::{Net, SRC_NET_A, SRC_NET_AT, SRC_NET_B};
use scope_core::table::{self, NETWORK_A, NETWORK_B, PERIOD_NS, Table, TableError};
use scope_core::wire;
use scope_decode::bytes::be16;
use scope_decode::frame::IP_ID;

use crate::synth::{self, Data, Message, VlFrames};

mod change;
mod faults;
mod file;
mod moves;
mod write;

pub use change::{ChangeError, Changes, Generated, generate};
pub use faults::{Bytes, Fault, Nets};
pub use file::{Codes, Entry, Expected, FileError, FileErrorKind, load, parse};
pub use write::{port_traffic, write_files, write_schedule};

/// One frame a network carries in a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// Network that carries it.
    pub net: Net,
    /// Planned start of the frame (its preamble), ns from T0.
    pub t_ns: i64,
    /// Bytes sent, from the destination MAC on, without FCS.
    pub bytes: Vec<u8>,
    /// Sent with a wrong FCS instead of the one the card adds.
    pub bad_fcs: bool,
    /// VL the frame was built for (a `dst_vl` fault names another in its bytes).
    pub vl: u16,
    /// The message it was built to carry a part of, whatever a fault did to its bytes. Those that
    /// `extra` and `burst` add are numbered from 1, without regard to the messages of the base
    /// schedule; those after a `restart` go on from the ones before it.
    pub message: Message,
    /// Place of the frame among its VL's frames on its network in the base schedule, from 0;
    /// `None` for a frame a fault added, those sent again after a `restart` among them.
    pub nth: Option<u32>,
    /// When the base schedule sends the frame, ns from T0, whatever a fault did to `t_ns`: in the
    /// run of the End System it belongs to, so after a `restart` counted from the new start;
    /// `None` for a frame that `extra`, `burst`, `wrong_net` or `repeat` added.
    pub due_ns: Option<i64>,
    /// Run of the End System that sends the frame, from 0; each `restart` begins the next.
    pub run: u32,
}

impl Planned {
    /// The SN of the frame: its last byte.
    #[must_use]
    pub fn sn(&self) -> u8 {
        self.bytes[self.bytes.len() - 1]
    }

    /// The IPv4 identification of the frame.
    ///
    /// # Panics
    /// When the frame ends before it: the frames the generator builds hold their headers.
    #[must_use]
    pub fn ip_id(&self) -> u16 {
        field16(&self.bytes, IP_ID)
    }
}

/// The 16-bit field `range` of frame `b`.
///
/// # Panics
/// When `b` ends before it: the frames the generator builds hold their headers.
fn field16(b: &[u8], range: Range<usize>) -> u16 {
    be16(b, range.start).expect("a frame the generator built holds its headers")
}

/// How a fault touched a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The fault set its bytes or its FCS.
    Changed,
    /// The fault added it (a `restart`: sent it again).
    Added,
    /// The fault removed it.
    Removed,
    /// The fault moved it from `from_ns`.
    Moved {
        /// Planned time before the move, ns from T0.
        from_ns: i64,
    },
    /// Only its SN and IPv4 identification moved on past frames the fault added before it, or
    /// its SN counts on from a frame the fault renumbered (`sn_from`).
    Renumbered,
}

/// A frame a fault touched, as it stands after the fault (a removed one as it was).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touched {
    /// Index of the fault in [`Scenario::faults`].
    pub fault: usize,
    /// Network of the frame.
    pub net: Net,
    /// VL the frame was built for.
    pub vl: u16,
    /// SN of the frame.
    pub sn: u8,
    /// IPv4 identification of the frame: the fragments of one message share it.
    pub ip_id: u16,
    /// Run of the End System it belongs to ([`Planned::run`]).
    pub run: u32,
    /// Planned time, ns from T0.
    pub t_ns: i64,
    /// What the fault did to it.
    pub change: Change,
}

impl Touched {
    /// The frame `p` that the fault at index `fault` did `change` to.
    fn new(fault: usize, p: &Planned, change: Change) -> Self {
        Self {
            fault,
            net: p.net,
            vl: p.vl,
            sn: p.sn(),
            ip_id: p.ip_id(),
            run: p.run,
            t_ns: p.t_ns,
            change,
        }
    }
}

/// The frames of a scenario, the table they were built from and the frames its faults touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frames {
    /// Configuration table bytes with the `vl_networks` faults applied.
    pub table: Vec<u8>,
    /// Link speed of the table, Mb/s.
    pub speed_mbps: u32,
    /// Frames of network A in planned order, then those of B.
    pub planned: Vec<Planned>,
    /// Frames touched, in the order of the faults.
    pub touched: Vec<Touched>,
}

/// A base schedule and the faults applied to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    /// Configuration table bytes (`table::parse`).
    pub table: Vec<u8>,
    /// Schedule periods sent; a `restart` fault sends as many again.
    pub periods: u32,
    /// What the messages hold.
    pub data: Data,
    /// Faults, applied in this order (`vl_networks` first, to the table).
    pub faults: Vec<Fault>,
}

/// Why a scenario gives no frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenarioError {
    /// The table cannot be read.
    Table(TableError),
    /// The table gives no link speed.
    NoSpeed,
    /// A fault cannot be applied.
    Fault {
        /// Index of the fault in [`Scenario::faults`].
        fault: usize,
        /// Why.
        cause: Cause,
    },
    /// A frame of VL `vl` would start before T0.
    BeforeStart {
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its planned time, ns.
        t_ns: i64,
    },
    /// A frame is still on the wire when the next one starts.
    Overlap {
        /// Network of the frames.
        net: Net,
        /// The frame on the wire.
        first: Named,
        /// The next frame.
        next: Named,
    },
}

/// Why a fault cannot be applied; its text names no fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The table does not have the VL.
    NoVl {
        /// The VL named.
        vl: u16,
    },
    /// The network does not carry the frame.
    NoFrame {
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its place in the base schedule.
        nth: u32,
    },
    /// The frame has no UDP header (it is not the first fragment) and so no field of it to set.
    NoUdpHeader {
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its place in the base schedule.
        nth: u32,
    },
    /// The frame begins no message: it is a later fragment.
    NoMessage {
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its place in the base schedule.
        nth: u32,
    },
    /// The message of the new length takes another number of frames.
    OtherFrameCount {
        /// VL of the message.
        vl: u16,
        /// Frames the message has.
        has: usize,
        /// Frames the new length takes.
        needs: usize,
    },
    /// The bytes to write do not lie in the frame.
    PastEnd {
        /// Network of the frame.
        net: Net,
        /// The frame.
        frame: Named,
        /// Its bytes before the FCS.
        len: usize,
    },
    /// The bytes to write lie on the IPv4 header checksum, which is made anew after them.
    OnChecksum,
    /// A `restart` has one of `lost_net` and `lost` without the other.
    HalfLost,
    /// A field is out of its range.
    Field(
        /// Its name in the scenario file.
        &'static str,
    ),
}

impl Cause {
    /// The error that the fault at index `fault` cannot be applied because of this.
    fn of(self, fault: usize) -> ScenarioError {
        ScenarioError::Fault { fault, cause: self }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NoVl { vl } => write!(f, "VL {vl} is not in the table"),
            Self::NoFrame { net, vl, nth } => {
                write!(f, "network {} has no frame {nth} of VL {vl}", net.name())
            }
            Self::NoUdpHeader { net, vl, nth } => write!(
                f,
                "frame {nth} of VL {vl} on network {} has no UDP header",
                net.name()
            ),
            Self::NoMessage { net, vl, nth } => write!(
                f,
                "frame {nth} of VL {vl} on network {} begins no message",
                net.name()
            ),
            Self::OtherFrameCount { vl, has, needs } => write!(
                f,
                "a message of this length on VL {vl} takes {needs} frames, the one there has {has}"
            ),
            Self::PastEnd { net, frame, len } => write!(
                f,
                "network {}: {frame} has {len} bytes before its FCS, too few for this change",
                net.name()
            ),
            Self::OnChecksum => write!(
                f,
                "bytes 24 and 25, the IPv4 header checksum, need keep_checksum = true"
            ),
            Self::HalfLost => write!(f, "lost_net and lost go together"),
            Self::Field(field) => write!(f, "{field} out of range"),
        }
    }
}

/// A frame as an error names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named {
    /// VL of the frame.
    pub vl: u16,
    /// Its place in the base schedule, if it has one ([`Planned::nth`]).
    pub nth: Option<u32>,
    /// Its planned time, ns.
    pub t_ns: i64,
}

impl From<&Planned> for Named {
    fn from(p: &Planned) -> Self {
        Self {
            vl: p.vl,
            nth: p.nth,
            t_ns: p.t_ns,
        }
    }
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { vl, nth, t_ns } = self;
        match nth {
            Some(nth) => write!(f, "frame {nth} of VL {vl} at {t_ns} ns"),
            None => write!(f, "a frame of VL {vl} at {t_ns} ns"),
        }
    }
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Table(e) => write!(f, "table: {e}"),
            Self::NoSpeed => write!(f, "the table gives no link speed"),
            Self::Fault { fault, cause } => write!(f, "faults[{fault}]: {cause}"),
            Self::BeforeStart { net, vl, t_ns } => write!(
                f,
                "a frame of VL {vl} on network {} starts at {t_ns} ns, before T0",
                net.name()
            ),
            Self::Overlap { net, first, next } => write!(
                f,
                "network {}: {first} is still on the wire when the next one starts, {next}",
                net.name()
            ),
        }
    }
}

impl std::error::Error for ScenarioError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Table(e) => Some(e),
            _ => None,
        }
    }
}

impl Scenario {
    /// The table bytes with the `vl_networks` faults applied; errors as [`Self::frames`].
    fn edited_table(&self) -> Result<Vec<u8>, ScenarioError> {
        let t = table::parse(&self.table).map_err(ScenarioError::Table)?;
        let mut b = self.table.clone();
        for (fault, f) in self.faults.iter().enumerate() {
            if let Fault::VlNetworks { vl, networks } = *f {
                let i = t
                    .vls
                    .iter()
                    .position(|v| v.vl_id == vl)
                    .ok_or(Cause::NoVl { vl }.of(fault))?;
                if networks == 0 || networks & !(NETWORK_A | NETWORK_B) != 0 {
                    return Err(Cause::Field("networks").of(fault));
                }
                synth::set_vl_networks(&mut b, i, networks);
            }
        }
        Ok(b)
    }

    /// Builds the base schedule and applies the faults.
    ///
    /// # Errors
    /// [`ScenarioError::Table`] when the table cannot be read; [`ScenarioError::NoSpeed`] for a
    /// table without a link speed; [`ScenarioError::Fault`] with its [`Cause`] for a fault that
    /// cannot be applied, one that names a VL or a frame that does not exist among them; frames
    /// that start before T0 or overlap on the wire.
    pub fn frames(&self) -> Result<Frames, ScenarioError> {
        let bytes = self.edited_table()?;
        let table = table::parse(&bytes).map_err(ScenarioError::Table)?;
        let mut w = Work::new(table, self.periods, self.data)?;
        // a `vl_networks` fault's VL was checked by `edited_table`
        let others = self.faults.iter().enumerate();
        for (fault, f) in others.filter(|(_, f)| !matches!(f, Fault::VlNetworks { .. })) {
            // a `restart` and a `silent` name no VL
            let Some(vl) = f.vl() else { continue };
            if w.parsed.vl_by_id(vl).is_none() {
                return Err(Cause::NoVl { vl }.of(fault));
            }
        }
        for (i, f) in self.faults.iter().enumerate() {
            w.fault = i;
            faults::apply(&mut w, f)?;
        }
        w.finish(bytes)
    }
}

/// Length of `periods` schedule periods, ns.
fn run_ns(periods: u32) -> i64 {
    i64::from(periods) * PERIOD_NS
}

/// The numbers with which the messages of the ports of `t` go on after those of `sent`, by the index
/// of the port in the table: 1 for a port without one.
fn next_messages(t: &Table, sent: &[Planned]) -> Vec<u32> {
    let mut next = vec![1; t.ports.len()];
    for m in sent.iter().map(|p| p.message) {
        if let Some(n) = m.port.and_then(|port| next.get_mut(port)) {
            *n = m.n.saturating_add(1).max(*n);
        }
    }
    next
}

/// The base schedule of `t` over `periods` periods, its messages holding `data`; `first_n` has the
/// number of the first message of each port, by its index in the table.
fn base(t: &Table, periods: u32, data: Data, first_n: &[u32]) -> Vec<Planned> {
    let mut vls: Vec<VlFrames> = (0..t.vls.len())
        .map(|i| VlFrames::new(t, i, 0, data).with_first_n(first_n))
        .collect();
    let mut nth = vec![0u32; t.vls.len()];
    let mut tx: Vec<_> = t.tx_entries().map(|(_, e)| *e).collect();
    tx.sort_by_key(|e| e.time_us);
    let mut out = Vec::new();
    for p in 0..i64::from(periods) {
        for e in &tx {
            let i = usize::from(e.vl);
            let v = &t.vls[i];
            let t_ns = p * PERIOD_NS + i64::from(e.time_us) * 1000;
            let (f, message) = vls[i].next_frame(t);
            for net in [Net::A, Net::B] {
                if v.networks & net.bit() != 0 {
                    out.push(Planned {
                        net,
                        t_ns,
                        bytes: on_net(f.clone(), net),
                        bad_fcs: false,
                        vl: v.vl_id,
                        message,
                        nth: Some(nth[i]),
                        due_ns: Some(t_ns),
                        run: 0,
                    });
                }
            }
            nth[i] += 1;
        }
    }
    out
}

/// Frame `f` with its source MAC naming `net`.
fn on_net(mut f: Vec<u8>, net: Net) -> Vec<u8> {
    f[SRC_NET_AT] = match net {
        Net::A => SRC_NET_A,
        Net::B => SRC_NET_B,
    };
    f
}

/// Wire time of a frame of `len` bytes without FCS at `speed_mbps` (not 0), ns; a frame longer
/// than 65,535 bytes counts as 65,535.
fn wire_ns(len: usize, speed_mbps: u32) -> i64 {
    let len = u16::try_from(len).unwrap_or(u16::MAX);
    wire::wire_ns(len, Some(speed_mbps)).expect("a link speed, checked in Scenario::frames")
}

/// Index of VL `vl` in `t`.
fn vl_index(t: &Table, vl: u16) -> Option<usize> {
    t.vls.iter().position(|v| v.vl_id == vl)
}

/// The frames while the faults are applied.
struct Work {
    /// The table the frames were built from.
    parsed: Table,
    /// Periods of the base schedule.
    periods: u32,
    /// What the messages hold.
    data: Data,
    /// End of the last period planned, ns from T0.
    end_ns: i64,
    /// Run of the End System that sends the frames planned last.
    run: u32,
    frames: Vec<Planned>,
    touched: Vec<Touched>,
    /// Index of the fault being applied.
    fault: usize,
}

impl Work {
    /// The base schedule of `table` over `periods` periods, its messages holding `data`.
    fn new(table: Table, periods: u32, data: Data) -> Result<Self, ScenarioError> {
        if table.speed_mbps == 0 {
            return Err(ScenarioError::NoSpeed);
        }
        Ok(Self {
            frames: base(&table, periods, data, &next_messages(&table, &[])),
            periods,
            data,
            end_ns: run_ns(periods),
            run: 0,
            parsed: table,
            touched: Vec::new(),
            fault: 0,
        })
    }

    /// Index in `frames` of frame `nth` (base schedule) of VL `vl` on `net`.
    fn find(&self, net: Net, vl: u16, nth: u32) -> Result<usize, ScenarioError> {
        self.frames
            .iter()
            .position(|p| p.net == net && p.vl == vl && p.nth == Some(nth))
            .ok_or_else(|| self.refuse(Cause::NoFrame { net, vl, nth }))
    }

    /// Indices in `frames` of the `count` frames from frame `nth` (base schedule) of VL `vl` on
    /// `net` on, in the order of their `nth`.
    fn find_range(
        &self,
        net: Net,
        vl: u16,
        nth: u32,
        count: u32,
    ) -> Result<Vec<usize>, ScenarioError> {
        if count == 0 {
            return Err(self.field("count"));
        }
        // no frame is the `u32::MAX`-th, so a range past it ends in `NoFrame`
        let range = nth..nth.saturating_add(count);
        let frames = self.frames.iter().enumerate();
        let of_vl = frames.filter(|(_, p)| p.net == net && p.vl == vl);
        let mut found: Vec<(u32, usize)> = of_vl
            .filter_map(|(i, p)| Some((p.nth.filter(|n| range.contains(n))?, i)))
            .collect();
        found.sort_unstable();
        let mut there = found.iter().map(|&(n, _)| n);
        let missing = range.clone().find(|&n| there.next() != Some(n));
        if let Some(nth) = missing.or(range.is_empty().then_some(nth)) {
            return Err(self.refuse(Cause::NoFrame { net, vl, nth }));
        }
        Ok(found.into_iter().map(|(_, i)| i).collect())
    }

    /// Index of VL `vl` in the table.
    fn vl_index(&self, vl: u16) -> Result<usize, ScenarioError> {
        vl_index(&self.parsed, vl).ok_or_else(|| self.refuse(Cause::NoVl { vl }))
    }

    /// Indices in `frames` of VL `vl`'s frames on `net`, in planned order.
    fn vl_order(&self, net: Net, vl: u16) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.frames.len())
            .filter(|&i| self.frames[i].net == net && self.frames[i].vl == vl)
            .collect();
        v.sort_by_key(|&i| (self.frames[i].t_ns, i));
        v
    }

    /// Records that the current fault did `change` to frame `i`.
    fn touch(&mut self, i: usize, change: Change) {
        let touched = Touched::new(self.fault, &self.frames[i], change);
        self.touched.push(touched);
    }

    /// The error that the current fault cannot be applied because of `cause`.
    fn refuse(&self, cause: Cause) -> ScenarioError {
        cause.of(self.fault)
    }

    /// A field-out-of-range error of the current fault.
    fn field(&self, field: &'static str) -> ScenarioError {
        self.refuse(Cause::Field(field))
    }

    /// The frames in order ([`Self::put_in_order`]); `table` is the table bytes they were built from.
    fn finish(mut self, table: Vec<u8>) -> Result<Frames, ScenarioError> {
        self.put_in_order()?;
        Ok(Frames {
            table,
            speed_mbps: self.parsed.speed_mbps,
            planned: self.frames,
            touched: self.touched,
        })
    }

    /// Orders the frames by network and time and checks the frames of each network keep apart
    /// on the wire.
    fn put_in_order(&mut self) -> Result<(), ScenarioError> {
        self.frames.sort_by_key(|p| (p.net, p.t_ns));
        if let Some(p) = self.frames.iter().find(|p| p.t_ns < 0) {
            return Err(ScenarioError::BeforeStart {
                net: p.net,
                vl: p.vl,
                t_ns: p.t_ns,
            });
        }
        self.keep_apart()
    }

    /// Checks that the frames of each network, which are in the order of their times, keep apart on
    /// the wire.
    fn keep_apart(&self) -> Result<(), ScenarioError> {
        let speed = self.parsed.speed_mbps;
        for net in [Net::A, Net::B] {
            let of_net = || self.frames.iter().filter(|p| p.net == net);
            for (a, b) in of_net().zip(of_net().skip(1)) {
                // a frame whose end is past the last time an `i64` holds is still on the wire
                let end = a.t_ns.checked_add(wire_ns(a.bytes.len(), speed));
                if end.is_none_or(|end| end > b.t_ns) {
                    return Err(ScenarioError::Overlap {
                        net,
                        first: a.into(),
                        next: b.into(),
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
