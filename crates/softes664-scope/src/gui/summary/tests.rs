// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

mod unchecked;

#[test]
fn ms3_rounds_without_negative_zero() {
    assert_eq!(ms3(17_999_600), "18.000 ms");
    assert_eq!(ms3(17_999_400), "17.999 ms");
    assert_eq!(ms3(-400), "0.000 ms");
    assert_eq!(ms3(-1_500), "\u{2212}0.002 ms");
    assert_eq!(ms3(500_000), "0.500 ms");
}
use scope_core::model::{CopySkew, IfaceStats, LbSource, Meta, RawChannel, RunStats};
use std::path::Path;

fn tx100() -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open::open(&path).expect("tx_100 opens")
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
    assert_eq!(get("Clock fit"), "A drift −0.16 ppm · spread 1570 ns");
    assert_eq!(get("Allowed jitter"), "A 196.960 us");
    assert_eq!(get("Lb (board)"), "A 195.000 us");
    assert_eq!(get("late_max (board)"), "A 9.666 us");
    assert_eq!(get("Frames"), "A 2240");
    assert!(s.iter().all(|i| i.key != "End System"), "it names none");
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
    b.net = Net::B;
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
    run.channels[0].fit = None;
    run.channels[1].fit = None;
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
    run.channels[1].fit = None;
    let get = |key| value(&run, key).expect("shown");
    assert_eq!(get("Lb (board)"), "A 195.000 us · B —");
    assert_eq!(get("late_max (board)"), "A — · B 9.666 us");
    assert!(get("Clock fit").ends_with(" · B none"));
}

#[test]
fn a_field_that_gives_a_reason_has_a_value() {
    let mut run = two_networks();
    run.table = None;
    run.meta.speed_mbps = None;
    run.stats = Some(RunStats::default());
    run.copy_skew = CopySkew::NoClocks;
    let get = |key| value(&run, key).expect("shown");
    assert_eq!(get("Link"), "speed unknown · no table");
    assert_eq!(get("Drops"), "unknown");
    assert_eq!(get("A/B skew"), "not measured (port clock offset unknown)");
}

#[test]
fn an_lb_typed_in_by_hand_stays_marked_manual() {
    let mut run = tx100();
    run.meta.lb_source = Some(LbSource::Manual);
    let s = summary(&run);
    let keys: Vec<&str> = s.iter().map(|i| i.key.as_str()).collect();
    let at = keys.iter().position(|&k| k == "Allowed jitter");
    let at = at.expect("the limit");
    assert_eq!(
        keys[at..at + 3],
        ["Allowed jitter", "Lb (manual)", "late_max (board)"]
    );
    assert_eq!(s[at + 1].value, "A 195.000 us");
}

#[test]
fn a_late_frame_names_the_allowed_jitter() {
    let mut run = tx100();
    let frame = run.channels[0].vls[1].frames[3];
    run.channels[0].frames[frame as usize].late_ns = Some(200_000);
    let w = Warning::at(WarningKind::Late, Net::A, 0, 0, Some(frame));
    let text = describe(&run, &w);
    assert!(
        text.ends_with(" late 200.000 us > allowed jitter 196.960 us"),
        "{text}"
    );
}

#[test]
fn tx100_packed_summary_and_chips_match_the_trio() {
    let pcap = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = scope_file::trio::read(&pcap, None, None).expect("trio reads");
    src.meta.board = Some("es664".to_owned());
    let out = std::env::temp_dir().join(format!(
        "softes664-scope-summary-{}.scope.pcapng",
        std::process::id()
    ));
    src.write(&out, true).expect("packed");
    let packed = scope_file::open::open(&out);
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
    let kinds = |run| groups(run).iter().map(|g| g.kind).collect::<Vec<_>>();
    let unknown = WarningKind::DropsUnknown { partly: false };
    assert_eq!(
        (kinds(&packed), kinds(&trio)),
        (vec![unknown], vec![unknown])
    );
}

/// An ARP request record (broadcast destination, Ethertype 0x0806), 60 bytes.
fn arp_record() -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, 0x20, 0x08, 0x06]);
    f.resize(60, 0);
    f
}

#[test]
fn the_four_chip_families_have_four_grounds() {
    let tones = [
        ChipTone::Orange,
        ChipTone::Red,
        ChipTone::Pink,
        ChipTone::Grey,
    ];
    for (i, a) in tones.iter().enumerate() {
        let (ground, _) = a.colours();
        for b in &tones[i + 1..] {
            assert_ne!(ground, b.colours().0, "{a:?} and {b:?}");
        }
    }
}

#[test]
fn chip_tone_grey_for_other_traffic() {
    assert_eq!(chip_tone(WarningKind::Other), ChipTone::Grey);
    assert_eq!(chip_tone(WarningKind::Drops { n: 1 }), ChipTone::Red);
    assert_eq!(
        chip_tone(WarningKind::NoFrames { periods: None }),
        ChipTone::Red
    );
    for kind in [
        WarningKind::Missing,
        WarningKind::CopyMissing,
        WarningKind::Late,
    ] {
        assert_eq!(chip_tone(kind), ChipTone::Orange, "{kind:?}");
    }
    assert_eq!(chip_tone(WarningKind::Unparsed), ChipTone::Grey);
}

#[test]
fn host_chip_is_grey_and_names_the_capture_host() {
    assert_eq!(chip_tone(WarningKind::HostFrame), ChipTone::Grey);
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x20];
    let mut rec = vec![0xff; 6];
    rec.extend_from_slice(&host);
    rec.extend_from_slice(&[0x08, 0x06]);
    rec.resize(60, 0);
    let mut ch = RawChannel::new("eth0", Some(Net::A));
    ch.mac = Some(host);
    ch.push(0, &rec);
    ch.push(1_000_000, &rec);
    let run = Run::build(Meta::default(), None, vec![ch]);
    let host_groups: Vec<Group> = groups(&run)
        .into_iter()
        .filter(|g| g.kind == WarningKind::HostFrame)
        .collect();
    assert_eq!(host_groups.len(), 1);
    assert_eq!(host_groups[0].items.len(), 1, "one warning for the channel");
    assert_eq!(
        chip_text(&run, &host_groups[0]),
        format!("A · {}", WarningKind::HostFrame.label())
    );
}

#[test]
fn host_chip_has_no_count_with_two_channels_on_one_network() {
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x20];
    let mut rec = vec![0xff; 6];
    rec.extend_from_slice(&host);
    rec.extend_from_slice(&[0x08, 0x06]);
    rec.resize(60, 0);
    let mut ch1 = RawChannel::new("eth0", Some(Net::A));
    ch1.mac = Some(host);
    ch1.push(0, &rec);
    let mut ch2 = RawChannel::new("eth1", Some(Net::A));
    ch2.mac = Some(host);
    ch2.push(1_000_000, &rec);
    let run = Run::build(Meta::default(), None, vec![ch1, ch2]);
    let g: Vec<Group> = groups(&run)
        .into_iter()
        .filter(|g| g.kind == WarningKind::HostFrame)
        .collect();
    assert_eq!(g.len(), 1, "one chip for network A");
    assert_eq!(g[0].items.len(), 2, "one warning per channel");
    let want = format!("A · {}", WarningKind::HostFrame.label());
    assert_eq!(chip_text(&run, &g[0]), want, "no count");
}

#[test]
fn other_chip_names_protocols_over_both_interfaces() {
    let arp = arp_record();
    let mut tftp = arp_record();
    tftp[0..6].copy_from_slice(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55]);
    tftp[12..14].copy_from_slice(&[0x08, 0x00]);
    tftp.truncate(14);
    tftp.extend_from_slice(&[
        0x45, 0, 0, 46, 0, 0, 0, 0, 1, 17, 0, 0, 10, 0, 0, 2, 10, 0, 0, 1,
    ]);
    tftp.extend_from_slice(&[0x04, 0xd2, 0, 69, 0, 26, 0, 0, 0, 1]);
    tftp.resize(60, 0);
    // two interfaces on network A: one chip, counts summed; B has one ARP frame
    let mut a1 = RawChannel::new("eth0", Some(Net::A));
    a1.push(0, &arp);
    a1.push(2_000_000, &tftp);
    let mut a2 = RawChannel::new("eth1", Some(Net::A));
    a2.push(1_000_000, &arp);
    let mut b1 = RawChannel::new("eth2", Some(Net::B));
    b1.push(3_000_000, &arp);
    let run = Run::build(Meta::default(), None, vec![a1, a2, b1]);
    let gs = groups(&run);
    let a: Vec<&Group> = gs.iter().filter(|g| g.net == Some(Net::A)).collect();
    assert_eq!(a.len(), 1, "one chip for network A");
    assert_eq!(a[0].items.len(), 3);
    assert_eq!(chip_text(&run, a[0]), "A · other traffic: ARP 2, TFTP 1");
    assert_eq!(
        chip_query(a[0].kind, a[0].net).as_deref(),
        Some("other net A")
    );
    assert_eq!(gs.iter().filter(|g| g.net == Some(Net::B)).count(), 1);
}

#[test]
fn empty_run_summary_and_warnings() {
    let run = Run::build(Meta::default(), None, Vec::<RawChannel>::new());
    let keys: Vec<String> = summary(&run).into_iter().map(|i| i.key).collect();
    assert_eq!(keys, ["Link"], "no field without a value");
    for g in groups(&run) {
        let w = &run.warnings[g.items[0]];
        assert!(!chip_text(&run, &g).is_empty(), "no chip text for {w:?}");
        assert_eq!(chip_query(w.kind, w.net), None, "{w:?}");
    }
}

#[test]
fn warnings_grouped_by_kind_and_network() {
    let mut run = tx100();
    let a = |kind, t_ns, frame| Warning::at(kind, Net::A, 0, t_ns, frame);
    let slot = run.channels[0].vls[0].slots[2];
    let fi = run.channels[0].vls[1].frames[3];
    let missing = Warning {
        slot: Some((0, 2)),
        ..a(WarningKind::Missing, slot.t_ns, None)
    };
    run.warnings = vec![
        Warning::run(WarningKind::NoConsole),
        missing,
        a(WarningKind::Late, 5, Some(fi)),
        missing,
        Warning::run(WarningKind::FileTruncated { frames: 7 }),
    ];
    let g = groups(&run);
    assert_eq!(g.len(), 4);
    assert_eq!(g[1].items, vec![1, 3]);
    assert_eq!(
        chip_text(&run, &g[0]),
        "no console log: the board's Lb and late_max unknown"
    );
    assert_eq!(chip_text(&run, &g[3]), "file truncated after 7 frames");
    let vl = run.channels[0].vls[0].vl_id;
    let t = format!("{:.3} ms", slot.t_ns as f64 / 1e6);
    // the first warning of the group and the count, no position
    assert_eq!(
        chip_text(&run, &g[1]),
        format!("A · VL {vl} slot {t}: no frame · 2")
    );
    let f = &run.channels[0].frames[fi as usize];
    let late = chip_text(&run, &g[2]);
    assert!(
        late.starts_with(&format!("A · VL {} SN{} late ", f.vl, f.sn)),
        "{late}"
    );
    assert_eq!(
        late,
        describe(&run, &run.warnings[2]),
        "one warning: no count"
    );
    // queries: run warnings none; the others name their key and network
    assert_eq!(chip_query(g[0].kind, g[0].net), None);
    assert_eq!(
        chip_query(g[1].kind, g[1].net).as_deref(),
        Some("warn missing net A")
    );
    assert_eq!(
        chip_query(g[2].kind, g[2].net).as_deref(),
        Some("warn late net A")
    );
    assert_eq!(chip_query(g[3].kind, g[3].net), None);
}

#[test]
fn chip_queries_per_kind_and_network() {
    let q = |kind, net| chip_query(kind, net);
    assert_eq!(
        q(WarningKind::HostFrame, Some(Net::A)).as_deref(),
        Some("host net A")
    );
    assert_eq!(
        q(WarningKind::Other, Some(Net::B)).as_deref(),
        Some("other net B")
    );
    assert_eq!(
        q(WarningKind::Unparsed, Some(Net::A)).as_deref(),
        Some("unparsed net A")
    );
    for (kind, key) in [
        (WarningKind::Late, "late"),
        (WarningKind::Unmatched, "unmatched"),
        (WarningKind::Missing, "missing"),
        (WarningKind::CopyMissing, "copy_missing"),
        (WarningKind::CopySkew, "copy_skew"),
        (WarningKind::IncompleteMessage, "incomplete_message"),
        (WarningKind::NetworkFromInterface, "network_from_interface"),
    ] {
        assert_eq!(q(kind, Some(Net::B)), Some(format!("warn {key} net B")));
        assert_eq!(q(kind, None), Some(format!("warn {key}")), "no network");
    }
    for kind in [
        WarningKind::NoTable,
        WarningKind::NoConsole,
        WarningKind::Drops { n: 1 },
        WarningKind::NoFrames { periods: None },
    ] {
        assert!(!kind.names_target());
        assert_eq!(q(kind, Some(Net::A)), None, "{kind:?}");
    }
}

#[test]
fn chip_queries_parse_and_find_their_warnings() {
    let mut run = tx100();
    let fs = &run.channels[0].vls[1].frames;
    let (f0, f1) = (fs[3], fs[7]);
    let late = |f: u32| {
        let t = run.channels[0].frames[f as usize].t_ns;
        Warning::at(WarningKind::Late, Net::A, 0, t, Some(f))
    };
    run.warnings = vec![late(f0), late(f1), Warning::run(WarningKind::NoConsole)];
    let g = groups(&run);
    let text = chip_query(g[0].kind, g[0].net).expect("late jumps");
    let q = scope_core::query::parse(&text).expect("a chip query parses");
    let found = scope_core::query::find(&run, &q).expect("finds");
    let frames: Vec<u32> = found
        .iter()
        .filter_map(|t| match *t {
            scope_core::query::Target::Frame { frame, .. } => Some(frame),
            scope_core::query::Target::Slot { .. } => None,
        })
        .collect();
    assert_eq!(frames, vec![f0, f1]);
}

#[test]
fn copy_missing_names_the_slot() {
    let mut run = tx100();
    let mut b = run.channels[0].clone();
    b.net = Net::B;
    let s = b.vls[0].slots[2];
    b.vls[0].slots[2].frame = None;
    run.channels.push(b);
    let a_frame = run.channels[0].vls[0].slots[2].frame;
    let w = Warning {
        slot: Some((0, 2)),
        other: a_frame.map(|f| (0, f)),
        ..Warning::at(WarningKind::CopyMissing, Net::B, 1, s.t_ns, None)
    };
    let vl = run.channels[1].vls[0].vl_id;
    assert_eq!(
        describe(&run, &w),
        format!(
            "B · VL {vl} slot {:.3} ms: copy missing",
            s.t_ns as f64 / 1e6
        )
    );
}

#[test]
fn copy_skew_names_the_later_copy_and_how_late_it_is() {
    let mut run = tx100();
    let mut b = run.channels[0].clone();
    b.net = Net::B;
    run.channels.push(b);
    let (vl, sn) = (run.channels[0].frames[3].vl, run.channels[0].frames[3].sn);
    // just over the limit: the value must not read as the limit
    for (skew, later, earlier, value) in [
        (500_001, Net::B, Net::A, "500.001 us"),
        (-500_001, Net::A, Net::B, "500.001 us"),
        (1_250_000, Net::B, Net::A, "1.250 000 ms"),
    ] {
        for ch in &mut run.channels {
            ch.frames[3].copy_skew_ns = Some(skew);
        }
        let c = usize::from(later == Net::B);
        let w = Warning {
            other: Some((1 - c, 3)),
            ..Warning::at(WarningKind::CopySkew, later, c, 0, Some(3))
        };
        assert_eq!(
            describe(&run, &w),
            format!("{later:?} · VL {vl} SN{sn}: {value} after {earlier:?}, limit 500.000 us")
        );
    }
}

/// `tx_100` on A and the same frames on B, B's copies of frames 3 and 7 and A's of frame 9
/// warned as too far from their twin.
fn late_copies() -> Run {
    let mut run = tx100();
    let mut b = run.channels[0].clone();
    b.net = Net::B;
    run.channels.push(b);
    run.warnings = [(1, 3, 600_000), (0, 9, -700_000), (1, 7, 800_000)]
        .map(|(later, f, skew): (usize, u32, i64)| {
            for ch in &mut run.channels {
                ch.frames[f as usize].copy_skew_ns = Some(skew);
            }
            let net = run.channels[later].net;
            Warning {
                other: Some((1 - later, f)),
                ..Warning::at(WarningKind::CopySkew, net, later, 0, Some(f))
            }
        })
        .to_vec();
    run
}

#[test]
fn copy_skew_chip_is_pink_one_per_network() {
    let run = late_copies();
    let g = groups(&run);
    let nets: Vec<Option<Net>> = g.iter().map(|g| g.net).collect();
    assert_eq!(nets, [Some(Net::B), Some(Net::A)]);
    assert!(g.iter().all(|g| chip_tone(g.kind) == ChipTone::Pink));
    assert_eq!(
        chip_text(&run, &g[1]),
        describe(&run, &run.warnings[1]),
        "one warning: no count"
    );
}

#[test]
fn copy_skew_chip_counts_the_late_copies_of_its_network() {
    let run = late_copies();
    let g = groups(&run);
    assert_eq!(g[0].items, [0, 2]);
    assert_eq!(
        chip_text(&run, &g[0]),
        format!("{} · 2", describe(&run, &run.warnings[0]))
    );
}

#[test]
fn copy_skew_chip_searches_the_late_copies_of_its_network() {
    use scope_core::query::{Target, find, parse};
    let run = late_copies();
    let g = groups(&run);
    let text = chip_query(g[0].kind, g[0].net).expect("the chip starts a search");
    assert_eq!(text, "warn copy_skew net B");
    let found = find(&run, &parse(&text).expect("a chip query parses")).expect("finds");
    let frames: Vec<(usize, u32)> = found
        .iter()
        .filter_map(|t| match *t {
            Target::Frame { channel, frame, .. } => Some((channel, frame)),
            Target::Slot { .. } => None,
        })
        .collect();
    assert_eq!(frames, [(1, 3), (1, 7)]);
}

#[test]
fn copy_skew_in_the_summary() {
    let mut run = tx100();
    let mut value = |skew| {
        run.copy_skew = skew;
        get(&summary(&run), "A/B skew")
    };
    let measured = |pairs, max_ns| CopySkew::Measured {
        channels: [0, 1],
        error_ns: 200,
        pairs,
        max_ns,
    };
    assert_eq!(
        value(measured(2240, Some(3_500))).as_deref(),
        Some("max 3.500 us (B − A) ± 0.200 us")
    );
    assert_eq!(
        value(measured(2240, Some(-803_500))).as_deref(),
        Some("max −803.500 us (B − A) ± 0.200 us"),
        "over the limit the text is the same: the chip names the frames"
    );
    assert_eq!(value(measured(0, None)).as_deref(), Some("no pairs"));
    assert_eq!(
        value(CopySkew::NoClocks).as_deref(),
        Some("not measured (port clock offset unknown)")
    );
    assert_eq!(value(CopySkew::NotApplicable), None);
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

#[test]
fn drops_chip_is_red_and_does_not_jump() {
    let mut run = captured([Some(0), Some(5)]);
    run.warnings
        .push(Warning::net(WarningKind::Drops { n: 5 }, Some(Net::B)));
    let g = groups(&run);
    let d = g
        .iter()
        .find(|g| matches!(g.kind, WarningKind::Drops { .. }))
        .unwrap();
    assert_eq!(chip_text(&run, d), "B · capture dropped 5 frames");
    assert!(is_red(d.kind));
    assert!(!is_red(WarningKind::Late));
    assert!(!is_red(WarningKind::Missing));
    // a drops chip has no time to show
    assert_eq!(chip_query(d.kind, Some(Net::A)), None);
    // without a network: described without one
    let anon = Warning::net(WarningKind::Drops { n: 3 }, None);
    assert_eq!(describe(&run, &anon), "capture dropped 3 frames");
}

#[test]
fn periods_dropped_chip_names_the_count_and_does_not_jump() {
    let mut run = tx100();
    let w = Warning::run(WarningKind::PeriodsDropped {
        periods: 4_000_000,
        limit: 21_847,
    });
    run.warnings.insert(0, w);
    assert_eq!(
        describe(&run, &w),
        "expected 4000000 periods not used (limit 21847): slots up to the last frame"
    );
    assert!(!w.kind.names_target());
    assert_eq!(chip_query(w.kind, w.net), None);
    assert!(!is_red(w.kind));
}

#[test]
fn clock_offset_unusable_chip_names_the_error_and_does_not_jump() {
    let run = tx100();
    let w = Warning::run(WarningKind::ClockOffsetUnusable { error_ns: 10_001 });
    assert_eq!(
        describe(&run, &w),
        "port clock offset not usable (error 10.001 us)"
    );
    assert!(!w.kind.names_target());
    assert_eq!(chip_query(w.kind, w.net), None);
    assert_eq!(chip_tone(w.kind), ChipTone::Orange);
}

#[test]
fn no_frames_chip_is_red_names_the_periods_and_does_not_jump() {
    let meta = Meta {
        periods: Some(40),
        ..Meta::default()
    };
    let run = Run::build(meta, None, vec![RawChannel::new("eth0", Some(Net::A))]);
    let w = run.warnings[0];
    assert_eq!(w.kind, WarningKind::NoFrames { periods: Some(40) });
    assert_eq!(
        describe(&run, &w),
        "no frames captured (40 periods expected)"
    );
    assert!(is_red(w.kind));
    assert!(!w.kind.names_target());
    assert_eq!(chip_query(w.kind, w.net), None);
}

#[test]
fn unusable_table_chip_is_red_names_the_file_and_does_not_jump() {
    let mut run = tx100();
    run.table_file = Some("data/tx_100.table.bin".into());
    let w = Warning::run(WarningKind::TableUnusable(
        scope_core::table::FormatError::Version(3).into(),
    ));
    run.warnings.insert(0, w);
    assert_eq!(
        describe(&run, &w),
        "tx_100.table.bin: table format version 3, expected 5: no slots"
    );
    assert!(is_red(w.kind));
    assert_eq!(chip_query(w.kind, w.net), None);
}

#[test]
fn networks_mixed_chip_is_red_names_the_port_and_jumps() {
    let run = tx100();
    let w = Warning::at(
        WarningKind::NetworksMixed { frames: 3 },
        Net::A,
        0,
        0,
        Some(0),
    );
    assert_eq!(describe(&run, &w), "A · port pcap: 3 frames of network B");
    assert!(w.kind.names_target());
    assert_eq!(
        chip_query(w.kind, w.net).as_deref(),
        Some("warn networks_mixed net A")
    );
    assert_eq!(chip_tone(w.kind), ChipTone::Red);
}

#[test]
fn port_network_differs_chip_is_red_names_the_port_and_does_not_search() {
    let run = tx100();
    let w = Warning::at(
        WarningKind::PortNetworkDiffers { port: Net::B },
        Net::A,
        0,
        0,
        None,
    );
    assert_eq!(
        describe(&run, &w),
        "A · port pcap is set as network B: cables swapped?"
    );
    assert!(!w.kind.names_target());
    assert_eq!(chip_query(w.kind, w.net), None);
    assert_eq!(chip_tone(w.kind), ChipTone::Red);
}

#[test]
fn sn_warnings_name_the_psn_or_the_restart_and_are_red() {
    let mut run = tx100();
    run.channels[0].frames[4].sn = 0;
    let (vl, sn) = (run.channels[0].frames[3].vl, run.channels[0].frames[3].sn);
    let rejected = Warning::at(WarningKind::SnRejected { psn: 20 }, Net::A, 0, 0, Some(3));
    assert_eq!(
        describe(&run, &rejected),
        format!("A · VL {vl} SN{sn}: after SN 20, a receiver drops it")
    );
    let restart = Warning::at(WarningKind::SnRestart, Net::A, 0, 0, Some(4));
    let vl = run.channels[0].frames[4].vl;
    assert_eq!(
        describe(&run, &restart),
        format!("A · VL {vl} SN0: SN 0, the sender restarted")
    );
    for (w, key) in [(rejected, "sn_rejected"), (restart, "sn_restart")] {
        assert_eq!(chip_tone(w.kind), ChipTone::Red, "{key}");
        assert_eq!(
            chip_query(w.kind, w.net),
            Some(format!("warn {key} net A")),
            "{key}"
        );
    }
}

#[test]
fn a_frame_check_chip_says_what_is_wrong_and_is_red() {
    let mut run = tx100();
    run.channels[0].frames[3].captured = 50;
    run.channels[0].frames[3].udp = Some((1100, 2999));
    let (vl, sn) = (run.channels[0].frames[3].vl, run.channels[0].frames[3].sn);
    let mac = [0x02, 0x55, 0, 0x01, 0x02, 0x20];
    let (found, expected) = (0x0235, 0x0234);
    let length = |total| WarningKind::IpLength { total, room: 92 };
    for (kind, key, text) in [
        (
            WarningKind::FrameShort,
            "frame_short",
            "54 bytes with FCS, under 64",
        ),
        (
            WarningKind::FrameLong { lmax: 48 },
            "frame_long",
            "54 bytes with FCS, over Lmax 48",
        ),
        (
            WarningKind::SourceMac { mac },
            "source_mac",
            "source MAC 02:55:00:01:02:20, constant field wrong",
        ),
        (
            WarningKind::IpChecksum { found, expected },
            "ip_checksum",
            "IPv4 checksum 0x0235, should be 0x0234",
        ),
        (
            length(96),
            "ip_length",
            "IPv4 total length 96, the frame holds 92",
        ),
        (length(20), "ip_length", "IPv4 total length 20, under 21"),
        (
            length(21),
            "ip_length",
            "IPv4 total length 21, the frame holds 92",
        ),
        (
            WarningKind::IpDestination {
                addr: [224, 224, 0, 99],
            },
            "ip_destination",
            "IPv4 destination 224.224.0.99 not in the table",
        ),
        (
            WarningKind::UdpPorts,
            "udp_ports",
            "UDP ports 1100 → 2999 not in the table",
        ),
    ] {
        let w = Warning::at(kind, Net::A, 0, 0, Some(3));
        assert_eq!(describe(&run, &w), format!("A · VL {vl} SN{sn}: {text}"));
        assert_eq!(chip_tone(kind), ChipTone::Red, "{key}");
        assert_eq!(
            chip_query(kind, w.net),
            Some(format!("warn {key} net A")),
            "{key}"
        );
    }
}

#[test]
fn copy_sn_differs_names_the_other_copy_s_sn_and_is_pink() {
    let mut run = tx100();
    let mut b = run.channels[0].clone();
    b.net = Net::B;
    run.channels.push(b);
    run.channels[1].frames[3].sn = 77;
    let (vl, sn) = (run.channels[0].frames[3].vl, run.channels[0].frames[3].sn);
    for (c, other_sn, other) in [(0, 77, Net::B), (1, sn, Net::A)] {
        let net = run.channels[c].net;
        let w = Warning {
            other: Some((1 - c, 3)),
            ..Warning::at(WarningKind::CopySnDiffers, net, c, 0, Some(3))
        };
        let own = run.channels[c].frames[3].sn;
        assert_eq!(
            describe(&run, &w),
            format!("{net:?} · VL {vl} SN{own}: SN {other_sn} on {other:?}")
        );
        assert_eq!(chip_tone(w.kind), ChipTone::Pink);
        assert_eq!(
            chip_query(w.kind, w.net),
            Some(format!("warn copy_sn_differs net {net:?}"))
        );
    }
}
