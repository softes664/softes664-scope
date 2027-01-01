// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rules between the records (TOR-TXCAP-096 and 097), each on a valid table with one break and
//! its nearest accepted neighbour.
//!
//! The table of [`valid`] has the header of `tx_100` and records of its own: VL 0 (transmit, lmax
//! 200, BAG 64 ms, partition 1), VL 1 (transmit on network B only, BAG 128 ms), VL 2 (receive); a
//! port of each; the entries of a period at 0 (RX), 1000 (VL 0), 2000 (VL 1), 65 000 (VL 0) and
//! 90 000 us (RX).

use scope_decode::table::{
    ACT_RX, ACT_TX, DIR_RX, DIR_TX, DST_MULTICAST, DST_UNICAST, Entry, MODE_QUEUING, MODE_SAMPLING,
    MODE_SAP, NETWORK_A, NETWORK_B, NO_VL, PortDef, Table, TablePlace, VlDef, decode,
};

use super::{RuleKind as Kind, *};

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// The ports of [`valid`] on VL 0 and on VL 2.
const TX_PORT: usize = 0;
const RX_PORT: usize = 2;

/// The entries of [`valid`] of VL 0.
const FIRST: usize = 1;
const SECOND: usize = 3;

/// An entry at `time_us` that sends a frame of VL `vl`.
fn tx(time_us: u32, vl: u16) -> Entry {
    Entry {
        time_us,
        vl,
        action: ACT_TX,
    }
}

/// An entry at `time_us` that only raises the receive service.
fn rx(time_us: u32) -> Entry {
    Entry {
        time_us,
        vl: NO_VL,
        action: ACT_RX,
    }
}

/// The valid table of the tests.
fn valid() -> Table {
    let mut t = decode(TX100).unwrap().table;
    let vl = VlDef {
        vl_id: 17,
        lmax: 200,
        dir: DIR_TX,
        bag_ms: 64,
        networks: NETWORK_A,
        sub_vl_count: 2,
        src_partition: 1,
        rx_slots: 0,
        skew_max_ms: 0,
        integrity: 0,
        redundancy: 0,
    };
    let port = PortDef {
        max_msg: 153,
        depth: 0,
        vl: 0,
        src_udp: 1001,
        dst_udp: 2001,
        dst_user_id: 0,
        mode: MODE_SAMPLING,
        dir: DIR_TX,
        partition: 1,
        sub_vl: 0,
        dst_kind: DST_MULTICAST,
        dst_partition: 0,
        ..t.ports[0]
    };
    t.vls = vec![
        vl,
        VlDef {
            vl_id: 18,
            bag_ms: 128,
            networks: NETWORK_B,
            ..vl
        },
        VlDef {
            vl_id: 19,
            dir: DIR_RX,
            sub_vl_count: 0,
            src_partition: 0,
            rx_slots: 1,
            skew_max_ms: 1,
            integrity: 1,
            redundancy: 1,
            ..vl
        },
    ];
    t.ports = vec![
        port,
        PortDef { vl: 1, ..port },
        PortDef {
            vl: 2,
            dir: DIR_RX,
            src_udp: 0,
            ..port
        },
    ];
    t.entries = vec![rx(0), tx(1000, 0), tx(2000, 1), tx(65_000, 0), rx(90_000)];
    t
}

/// [`rules`] on [`valid`] after `edit`, as place and kind.
fn after(edit: impl FnOnce(&mut Table)) -> Vec<(TablePlace, Kind)> {
    let mut t = valid();
    edit(&mut t);
    rules(&t).into_iter().map(|d| (d.place, d.kind)).collect()
}

#[test]
fn tor_txcap_096_097_the_valid_tables_are_taken() {
    assert_eq!(after(|_| {}), []);
    assert_eq!(rules(&decode(TX100).unwrap().table), []);
}

#[test]
fn tor_txcap_096_a_vl_id_is_that_of_one_record() {
    // Also between a transmit and a receive VL.
    let want = (TablePlace::Vl(2), Kind::VlIdRepeated { other: 0 });
    assert_eq!(after(|t| t.vls[2].vl_id = 17), [want]);
    assert_eq!(after(|t| t.vls[2].vl_id = 16), []);
    let got = after(|t| t.vls.iter_mut().for_each(|v| v.vl_id = 5));
    let first = (TablePlace::Vl(1), Kind::VlIdRepeated { other: 0 });
    assert_eq!(got, [first, want]);
}

#[test]
fn tor_txcap_096_a_port_names_a_vl_of_its_direction() {
    let got = after(|t| t.ports[RX_PORT].vl = 0);
    assert_eq!(got, [(TablePlace::Port(2), Kind::PortDirection(0))]);
    // A transmit port besides those of the transmit VLs.
    let with = |vl| {
        after(|t| {
            let p = t.ports[TX_PORT];
            t.ports.push(PortDef {
                vl,
                dst_udp: 9,
                ..p
            });
        })
    };
    assert_eq!(with(2), [(TablePlace::Port(3), Kind::PortDirection(2))]);
    assert_eq!(with(1), []);
}

#[test]
fn tor_txcap_096_a_transmit_sampling_message_fits_one_frame() {
    // lmax 200: 153 bytes with the 47 of the headers, SN and FCS.
    let sized = |port: usize, mode, max_msg| {
        after(|t| (t.ports[port].mode, t.ports[port].max_msg) = (mode, max_msg))
    };
    assert_eq!(sized(TX_PORT, MODE_SAMPLING, 153), []);
    for max_msg in [154, u16::MAX] {
        let kind = Kind::SamplingMessage { max_msg, most: 153 };
        let got = sized(TX_PORT, MODE_SAMPLING, max_msg);
        assert_eq!(got, [(TablePlace::Port(0), kind)]);
    }
    // The least lmax: one frame of 17 bytes.
    let least = |max_msg| {
        after(|t| {
            t.vls[0].lmax = 64;
            t.ports[TX_PORT].max_msg = max_msg;
        })
    };
    assert_eq!(least(17), []);
    let (max_msg, most) = (18, 17);
    let kind = Kind::SamplingMessage { max_msg, most };
    assert_eq!(least(max_msg), [(TablePlace::Port(0), kind)]);
    // Neither a queuing port, whose message is fragmented, nor a receive port.
    assert_eq!(sized(TX_PORT, MODE_QUEUING, 154), []);
    assert_eq!(sized(RX_PORT, MODE_SAMPLING, 154), []);
}

#[test]
fn tor_txcap_096_a_transmit_port_has_the_partition_of_its_vl() {
    for partition in [0, 2] {
        let src_partition = 1;
        let kind = Kind::PortPartition {
            partition,
            src_partition,
        };
        let got = after(|t| t.ports[TX_PORT].partition = partition);
        assert_eq!(got, [(TablePlace::Port(0), kind)]);
    }
    // A receive VL has no source partition.
    assert_eq!(after(|t| t.ports[RX_PORT].partition = 7), []);
}

#[test]
fn tor_txcap_096_a_transmit_ports_sub_vl_is_below_the_count_of_its_vl() {
    let with = |sub_vl, count| {
        after(|t| {
            t.ports[TX_PORT].sub_vl = sub_vl;
            t.vls[0].sub_vl_count = count;
        })
    };
    for count in 1..=4 {
        assert_eq!(with(count - 1, count), []);
        let sub_vl = count;
        let kind = Kind::PortSubVl { sub_vl, count };
        assert_eq!(with(sub_vl, count), [(TablePlace::Port(0), kind)]);
    }
}

#[test]
fn tor_txcap_096_no_two_transmit_ports_of_a_vl_have_one_source_port_and_destination() {
    // Port 0 unicast, and port 3 like it but for `edit`.
    let second = |edit: fn(&mut PortDef)| {
        after(|t| {
            let p = &mut t.ports[TX_PORT];
            (p.dst_kind, p.dst_user_id, p.dst_partition) = (DST_UNICAST, 0x0304, 5);
            let mut p = *p;
            edit(&mut p);
            t.ports.push(p);
        })
    };
    let repeats = [(TablePlace::Port(3), Kind::DuplicateTxPort { other: 0 })];
    assert_eq!(second(|_| {}), repeats);
    // Fields that do not tell the ports' messages apart.
    assert_eq!(second(|p| (p.sub_vl, p.max_msg) = (1, 9)), repeats);
    assert_eq!(second(|p| (p.mode, p.depth) = (MODE_QUEUING, 1)), repeats);
    // Each field that does, and the same fields on another VL.
    let differs: [fn(&mut PortDef); 6] = [
        |p| p.src_udp += 1,
        |p| p.dst_udp += 1,
        |p| p.dst_kind = DST_MULTICAST,
        |p| p.dst_user_id += 1,
        |p| p.dst_partition += 1,
        |p| p.vl = 1,
    ];
    for (i, edit) in differs.into_iter().enumerate() {
        assert_eq!(second(edit), [], "{i}");
    }
}

#[test]
fn tor_txcap_096_a_repeated_port_names_the_first_and_receive_ports_may_repeat() {
    let copies = |port: usize| {
        after(|t| {
            let p = t.ports[port];
            t.ports.extend([p, p]);
        })
    };
    let kind = Kind::DuplicateTxPort { other: 0 };
    let want = [3, 4].map(|i| (TablePlace::Port(i), kind));
    assert_eq!(copies(TX_PORT), want);
    assert_eq!(copies(RX_PORT), []);
}

#[test]
fn tor_txcap_096_every_transmit_vl_has_a_transmit_port() {
    for vl in [0, 1_u16] {
        let got = after(|t| {
            t.ports.remove(usize::from(vl));
        });
        assert_eq!(got, [(TablePlace::Vl(vl), Kind::NoTxPort)]);
    }
    // A receive VL needs none.
    let got = after(|t| {
        t.ports.remove(RX_PORT);
    });
    assert_eq!(got, []);
    // A receive port is not the one a transmit VL needs.
    let got = after(|t| t.ports[TX_PORT].dir = DIR_RX);
    let want = [
        (TablePlace::Port(0), Kind::PortDirection(0)),
        (TablePlace::Vl(0), Kind::NoTxPort),
    ];
    assert_eq!(got, want);
}

#[test]
fn tor_txcap_096_no_transmit_port_is_a_sap_port() {
    let sap = |port: usize| {
        after(|t| {
            let p = &mut t.ports[port];
            (p.mode, p.depth) = (MODE_SAP, 1);
        })
    };
    assert_eq!(sap(TX_PORT), [(TablePlace::Port(0), Kind::TxSapPort)]);
    assert_eq!(sap(RX_PORT), []);
}

#[test]
fn tor_txcap_097_the_entry_times_rise() {
    // The RX entry at 90 000 us after the one at 65 000 us.
    let last = |time_us| after(|t| t.entries[4].time_us = time_us);
    for time_us in [65_001, 127_999] {
        assert_eq!(last(time_us), []);
    }
    for time_us in [0, 64_999, 65_000] {
        let before_us = 65_000;
        let kind = Kind::EntryOrder { time_us, before_us };
        assert_eq!(last(time_us), [(TablePlace::Entry(4), kind)]);
    }
}

#[test]
fn tor_txcap_097_a_tx_entry_names_a_transmit_vl() {
    let with = |entry| after(|t| t.entries.push(entry));
    let want = (TablePlace::Entry(5), Kind::EntryNotTransmit(2));
    assert_eq!(with(tx(91_000, 2)), [want]);
    assert_eq!(with(rx(91_000)), []);
}

#[test]
fn tor_txcap_097_a_transmit_vl_has_one_entry_per_bag() {
    // VL 1, BAG 128 ms, has one entry; VL 0, BAG 64 ms, two.
    let count = |vl, entries, expected| {
        let kind = Kind::EntryCount { entries, expected };
        [(TablePlace::Vl(vl), kind)]
    };
    let without = |entry: usize| {
        after(|t| {
            t.entries.remove(entry);
        })
    };
    assert_eq!(without(SECOND), count(0, 1, 2));
    assert_eq!(without(2), count(1, 0, 1));
    // VL 0 with two entries and a BAG they are too many or too few for.
    assert_eq!(after(|t| t.vls[0].bag_ms = 32), count(0, 2, 4));
    let got = after(|t| t.vls[0].bag_ms = 128);
    assert_eq!(got.last(), Some(&count(0, 2, 1)[0]));
    // A receive VL has none.
    assert_eq!(after(|t| t.vls[2].bag_ms = 1), []);
}

#[test]
fn tor_txcap_097_each_bag_has_its_count_of_entries() {
    for shift in 0..=7 {
        let bag_ms = 1_u8 << shift;
        let entries = 128 / u32::from(bag_ms);
        let sent = |n: u32| {
            after(|t| {
                t.vls[0].bag_ms = bag_ms;
                let step = 1000 * u32::from(bag_ms);
                t.entries = (0..n).map(|k| tx(100 + k * step, 0)).collect();
                // VL 1 in its place, between two of VL 0.
                t.entries.insert(1.min(t.entries.len()), tx(101, 1));
            })
        };
        assert_eq!(sent(entries), [], "{bag_ms}");
        let kind = Kind::EntryCount {
            entries: entries - 1,
            expected: entries,
        };
        assert_eq!(sent(entries - 1), [(TablePlace::Vl(0), kind)], "{bag_ms}");
    }
}

#[test]
fn tor_txcap_097_entries_of_a_vl_are_its_bag_apart() {
    let gap = |entry| {
        let kind = Kind::EntryGap {
            gap_us: 63_999,
            bag_us: 64_000,
        };
        [(TablePlace::Entry(entry), kind)]
    };
    let second = |time_us| after(|t| t.entries[SECOND].time_us = time_us);
    // 64 000 us after the first one and 64 000 us before the first one of the next period.
    assert_eq!(second(65_000), []);
    assert_eq!(second(64_999), gap(3));
    // Too close to the first one of the next period, which is the entry named.
    assert_eq!(second(65_001), gap(1));
    let first = after(|t| t.entries[FIRST].time_us = 1001);
    assert_eq!(first, gap(3));
}

#[test]
fn tor_txcap_096_097_the_first_break_is_of_the_first_kind_of_record() {
    let got = after(|t| {
        t.entries[SECOND].time_us = 64_999;
        t.entries[4].time_us = 64_999;
        t.ports[TX_PORT].partition = 0;
        t.vls[1].vl_id = 17;
    });
    let places: Vec<TablePlace> = got.into_iter().map(|(place, _)| place).collect();
    let want = [
        TablePlace::Vl(1),
        TablePlace::Port(0),
        TablePlace::Entry(4),
        TablePlace::Entry(3),
    ];
    assert_eq!(places, want);
}
