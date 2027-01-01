// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The value of a stamp and its step back from the largest one before it (TOR-TXCAP-106).

use super::*;

/// The stamps of a capture whose packets were received at `units` of resolution `tsresol`
/// (`None`: no `if_tsresol`).
fn stamps(order: Order, tsresol: Option<u8>, units: &[u64]) -> Result<Vec<i64>, PcapngError> {
    let packets = units.iter().map(|u| Packet::at(*u, &DATA)).collect();
    let mut c = AgentCapture::new(order, packets);
    c.interface.options.retain(|o| o.code != 9);
    if let Some(v) = tsresol {
        c.interface.options.insert(0, Opt::bytes(9, [v]));
    }
    decode(&c.bytes()).map(|c| c.records.iter().map(|r| r.stamp_ns).collect())
}

#[test]
fn tor_txcap_106_the_upper_half_of_a_stamp_comes_first() {
    for order in Order::BOTH {
        let got = stamps(
            order,
            Some(9),
            &[0x0000_0001_0000_0002, 0x0102_0304_0506_0708],
        );
        assert_eq!(
            got,
            Ok(vec![0x0000_0001_0000_0002, 0x0102_0304_0506_0708]),
            "{order:?}"
        );
    }
}

#[test]
fn tor_txcap_106_a_stamp_counts_us_or_ns() {
    let units = [0, 1, 1_766_440_000_123_456];
    let micros = vec![0, 1000, 1_766_440_000_123_456_000];
    for order in Order::BOTH {
        assert_eq!(stamps(order, None, &units), Ok(micros.clone()));
        assert_eq!(stamps(order, Some(6), &units), Ok(micros.clone()));
        assert_eq!(
            stamps(order, Some(9), &units),
            Ok(vec![0, 1, 1_766_440_000_123_456])
        );
    }
}

#[test]
fn tor_txcap_106_a_stamp_is_below_2_to_the_63_ns() {
    // floor((2^63 - 1) / 1000), the largest us stamp.
    const MOST_US: u64 = 9_223_372_036_854_775;
    const MOST_NS: u64 = 0x7FFF_FFFF_FFFF_FFFF;
    for order in Order::BOTH {
        assert_eq!(stamps(order, Some(9), &[MOST_NS]), Ok(vec![i64::MAX]));
        assert_eq!(
            stamps(order, Some(6), &[MOST_US]),
            Ok(vec![9_223_372_036_854_775_000])
        );
        let refused = [
            (Some(9), MOST_NS + 1),
            (Some(9), u64::MAX),
            (Some(6), MOST_US + 1),
            (None, MOST_US + 1),
            (Some(6), u64::MAX),
        ];
        for (tsresol, units) in refused {
            let mut c = AgentCapture::new(order, vec![]);
            c.interface.options.retain(|o| o.code != 9);
            c.interface
                .options
                .splice(0..0, tsresol.map(|v| Opt::bytes(9, [v])));
            let expected = PcapngError {
                offset: blocks_of(&c)[..2].concat().len() + 12,
                record: Some(1),
                kind: PcapngErrorKind::Stamp(units),
                code: Code::Cap047,
            };
            assert_eq!(stamps(order, tsresol, &[units]), Err(expected));
        }
    }
}

/// A capture of packets of ns stamps `stamps` whose set-up states the accuracy `acc_ns`.
fn stated(order: Order, acc_ns: u32, stamps: &[u64]) -> AgentCapture {
    let packets = stamps.iter().map(|s| Packet::at(*s, &DATA)).collect();
    let mut c = AgentCapture::new(order, packets);
    let line = SETUP.replace("stamp_acc_ns=2000", &format!("stamp_acc_ns={acc_ns}"));
    put(&mut c, IDB, Opt::bytes(1, line));
    c
}

/// The record refused for a step back and the step in ns; `None` when all are taken.
type Refused = Option<(usize, i64)>;

/// The defect of a step of `back_ns` at record `record` of `c`.
fn step(c: &AgentCapture, record: usize, back_ns: i64) -> PcapngError {
    let blocks_before = record + 1;
    PcapngError {
        offset: blocks_of(c)[..blocks_before].concat().len() + 12,
        record: Some(u64::try_from(record).unwrap()),
        kind: PcapngErrorKind::StampStep(back_ns),
        code: Code::Cap048,
    }
}

#[test]
fn tor_txcap_106_a_step_back_of_twice_the_accuracy_is_taken_and_no_more() {
    const T: u64 = 1_000_000_000_000;
    for order in Order::BOTH {
        for acc_ns in [0, 1, 2000, 1_000_000] {
            let most = 2 * u64::from(acc_ns);
            for back in [0, most / 2, most] {
                let file = stated(order, acc_ns, &[T, T - back]).bytes();
                let got = decode(&file).map(|c| c.records[1].stamp_ns);
                assert_eq!(got, Ok(i64::try_from(T - back).unwrap()), "{acc_ns}");
            }
            for back in [most + 1, most + 1000, T] {
                let c = stated(order, acc_ns, &[T, T - back]);
                let expected = step(&c, 2, i64::try_from(back).unwrap());
                assert_eq!(refused(&c.bytes(), "step back"), expected, "{acc_ns}");
            }
        }
    }
}

#[test]
fn tor_txcap_106_the_largest_stamp_before_counts_not_the_last_one() {
    const T: u64 = 1_000_000_000_000;
    // The stamps at an accuracy of 2000 ns, and the record refused with its step.
    let cases: [(&[u64], Refused); 7] = [
        (&[T, T - 3000, T - 6000], Some((3, 6000))),
        (&[T, T - 3000, T - 4000, T - 4001], Some((4, 4001))),
        (&[T, T - 3000, T - 1000, T - 4001], Some((4, 4001))),
        (&[T, T - 4000, T - 4000, T, T - 4000], None),
        // A larger stamp after a step back is the one that counts from there on.
        (&[T, T - 4000, T + 10, T - 3990], None),
        (&[T, T - 4000, T + 10, T - 3991], Some((4, 4001))),
        (&[T, T, T], None),
    ];
    for order in Order::BOTH {
        for (stamps, defect) in cases {
            let c = stated(order, 2000, stamps);
            let expected = match defect {
                Some((record, back_ns)) => Err(step(&c, record, back_ns)),
                None => Ok(stamps.len()),
            };
            let file = c.bytes();
            let got = decode(&file).map(|c| c.records.len());
            assert_eq!(got, expected, "{stamps:?}, {order:?}");
        }
    }
}

#[test]
fn tor_txcap_106_the_step_is_judged_in_ns_with_us_stamps() {
    for order in Order::BOTH {
        for (back_us, taken) in [(4, true), (5, false)] {
            let mut c = stated(order, 2000, &[1_000_000, 1_000_000 - back_us]);
            put(&mut c, IDB, Opt::bytes(9, [6]));
            let expected = if taken { Ok(2) } else { Err(step(&c, 2, 5000)) };
            let got = decode(&c.bytes()).map(|c| c.records.len());
            assert_eq!(got, expected, "{back_us} us, {order:?}");
        }
    }
}

#[test]
fn tor_txcap_106_every_record_counts_for_the_step() {
    const T: u64 = 1_000_000_000;
    // A frame of an End System, an ARP request of another station, a record without data.
    let mut es = [0x5A; 60];
    es[..14].copy_from_slice(&[3, 0, 0, 0, 0, 0x11, 2, 0, 0, 0, 1, 0x20, 8, 0]);
    let mut arp = [0; 60];
    arp[..6].fill(0xFF);
    arp[6..14].copy_from_slice(&[0x00, 0x1B, 0x21, 1, 2, 3, 8, 6]);
    let kinds: [&[u8]; 3] = [&es, &arp, &[]];
    for order in Order::BOTH {
        for before in kinds {
            for after in kinds {
                let packets = vec![Packet::at(T, before), Packet::at(T - 4001, after)];
                let c = AgentCapture::new(order, packets);
                let e = refused(&c.bytes(), "step back");
                assert_eq!(e, step(&c, 2, 4001), "{order:?}");
                let packets = vec![Packet::at(T, before), Packet::at(T - 4000, after)];
                assert!(decode(&AgentCapture::new(order, packets).bytes()).is_ok());
            }
        }
    }
}

#[test]
fn tor_txcap_106_the_stamp_of_the_statistics_is_not_judged() {
    // Below the packets' stamps, 2^32 (its upper half 1), and more ns than an i64 holds.
    for stamp in [0, 1, 0x1_0000_0000, u64::MAX] {
        takes(&format!("statistics at {stamp}"), |c| {
            c.statistics.stamp = stamp;
        });
    }
}
