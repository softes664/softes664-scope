// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which records of a capture are compared (130), and which of them are judged (119).

use super::kit::{A_ONLY, B_ONLY, table};
use super::*;
use crate::checks::testkit::RECEIVE_VL;

/// The number of each record of A and of B that is compared, and whether it is judged.
fn compared(pair: &Pair) -> [Vec<(u64, bool)>; 2] {
    pair.with(|table, a, b| {
        let (_, sides) = sides(table, a, b).unwrap();
        assert_eq!(sides.each_ref().map(|side| side.net), Net::ALL);
        sides.map(|side| {
            let record = |f: &Frame<'_>| match f.place {
                Place::Compared { net, record, .. } if net == side.net => (record, f.judged),
                other => panic!("{other:?}"),
            };
            side.frames.iter().map(record).collect()
        })
    })
}

/// The frame of `net` at [`MIDDLE_NS`] and none on the other network, in two recordings of these
/// host times, A first.
fn one_frame(net: Net, times: [(i64, i64); 2]) -> Pair {
    let [mut a, mut b] = times.map(|(from_ns, to_ns)| Recording::exact(from_ns, to_ns));
    let data = frame(net, 0);
    match net {
        Net::A => a = a.with(MIDDLE_NS, &data),
        Net::B => b = b.with(MIDDLE_NS, &data),
    }
    Pair::of(a, b)
}

/// Whether the frame of network `net` of [`one_frame`] is judged.
fn is_judged(net: Net, times: [(i64, i64); 2]) -> bool {
    let [a, b] = compared(&one_frame(net, times));
    let (own, other) = if net == Net::A { (a, b) } else { (b, a) };
    assert_eq!((own.len(), other.len()), (1, 0));
    own[0].1
}

#[test]
fn tor_txcap_119_130_every_frame_of_both_networks_inside_a_right_pair_is_judged() {
    let pair = Pair::right(2);
    let [a, b] = compared(&pair);
    assert_eq!((a.len(), b.len()), (24, 24));
    assert!(a.iter().chain(&b).all(|(_, judged)| *judged));
}

#[test]
fn tor_txcap_130_the_source_and_the_destination_say_which_records_are_compared() {
    for (net, other) in [(Net::A, Net::B), (Net::B, Net::A)] {
        let right = frame(net, 0);
        let changed = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut data = right.clone();
            change(&mut data);
            data
        };
        let vl_id = |vl: usize| table().vls[vl].vl_id.to_be_bytes();
        let to = |id: [u8; 2]| changed(&|d| d[4..6].copy_from_slice(&id));
        let records = [
            (right.clone(), true),
            (frame(net, 1), true),
            // The source of the other network, of another End System, cut and whole.
            (frame(other, 0), false),
            (changed(&|d| d[4 + 6] ^= 1), false),
            (changed(&|d| d.truncate(11)), false),
            (changed(&|d| d.truncate(12)), true),
            // Another EtherType.
            (changed(&|d| d[12..14].copy_from_slice(&[0x86, 0xDD])), true),
            // A VL of one network, on its own and on the other, and the receive VL.
            (to(vl_id(A_ONLY)), false),
            (to(vl_id(B_ONLY)), false),
            (to(vl_id(RECEIVE_VL)), false),
            // Another constant, and a `vl_id` the table does not have.
            (changed(&|d| d[3] ^= 1), false),
            (to([0, 99]), false),
            (right.clone(), true),
        ];
        let [mut own, empty] = around();
        for (ms, (data, _)) in (0..).zip(&records) {
            own = own.with(MIDDLE_NS + ms * 100_000, data);
        }
        let numbered = (1..).zip(&records).filter(|(_, (_, taken))| *taken);
        let want: Vec<(u64, bool)> = numbered.map(|(n, _)| (n, true)).collect();
        let [a, b] = match net {
            Net::A => compared(&Pair::of(own, empty)),
            Net::B => compared(&Pair::of(empty, own)),
        };
        let (own, other) = if net == Net::A { (a, b) } else { (b, a) };
        assert_eq!((own, other), (want, Vec::new()), "{net:?}");
    }
}

/// Verifies TOR-TXCAP-119: the later of the two starts and the earlier of the two ends count,
/// whichever file they are in, and a frame at either limit is judged.
#[test]
fn tor_txcap_119_a_frame_is_judged_up_to_the_limits_at_both_ends() {
    let wide = (MIDDLE_NS - HALF_NS, MIDDLE_NS + HALF_NS);
    for net in Net::ALL {
        for file in 0..2 {
            for (beyond_ns, judged) in [(0, true), (1, false)] {
                let mut times = [wide; 2];
                times[file].0 = MIDDLE_NS - APART_NS + beyond_ns;
                assert_eq!(is_judged(net, times), judged, "start, {net:?} {file}");
                let mut times = [wide; 2];
                times[file].1 = MIDDLE_NS + APART_NS - beyond_ns;
                assert_eq!(is_judged(net, times), judged, "end, {net:?} {file}");
            }
        }
    }
}

#[test]
fn tor_txcap_119_captures_without_a_common_time_have_no_judged_frame() {
    let long = (MIDDLE_NS - HALF_NS, MIDDLE_NS + HALF_NS);
    let end = long.1;
    for net in Net::ALL {
        // The other file begins with the end of the first, or behind it.
        for later in [(end, end + HALF_NS), (end + HALF_NS, end + 2 * HALF_NS)] {
            let times = if net == Net::A {
                [long, later]
            } else {
                [later, long]
            };
            assert!(!is_judged(net, times));
        }
        // One reading alone, in either file or in both.
        for files in [&[0][..], &[1], &[0, 1]] {
            let mut pair = one_frame(net, [long; 2]);
            for file in files {
                let side = if *file == 0 { &mut pair.a } else { &mut pair.b };
                side.readings.truncate(1);
            }
            let [a, b] = compared(&pair);
            assert!(a.iter().chain(&b).all(|(_, judged)| !judged), "{files:?}");
            assert_eq!(a.len() + b.len(), 1);
        }
    }
}

/// Verifies TOR-TXCAP-105, 119, 129: a frame at the same moment on both networks is judged by the
/// accuracy of the stamps and of the rate of its own file.
#[test]
fn tor_txcap_105_119_each_capture_is_judged_by_its_own_accuracies() {
    // With stamps off by 100 000 ns, an interval reaches 100 008 ns to either side at 20 000 ppb
    // (7.0001 rounded up) and 100 016 ns at 100 000 ppb (15.0015 rounded up); with exact ones it
    // is a point.
    let exact = ((0, 20_000), 0);
    let wide = ((100_000, 20_000), 100_008);
    let widest = ((100_000, 100_000), 100_016);
    for (narrow, wide) in [(exact, wide), (wide, widest)] {
        for swapped in [false, true] {
            for (beyond_ns, judged) in [(0, true), (1, false)] {
                let near = wide.1 + APART_NS - beyond_ns;
                for (before, after) in [(near, HALF_NS), (HALF_NS, near)] {
                    let recorded = |net, ((acc_ns, timebase_ppb), _)| Recording {
                        acc_ns,
                        timebase_ppb,
                        ..Recording::exact(MIDDLE_NS - before, MIDDLE_NS + after)
                            .with(MIDDLE_NS, &frame(net, 0))
                    };
                    let (on_a, on_b) = if swapped {
                        (wide, narrow)
                    } else {
                        (narrow, wide)
                    };
                    let pair = Pair::of(recorded(Net::A, on_a), recorded(Net::B, on_b));
                    let want = [on_a, on_b].map(|side| vec![(1, side == narrow || judged)]);
                    assert_eq!(compared(&pair), want, "{on_a:?} {on_b:?} {beyond_ns}");
                }
            }
        }
    }
}
