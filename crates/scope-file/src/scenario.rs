// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Fault scenarios: a base schedule built from a configuration table with faults applied, as the
//! frames each network carries ([`Scenario::frames`]). The same frames make the sender's schedule
//! files and a synthetic capture.
//!
//! The base schedule sends every TX entry of the table once per period for `periods` periods,
//! one frame per entry on each network the VL is on, the SN counting per VL and network from 0
//! (then 1 to 255, 255 wrapping to 1). Planned times count from T0, the start of the first
//! period.
//!
//! A scenario file (`scenarios.toml`, [`load`]) lists scenarios by ID and version, each with its
//! faults and the warnings scope is expected to show.

use std::fmt;
use std::ops::Range;

use scope_core::fit::PERIOD_NS;
use scope_core::frame::{Net, SRC_NET_A, SRC_NET_AT, SRC_NET_B};
use scope_core::table::{self, NETWORK_A, NETWORK_B, Table, TableError};
use scope_core::wire;
use scope_decode::bytes::be16;
use scope_decode::frame::IP_ID;

use crate::synth::{self, VlFrames};

mod faults;
mod file;
mod moves;
mod write;

pub use faults::{Fault, Nets};
pub use file::{Entry, FileError, FileErrorKind, load, parse};
pub use write::{write_capture, write_files, write_schedule};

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
    /// Place of the frame among its VL's frames on its network in the base schedule, from 0;
    /// `None` for a frame a fault added, those sent again after a `restart` among them.
    pub nth: Option<u32>,
    /// When the base schedule sends the frame, ns from T0, whatever a fault did to `t_ns`: in the
    /// run of the End System it belongs to, so after a `restart` counted from the new start;
    /// `None` for a frame that `extra`, `burst` or `wrong_net` added.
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
    /// Fault `fault` names a VL the table does not have.
    NoVl {
        /// Index of the fault.
        fault: usize,
        /// The VL named.
        vl: u16,
    },
    /// Fault `fault` names a frame the network does not carry.
    NoFrame {
        /// Index of the fault.
        fault: usize,
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its place in the base schedule.
        nth: u32,
    },
    /// Fault `fault` sets a UDP field of a frame without a UDP header (not the first fragment).
    NoUdpHeader {
        /// Index of the fault.
        fault: usize,
        /// Network of the frame.
        net: Net,
        /// VL of the frame.
        vl: u16,
        /// Its place in the base schedule.
        nth: u32,
    },
    /// A field of fault `fault` is out of its range.
    Field {
        /// Index of the fault.
        fault: usize,
        /// The field's name in the scenario file.
        field: &'static str,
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
    /// A frame of VL `vl` is still on the wire when the next one, of VL `next_vl`, starts.
    Overlap {
        /// Network of the frames.
        net: Net,
        /// VL of the first frame.
        vl: u16,
        /// Planned time of the first frame, ns.
        t_ns: i64,
        /// VL of the next frame.
        next_vl: u16,
        /// Planned time of the next frame, ns.
        next_ns: i64,
    },
}

impl fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Table(e) => write!(f, "table: {e}"),
            Self::NoSpeed => write!(f, "the table gives no link speed"),
            Self::NoVl { fault, vl } => write!(f, "faults[{fault}]: VL {vl} is not in the table"),
            Self::NoFrame {
                fault,
                net,
                vl,
                nth,
            } => write!(
                f,
                "faults[{fault}]: network {} has no frame {nth} of VL {vl}",
                net.name()
            ),
            Self::NoUdpHeader {
                fault,
                net,
                vl,
                nth,
            } => write!(
                f,
                "faults[{fault}]: frame {nth} of VL {vl} on network {} has no UDP header",
                net.name()
            ),
            Self::Field { fault, field } => write!(f, "faults[{fault}]: {field} out of range"),
            Self::BeforeStart { net, vl, t_ns } => write!(
                f,
                "a frame of VL {vl} on network {} starts at {t_ns} ns, before T0",
                net.name()
            ),
            Self::Overlap {
                net,
                vl,
                t_ns,
                next_vl,
                next_ns,
            } => write!(
                f,
                "network {}: the frame of VL {vl} at {t_ns} ns is still on the wire when the \
                 frame of VL {next_vl} starts at {next_ns} ns",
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
                    .ok_or(ScenarioError::NoVl { fault, vl })?;
                if networks == 0 || networks & !(NETWORK_A | NETWORK_B) != 0 {
                    return Err(ScenarioError::Field {
                        fault,
                        field: "networks",
                    });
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
    /// table without a link speed; a fault naming a VL or frame that does not exist, a UDP field
    /// of a frame without UDP header or a field out of range (a `vl_networks` fault naming no
    /// network among them); frames that start before T0 or overlap on the wire.
    pub fn frames(&self) -> Result<Frames, ScenarioError> {
        let bytes = self.edited_table()?;
        let table = table::parse(&bytes).map_err(ScenarioError::Table)?;
        if table.speed_mbps == 0 {
            return Err(ScenarioError::NoSpeed);
        }
        // a `vl_networks` fault's VL was checked by `edited_table`
        let others = self.faults.iter().enumerate();
        for (fault, f) in others.filter(|(_, f)| !matches!(f, Fault::VlNetworks { .. })) {
            // a `restart` names no VL
            let Some(vl) = f.vl() else { continue };
            if table.vl_by_id(vl).is_none() {
                return Err(ScenarioError::NoVl { fault, vl });
            }
        }
        let mut w = Work {
            frames: base(&table, self.periods),
            periods: self.periods,
            end_ns: run_ns(self.periods),
            run: 0,
            parsed: table,
            touched: Vec::new(),
            fault: 0,
        };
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

/// The base schedule of `t` over `periods` periods.
fn base(t: &Table, periods: u32) -> Vec<Planned> {
    let mut vls: Vec<VlFrames> = (0..t.vls.len()).map(|i| VlFrames::new(t, i, 0)).collect();
    let mut nth = vec![0u32; t.vls.len()];
    let mut tx: Vec<_> = t.tx_entries().map(|(_, e)| *e).collect();
    tx.sort_by_key(|e| e.time_us);
    let mut out = Vec::new();
    for p in 0..i64::from(periods) {
        for e in &tx {
            let i = usize::from(e.vl);
            let v = &t.vls[i];
            let t_ns = p * PERIOD_NS + i64::from(e.time_us) * 1000;
            let f = vls[i].next_frame();
            for net in [Net::A, Net::B] {
                if v.networks & net.bit() != 0 {
                    out.push(Planned {
                        net,
                        t_ns,
                        bytes: on_net(f.clone(), net),
                        bad_fcs: false,
                        vl: v.vl_id,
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

/// The frames while the faults are applied.
struct Work {
    /// The table the frames were built from.
    parsed: Table,
    /// Periods of the base schedule.
    periods: u32,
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
    /// Index in `frames` of frame `nth` (base schedule) of VL `vl` on `net`.
    fn find(&self, net: Net, vl: u16, nth: u32) -> Result<usize, ScenarioError> {
        self.frames
            .iter()
            .position(|p| p.net == net && p.vl == vl && p.nth == Some(nth))
            .ok_or(ScenarioError::NoFrame {
                fault: self.fault,
                net,
                vl,
                nth,
            })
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
        let p = &self.frames[i];
        self.touched.push(Touched {
            fault: self.fault,
            net: p.net,
            vl: p.vl,
            sn: p.sn(),
            ip_id: p.ip_id(),
            run: p.run,
            t_ns: p.t_ns,
            change,
        });
    }

    /// A field-out-of-range error of the current fault.
    fn field(&self, field: &'static str) -> ScenarioError {
        ScenarioError::Field {
            fault: self.fault,
            field,
        }
    }

    /// Orders the frames by network and time and checks the frames of each network keep apart
    /// on the wire; `table` is the table bytes they were built from.
    fn finish(mut self, table: Vec<u8>) -> Result<Frames, ScenarioError> {
        let speed = self.parsed.speed_mbps;
        self.frames.sort_by_key(|p| (p.net, p.t_ns));
        if let Some(p) = self.frames.iter().find(|p| p.t_ns < 0) {
            return Err(ScenarioError::BeforeStart {
                net: p.net,
                vl: p.vl,
                t_ns: p.t_ns,
            });
        }
        for w in self.frames.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            // a frame whose end is past the last time an `i64` holds is still on the wire
            let end = a.t_ns.checked_add(wire_ns(a.bytes.len(), speed));
            if a.net == b.net && end.is_none_or(|end| end > b.t_ns) {
                return Err(ScenarioError::Overlap {
                    net: a.net,
                    vl: a.vl,
                    t_ns: a.t_ns,
                    next_vl: b.vl,
                    next_ns: b.t_ns,
                });
            }
        }
        Ok(Frames {
            table,
            speed_mbps: speed,
            planned: self.frames,
            touched: self.touched,
        })
    }
}

#[cfg(test)]
mod tests;
