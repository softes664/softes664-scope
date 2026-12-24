// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details of a frame a frame check warned: the faulty field in red with its reason.

use std::path::Path;

use super::super::*;
use scope_core::model::{Net, Warning, WarningKind};

/// The keys of a data frame without a frame check warning, in their order.
const PLAIN_KEYS: [&str; 12] = [
    "Network",
    "VL",
    "SN",
    "Start",
    "On wire",
    "Captured",
    "UDP ports",
    "IPv4 id",
    "Fragment",
    "Slot",
    "Lateness",
    "A/B skew",
];

fn tx100() -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open::open(&path).expect("tx_100 opens")
}

/// Field `key` of frame `i` of channel 0 of `run`.
fn field_of(run: &Run, i: u32, key: &str) -> Field {
    fields(run, 0, i)
        .into_iter()
        .find(|f| f.key == key)
        .unwrap_or_else(|| panic!("{key} is shown"))
}

fn keys(run: &Run, c: usize, i: u32) -> Vec<&'static str> {
    fields(run, c, i).into_iter().map(|f| f.key).collect()
}

const MAC: [u8; 6] = [0x02, 0x55, 0, 0x01, 0x02, 0x20];

fn ip_length(total: u16) -> WarningKind {
    WarningKind::IpLength { total, room: 92 }
}

#[test]
fn each_frame_check_shows_its_field_in_red_with_the_reason() {
    let mut base = tx100();
    base.channels[0].frames[3].udp = Some((1100, 2999));
    let checksum = WarningKind::IpChecksum {
        found: 0x1235,
        expected: 0x1234,
    };
    let dest = WarningKind::IpDestination {
        addr: [224, 224, 0, 99],
    };
    for (captured, kind, key, value) in [
        (
            50,
            WarningKind::FrameShort,
            "Captured",
            "50 B: 54 with FCS, under 64",
        ),
        (
            136,
            WarningKind::FrameLong { lmax: 128 },
            "Captured",
            "136 B: 140 with FCS, over Lmax 128",
        ),
        (
            60,
            WarningKind::SourceMac { mac: MAC },
            "Source MAC",
            "02:55:00:01:02:20: wrong constant field",
        ),
        (60, checksum, "IPv4 checksum", "0x1235: should be 0x1234"),
        (60, ip_length(96), "IPv4 length", "96: the frame holds 92"),
        (60, ip_length(20), "IPv4 length", "20: under 21"),
        (60, ip_length(21), "IPv4 length", "21: the frame holds 92"),
        (60, dest, "IPv4 dest.", "224.224.0.99: not in the table"),
        (
            60,
            WarningKind::UdpPorts,
            "UDP ports",
            "1100 → 2999: not in the table",
        ),
    ] {
        let mut run = base.clone();
        run.channels[0].frames[3].captured = captured;
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(3)));
        let f = field_of(&run, 3, key);
        assert_eq!((f.value.as_str(), f.tone), (value, Tone::Red), "{kind:?}");
    }
}

#[test]
fn the_new_fields_follow_the_fragment_in_the_order_of_the_warnings() {
    let mut run = tx100();
    run.channels[0].frames[3].captured = 50;
    for kind in [
        WarningKind::FrameShort,
        WarningKind::SourceMac { mac: MAC },
        WarningKind::IpChecksum {
            found: 1,
            expected: 2,
        },
        ip_length(96),
        WarningKind::IpDestination {
            addr: [10, 0, 0, 1],
        },
        WarningKind::UdpPorts,
    ] {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(3)));
    }
    let got = fields(&run, 0, 3);
    let keys: Vec<_> = got.iter().map(|f| f.key).collect();
    let mut want = PLAIN_KEYS.to_vec();
    want.splice(
        9..9,
        ["Source MAC", "IPv4 checksum", "IPv4 length", "IPv4 dest."],
    );
    assert_eq!(keys, want);
    let red: Vec<_> = got
        .iter()
        .filter(|f| f.tone == Tone::Red)
        .map(|f| f.key)
        .collect();
    assert_eq!(
        red,
        [
            "Captured",
            "UDP ports",
            "Source MAC",
            "IPv4 checksum",
            "IPv4 length",
            "IPv4 dest."
        ]
    );
}

#[test]
fn a_frame_without_a_check_warning_keeps_its_fields() {
    let mut clean = tx100();
    clean.channels[0].frames[3].udp = Some((1100, 2999));
    let before = fields(&clean, 0, 3);
    assert_eq!(keys(&clean, 0, 3), PLAIN_KEYS);
    let mut run = clean.clone();
    // check warnings on another frame and on another channel, and an SN warning on this one
    for kind in [
        WarningKind::FrameShort,
        WarningKind::SourceMac { mac: MAC },
        WarningKind::UdpPorts,
    ] {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(4)));
        run.warnings.push(Warning::at(kind, Net::B, 1, 0, Some(3)));
    }
    run.warnings
        .push(Warning::at(WarningKind::SnRestart, Net::A, 0, 0, Some(3)));
    let after = fields(&run, 0, 3);
    let plain =
        |fs: &[Field]| -> Vec<Field> { fs.iter().filter(|f| f.key != "SN").cloned().collect() };
    assert_eq!(plain(&after), plain(&before));
    let f = &clean.channels[0].frames[3];
    assert_eq!(
        field_of(&run, 3, "Captured").value,
        format!("{} B", f.captured)
    );
    let (s, d) = f.udp.expect("tx_100 frames have UDP ports");
    assert_eq!(field_of(&run, 3, "UDP ports").value, format!("{s} → {d}"));
    assert!(after.iter().all(|f| f.key == "SN" || f.tone != Tone::Red));
}

/// The scenarios of the seven checks, each with the field its warning marks.
const SCENARIOS: [(&str, &str, &str); 7] = [
    ("FS-13", "source_mac", "Source MAC"),
    ("FS-24", "frame_long", "Captured"),
    ("FS-25", "frame_short", "Captured"),
    ("FS-27", "ip_checksum", "IPv4 checksum"),
    ("FS-28", "ip_length", "IPv4 length"),
    ("FS-29", "udp_ports", "UDP ports"),
    ("FS-30", "ip_destination", "IPv4 dest."),
];

/// Scenario `id` of the catalogue, its files written to `dir` and its capture opened.
fn scenario_run(dir: &Path, id: &str) -> Run {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/scenarios.toml");
    let entries = scope_file::scenario::load(&file).expect("the catalogue loads");
    let e = entries
        .iter()
        .find(|e| e.id == id)
        .expect("in the catalogue");
    let frames = e.scenario.frames().expect("its frames");
    scope_file::scenario::write_files(dir, e, &frames).expect("its files");
    scope_file::open(&dir.join(format!("{id}.scope.pcapng"))).expect("its capture opens")
}

/// Channel and frame of the first warning of `run` with `key`.
fn warned(run: &Run, key: &str) -> (usize, u32) {
    let w = run
        .warnings
        .iter()
        .find(|w| w.kind.key() == key)
        .unwrap_or_else(|| panic!("a {key} warning"));
    w.channel.zip(w.frame).expect("on a frame")
}

#[test]
fn each_check_scenario_shows_its_field_in_red() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    for (id, key, field) in SCENARIOS {
        let run = scenario_run(dir.path(), id);
        let (c, i) = warned(&run, key);
        let f = fields(&run, c, i)
            .into_iter()
            .find(|f| f.key == field)
            .unwrap_or_else(|| panic!("{id}: {field} is shown"));
        assert_eq!(f.tone, Tone::Red, "{id}: {f:?}");
        assert!(f.value.contains(": "), "{id}: {f:?} gives a reason");
    }
}

/// The fields of the tree of frame `i` of channel `c` that its wrong bytes mark, by name, and
/// those bytes, one by one.
fn marked(run: &Run, c: usize, i: u32) -> (Vec<&'static str>, Vec<usize>) {
    let wrong = wrong_bytes(run, c, i);
    let names = frame_layout(run, c, i)
        .iter()
        .flat_map(|g| &g.fields)
        .filter(|f| is_wrong(&f.bytes, &wrong))
        .map(|f| f.name)
        .collect();
    let n = frame_bytes(run, c, i).len();
    let bytes = (0..n)
        .filter(|b| wrong.iter().any(|r| r.contains(b)))
        .collect();
    (names, bytes)
}

#[test]
fn each_check_scenario_marks_its_field_in_the_tree_and_its_bytes() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let none: &[&str] = &[];
    for (id, key, tree, bytes) in [
        ("FS-13", "source_mac", &["Source: Constant field"][..], 6..9),
        ("FS-24", "frame_long", none, 0..0),
        ("FS-25", "frame_short", none, 0..0),
        ("FS-27", "ip_checksum", &["Header checksum"], 24..26),
        ("FS-28", "ip_length", &["Total length"], 16..18),
        (
            "FS-29",
            "udp_ports",
            &["Source port", "Destination port"],
            34..38,
        ),
        ("FS-30", "ip_destination", &["Destination address"], 30..34),
    ] {
        let run = scenario_run(dir.path(), id);
        let (c, i) = warned(&run, key);
        let (names, got) = marked(&run, c, i);
        assert_eq!(names, tree, "{id}: the tree");
        assert_eq!(got, bytes.collect::<Vec<_>>(), "{id}: the bytes");
    }
}

#[test]
fn an_sn_fault_marks_the_sn_in_the_tree_and_its_byte() {
    for kind in [WarningKind::SnRejected { psn: 1 }, WarningKind::SnRestart] {
        let mut run = tx100();
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(3)));
        let n = frame_bytes(&run, 0, 3).len();
        assert_eq!(marked(&run, 0, 3), (vec!["Sequence Number"], vec![n - 1]));
    }
    let dir = tempfile::tempdir().expect("a temporary folder");
    let run = scenario_run(dir.path(), "FS-18");
    let (c, i) = warned(&run, "sn_rejected");
    let n = frame_bytes(&run, c, i).len();
    assert_eq!(marked(&run, c, i), (vec!["Sequence Number"], vec![n - 1]));
}

#[test]
fn a_wrong_source_mac_marks_the_constant_field_that_is_wrong() {
    let source_mac = |mac| WarningKind::SourceMac { mac };
    for (mac, tree, bytes) in [
        (MAC, &["Source: Constant field"][..], vec![6, 7, 8]),
        (
            [0x02, 0, 0, 0x01, 0x02, 0x21],
            &["Source: Interface_ID"],
            vec![11],
        ),
        (
            [0x03, 0, 0, 0x01, 0x02, 0x30],
            &["Source: Constant field", "Source: Interface_ID"],
            vec![6, 7, 8, 11],
        ),
    ] {
        let mut run = tx100();
        run.warnings
            .push(Warning::at(source_mac(mac), Net::A, 0, 0, Some(3)));
        assert_eq!(marked(&run, 0, 3), (tree.to_vec(), bytes), "{mac:02x?}");
    }
}

#[test]
fn a_frame_without_a_field_warning_marks_nothing() {
    let mut run = tx100();
    assert_eq!(marked(&run, 0, 3), (Vec::new(), Vec::new()));
    // warnings on other frames and channels, and warnings that name no field of this one
    for kind in [
        WarningKind::SnRestart,
        WarningKind::IpChecksum {
            found: 1,
            expected: 2,
        },
        WarningKind::UdpPorts,
    ] {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(4)));
        run.warnings.push(Warning::at(kind, Net::B, 1, 0, Some(3)));
    }
    for kind in [
        WarningKind::Late,
        WarningKind::CopySkew,
        WarningKind::FrameShort,
        WarningKind::FrameLong { lmax: 64 },
    ] {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(3)));
    }
    assert_eq!(wrong_bytes(&run, 0, 3), Vec::new());
    assert_eq!(marked(&run, 0, 3), (Vec::new(), Vec::new()));
}

#[test]
fn a_field_is_wrong_when_a_wrong_byte_is_in_it() {
    let wrong = [16..18, 30..34];
    assert!(is_wrong(&(16..18), &wrong));
    assert!(is_wrong(&(28..31), &wrong));
    assert!(!is_wrong(&(18..20), &wrong));
    assert!(!is_wrong(&(14..16), &wrong));
    assert!(!is_wrong(&(20..20), &wrong));
    assert!(!is_wrong(&(16..18), &[]));
}
