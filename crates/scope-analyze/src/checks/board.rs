// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The board frames of a capture: the records the End System sent, in file order (TOR-TXCAP-030),
//! each with its VL record (TOR-TXCAP-031). The capture has one receive queue, so the order of its
//! records is that on the wire, while two stamps may be swapped within their accuracy.
//!
//! [`select`] builds the [`Board`] once per run, before its limits.

use std::collections::BTreeMap;

use scope_decode::bytes::be16;
use scope_decode::frame::{
    DST_CONSTANT, DST_VL_ID, ETH_SRC, ETH_TYPE, ETHERTYPE_IPV4, SRC_MAC_CONST,
};
use scope_decode::table::{Table, VlDef};

use crate::cli::Net;
use crate::out::Place;
use crate::pcapng::{Capture, Record};

/// The UID of the check of which frames are board frames.
pub(super) const UID_030: u16 = 30;

/// The board frames of a capture and the number of its other records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Board<'a> {
    /// The board frames, in file order.
    pub frames: Vec<BoardFrame<'a>>,
    /// The number of the other records of the capture.
    pub skipped: usize,
    /// The destinations of the VLs the End System sends on the network.
    destinations: Destinations,
}

impl Board<'_> {
    /// The index in the table's VL records of the transmit VL of the network that the destination
    /// MAC of frame `data` names, whatever its `EtherType`; `None` when it names none or `data`
    /// ends within it.
    pub(super) fn destination_vl(&self, data: &[u8]) -> Option<usize> {
        self.destinations.vl(data)
    }
}

impl<'a> Board<'a> {
    /// The board frames of each VL that has one, by the index of its record, in file order.
    pub(super) fn by_vl(&self) -> BTreeMap<usize, Vec<&BoardFrame<'a>>> {
        let mut of_vls: BTreeMap<usize, Vec<&BoardFrame<'a>>> = BTreeMap::new();
        for frame in &self.frames {
            if let Some(vl) = frame.vl {
                of_vls.entry(vl).or_default().push(frame);
            }
        }
        of_vls
    }
}

/// The destination MACs of some VLs of a table: its constant, then the `vl_id`, most significant
/// byte first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Destinations {
    /// The table's constant.
    mac_const: [u8; 4],
    /// The index of the VL record of each `vl_id`.
    vls: BTreeMap<u16, usize>,
}

impl Destinations {
    /// Those of the VLs of `table`, whose `vl_id`s differ (TOR-TXCAP-096), that are `wanted`.
    pub(crate) fn of(table: &Table, wanted: impl Fn(&VlDef) -> bool) -> Destinations {
        let vls = table.vls.iter().enumerate();
        Destinations {
            mac_const: table.mac_const,
            vls: vls
                .filter(|(_, v)| wanted(v))
                .map(|(i, v)| (v.vl_id, i))
                .collect(),
        }
    }

    /// The VL record whose destination MAC frame `data` begins with.
    pub(crate) fn vl(&self, data: &[u8]) -> Option<usize> {
        if data.get(DST_CONSTANT)? != self.mac_const {
            return None;
        }
        self.vls.get(&be16(data, DST_VL_ID.start)?).copied()
    }

    /// The VL of the frame `data`: that of its destination when its `EtherType` is that of IPv4. A
    /// frame that fails 031 has none.
    ///
    /// Implements: TOR-TXCAP-031
    fn frame_vl(&self, data: &[u8]) -> Option<usize> {
        let ipv4 = be16(data, ETH_TYPE.start) == Some(ETHERTYPE_IPV4);
        self.vl(data).filter(|_| ipv4)
    }
}

/// One board frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardFrame<'a> {
    /// Its record, as the capture holds it.
    pub record: Record<'a>,
    /// Its place in the failure lines: record number and file stamp.
    pub place: Place,
    /// The index in the table's VL records of its VL, the transmit VL of the network its
    /// destination MAC names; `None` when it names none or the `EtherType` is not that of IPv4.
    pub vl: Option<usize>,
    /// The network whose address of the End System is its source.
    pub net: Net,
}

/// Selects the board frames of `capture` for `table`, in file order, each with its VL among the
/// transmit VLs of network `net`. They are the records of 12 bytes at least whose source MAC is an
/// address of the End System, on either network.
///
/// Implements: TOR-TXCAP-030
#[must_use]
pub fn select<'a>(table: &Table, capture: &Capture<'a>, net: Net) -> Board<'a> {
    let own = Net::ALL.map(|n| (n, source(table.user_id, n)));
    let destinations = Destinations::of(table, |v| v.transmits_on(net.bit()));
    let mut frames = Vec::new();
    for record in &capture.records {
        let src = record.data.get(ETH_SRC);
        let Some((sent_on, _)) = own.iter().find(|(_, mac)| src == Some(mac.as_slice())) else {
            continue;
        };
        frames.push(BoardFrame {
            record: record.clone(),
            place: Place::frame(capture.resolution, record),
            vl: destinations.frame_vl(record.data),
            net: *sent_on,
        });
    }
    Board {
        // The frames are some of the records.
        skipped: capture.records.len().saturating_sub(frames.len()),
        frames,
        destinations,
    }
}

/// The source MAC of the End System of `user_id` on network `net` (HLR-TX-015): 02:00:00, the
/// `user_id` most significant byte first, the `Interface_ID` in bits 7 to 5 and 5 zero bits.
#[must_use]
pub fn source(user_id: u16, net: Net) -> [u8; 6] {
    let [high, low] = user_id.to_be_bytes();
    let [a, b, c] = SRC_MAC_CONST;
    [a, b, c, high, low, net.interface_byte()]
}

#[cfg(test)]
mod tests;
