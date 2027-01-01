// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Runs on network B: each rule on the kit's table, whose networks differ, so that a value taken
//! from network A shows.
//!
//! Per period the table sends on B VL 17 at 1 ms and VL 21 at 4 ms, on A VL 17, 18, 19 and 19: two
//! TX entries against four. J is 40 000 ns and the 148 + 148 bytes of the VLs of B at 80 ns, 63 680
//! ns (A: 76 160), and Ls 1 + 2 x 2000 ns more, 67 681 ns (A: 80 161). In a recording of B the
//! frames of an even index are of VL 17, those of an odd one of VL 21.

use scope_decode::table::Table;

use super::codes::detail;
use super::*;
use crate::checks::testkit::{NETWORK_B_ONLY, least_step_ns};
use crate::checks::whole::Small;
use crate::cli::Net;

/// J of the kit's table on network B, ns.
const J_NS: i64 = 63_680;

/// Ls of the kit's runs on network B, ns.
const LS_NS: i64 = J_NS + 1 + 2 * 2000;

/// The records of `periods` periods of the kit's table on network `net`.
fn recorded(net: Net, periods: u32) -> Vec<Rec> {
    testkit::recs(&testkit::run_on(&testkit::sample(), net, periods))
}

/// A run with `--net B` on table `t` and a capture of `recs` with the losses `marks`.
fn on_b(t: &Table, recs: &[Rec], marks: &[(usize, u32)]) -> Setup {
    let file = testkit::marked_file(recs, marks);
    let setup = Setup::n().with("--net", "B");
    setup.table(&testkit::encode(t)).capture(&file)
}

/// The requirement and the record of each failure line of the run on `setup`, which must end with
/// a verdict.
fn failures(setup: &Setup) -> Vec<(u16, u64)> {
    let (lines, status) = setup.run();
    let failure = |line: &String| {
        let words: Vec<&str> = line.strip_prefix("FAIL TOR-TXCAP-")?.split(' ').collect();
        assert_eq!(words[1], "frame", "{line}");
        Some((words[0].parse().unwrap(), words[2].parse().unwrap()))
    };
    let failures: Vec<(u16, u64)> = lines.iter().filter_map(failure).collect();
    assert_eq!(status, u8::from(!failures.is_empty()), "{lines:?}");
    failures
}

/// The failures of a run on `recs`, a recording of the kit's table without a loss.
fn failures_of(recs: &[Rec]) -> Vec<(u16, u64)> {
    failures(&on_b(&testkit::sample(), recs, &[]))
}

/// Verifies TOR-TXCAP-010, 013, 031, 034, 050, 098: the whole report of a recording that begins at
/// the entry of VL 21.
#[test]
fn tor_txcap_010_013_the_report_is_that_of_network_b() {
    let recs = &recorded(Net::B, 12)[1..];
    let (lines, status) = on_b(&testkit::sample(), recs, &[]).run();
    let setup = SETUP.strip_prefix("softes664-capture/1 ").unwrap();
    let want = [
        &format!("tool {VERSION}"),
        "option net=B",
        "input table t.bin",
        "input capture x.pcapng",
        "value skipped=0",
        &format!("value setup {setup}"),
        "value opening entry=3 time_us=4000",
        "value losses=0 first=0 last=0 damaged=0",
        "value vl vl_id=0x0011 frames=11 entries=11 spread_ns=0",
        "value vl vl_id=0x0015 frames=12 entries=12 spread_ns=0",
        "value rate_ppb=0.00",
        "value j_ns=63680 limit_ns=67681",
        "value spread_ns=0",
        "PASS",
    ];
    assert_eq!(lines, want);
    assert_eq!(status, 0);
}

/// Verifies TOR-TXCAP-030: a frame with the address of the other network fails, at any place, and
/// every frame of a recording given with the wrong network.
#[test]
fn tor_txcap_030_a_frame_of_the_other_network_fails() {
    let of_030 = |setup: &Setup| -> Vec<u64> {
        let failures = failures(setup).into_iter();
        failures.filter(|f| f.0 == 30).map(|f| f.1).collect()
    };
    let t = testkit::sample();
    let (of_a, of_b) = (recorded(Net::A, 3), recorded(Net::B, 6));
    let every: Vec<u64> = (1..=12).collect();
    assert_eq!(of_030(&on_b(&t, &of_a, &[])), every);
    assert_eq!(of_030(&on_b(&t, &of_b, &[]).with("--net", "A")), every);
    for at in 0..of_b.len() {
        let mut recs = of_b.clone();
        recs[at].data[11] = 0x20;
        let setup = on_b(&t, &recs, &[]);
        let record = u64::try_from(at + 1).unwrap();
        assert_eq!(failures(&setup), [(30, record)]);
        // From 1 s on, at 1 and 4 ms of each period.
        let ms = 1000 + at / 2 * 128 + [1, 4][at % 2];
        let line = format!(
            "FAIL TOR-TXCAP-030 frame {record} {}.{:03}000000 source 02:00:00:01:02:20 is the \
             address on network A, not B",
            ms / 1000,
            ms % 1000
        );
        let (lines, _) = setup.run();
        assert!(lines.contains(&line), "{lines:?}");
    }
}

/// Verifies TOR-TXCAP-031, 040, 050: VL 18, which only network A sends, is no VL of B.
#[test]
fn tor_txcap_031_a_vl_of_network_a_only_fails() {
    let mut recs = recorded(Net::B, 6);
    for rec in recs[7..].iter_mut().step_by(2).take(2) {
        rec.data[5] = 18;
    }
    // A wrong number in the second is no failure: 040 follows the VLs of network B alone.
    *recs[9].data.last_mut().unwrap() = 200;
    let failed = [(31, 8), (31, 10), (40, 12), (50, 8), (50, 10)];
    assert_eq!(failures_of(&recs), failed);
    let line = "FAIL TOR-TXCAP-031 frame 8 1.388000000 destination 03:00:00:00:00:12 is not \
                the table's constant and the vl_id of a transmit VL of network B";
    let (lines, _) = on_b(&testkit::sample(), &recs, &[]).run();
    assert!(lines.iter().any(|l| l == line), "{lines:?}");
}

/// Verifies TOR-TXCAP-077, 093: the entries that went by in a pause are those of network B.
#[test]
fn tor_txcap_077_093_a_pause_counts_the_entries_of_network_b() {
    let all = recorded(Net::B, 7);
    let mut recs = [&all[..5], &all[9..]].concat();
    let t = testkit::sample();
    let (lines, status) = on_b(&t, &recs, &[(5, 1)]).run();
    let pause = "value pause before=5 after=6 losses=1 pause_ns=259000000 entries=4";
    assert!(lines.iter().any(|l| l == pause), "{lines:?}");
    assert_eq!(status, 0, "{lines:?}");
    // The numbers of VL 21 one further from its first frame after the pause on.
    for rec in recs[5..].iter_mut().step_by(2) {
        *rec.data.last_mut().unwrap() += 1;
    }
    assert_eq!(failures(&on_b(&t, &recs, &[(5, 1)])), [(77, 6)]);
}

/// Verifies TOR-TXCAP-094, 095: a frame inside the capture may be late by Ls of network B.
#[test]
fn tor_txcap_094_095_the_limit_is_that_of_network_b() {
    let late = |late_ns| {
        let mut recs = recorded(Net::B, 12);
        recs[10].stamp_ns += late_ns;
        on_b(&testkit::sample(), &recs, &[])
    };
    assert_eq!(failures(&late(LS_NS)), []);
    let (lines, _) = late(LS_NS).run();
    let spread = "value spread_ns=67681";
    assert!(lines.iter().any(|l| l == spread), "{lines:?}");
    assert_eq!(failures(&late(LS_NS + 1)), [(94, 11), (95, 11)]);
}

/// Verifies TOR-TXCAP-091: the least step of a VL is that by J of network B. The late frame before
/// it is above Ls too.
#[test]
fn tor_txcap_091_the_least_step_is_that_of_network_b() {
    let bag_ns = 128_000_000;
    let stepped = |step_ns| {
        let mut recs = recorded(Net::B, 12);
        recs[10].stamp_ns += bag_ns - step_ns;
        failures_of(&recs)
    };
    let least = least_step_ns(bag_ns, J_NS, (2000, 5000));
    assert_eq!(stepped(least), [(94, 11), (95, 11)]);
    assert_eq!(stepped(least - 1), [(91, 13), (94, 11), (95, 11)]);
}

/// Verifies TOR-TXCAP-101: the sub-VLs of a VL that only network B sends take turns.
#[test]
fn tor_txcap_101_the_sub_vls_of_network_b_take_turns() {
    let t = testkit::with_sub_vls(testkit::sample(), NETWORK_B_ONLY, &[0, 1]);
    let mut recs = testkit::recs(&testkit::run_on(&t, Net::B, 6));
    assert_eq!(failures(&on_b(&t, &recs, &[])), []);
    // Two messages of VL 21 change places, the sequence numbers, their last bytes, do not.
    let number = |rec: &Rec| *rec.data.last().unwrap();
    let (fifth, seventh) = (number(&recs[5]), number(&recs[7]));
    let message = std::mem::take(&mut recs[5].data);
    recs[5].data = std::mem::replace(&mut recs[7].data, message);
    *recs[5].data.last_mut().unwrap() = fifth;
    *recs[7].data.last_mut().unwrap() = seventh;
    assert_eq!(failures(&on_b(&t, &recs, &[])), [(101, 6)]);
}

/// Verifies TOR-TXCAP-110: a capture needs two periods of network B and a frame.
#[test]
fn tor_txcap_110_the_frames_needed_are_those_of_network_b() {
    let recs = recorded(Net::B, 3);
    assert_eq!(failures_of(&recs[..5]), []);
    let error = on_b(&testkit::sample(), &recs[..4], &[]).error();
    assert!(error.contains("expected at least 5,"), "{error}");
}

/// Verifies TOR-TXCAP-011, 098: a table that sends nothing on network B.
#[test]
fn tor_txcap_098_a_table_without_a_vl_on_network_b_is_an_input_error() {
    let error = Setup::n().with("--net", "B").error();
    assert_eq!(error, "ERROR table has no transmit VL on network B");
}

/// Table `t` and the records `recs` of network A with the networks A and B exchanged.
fn exchanged(mut t: Table, mut recs: Vec<Rec>) -> (Table, Vec<Rec>) {
    for vl in &mut t.vls {
        // The bits of the two networks change places.
        vl.networks = vl.networks >> 1 | (vl.networks & 1) << 1;
    }
    for rec in &mut recs {
        assert_eq!(rec.data[11], 0x20);
        rec.data[11] = 0x40;
    }
    (t, recs)
}

/// Verifies TOR-TXCAP-013: with networks A and B exchanged in the table and in the source addresses
/// a run on network B gives the report and the detail lines of the run on A, on captures that end
/// in any way. The tables have the same J on both networks or have it exchanged too, and no VL with
/// two sub-VLs: the limits and 101 have their own tests above.
#[test]
fn tor_txcap_013_a_mirrored_run_gives_the_same_report() {
    let small = |seed| {
        let small = Small::seeded(seed);
        (testkit::sample(), small.recs, small.marks)
    };
    let (mut told, mut untold) = (0, 0);
    let captures = (1..=200).map(|seed| (seed, changed::changed(seed)));
    for (seed, (t, recs, marks)) in captures.chain((1..=200).map(|seed| (seed, small(seed)))) {
        let on_a = on_b(&t, &recs, &marks).with("--net", "A");
        let (t, recs) = exchanged(t, recs);
        let on_b = on_b(&t, &recs, &marks);
        let (detail_a, detail_b) = (detail(&on_a), detail(&on_b));
        let (lines_a, status_a) = changed::run_in_time(seed, on_a);
        let (lines_b, status_b) = changed::run_in_time(seed, on_b);
        // The replacement below would hide a wrong name.
        let of_a = |line: &String| line.contains("network A");
        assert!(!lines_b.iter().any(of_a), "seed {seed}: {lines_b:?}");
        let named_a = |line: &String| {
            let line = line.replace("option net=B", "option net=A");
            line.replace("network B", "network A")
        };
        let lines_b: Vec<String> = lines_b.iter().map(named_a).collect();
        assert_eq!((lines_b, status_b), (lines_a, status_a), "seed {seed}");
        assert_eq!(detail_b, detail_a, "seed {seed}");
        let is_fitting = detail_a[0] == "placement fits=yes" || status_a != 1;
        let is = |word: &str| u32::from(!is_fitting && detail_a[1].starts_with(word));
        told += is("part ");
        untold += is("unplaced ");
    }
    assert!(told > 60 && untold > 60, "{told} {untold}");
}
