// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The transmit ports of the VLs sent on a network, by the VL, the IP addresses and the UDP ports
//! of their frames.

use std::collections::BTreeMap;

use scope_decode::frame::{Addresses, UdpPorts};
use scope_decode::table::{DIR_TX, MODE_QUEUING, PortDef, Table};

use crate::cli::Net;

/// The first byte of the IP address of an End System (`10.<user_id>.<partition>`).
const ES_NET: u8 = 10;

/// The IP source and destination addresses of the frames of transmit port `port` of `table`: its
/// End System and partition, and [`PortDef::dst_ip`]; `None` for a port without a fixed
/// destination or of a VL the table does not hold.
pub(super) fn addresses(table: &Table, port: &PortDef) -> Option<Addresses> {
    let vl = table.vls.get(usize::from(port.vl))?;
    let source = source(table.user_id, port.partition);
    Some((source, port.dst_ip(vl.vl_id)?))
}

/// The IP address of partition `partition` of the End System `user_id`.
///
/// Implements: TOR-TXCAP-034
pub(in crate::checks) fn source(user_id: u16, partition: u8) -> [u8; 4] {
    let [high, low] = user_id.to_be_bytes();
    [ES_NET, high, low, partition]
}

/// The port the addresses and the UDP ports of a frame name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Named {
    /// Its `max_msg`.
    pub max_msg: u16,
    /// Whether it is a queuing port.
    pub queuing: bool,
    /// Its `sub_vl`.
    pub sub_vl: u8,
}

impl Named {
    /// Its `max_msg` as that of a set of this port alone.
    pub fn largest(self) -> Largest {
        Largest {
            any: self.max_msg,
            queuing: self.queuing.then_some(self.max_msg),
        }
    }
}

/// The largest `max_msg` of some ports, one at least.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Largest {
    /// That of all of them.
    pub any: u16,
    /// That of the queuing ones; `None` without one.
    pub queuing: Option<u16>,
}

/// The transmit ports of the VLs an End System sends on a network.
#[derive(Debug, Clone)]
pub(crate) struct Ports {
    /// By the VL record and the addresses: the largest `max_msg` of the ports.
    by_addresses: BTreeMap<(usize, Addresses), Largest>,
    /// By the VL record, the addresses and the UDP ports, which differ from port to port of a VL
    /// (TOR-TXCAP-096).
    by_quintuplet: BTreeMap<(usize, Addresses, UdpPorts), Named>,
    /// The sub-VLs of the ports of each VL record, rising, each once.
    cycles: BTreeMap<usize, Vec<u8>>,
}

impl Ports {
    /// Those of `table` on network `net`.
    pub fn new(table: &Table, net: Net) -> Ports {
        let sent = |p: &&PortDef| {
            let vl = table.vls.get(usize::from(p.vl));
            p.dir == DIR_TX && vl.is_some_and(|v| v.transmits_on(net.bit()))
        };
        let mut by_addresses: BTreeMap<(usize, Addresses), Largest> = BTreeMap::new();
        let mut by_quintuplet = BTreeMap::new();
        let mut cycles: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
        for port in table.ports.iter().filter(sent) {
            let (vl, sub_vl) = (usize::from(port.vl), port.sub_vl);
            let cycle = cycles.entry(vl).or_default();
            if let Err(at) = cycle.binary_search(&sub_vl) {
                cycle.insert(at, sub_vl);
            }
            let Some(addresses) = addresses(table, port) else {
                continue;
            };
            let named = Named {
                max_msg: port.max_msg,
                queuing: port.mode == MODE_QUEUING,
                sub_vl,
            };
            let one = named.largest();
            let largest = by_addresses.entry((vl, addresses)).or_insert(one);
            largest.any = largest.any.max(one.any);
            largest.queuing = largest.queuing.max(one.queuing);
            by_quintuplet.insert((vl, addresses, (port.src_udp, port.dst_udp)), named);
        }
        Ports {
            by_addresses,
            by_quintuplet,
            cycles,
        }
    }

    /// The sub-VLs of the ports of VL record `vl`, rising, each once: the order in which they take
    /// turns (TOR-TXCAP-101); none for a VL not sent on the network.
    pub fn cycle(&self, vl: usize) -> &[u8] {
        self.cycles.get(&vl).map_or(&[], Vec::as_slice)
    }

    /// Whether a port on VL record `vl` has `addresses`.
    pub fn carries(&self, vl: usize, addresses: Addresses) -> bool {
        self.by_addresses.contains_key(&(vl, addresses))
    }

    /// The largest `max_msg` of the ports of `addresses` on VL record `vl`; `None` without one.
    pub fn largest(&self, vl: usize, addresses: Addresses) -> Option<Largest> {
        self.by_addresses.get(&(vl, addresses)).copied()
    }

    /// The port of `addresses` and the UDP source and destination ports `udp` on VL record `vl`.
    pub fn by_quintuplet(&self, vl: usize, addresses: Addresses, udp: UdpPorts) -> Option<Named> {
        self.by_quintuplet.get(&(vl, addresses, udp)).copied()
    }
}
