// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The transmit ports of a network by the addresses and UDP ports of a frame.
//!
//! In the sample table each VL has one port of its index: VL 17 (10.1.2.1 to 224.224.0.17) also on
//! network B, VL 18 (10.1.2.2 to 10.3.4.5), VL 19 (10.1.2.3 to 224.224.0.19), the receive VL 20
//! and VL 21 (10.1.2.1 to 224.224.0.21) of network B only.

use scope_decode::table::{MODE_QUEUING, PortDef, Table};

use super::super::Ports;
use super::super::ports::{Named, addresses};
use super::{ADDR_17, ADDR_18, ADDR_19, VL17, VL18, VL19};
use crate::checks::testkit::{self, NETWORK_B_ONLY, RECEIVE_VL};
use crate::cli::Net;

#[test]
fn tor_txcap_034_a_vl_carries_the_addresses_of_its_own_ports_only() {
    let ports = Ports::new(&testkit::sample(), Net::A);
    let of_each = [ADDR_17, ADDR_18, ADDR_19];
    for vl in [VL17, VL18, VL19] {
        let carried = of_each.map(|a| ports.carries(vl, a));
        assert_eq!(carried, [VL17, VL18, VL19].map(|k| k == vl), "{vl}");
    }
}

#[test]
fn tor_txcap_034_the_source_and_the_destination_are_those_of_one_port() {
    let mut t = testkit::sample();
    let mut p = t.ports[0];
    (p.partition, p.src_udp) = (1, 1009);
    (p.dst_kind, p.dst_user_id, p.dst_partition) = (scope_decode::table::DST_UNICAST, 0x0708, 9);
    t.ports.push(p);
    let t = testkit::decoded(&t).table;
    let ports = Ports::new(&t, Net::A);
    let unicast = ([10, 1, 2, 1], [10, 7, 8, 9]);
    assert!(ports.carries(VL17, ADDR_17));
    assert!(ports.carries(VL17, unicast));
    for (at, byte) in [(0, 11), (1, 2), (2, 1), (3, 2)] {
        let (mut src, mut dst) = unicast;
        src[at] = byte;
        let other = ports.carries(VL17, (src, unicast.1));
        assert!(!other, "source byte {at}");
        dst[at] = byte;
        let other = ports.carries(VL17, (unicast.0, dst));
        assert!(!other, "destination byte {at}");
    }
}

#[test]
fn tor_txcap_034_receive_ports_and_the_vls_of_the_other_network_are_left_out() {
    let t = testkit::sample();
    let of_port = |port: usize| addresses(&t, &t.ports[port]).unwrap();
    let on_b = ([10, 1, 2, 1], [224, 224, 0, 21]);
    assert_eq!(of_port(NETWORK_B_ONLY), on_b);
    let a = Ports::new(&t, Net::A);
    assert!(a.carries(VL17, ADDR_17));
    assert!(!a.carries(RECEIVE_VL, of_port(RECEIVE_VL)));
    assert!(!a.carries(NETWORK_B_ONLY, on_b));
    // Network B has VL 17 and VL 21, not VL 18 and VL 19.
    let b = Ports::new(&t, Net::B);
    assert!(b.carries(VL17, ADDR_17));
    assert!(b.carries(NETWORK_B_ONLY, on_b));
    assert!(!b.carries(VL18, ADDR_18) && !b.carries(VL19, ADDR_19));
    assert!(!b.carries(RECEIVE_VL, of_port(RECEIVE_VL)));
}

/// The sample table with a queuing port of `max_msg` 30 on VL 17, of the addresses of its sampling
/// port of `max_msg` 40, to UDP 1009 to 2009.
fn two_modes() -> Table {
    let mut t = testkit::sample();
    t.ports.push(PortDef {
        max_msg: 30,
        depth: 1,
        mode: MODE_QUEUING,
        src_udp: 1009,
        dst_udp: 2009,
        ..t.ports[0]
    });
    testkit::decoded(&t).table
}

#[test]
fn tor_txcap_043_ports_of_the_same_addresses_give_the_largest_message_of_the_queuing_ones() {
    let largest = |t: &Table, vl, addresses| Ports::new(t, Net::A).largest(vl, addresses);
    let of = |t: &Table, vl, addresses| largest(t, vl, addresses)?.queuing;
    let mut t = two_modes();
    assert_eq!(of(&t, VL17, ADDR_17), Some(30));
    // Two queuing ports, in either order of the table.
    let port = PortDef {
        max_msg: 20,
        src_udp: 1010,
        ..t.ports[5]
    };
    t.ports.push(port);
    assert_eq!(of(&t, VL17, ADDR_17), Some(30));
    t.ports.swap(5, 6);
    assert_eq!(of(&t, VL17, ADDR_17), Some(30));
    let any = |vl, addresses| largest(&t, vl, addresses).map(|l| l.any);
    assert_eq!(any(VL17, ADDR_17), Some(40));
    assert_eq!((any(VL19, ADDR_19), any(VL17, ADDR_18)), (Some(200), None));
    // No queuing port, a queuing port alone, no port.
    assert_eq!(of(&t, VL18, ADDR_18), None);
    assert_eq!(of(&t, VL19, ADDR_19), Some(200));
    assert_eq!(of(&t, VL17, ADDR_18), None);
}

#[test]
fn tor_txcap_035_the_addresses_and_udp_ports_name_one_port() {
    let ports = Ports::new(&two_modes(), Net::A);
    for (udp, max_msg, queuing) in [((1001, 2001), 40, false), ((1009, 2009), 30, true)] {
        let named = Named {
            max_msg,
            queuing,
            sub_vl: 0,
        };
        assert_eq!(ports.by_quintuplet(VL17, ADDR_17, udp), Some(named));
    }
    // The ports of the two crossed, either one off, the addresses or the VL of another port.
    for (vl, addresses, udp) in [
        (VL17, ADDR_17, (1001, 2009)),
        (VL17, ADDR_17, (1009, 2001)),
        (VL17, ADDR_17, (1002, 2001)),
        (VL17, ADDR_17, (1001, 2002)),
        (VL17, ADDR_17, (2001, 1001)),
        (VL17, ADDR_18, (1001, 2001)),
        (VL18, ADDR_17, (1001, 2001)),
    ] {
        assert_eq!(
            ports.by_quintuplet(vl, addresses, udp),
            None,
            "{vl} {udp:?}"
        );
    }
}

#[test]
fn tor_txcap_100_the_addresses_and_udp_ports_name_the_sub_vl_of_the_port() {
    let t = testkit::sample_of_sub_vls(&[2, 0, 2]);
    let ports = Ports::new(&t, Net::A);
    // The ports of VL 19 are those of index 2, 5 and 6.
    for (src_udp, sub_vl) in [(3002, 2), (3005, 0), (3006, 2)] {
        let named = ports.by_quintuplet(VL19, ADDR_19, (src_udp, 2003));
        assert_eq!(named.map(|n| n.sub_vl), Some(sub_vl), "{src_udp}");
    }
    assert_eq!(ports.by_quintuplet(VL19, ADDR_19, (3003, 2003)), None);
}

#[test]
fn tor_txcap_101_the_cycle_of_a_vl_is_the_sub_vls_of_its_ports_in_rising_order() {
    for (sub_vls, cycle) in [
        (&[0][..], &[0][..]),
        (&[1, 1], &[1]),
        (&[1, 0], &[0, 1]),
        (&[2, 0, 2], &[0, 2]),
        (&[3, 1, 2, 0, 1], &[0, 1, 2, 3]),
    ] {
        let t = testkit::sample_of_sub_vls(sub_vls);
        let ports = Ports::new(&t, Net::A);
        assert_eq!(ports.cycle(VL19), cycle);
        assert_eq!((ports.cycle(VL17), ports.cycle(VL18)), (&[0][..], &[0][..]));
        // A receive VL and one of the other network have none.
        for vl in [RECEIVE_VL, NETWORK_B_ONLY] {
            assert_eq!(ports.cycle(vl), [], "{vl}");
        }
    }
}
