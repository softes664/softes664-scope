// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::time::Instant;

use super::*;
use crate::model::{Meta, RawChannel, Run};
use crate::table::{ACT_TX, DIR_TX, Entry, NETWORK_A, NETWORK_B, VlDef};
use crate::test_util::{MS, US};

/// The entries of [`table`]: the time in us, the index of the VL, whether the VL is sent.
const ENTRIES: [(u32, u16, bool); 6] = [
    (0, 0, true),
    (10_000, 1, true),
    (20_000, 2, false),
    (64_000, 0, true),
    (100_000, 1, true),
    (110_000, 2, false),
];

/// VL 16 on both networks (entries 0 and 3), VL 32 on A alone (1 and 4), VL 48 only received.
fn table() -> Table {
    let vl = |vl_id, dir, networks| VlDef {
        vl_id,
        lmax: 64,
        dir,
        bag_ms: 64,
        networks,
        sub_vl_count: 1,
        src_partition: 0,
        rx_slots: 0,
        skew_max_ms: 0,
        integrity: 0,
        redundancy: 0,
    };
    let both = NETWORK_A | NETWORK_B;
    Table {
        header_size: 64,
        total_size: 0,
        crc32: 0,
        config_id: 0,
        bsp_id: 0,
        late_reaction: 1,
        late_m: 1,
        accident_limit: 1,
        speed_mbps: 100,
        mac_const: [3, 0, 0, 0],
        user_id: 0,
        ttl: 1,
        tos: 0,
        vl_off: 64,
        port_off: 0,
        vls: vec![
            vl(16, DIR_TX, both),
            vl(32, DIR_TX, NETWORK_A),
            vl(48, DIR_TX + 1, both),
        ],
        ports: Vec::new(),
        entries: ENTRIES.map(entry).to_vec(),
    }
}

fn entry((time_us, vl, sent): (u32, u16, bool)) -> Entry {
    let action = if sent { ACT_TX } else { ACT_TX << 1 };
    Entry {
        time_us,
        vl,
        action,
    }
}

/// The time of `entry` in `period`, ns.
fn time_of(table: &Table, period: u32, entry: u32) -> i64 {
    let time_us = table.entries[entry as usize].time_us;
    i64::from(period) * PERIOD_NS + i64::from(time_us) * US
}

/// A channel on `net` with frames at `stamps`; its frames start at 0.
fn channel(table: &Table, net: Net, stamps: impl IntoIterator<Item = i64>) -> Channel {
    let mut raw = RawChannel::new("cap0", Some(net));
    for stamp in stamps {
        raw.push(stamp, &[0; 60]);
    }
    let mut run = Run::build(Meta::default(), Some(table.clone()), vec![raw]);
    run.channels.remove(0)
}

/// A frame in range of `entry` in `period`, `delay_ns` after its time.
fn on(period: u32, entry: u32, delay_ns: i64) -> Line {
    Line {
        frame: 0,
        period,
        entry,
        delay_ns: Some(delay_ns),
        in_range: true,
    }
}

/// The same, out of range.
fn off(period: u32, entry: u32, delay_ns: i64) -> Line {
    Line {
        in_range: false,
        ..on(period, entry, delay_ns)
    }
}

fn missed(period: u32, entry: u32, count: u32) -> Missed {
    Missed {
        period,
        entry,
        count,
    }
}

/// The layer on `net` of frames that lie as `lines` say, in the order of the file; the number of each
/// is its frame.
fn lay_on(table: &Table, net: Net, lines: &[Line], missed: &[Missed]) -> Option<Layer> {
    let stamp = |l: &Line| time_of(table, l.period, l.entry) + l.delay_ns.unwrap_or(0);
    let channel = channel(table, net, lines.iter().map(stamp));
    let frames = (0..).zip(lines).map(|(frame, l)| Line { frame, ..*l });
    let lines: Vec<Line> = frames.collect();
    Layer::of(&channel, table, net, &lines, missed)
}

fn lay(lines: &[Line], missed: &[Missed]) -> Option<Layer> {
    lay_on(&table(), Net::A, lines, missed)
}

/// The entries of `row`: period, entry, frame and whether it is a fault. The time of each is that of
/// the schedule from that of the first entry on, which lies `start` ns before the first frame.
fn row(layer: &Layer, row: usize, start: i64) -> Vec<(u32, u32, Option<u32>, bool)> {
    let first = layer.rows.iter().filter_map(|r| r.first());
    let first = first.min_by_key(|d| (d.period, d.entry)).unwrap();
    let zero = time_of(&table(), first.period, first.entry) + start;
    let of = |d: &Due| {
        let time = time_of(&table(), d.period, d.entry) - zero;
        assert_eq!(d.t_ns, time, "period {} entry {}", d.period, d.entry);
        (d.period, d.entry, d.frame, d.fault)
    };
    layer.row(row).iter().map(of).collect()
}

#[test]
fn every_frame_lies_on_its_entry() {
    let delays = [300, 0, 500, 200, 100];
    let places = [(0, 0), (0, 1), (0, 3), (0, 4), (1, 0)];
    let lines: Vec<Line> = places
        .iter()
        .zip(delays)
        .map(|(&(p, e), d)| on(p, e, d))
        .collect();
    let layer = lay(&lines, &[]).unwrap();
    // the first entry lies before the first frame
    let vl_16 = [
        (0, 0, Some(0), false),
        (0, 3, Some(2), false),
        (1, 0, Some(4), false),
    ];
    assert_eq!(row(&layer, 0, 300), vl_16);
    assert_eq!(layer.row(0)[0].t_ns, -300);
    let vl_32 = [(0, 1, Some(1), false), (0, 4, Some(3), false)];
    assert_eq!(row(&layer, 1, 300), vl_32);
    assert_eq!(layer.row(2), [], "a row the channel does not have");
    for (frame, (place, delay)) in (0..).zip(places.iter().zip(delays)) {
        let (due, late) = layer.place(frame).unwrap();
        assert_eq!(((due.period, due.entry), late), (*place, delay));
        let (row, index) = layer.find(place.0, place.1).unwrap();
        assert_eq!(layer.row(row)[index], *due);
        assert_eq!(layer.frames_on(row, index).collect::<Vec<_>>(), [frame]);
    }
    assert_eq!(layer.place(5), None);
    // an entry that receives, one behind the last, one that the table does not have
    let others = [(0, 2), (1, 1), (0, 6)];
    assert!(others.iter().all(|&(p, e)| layer.find(p, e).is_none()));
}

#[test]
fn an_entry_without_a_frame_is_between_its_neighbours() {
    let lines = [on(0, 0, 0), on(0, 3, 0), on(0, 4, 0)];
    let layer = lay(&lines, &[]).unwrap();
    assert_eq!(row(&layer, 1, 0)[0], (0, 1, None, false));
    let layer = lay(&lines, &[missed(0, 1, 1)]).unwrap();
    assert_eq!(row(&layer, 1, 0)[0], (0, 1, None, true));
    let (at, index) = layer.find(0, 1).unwrap();
    assert_eq!(layer.frames_on(at, index).count(), 0);
}

#[test]
fn the_time_of_an_empty_entry_follows_the_clock_of_the_recording() {
    let table = table();
    // a clock that runs 100 ppm fast
    let stamp = |period, entry| time_of(&table, period, entry) / 10_000 * 10_001;
    let channel = channel(&table, Net::A, [stamp(0, 0), stamp(1, 0)]);
    let lines = [on(0, 0, 0), on(1, 0, 0)].into_iter().zip(0..);
    let lines: Vec<Line> = lines.map(|(l, frame)| Line { frame, ..l }).collect();
    let layer = Layer::of(&channel, &table, Net::A, &lines, &[]).unwrap();
    for (period, entry) in [(0, 1), (0, 3), (0, 4)] {
        let (row, index) = layer.find(period, entry).unwrap();
        assert_eq!(layer.row(row)[index].t_ns, stamp(period, entry));
    }
}

#[test]
fn a_pause_over_the_end_of_a_period_marks_the_rows_of_its_vls() {
    let lines = [on(0, 0, 0), on(0, 3, 0), on(2, 1, 0), on(2, 3, 0)];
    // four of the five entries of the pause
    let layer = lay(&lines, &[missed(0, 4, 4)]).unwrap();
    let vl_16 = [
        (0, 0, Some(0), false),
        (0, 3, Some(1), false),
        (1, 0, None, true),
        (1, 3, None, true),
        (2, 0, None, false),
        (2, 3, Some(3), false),
    ];
    assert_eq!(row(&layer, 0, 0), vl_16);
    let vl_32 = [
        (0, 1, None, false),
        (0, 4, None, true),
        (1, 1, None, true),
        (1, 4, None, false),
        (2, 1, Some(2), false),
    ];
    assert_eq!(row(&layer, 1, 0), vl_32);
}

#[test]
fn each_fault_marks_its_own_entries() {
    let lines = [on(0, 0, 0), on(0, 3, 0), on(1, 0, 0), on(1, 4, 0)];
    let faults = [missed(1, 1, 2), missed(0, 1, 1)];
    let layer = lay(&lines, &faults).unwrap();
    let marked = |r: usize| row(&layer, r, 0).into_iter().filter(|d| d.3);
    let marked: Vec<_> = marked(0).chain(marked(1)).map(|d| (d.0, d.1)).collect();
    assert_eq!(marked, [(1, 3), (0, 1), (1, 1)]);
}

#[test]
fn faults_that_overlap_mark_all_their_entries() {
    let lines = [on(0, 0, 0), on(1, 1, 0)];
    let layer = lay(&lines, &[missed(0, 1, 4), missed(0, 3, 1)]).unwrap();
    let empty = layer.rows.iter().flatten().filter(|d| d.frame.is_none());
    let faults: Vec<bool> = empty.map(|d| d.fault).collect();
    assert_eq!(faults, [true; 4]);
}

#[test]
fn two_frames_on_one_entry_are_both_on_it() {
    let lines = [
        on(0, 0, 0),
        on(0, 1, 0),
        on(0, 1, 400),
        on(0, 1, 900),
        on(0, 3, 0),
        on(0, 3, 50),
    ];
    let layer = lay(&lines, &[]).unwrap();
    assert_eq!(row(&layer, 1, 0), [(0, 1, Some(1), false)]);
    assert_eq!(row(&layer, 0, 0).len(), 2);
    assert_eq!(layer.frames_on(1, 0).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(layer.frames_on(0, 1).collect::<Vec<_>>(), [4, 5]);
    assert_eq!(layer.frames_on(0, 0).collect::<Vec<_>>(), [0]);
    let (first, second) = (layer.place(1).unwrap(), layer.place(2).unwrap());
    assert_eq!((first.0, first.1, second.1), (second.0, 0, 400));
}

#[test]
fn a_late_frame_behind_the_next_one_keeps_its_entry() {
    // the frame of entry 1 comes after those of the entries 3 and 4
    let lines = [
        on(0, 0, 0),
        on(0, 3, 0),
        on(0, 4, 0),
        off(0, 1, 95 * MS),
        on(1, 0, 0),
    ];
    let layer = lay(&lines, &[]).unwrap();
    let vl_32 = [(0, 1, Some(3), false), (0, 4, Some(2), false)];
    assert_eq!(row(&layer, 1, 0), vl_32);
    assert_eq!(layer.place(3).unwrap().1, 95 * MS);
}

#[test]
fn a_network_has_its_own_entries_alone() {
    let lines = [on(0, 0, 0), on(1, 3, 0)];
    let layer = lay_on(&table(), Net::B, &lines, &[]).unwrap();
    let vl_16 = [
        (0, 0, Some(0), false),
        (0, 3, None, false),
        (1, 0, None, false),
        (1, 3, Some(1), false),
    ];
    assert_eq!(row(&layer, 0, 0), vl_16);
    assert_eq!(layer.rows.len(), 1, "VL 32 is on A, VL 48 is received");
    assert_eq!(lay_on(&table(), Net::B, &[on(0, 1, 0)], &[]), None);
}

#[test]
fn nothing_is_empty_beyond_the_frames_in_range() {
    let lines = [
        off(0, 0, 30 * MS),
        on(1, 3, 0),
        on(2, 0, 0),
        off(4, 0, -20 * MS),
    ];
    let layer = lay(&lines, &[]).unwrap();
    let vl_16 = [
        (0, 0, Some(0), false),
        (1, 3, Some(1), false),
        (2, 0, Some(2), false),
        (4, 0, Some(3), false),
    ];
    assert_eq!(row(&layer, 0, 30 * MS), vl_16);
    assert_eq!(row(&layer, 1, 30 * MS), [(1, 4, None, false)]);
    let layer = lay(&[off(0, 0, 0), off(1, 0, 0)], &[]).unwrap();
    assert_eq!((layer.row(0).len(), layer.row(1).len()), (2, 0));
}

#[test]
fn times_never_go_back() {
    // two entries at one time, one more between two frames at this time, delays rounded either way
    let mut table = table();
    table.entries = [
        (0, 0, true),
        (0, 1, true),
        (0, 1, true),
        (0, 0, true),
        (50, 1, true),
    ]
    .map(entry)
    .to_vec();
    let channel = channel(&table, Net::A, [1000, 1000, 51_000]);
    let line = |frame, entry, delay| Line {
        frame,
        ..on(0, entry, delay)
    };
    let lines = [line(0, 0, 999), line(1, 3, 1001), line(2, 4, 1000)];
    let layer = Layer::of(&channel, &table, Net::A, &lines, &[]).unwrap();
    let times = |r: usize| -> Vec<i64> { layer.row(r).iter().map(|d| d.t_ns).collect() };
    assert_eq!(times(0), [-999, -999]);
    assert_eq!(times(1), [-999, -999, 49_000]);
    let lines = [line(0, 0, 999), line(1, 3, 1010), line(2, 4, 1000)];
    assert_eq!(Layer::of(&channel, &table, Net::A, &lines, &[]), None);
}

#[test]
fn lines_that_cannot_be_right_give_no_layer() {
    let good = [on(0, 0, 0), on(0, 1, 0), on(0, 3, 0)];
    assert!(lay(&good, &[]).is_some());
    assert_eq!(lay(&[], &[]), None);
    let table = table();
    let channel = channel(&table, Net::A, [0, 10 * MS, 64 * MS]);
    let with = |line: Line| {
        let mut lines: Vec<Line> = (0..)
            .zip(good)
            .map(|(f, l)| Line { frame: f, ..l })
            .collect();
        lines[1] = line;
        Layer::of(&channel, &table, Net::A, &lines, &[])
    };
    let line = Line {
        frame: 1,
        ..on(0, 1, 0)
    };
    assert!(with(line).is_some());
    let delay = |delay_ns| Line { delay_ns, ..line };
    let wrong = [
        ("a frame twice", Line { frame: 0, ..line }),
        ("no such frame", Line { frame: 3, ..line }),
        ("no such entry", Line { entry: 6, ..line }),
        ("an entry that receives", Line { entry: 2, ..line }),
        (
            "the last period",
            Line {
                period: u32::MAX,
                ..line
            },
        ),
        ("no delay", delay(None)),
        ("the least delay", delay(Some(i64::MIN))),
        ("the greatest delay", delay(Some(i64::MAX))),
        ("more than a period", delay(Some(PERIOD_NS + 1))),
        ("before the entry before", delay(Some(11 * MS))),
    ];
    for (what, line) in wrong {
        assert_eq!(with(line), None, "{what}");
    }
    // the recording lasts less than a period
    let last = |period| {
        let lines = [
            line,
            on(0, 0, 0),
            Line {
                frame: 2,
                ..on(period, 3, 0)
            },
        ];
        Layer::of(&channel, &table, Net::A, &lines, &[])
    };
    assert!(last(16).is_some());
    assert_eq!(last(17), None);
    assert_eq!(lay(&good, &[missed(0, 2, 1)]), None);
    // a count beyond the last frame marks what is there
    let layer = lay(&[on(0, 0, 0), on(0, 3, 0)], &[missed(0, 1, u32::MAX)]).unwrap();
    assert_eq!(row(&layer, 1, 0), [(0, 1, None, true)]);
    assert_eq!(row(&layer, 0, 0)[1], (0, 3, Some(1), false));
}

#[test]
fn a_silence_of_weeks_gives_no_layer() {
    assert_eq!(MOST_ENTRIES, 16 * 1024 * 1024);
    let hour = 3_600_000_000_000 / PERIOD_NS.unsigned_abs();
    assert!(!too_many(hour + 1, 580));
    // the table has four entries a period on A
    let most = MOST_ENTRIES / 4;
    assert!(!too_many(most, 4) && too_many(most + 1, 4));
    // the recording lasts as long as its lines say
    let last = u32::try_from(most).unwrap();
    assert_eq!(lay(&[on(0, 0, 0), on(last, 0, 0)], &[]), None);
}

#[test]
fn a_table_whose_times_go_back_gives_no_layer() {
    let mut table = table();
    table.entries.swap(0, 3);
    let lines = [on(0, 3, 0), on(0, 0, 0)];
    assert_eq!(lay_on(&table, Net::A, &lines, &[]), None);
}

#[test]
fn a_table_with_an_entry_outside_the_period_gives_no_layer() {
    let lines = [on(0, 0, 0), on(0, 1, 0)];
    let laid = |entry: usize, time_us| {
        let mut table = table();
        table.entries[entry].time_us = time_us;
        lay_on(&table, Net::A, &lines, &[]).is_some()
    };
    assert!(laid(4, 127_999));
    for time_us in [128_000, u32::MAX] {
        assert!(!laid(4, time_us), "{time_us}");
        // the entries after it are earlier
        assert!(!laid(1, time_us), "{time_us}");
        // one that receives is no part of the schedule
        assert!(laid(5, time_us), "{time_us}");
    }
}

/// The time a long recording adds to the opening; run by hand, in a release build.
#[test]
#[ignore = "10^6 frames and a pause of an hour, for a release build"]
fn long_layer() {
    const N: u32 = 200;
    const FRAMES: u32 = 1_000_000;
    const PAUSE: u32 = 28_125;
    let mut table = table();
    let entries = (0..N).map(|e| (e * 640, u16::from(e % 2 == 1), true));
    table.entries = entries.map(entry).collect();
    let period = |n: u32| n / N + if n < FRAMES / 2 { 0 } else { PAUSE };
    let line = |n: u32| Line {
        frame: n,
        ..on(period(n), n % N, i64::from(n % 1000))
    };
    let lines: Vec<Line> = (0..FRAMES).map(line).collect();
    let stamps = lines.iter().map(|l| {
        let delay = l.delay_ns.unwrap();
        time_of(&table, l.period, l.entry) + delay
    });
    let channel = channel(&table, Net::A, stamps);
    let fault = missed(FRAMES / 2 / N, 0, PAUSE * N);
    let started = Instant::now();
    let layer = Layer::of(&channel, &table, Net::A, &lines, &[fault]).unwrap();
    let took = started.elapsed();
    let dues: Vec<&Due> = layer.rows.iter().flatten().collect();
    assert_eq!(dues.len(), (FRAMES + PAUSE * N) as usize);
    let faults = dues.iter().filter(|d| d.fault).count();
    assert_eq!(faults, (PAUSE * N) as usize);
    println!("{} entries in {took:?}", dues.len());
    assert!(took.as_millis() < 1000, "{took:?}");
}
