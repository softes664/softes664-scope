// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the comparison takes of one of the two captures: its frames to compare, which of them are
//! judged (TOR-TXCAP-119, 130), and its gaps (`gaps.rs`).

use scope_decode::frame::{ETH_HDR, ETH_SRC};
use scope_decode::table::{Table, VlDef};

use super::gaps::{self, Gap};
use crate::checks::{Destinations, source};
use crate::cli::Net;
use crate::host::{HostClock, Interval};
use crate::out::Place;
use crate::pcapng::{Capture, Record};

/// The most the two copies of a frame may lie apart in host time, ns: 0.5 ms (ARINC 664 P7,
/// 3.2.6.1) by a host clock off by 50 000 ppb.
pub(super) const MOST_APART_NS: i128 = 500_025;

/// Whether the frames of `vl` are to be compared: a transmit VL on both networks.
///
/// Implements: TOR-TXCAP-118, TOR-TXCAP-130
pub(super) fn is_compared(vl: &VlDef) -> bool {
    Net::ALL.iter().all(|net| vl.transmits_on(net.bit()))
}

/// The host time both captures cover.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommonTime {
    pub from_ns: i128,
    /// Not above `from_ns` when there is none.
    pub to_ns: i128,
}

impl CommonTime {
    /// That of the captures of the clocks `a` and `b`.
    ///
    /// Implements: TOR-TXCAP-119
    pub(super) fn of(a: &HostClock<'_>, b: &HostClock<'_>) -> CommonTime {
        let (a, b) = (a.covered(), b.covered());
        CommonTime {
            from_ns: a.low_ns.max(b.low_ns),
            to_ns: a.high_ns.min(b.high_ns),
        }
    }

    /// Whether a copy sent in time of a frame of the host times `frame` lies in it for certain.
    ///
    /// Implements: TOR-TXCAP-119
    fn holds_copy_of(&self, frame: Interval) -> bool {
        // Host times are far from the ends of 128 bits: nothing saturates.
        frame.low_ns.saturating_sub(MOST_APART_NS) >= self.from_ns
            && frame.high_ns.saturating_add(MOST_APART_NS) <= self.to_ns
    }
}

/// What a comparison takes of one capture.
#[derive(Debug)]
pub(super) struct Side<'c, 'a> {
    /// The network of the capture.
    pub net: Net,
    /// The capture itself.
    pub capture: &'c Capture<'a>,
    /// The number of its records that are no frames of the ES on this network.
    pub skipped: usize,
    /// The frames to compare, in file order.
    pub frames: Vec<Frame<'a>>,
    /// Its gaps with the link lost, in file order.
    pub gaps: Vec<Gap>,
}

/// A frame to compare: one of the ES of a transmit VL on both networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Frame<'a> {
    /// Its place in the failure lines.
    pub place: Place,
    /// The index in the table's VL records of its VL.
    pub vl: usize,
    /// Its sequence number, the last byte; `None` for a frame that ends with its Ethernet header or
    /// within it.
    pub number: Option<u8>,
    /// Its bytes from the destination MAC on, without the FCS.
    pub data: &'a [u8],
    /// The host times between which its first bit was on the wire.
    pub interval: Interval,
    /// It lies so far inside the common time that a copy sent in time does too.
    pub judged: bool,
}

/// The frames to compare of `capture`, that of network `net`, in file order, each with the index of
/// its VL in the records of `table`: what the ES sent there on a VL that is to be compared,
/// whatever its `EtherType`.
///
/// Implements: TOR-TXCAP-130
pub(super) fn to_compare<'c, 'a>(
    table: &Table,
    net: Net,
    capture: &'c Capture<'a>,
) -> impl Iterator<Item = (usize, &'c Record<'a>)> {
    let own = source(table.user_id, net);
    let destinations = Destinations::of(table, is_compared);
    let of_es = capture.records.iter().filter(move |r| is_sent_by(own, r));
    of_es.filter_map(move |r| Some((destinations.vl(r.data)?, r)))
}

/// Whether `record` has the source address `own`.
fn is_sent_by(own: [u8; 6], record: &Record<'_>) -> bool {
    record.data.get(ETH_SRC) == Some(own.as_slice())
}

impl<'c, 'a> Side<'c, 'a> {
    /// What the comparison takes of `capture`, that of network `net` with the clock `clock`: the
    /// frames to compare ([`to_compare`]) and the gaps between all the ES sent there.
    ///
    /// Implements: TOR-TXCAP-105, TOR-TXCAP-119, TOR-TXCAP-130
    pub(super) fn of(
        table: &Table,
        net: Net,
        capture: &'c Capture<'a>,
        clock: &HostClock<'_>,
        common: &CommonTime,
    ) -> Side<'c, 'a> {
        let own = source(table.user_id, net);
        let is_es = |r: &Record<'_>| is_sent_by(own, r);
        let frame = |(vl, r): (usize, &Record<'a>)| {
            let interval = clock.interval(r.stamp_ns);
            Frame {
                place: Place::compared(net, capture.resolution, r),
                vl,
                number: r.data.get(ETH_HDR..).and_then(<[u8]>::last).copied(),
                data: r.data,
                interval,
                judged: common.holds_copy_of(interval),
            }
        };
        Side {
            net,
            capture,
            skipped: capture.records.iter().filter(|r| !is_es(r)).count(),
            frames: to_compare(table, net, capture).map(frame).collect(),
            gaps: gaps::gaps(capture, clock, is_es),
        }
    }
}
