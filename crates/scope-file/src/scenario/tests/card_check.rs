// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The schedules of the card check, `tools/sender/card-check.toml`. The long ones are not made here:
//! every burst stands at the same place of its period, so four periods with one burst show them all.

use super::*;

/// Frames of a period on each network.
const PER_PERIOD: usize = 56;
/// Frames of VL 17 in a period on each network.
const VL17_PER_PERIOD: u32 = 16;

fn entry(id: &str) -> Entry {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/sender/card-check.toml");
    let entries = load(&file).unwrap_or_else(|e| panic!("{e}"));
    entries.into_iter().find(|e| e.id == id).expect(id)
}

/// The bursts of `e`: the frame of VL 17 each follows on both networks, and its frames.
fn bursts(e: &Entry) -> Vec<(u32, u32)> {
    let of = |f: &Fault| match *f {
        Fault::Burst {
            net: Nets::Both,
            vl: VL17,
            after_nth,
            count,
        } => (after_nth, count),
        _ => panic!("{f:?}"),
    };
    e.scenario.faults.iter().map(of).collect()
}

/// `e` with four periods and its first burst in the second of them.
fn short(e: &Entry) -> Entry {
    let mut e = e.clone();
    e.scenario.periods = 4;
    e.scenario.faults.truncate(1);
    for f in &mut e.scenario.faults {
        let Fault::Burst { after_nth, .. } = f else {
            panic!("{f:?}");
        };
        *after_nth = VL17_PER_PERIOD + *after_nth % VL17_PER_PERIOD;
    }
    e
}

/// The time on `net` in which nothing is sent, before each frame but the first, inter-frame gap
/// left out; for the frames of a burst and for the others.
fn idle(f: &Frames, net: Net) -> (Vec<i64>, Vec<i64>) {
    let on: Vec<&Planned> = f.planned.iter().filter(|p| p.net == net).collect();
    let (mut burst, mut base) = (Vec::new(), Vec::new());
    for w in on.windows(2) {
        let idle = w[1].t_ns - w[0].t_ns - wire_ns(w[0].bytes.len(), f.speed_mbps);
        let of = if w[1].nth.is_none() {
            &mut burst
        } else {
            &mut base
        };
        of.push(idle);
    }
    (burst, base)
}

/// Checks the schedule `id`: `speed` Mb/s, `periods`, `n` bursts of `count` frames, and at least
/// `least` ns of silence between other frames.
fn check(id: &str, speed: u32, periods: u32, (n, count): (usize, u32), least: i64) {
    let e = entry(id);
    assert_eq!(e.scenario.periods, periods, "{id}");
    let all = bursts(&e);
    assert_eq!(all.len(), n, "{id}");
    assert!(all.iter().all(|b| b.1 == count), "{id}");
    assert!(all.iter().all(|b| b.0 % VL17_PER_PERIOD == 1), "{id}");
    // once a minute, the first and the last well inside the run
    let period = |b: &(u32, u32)| b.0 / VL17_PER_PERIOD;
    assert!(all.windows(2).all(|w| period(&w[1]) - period(&w[0]) == 468));
    assert!(all.iter().all(|b| (10..periods - 10).contains(&period(b))));

    let e = short(&e);
    let f = e
        .scenario
        .frames()
        .unwrap_or_else(|err| panic!("{id}: {err}"));
    assert_eq!(f.speed_mbps, speed, "{id}");
    let added = if n == 0 { 0 } else { count as usize };
    for net in [Net::A, Net::B] {
        let frames = f.planned.iter().filter(|p| p.net == net).count();
        assert_eq!(frames, 4 * PER_PERIOD + added, "{id}");
        let (burst, base) = idle(&f, net);
        assert_eq!(burst, vec![0; added], "{id}: back to back");
        assert_eq!(base.iter().min(), Some(&least), "{id}");
    }

    // what scope shows of it, as the file says
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.scope.pcapng");
    let capture = write_capture(Vec::new(), &e, &f).unwrap();
    std::fs::write(&path, capture).unwrap();
    let run = crate::open(&path).unwrap();
    let unmatched = |w: &&scope_core::model::Warning| w.kind.key() == "unmatched";
    let shown = run.warnings.iter().filter(unmatched).count();
    assert_eq!((shown, run.warnings.len()), (2 * added, 2 * added), "{id}");
    let said = entry(id).scope.unwrap();
    let want = u32::try_from(2 * n * added).unwrap();
    assert_eq!(said.values().sum::<u32>(), want, "{id}");
}

#[test]
fn cc_100_is_five_minutes_with_bursts_of_100() {
    // the 100 frames of 131 bytes after the one at 10 ms end 941.52 us before the next at 12 ms
    check("CC-100", 100, 2350, (5, 100), 941_520);
}

#[test]
fn cc_10_is_the_same_at_10_mbps_with_bursts_of_10() {
    // a fragment of 1531 bytes on the wire takes 1224.8 of the 2000 us to the next frame
    check("CC-10", 10, 2350, (5, 10), 775_200);
}

#[test]
fn cc_long_is_thirty_minutes_in_one_piece() {
    check("CC-LONG", 100, 14_100, (30, 100), 941_520);
}

#[test]
fn cc_s_is_short_and_has_no_burst() {
    // a frame of VL 18 takes 13.36 of the 1000 us to the next
    check("CC-S", 100, 100, (0, 0), 986_640);
    // whole: some thousand frames only
    let f = entry("CC-S").scenario.frames().unwrap();
    assert_eq!(f.planned.len(), 2 * 100 * PER_PERIOD);
}
