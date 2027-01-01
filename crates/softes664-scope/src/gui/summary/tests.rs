// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::Path;

use scope_core::model::{Aligned, IfaceStats, LbSource, Meta, RawChannel, RunStats};

use super::*;

mod link_lost;

fn tx100() -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open(&path).expect("tx_100 opens")
}

#[test]
fn tx100_summary() {
    let run = tx100();
    let s = summary(&run);
    let get = |k: &str| {
        s.iter()
            .find(|i| i.key == k)
            .map_or_default(|i| i.value.clone())
    };
    assert_eq!(get("Link"), "100 Mb/s · 3 TX VLs");
    assert_eq!(get("Lb (board)"), "A 195.000 us");
    assert_eq!(get("late_max (board)"), "A 9.666 us");
    assert_eq!(get("Frames"), "A 2240");
    // it names no End System
    let keys: Vec<&str> = s.iter().map(|i| i.key.as_str()).collect();
    let of_the_board = ["Lb (board)", "late_max (board)"];
    assert_eq!(
        keys,
        [
            "Channels",
            "Link",
            of_the_board[0],
            of_the_board[1],
            "Frames"
        ]
    );
}

/// The value of the item `key` of the summary of `run`, if it is shown.
fn value(run: &Run, key: &str) -> Option<String> {
    let s = summary(run);
    s.into_iter().find(|i| i.key == key).map(|i| i.value)
}

/// `tx_100` with a second channel, a copy of the first on network B.
fn two_networks() -> Run {
    let mut run = tx100();
    let mut b = run.channels[0].clone();
    b.net = Some(Net::B);
    run.channels.push(b);
    run
}

#[test]
fn a_field_without_a_value_is_left_out() {
    let mut run = two_networks();
    run.meta.board = Some(String::new());
    run.meta.note = Some(String::new());
    run.meta.lb_a_ns = None;
    run.meta.lb_b_ns = None;
    run.meta.late_max_a_ns = None;
    run.meta.late_max_b_ns = None;
    run.table = None;
    let keys: Vec<String> = summary(&run).into_iter().map(|i| i.key).collect();
    assert_eq!(keys, ["Channels", "Link", "Frames"]);
}

#[test]
fn a_field_with_a_value_on_one_network_stays() {
    let mut run = two_networks();
    run.meta.lb_a_ns = Some(195_000);
    run.meta.lb_b_ns = None;
    run.meta.late_max_a_ns = None;
    run.meta.late_max_b_ns = Some(9_666);
    let get = |key| value(&run, key).expect("shown");
    assert_eq!(get("Lb (board)"), "A 195.000 us · B —");
    assert_eq!(get("late_max (board)"), "A — · B 9.666 us");
}

#[test]
fn a_time_of_the_board_that_cannot_be_is_unknown() {
    let mut run = two_networks();
    run.meta.lb_a_ns = Some(i64::MAX);
    run.meta.lb_b_ns = None;
    run.meta.late_max_a_ns = Some(i64::MIN);
    run.meta.late_max_b_ns = Some(9_666);
    let get = |key| value(&run, key).expect("shown");
    assert_eq!(get("Lb (board)"), "A unknown · B —");
    assert_eq!(get("late_max (board)"), "A unknown · B 9.666 us");
}

#[test]
fn the_clocks_are_there_with_their_error_when_they_are_aligned() {
    let mut run = two_networks();
    assert_eq!(value(&run, "Clocks of A and B"), None);
    for (error_ns, text) in [
        (Some(120), "aligned ± 120 ns"),
        (None, "aligned, error unknown"),
    ] {
        run.aligned = Some(Aligned { error_ns });
        assert_eq!(value(&run, "Clocks of A and B").as_deref(), Some(text));
    }
}

#[test]
fn a_field_that_gives_a_reason_has_a_value() {
    let mut run = two_networks();
    run.table = None;
    run.meta.speed_mbps = None;
    run.stats = Some(RunStats::default());
    let get = |key| value(&run, key).expect("shown");
    assert_eq!(get("Link"), "speed unknown · no table");
    assert_eq!(get("Drops"), "unknown");
}

#[test]
fn an_lb_typed_in_by_hand_stays_marked_manual() {
    let mut run = tx100();
    run.meta.lb_source = Some(LbSource::Manual);
    let s = summary(&run);
    let keys: Vec<&str> = s.iter().map(|i| i.key.as_str()).collect();
    let at = keys.iter().position(|&k| k == "Lb (manual)");
    let at = at.expect("the value typed in");
    assert_eq!(keys[at + 1], "late_max (board)");
    assert_eq!(s[at].value, "A 195.000 us");
}

#[test]
fn tx100_packed_summary_matches_the_trio() {
    let pcap = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = scope_file::trio::read(&pcap, None, None).expect("trio reads");
    src.meta.board = Some("es664".to_owned());
    let out = std::env::temp_dir().join(format!(
        "softes664-scope-summary-{}.scope.pcapng",
        std::process::id()
    ));
    src.write(&out, true).expect("packed");
    let packed = scope_file::open(&out);
    let _ = std::fs::remove_file(&out);
    let packed = packed.expect("packed opens");
    let trio = tx100();
    let strip = |s: Vec<Item>| -> Vec<(String, String)> {
        s.into_iter()
            .filter(|i| i.key != "End System")
            .map(|i| (i.key, i.value))
            .collect()
    };
    assert_eq!(strip(summary(&packed)), strip(summary(&trio)));
    assert!(summary(&packed).iter().all(|i| i.key != "Drops"));
    assert_eq!(
        summary(&packed)
            .iter()
            .find(|i| i.key == "End System")
            .map(|i| i.value.as_str()),
        Some("es664")
    );
}

#[test]
fn a_run_without_channels_has_the_link_alone() {
    let run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
    let keys: Vec<String> = summary(&run).into_iter().map(|i| i.key).collect();
    assert_eq!(keys, ["Link"], "no field without a value");
}

fn get(s: &[Item], k: &str) -> Option<String> {
    s.iter().find(|i| i.key == k).map(|i| i.value.clone())
}

/// `tx_100` as if captured by the agent on A and an idle B, with `drops` per interface.
fn captured(drops: [Option<u64>; 2]) -> Run {
    let mut run = tx100();
    run.meta.from_trio = false;
    let iface = |name: &str, net, frames, drops| IfaceStats {
        iface: name.into(),
        net: Some(net),
        frames: Some(frames),
        drops,
        link_losses: None,
        damaged: None,
    };
    run.stats = Some(RunStats {
        ifaces: vec![
            iface("cap0", Net::A, 2240, drops[0]),
            iface("port2", Net::B, 0, drops[1]),
        ],
        stop_utc_ns: None,
    });
    run
}

#[test]
fn drops_in_the_summary() {
    assert_eq!(get(&summary(&tx100()), "Drops"), None, "old trio: no item");
    let s = summary(&captured([Some(0), Some(5)]));
    assert_eq!(get(&s, "Drops").as_deref(), Some("A 0 · B 5"));
    // after Frames
    let at = |k: &str| s.iter().position(|i| i.key == k).unwrap();
    assert_eq!(at("Drops"), at("Frames") + 1);
    let s = summary(&captured([None, None]));
    assert_eq!(get(&s, "Drops").as_deref(), Some("unknown"));
    // our file without a stats block
    let mut run = captured([None, None]);
    run.stats = Some(RunStats::default());
    assert_eq!(get(&summary(&run), "Drops").as_deref(), Some("unknown"));
}
