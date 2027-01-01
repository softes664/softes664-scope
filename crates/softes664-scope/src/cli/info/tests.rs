// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_core::model::{Fact, FactKind, IfaceStats, Meta, RawChannel, RunStats, VlRow};

use super::*;

fn stats(ifaces: &[(&str, Option<Net>, Option<u64>)]) -> RunStats {
    RunStats {
        ifaces: ifaces
            .iter()
            .map(|&(name, net, drops)| IfaceStats {
                iface: name.into(),
                net,
                frames: Some(0),
                drops,
                link_losses: None,
                damaged: None,
            })
            .collect(),
        stop_utc_ns: None,
    }
}

/// A run with an empty channel, B on `eth1`, and no fact.
fn empty_run() -> Run {
    let channel = RawChannel::new("eth1", Some(Net::B));
    let mut run = Run::build(Meta::default(), None, vec![channel]);
    run.facts.clear();
    run
}

fn text_of(run: &Run) -> String {
    summary(Path::new("x.scope.pcapng"), run, &Results::default())
}

fn json_of(run: &Run) -> serde_json::Value {
    let summary = Summary::of(Path::new("x.scope.pcapng"), run, &Results::default());
    serde_json::to_value(summary).unwrap()
}

#[test]
fn negative_times_carry_u2212_in_the_text_alone() {
    // Only a negative value carries a sign, written U+2212
    assert_eq!(ms(-1_570), "\u{2212}0.001570 ms");
    assert_eq!(ms(1_570), "0.001570 ms");
    let ns = |t| Some(BoardTime::Ns(t));
    let both = per_net(ns(-160), ns(-1));
    assert_eq!(both, "A \u{2212}160 ns, B \u{2212}1 ns");
    assert_eq!(per_net(ns(0), None), "A 0 ns, B -");
    let mut run = empty_run();
    run.meta.lb_a_ns = Some(-640);
    let s = text_of(&run);
    assert!(s.contains("Lb (board): A \u{2212}640 ns, B -\n"), "{s}");
    let j = json_of(&run);
    assert_eq!(j["lb_ns"], serde_json::json!({"A": -640, "B": null}));
    assert_eq!(j["lb_source"], serde_json::Value::Null);
}

#[test]
fn a_vl_that_is_not_in_the_table_has_its_frames_alone() {
    let mut run = empty_run();
    let row = |vl_id, bag_ns, lmax| VlRow {
        vl_id,
        bag_ns,
        lmax,
        frames: vec![0, 1],
    };
    run.channels[0].vls = vec![row(17, None, None), row(18, Some(4_000_000), Some(64))];
    let s = text_of(&run);
    let lines = "channel B (eth1): 0 frames\n  VL 17: 2 frames\n  \
                 VL 18: 2 frames, BAG 4 ms, Lmax 64\n";
    assert!(s.ends_with(lines), "{s}");
    assert_eq!(
        json_of(&run)["channels"],
        serde_json::json!([{"net": "B", "iface": "eth1", "frames": 0, "vls": [
            {"vl": 17, "frames": 2, "bag_ns": null, "lmax": null},
            {"vl": 18, "frames": 2, "bag_ns": 4_000_000, "lmax": 64},
        ], "other": [], "unparsed": 0, "host_frames": 0}])
    );
}

#[test]
fn json_keeps_an_unknown_count_per_interface() {
    let mut run = empty_run();
    assert_eq!(json_of(&run)["drops"], serde_json::Value::Null);
    let mut counts = stats(&[("cap0", Some(Net::A), Some(0)), ("usb0", None, None)]);
    counts.ifaces[0].frames = Some(7);
    counts.ifaces[1].frames = None;
    (counts.ifaces[0].link_losses, counts.ifaces[0].damaged) = (Some(2), Some(3));
    run.stats = Some(counts);
    assert_eq!(
        json_of(&run)["drops"],
        serde_json::json!([
            {"iface": "cap0", "net": "A", "frames": 7, "drops": 0, "link_losses": 2, "damaged": 3},
            {"iface": "usb0", "net": null, "frames": null, "drops": null, "link_losses": null,
                "damaged": null}
        ])
    );
}

#[test]
fn drops_text_names_an_interface_without_a_network() {
    let s = stats(&[("cap0", Some(Net::A), Some(0)), ("usb0", None, Some(5))]);
    assert_eq!(s.drops_text(", "), "A 0, usb0 5");
    // a count that is not known hides no other
    let s = stats(&[("cap0", Some(Net::A), Some(0)), ("usb0", None, None)]);
    assert_eq!(s.drops_text(", "), "A 0, usb0 unknown");
    let s = stats(&[("cap0", Some(Net::A), None), ("usb0", None, None)]);
    assert_eq!(s.drops_text(", "), "unknown");
    assert_eq!(RunStats::default().drops_text(", "), "unknown");
}

#[test]
fn link_text_has_the_damaged_frames_and_says_what_is_not_known() {
    let text = |counts: [(Option<u64>, Option<u64>); 2]| {
        let mut s = stats(&[("cap0", Some(Net::A), None), ("cap1", Some(Net::B), None)]);
        for (i, count) in s.ifaces.iter_mut().zip(counts) {
            (i.link_losses, i.damaged) = count;
        }
        s.link_text(", ")
    };
    let none = (Some(0), Some(0));
    for (b, want) in [
        (none, "A 0, B 0"),
        ((Some(2), Some(3)), "A 0, B 2 (3 damaged frames)"),
        ((Some(1), Some(1)), "A 0, B 1 (1 damaged frame)"),
        ((None, None), "A 0, B unknown"),
    ] {
        assert_eq!(text([none, b]).as_deref(), Some(want));
    }
    assert_eq!(text([(None, None); 2]), None, "no file of ours says it");
}

#[test]
fn a_fact_has_a_line_and_an_object() {
    let mut run = empty_run();
    assert_eq!(json_of(&run)["facts"], serde_json::json!([]));
    run.facts = vec![
        Fact::of_net(FactKind::Drops { n: 5 }, None),
        Fact::of_net(FactKind::FileTruncated { frames: 7 }, Some(Net::B)),
    ];
    let s = text_of(&run);
    let lines = "fact: 5 frames not recorded\nfact: B: file cut or damaged after 7 frames\n";
    assert!(s.ends_with(lines), "{s}");
    assert_eq!(
        json_of(&run)["facts"],
        serde_json::json!([
            {"key": "drops", "net": null, "text": "5 frames not recorded"},
            {"key": "file_truncated", "net": "B", "text": "file cut or damaged after 7 frames"},
        ])
    );
}

#[test]
fn a_time_of_the_board_that_cannot_be_is_unknown_and_one_that_is_not_there_a_dash() {
    let mut run = empty_run();
    run.meta.lb_a_ns = Some(i64::MAX);
    run.meta.lb_b_ns = Some(-640);
    run.meta.late_max_b_ns = Some(i64::MIN);
    let s = text_of(&run);
    let lines = "Lb (board): A unknown, B \u{2212}640 ns\nlate_max (board): A -, B unknown\n";
    assert!(s.contains(lines), "{s}");
    let j = json_of(&run);
    assert_eq!(j["lb_ns"], serde_json::json!({"A": null, "B": -640}));
    assert_eq!(j["late_max_ns"], serde_json::json!({"A": null, "B": null}));
}

#[test]
fn the_error_of_the_clocks_has_a_line_and_an_object() {
    let mut run = empty_run();
    assert!(!text_of(&run).contains("clocks"));
    assert_eq!(json_of(&run)["clocks"], serde_json::Value::Null);
    for (error_ns, text) in [
        (Some(9_000_000), "aligned ± 9.000 000 ms"),
        (None, "aligned, error unknown"),
    ] {
        run.aligned = Some(Aligned { error_ns });
        let s = text_of(&run);
        assert!(s.contains(&format!("\nclocks of A and B: {text}\n")), "{s}");
        let want = serde_json::json!({"error_ns": error_ns});
        assert_eq!(json_of(&run)["clocks"], want);
    }
}

#[test]
fn other_traffic_and_the_frames_of_the_host_are_counted() {
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x20];
    let mut arp = vec![0xff; 6];
    arp.extend(host);
    arp.extend([0x08, 0x06]);
    arp.resize(60, 0);
    let mut ipv6 = arp.clone();
    ipv6[6] = 2; // from somebody else
    ipv6[12..14].copy_from_slice(&[0x86, 0xdd]);
    let mut channel = RawChannel::new("eth0", Some(Net::A));
    channel.mac = Some(host);
    let cut = vec![0x03, 0, 0];
    for (t, bytes) in (0..).zip([&arp, &ipv6, &arp, &cut]) {
        channel.push(t, bytes);
    }
    let run = Run::build(Meta::default(), None, vec![channel]);
    let s = text_of(&run);
    let lines = "channel A (eth0): 4 frames\n  other traffic: 3 frames (ARP 2, Ethertype 0x86dd 1)\n  \
                 not parsed: 1 frames\n  sent by the capture host: 2 frames\n";
    assert!(s.ends_with(lines), "{s}");
    let j = json_of(&run);
    let other = serde_json::json!([
        {"proto": "ARP", "frames": 2},
        {"proto": "Ethertype 0x86dd", "frames": 1},
    ]);
    assert_eq!(j["channels"][0]["other"], other);
    assert_eq!(j["channels"][0]["unparsed"], 1);
    assert_eq!(j["channels"][0]["host_frames"], 2);
}

#[test]
fn a_channel_without_other_frames_has_no_line_and_the_keys() {
    let run = empty_run();
    let s = text_of(&run);
    assert!(s.ends_with("channel B (eth1): 0 frames\n"), "{s}");
    let j = json_of(&run);
    assert_eq!(j["channels"][0]["other"], serde_json::json!([]));
    assert_eq!(j["channels"][0]["unparsed"], 0);
    assert_eq!(j["channels"][0]["host_frames"], 0);
}

#[test]
fn a_channel_whose_network_no_frame_names_is_unknown() {
    let channel = RawChannel::new("eth1", None);
    let run = Run::build(Meta::default(), None, vec![channel]);
    let s = text_of(&run);
    assert!(s.contains("\nchannel unknown (eth1): 0 frames\n"), "{s}");
    let j = json_of(&run);
    assert_eq!(j["channels"][0]["net"], serde_json::Value::Null);
}

#[test]
fn a_table_that_cannot_be_used_is_named_by_its_file() {
    let mut run = empty_run();
    run.table_file = Some("x.table.bin".into());
    let error = scope_core::table::parse(&[]).unwrap_err();
    run.facts = vec![Fact::of_run(FactKind::TableUnusable(error))];
    let text = json_of(&run)["facts"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.ends_with(" (x.table.bin)"), "{text}");
    assert!(text_of(&run).ends_with(&format!("fact: {text}\n")));
}
