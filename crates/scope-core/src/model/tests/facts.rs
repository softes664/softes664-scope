// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Run::build`]: the frames as they lie in the file, and the facts in words.
use super::*;

use crate::table::TableError;

const APART: &str = "clocks of A and B not aligned";

/// B's port clock minus A's, ns.
const AHEAD: i64 = 3 * MS;

/// 4 periods of [`two_vls`] on A, and on B `after` ns later with some frames lost and one of them late.
fn a_and_b(after: i64) -> Vec<RawChannel> {
    let t = two_vls(0x03);
    let a = frames_of(&t, 4, SRC_NET_A, 100 * MS, all);
    let mut b = frames_of(&t, 4, SRC_NET_B, 100 * MS + after, |p, k| {
        p != 2 || k % 5 != 0
    });
    b.stamps[7] += 700_000;
    vec![a, b]
}

fn with_clocks(mut raw: Vec<RawChannel>, offsets: &[i64]) -> Vec<RawChannel> {
    for (r, &offset_ns) in raw.iter_mut().zip(offsets) {
        r.clock = Some(ClockOffset {
            offset_ns,
            error_ns: Some(0),
        });
    }
    raw
}

/// The run of `raw` with a table.
fn built(raw: Vec<RawChannel>) -> Run {
    Run::build(meta(), Some(two_vls(0x03)), raw)
}

/// The facts shown of `run`.
fn texts(run: &Run) -> Vec<String> {
    run.shown_facts().iter().map(ToString::to_string).collect()
}

/// A recording whose name says `net`.
fn recorded(mut raw: RawChannel, net: Option<Net>) -> RawChannel {
    raw.net = net;
    raw.file = Some(RecordingFile {
        path: PathBuf::from("x.pcapng"),
        net,
        sha256: [0; 32],
    });
    raw
}

/// The network and the interface of each channel.
fn nets(run: &Run) -> Vec<(Option<Net>, &str)> {
    let channels = run.channels.iter();
    channels.map(|c| (c.net, c.iface.as_str())).collect()
}

#[test]
fn time_0_is_the_first_frame_of_all_channels() {
    let first = |run: &Run| [0, 1].map(|c| run.channels[c].frames[0].t_ns);
    assert_eq!(first(&built(a_and_b(MS))), [0, MS]);
    // B's first frame is the earlier one, by the common clock alone
    let run = built(with_clocks(a_and_b(AHEAD - MS), &[0, AHEAD]));
    assert_eq!(first(&run), [MS, 0]);
}

#[test]
fn a_channel_is_on_the_network_of_its_file() {
    // the VLs of A and of B in the table: 16 on both, 32 on A alone
    let mut t = two_vls(0x03);
    t.vls[1].networks = 0x01;
    let [a, b] = [SRC_NET_A, SRC_NET_B].map(|src| frames_of(&t, 1, src, 0, all));
    let run = |raw| Run::build(meta(), Some(t.clone()), raw);
    let a_then_b = [(Some(Net::A), "eth1"), (Some(Net::B), "eth0")];
    // the cables are swapped: the frames of A are in the file of B
    let swapped = vec![
        recorded(b.clone(), Some(Net::A)),
        recorded(a.clone(), Some(Net::B)),
    ];
    let swapped = run(swapped);
    assert_eq!(nets(&swapped), a_then_b);
    // VL 32 is no VL of B, but the table has it
    for channel in &swapped.channels {
        let rows: Vec<_> = (channel.vls.iter().map(|r| (r.vl_id, r.lmax))).collect();
        assert_eq!(rows, [(0x10, Some(64)), (0x20, Some(64))]);
    }
    // a port of another capture file
    let port = |mut raw: RawChannel, net| {
        raw.net = Some(net);
        raw
    };
    let ports = run(vec![port(b.clone(), Net::A), port(a, Net::B)]);
    assert_eq!(nets(&ports), a_then_b);
    // a renamed recording names none: that of its frames, not of the first one
    let mut mixed = RawChannel::new("eth1", None);
    mixed.push(0, &frame(0x10, SRC_NET_A, 1));
    for (sn, r) in (0..).zip(&b.ranges) {
        mixed.push(MS * (sn + 1), &b.data[r.clone()]);
    }
    let renamed = run(vec![recorded(mixed, None)]);
    assert_eq!(nets(&renamed), [(Some(Net::B), "eth1")]);
    // without any frame that names one it is unknown: last, and without rows of the table
    let mut idle = RawChannel::new("eth1", None);
    idle.push(0, &arp([2; 6]));
    idle.losses = vec![(None, 1)];
    let named = frames_of(&t, 1, SRC_NET_B, 0, all);
    let idle = run(vec![recorded(idle, None), named]);
    assert_eq!(nets(&idle), [(Some(Net::B), "eth1"), (None, "eth1")]);
    assert_eq!(idle.channels[1].vls, []);
    assert_eq!(texts(&idle), ["link lost once"]);
    let find = |text| crate::query::find(&idle, &crate::query::parse(text).unwrap());
    assert_eq!(
        find("net A").unwrap_err().to_string(),
        "network A has no channel; present: B"
    );
    assert_eq!(find("arp").unwrap().len(), 1);
}

#[test]
fn a_frame_that_is_left_out_names_no_network() {
    let mut raw = RawChannel::new("eth1", None);
    raw.push(i64::MAX, &frame(0x10, SRC_NET_A, 1));
    raw.push(0, &frame(0x10, SRC_NET_B, 1));
    raw.find_net();
    assert_eq!(raw.net, Some(Net::B));
}

#[test]
fn a_run_without_frames_says_so() {
    let mut a = RawChannel::new("eth0", Some(Net::A));
    a.losses = vec![(None, 2)];
    let run = built(vec![a, RawChannel::new("eth1", Some(Net::B))]);
    assert_eq!(texts(&run), ["A: link lost 2 times", "no frames recorded"]);
}

#[test]
fn frames_with_impossible_stamps_are_left_out_and_counted() {
    let mut raw = a_and_b(0);
    raw[0].stamps[3] = i64::MAX;
    raw[1].stamps[4] = i64::MIN;
    raw[1].stamps[5] = MAX_STAMP_NS + 1;
    let len = raw[1].stamps.len();
    let run = built(raw);
    let texts = texts(&run);
    assert_eq!(texts[0], "3 frames left out: impossible time stamp");
    assert_eq!(texts[1..], [APART]);
    assert_eq!(run.channels[1].frames.len(), len - 2);
}

#[test]
fn a_time_of_the_board_beyond_a_period_is_unknown() {
    for (ns, want, text) in [
        (MAX_LIMIT_NS, Some(MAX_LIMIT_NS), "128000000"),
        (-MAX_LIMIT_NS, Some(-MAX_LIMIT_NS), "-128000000"),
        (MAX_LIMIT_NS + 1, None, "unknown"),
        (-MAX_LIMIT_NS - 1, None, "unknown"),
        (i64::MAX, None, "unknown"),
        (i64::MIN, None, "unknown"),
    ] {
        let meta = Meta {
            lb_a_ns: Some(ns),
            late_max_b_ns: Some(ns),
            ..Meta::default()
        };
        let run = Run::build(meta, None, Vec::new());
        for time in [run.meta.lb(Net::A), run.meta.late_max(Net::B)] {
            let time = time.expect("the file has a value");
            assert_eq!(
                (time.ns(), time.text(|ns| ns.to_string())),
                (want, text.into())
            );
        }
        assert_eq!(
            (run.meta.lb(Net::B), run.meta.late_max(Net::A)),
            (None, None)
        );
    }
}

#[test]
fn the_clocks_are_apart_when_an_offset_lacks_between_frames_of_a_and_b() {
    let apart = |run: &Run| texts(run) == [APART];
    assert!(apart(&built(a_and_b(0))));
    // one offset of two is none
    assert!(apart(&built(with_clocks(a_and_b(0), &[0]))));
    // also without a table
    assert!(apart(&Run::build(meta(), None, a_and_b(0))));
    let whole = |run: &Run| run.facts.is_empty();
    assert!(whole(&built(with_clocks(a_and_b(0), &[0, AHEAD]))));
    // there is nothing to compare
    let mut raw = a_and_b(0);
    raw.truncate(1);
    assert!(whole(&built(raw.clone())));
    raw.push(raw[0].clone());
    assert!(whole(&built(raw.clone())), "two ports of A");
    raw[1] = RawChannel::new("eth1", Some(Net::B));
    assert!(whole(&built(raw)), "no frame on B");
}

#[test]
fn frames_of_the_capture_host_are_no_frames_received_on_a_network() {
    let host = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
    for (src, received) in [(host, false), ([2; 6], true)] {
        let mut b = RawChannel::new("eth1", Some(Net::B));
        b.mac = Some(host);
        b.push(100 * MS, &arp(src));
        let raw = vec![a_and_b(0).remove(0), b];
        let apart: &[&str] = if received { &[APART] } else { &[] };
        assert_eq!(texts(&built(raw.clone())), apart, "{src:?}");
        let run = built(with_clocks(raw, &[0, AHEAD]));
        assert_eq!((run.aligned.is_some(), texts(&run)), (received, vec![]));
    }
}

#[test]
fn absurd_counts_of_lost_links_do_not_overflow() {
    let mut a = RawChannel::new("eth0", Some(Net::A));
    a.push(0, &frame(0x10, SRC_NET_A, 1));
    a.losses = vec![(None, u64::MAX), (None, 1)];
    let run = built(vec![a.clone()]);
    assert_eq!(texts(&run), [format!("A: link lost {} times", u64::MAX)]);
    a.losses = vec![(None, 1)];
    assert_eq!(texts(&built(vec![a])), ["A: link lost once"]);
}

/// A run without frames that says `facts` alone.
fn saying(facts: Vec<Fact>) -> Run {
    let mut run = built(Vec::new());
    run.facts = facts;
    run
}

#[test]
fn each_kind_has_its_key_and_its_words() {
    let table = TableError::Version(3);
    let wrong_table = format!("table unusable: {table}");
    let kinds = [
        (FactKind::Drops { n: 3 }, "drops", "3 frames not recorded"),
        (FactKind::Drops { n: 1 }, "drops", "1 frame not recorded"),
        (
            FactKind::LinkLost { n: 5 },
            "link_lost",
            "link lost 5 times",
        ),
        (
            FactKind::FileTruncated { frames: 1 },
            "file_truncated",
            "file cut or damaged after 1 frame",
        ),
        (
            FactKind::TableUnusable(table),
            "table_unusable",
            &wrong_table,
        ),
        (FactKind::NoFrames, "no_frames", "no frames recorded"),
        (
            FactKind::StampsDropped { n: 4 },
            "stamps_dropped",
            "4 frames left out: impossible time stamp",
        ),
        (FactKind::ClocksApart, "clocks_apart", APART),
        (FactKind::NoTable, "no_table", "no table"),
        (FactKind::NoConsole, "no_console", "no console log"),
        (
            FactKind::ConsoleUnusable,
            "console_unusable",
            "console log unusable",
        ),
        (
            FactKind::DropsUnknown { partly: false },
            "drops_unknown",
            "lost frames unknown: the file has no counts",
        ),
        (
            FactKind::DropsUnknown { partly: true },
            "drops_unknown",
            "lost frames unknown: no count for this port",
        ),
    ];
    for (kind, key, text) in kinds {
        let fact = Fact::of_net(kind, Some(Net::B));
        assert_eq!((fact.key(), fact.text().as_str()), (key, text));
        assert_eq!(fact.to_string(), format!("B: {text}"));
        assert_eq!(Fact::of_run(kind).to_string(), text);
    }
}

#[test]
fn the_facts_shown_are_in_their_order_without_what_a_file_came_without() {
    let of_a = |kind| Fact::of_net(kind, Some(Net::A));
    let run = saying(vec![
        Fact::of_run(FactKind::NoTable),
        Fact::of_run(FactKind::ClocksApart),
        of_a(FactKind::FileTruncated { frames: 7 }),
        Fact::of_run(FactKind::NoConsole),
        Fact::of_run(FactKind::ConsoleUnusable),
        of_a(FactKind::DropsUnknown { partly: true }),
        Fact::of_run(FactKind::StampsDropped { n: 4 }),
        of_a(FactKind::LinkLost { n: 2 }),
        of_a(FactKind::Drops { n: 3 }),
    ]);
    assert_eq!(
        texts(&run),
        [
            "A: 3 frames not recorded",
            "A: link lost 2 times",
            "A: file cut or damaged after 7 frames",
            "4 frames left out: impossible time stamp",
            APART,
        ]
    );
}
