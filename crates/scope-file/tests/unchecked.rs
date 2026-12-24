// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The warnings that a check was not done: lost frames unknown, and the A/B skew not checked.

use std::fs;
use std::path::{Path, PathBuf};

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{CopySkew, Meta, Net, Run, Warning, WarningKind};
use scope_file::blocks::{ClockOffsets, Stats};
use scope_file::pcapng::Writer;
use scope_file::{open, synth, trio};

/// No port of the file has a count of lost frames.
const NO_COUNTS: WarningKind = WarningKind::DropsUnknown { partly: false };
/// One port has none, another one has.
const NO_COUNT: WarningKind = WarningKind::DropsUnknown { partly: true };
const UNCHECKED: WarningKind = WarningKind::CopySkewUnchecked;

/// The MAC of every capture port, the source of the frames that the host sends.
const HOST: [u8; 6] = [0x02, 0x1B, 0x21, 0, 0, 1];

fn sample(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    dir.join(name)
}

/// An empty scratch directory for one test.
fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("unchecked")
        .join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// What a capture port receives.
#[derive(Clone, Copy, PartialEq)]
enum Traffic {
    /// The frames of `tx_100`.
    Vls,
    /// One ARP frame of another computer.
    Arp,
    /// One ARP frame that the capture host itself sent.
    OwnArp,
    Nothing,
}

use Traffic::{Arp, Nothing, OwnArp, Vls};

/// Writes a capture of `ports` with `table`; without `stats` the file is never closed.
fn capture(
    name: &str,
    ports: &[(Net, Traffic)],
    table: Option<&[u8]>,
    stats: impl Into<Option<Stats>>,
) -> PathBuf {
    let src = trio::read(&sample("tx_100.pcap"), None, None).unwrap();
    let meta = Meta {
        from_trio: false,
        ..src.meta.clone()
    };
    let out = scratch(name).join("cap.scope.pcapng");
    let nets: Vec<Option<Net>> = ports.iter().map(|p| Some(p.0)).collect();
    let mut w = Writer::create(&out, &meta, &nets, table).unwrap();
    for i in 0..ports.len() {
        w.add_interface_with_mac(&format!("port{i}"), Some(HOST))
            .unwrap();
    }
    let frames = &src.channels[0];
    for (i, &(net, traffic)) in (0u32..).zip(ports) {
        let mut arp = vec![0xFF; 6];
        arp.extend(if traffic == OwnArp { HOST } else { [4; 6] });
        arp.extend([0x08, 0x06]);
        arp.resize(60, 0);
        match traffic {
            Vls => {
                for (&stamp, range) in frames.stamps.iter().zip(&frames.ranges) {
                    let mut bytes = frames.data[range.clone()].to_vec();
                    if net == Net::B {
                        bytes[SRC_NET_AT] = SRC_NET_B;
                    }
                    w.write_frame(i, stamp, &bytes).unwrap();
                }
            }
            Arp | OwnArp => w.write_frame(i, frames.stamps[0], &arp).unwrap(),
            Nothing => {}
        }
    }
    match stats.into() {
        Some(s) => {
            w.finish(&s).unwrap();
        }
        None => drop(w),
    }
    out
}

/// The statistics of a closed file with these counts of lost frames and port clocks.
fn closed(drops: &[u64], clocks: impl Into<Option<ClockOffsets>>) -> Stats {
    Stats {
        drops: drops.to_vec(),
        clocks: clocks.into(),
        ..Stats::default()
    }
}

/// Offsets of `n` port clocks, 0 each, read with `error_ns`.
fn clocks(n: usize, error_ns: u64) -> ClockOffsets {
    ClockOffsets {
        start: vec![0; n],
        stop: vec![0; n],
        error_ns,
    }
}

/// The warnings of `run` that a check was not done.
fn unchecked(run: &Run) -> Vec<Warning> {
    let ours = |w: &&Warning| w.kind.same_kind(NO_COUNTS) || w.kind == UNCHECKED;
    run.warnings.iter().filter(ours).copied().collect()
}

const BOTH: [(Net, Traffic); 2] = [(Net::A, Vls), (Net::B, Vls)];

/// The unchecked warnings of a [`capture`] with a table that sends every VL on both networks.
fn found(name: &str, ports: &[(Net, Traffic)], stats: impl Into<Option<Stats>>) -> Vec<Warning> {
    let path = capture(name, ports, Some(&synth::table_bytes()), stats);
    unchecked(&open(&path).unwrap())
}

#[test]
fn a_file_with_counts_and_clocks_has_neither() {
    let got = found("whole", &BOTH, closed(&[0, 0], clocks(2, 200)));
    assert_eq!(got, []);
    // lost frames are known, not unknown
    let got = found("lost", &BOTH, closed(&[0, 7], clocks(2, 200)));
    assert_eq!(got, []);
}

#[test]
fn a_file_without_counts_says_so_once() {
    let got = found("no_counts", &BOTH, closed(&[], clocks(2, 200)));
    assert_eq!(got, [Warning::run(NO_COUNTS)]);
}

#[test]
fn a_port_without_a_count_is_named_by_its_network() {
    for (name, ports, net) in [
        ("only_a", BOTH, Net::B),
        ("only_b", [BOTH[1], BOTH[0]], Net::A),
    ] {
        let got = found(name, &ports, closed(&[0], clocks(2, 200)));
        assert_eq!(got, [Warning::net(NO_COUNT, Some(net))], "{name}");
    }
    // the known count is still reported
    let table = synth::table_bytes();
    let path = capture("a_lost", &BOTH, Some(&table), closed(&[3], clocks(2, 200)));
    let run = open(&path).unwrap();
    assert_eq!(
        run.warnings,
        [
            Warning::net(WarningKind::Drops { n: 3 }, Some(Net::A)),
            Warning::net(NO_COUNT, Some(Net::B)),
        ]
    );
}

#[test]
fn copies_without_port_clocks_are_not_checked() {
    let got = found("no_clocks", &BOTH, closed(&[0, 0], None));
    assert_eq!(got, [Warning::run(UNCHECKED)]);
    // offsets for another number of ports are no offsets
    let got = found("other_clocks", &BOTH, closed(&[0, 0], clocks(1, 200)));
    assert_eq!(got, [Warning::run(UNCHECKED)]);
}

#[test]
fn an_offset_that_is_not_usable_is_said_once() {
    let table = synth::table_bytes();
    let stats = closed(&[0, 0], clocks(2, 10_001));
    let run = open(&capture("not_usable", &BOTH, Some(&table), stats)).unwrap();
    assert_eq!(run.copy_skew, CopySkew::NoClocks);
    let error_ns = 10_001;
    let said = Warning::run(WarningKind::ClockOffsetUnusable { error_ns });
    assert_eq!(run.warnings, [said]);
}

#[test]
fn a_file_never_closed_has_both() {
    let got = found("not_closed", &BOTH, None);
    assert_eq!(got, [NO_COUNTS, UNCHECKED].map(Warning::run));
}

#[test]
fn a_file_cut_in_its_last_block_has_both_and_is_truncated() {
    let table = synth::table_bytes();
    let stats = closed(&[0, 0], clocks(2, 200));
    let path = capture("cut", &BOTH, Some(&table), stats);
    let bytes = fs::read(&path).unwrap();
    // the counts come before the offsets in the block: they are written, but the block is not whole
    for cut in [1, 20, 60] {
        fs::write(&path, &bytes[..bytes.len() - cut]).unwrap();
        let run = open(&path).unwrap();
        let truncated = WarningKind::FileTruncated { frames: 4480 };
        assert_eq!(
            run.warnings,
            [truncated, NO_COUNTS, UNCHECKED].map(Warning::run),
            "{cut} bytes"
        );
    }
}

#[test]
fn one_network_has_no_skew_to_check() {
    let got = found("one_port", &BOTH[..1], closed(&[0], None));
    assert_eq!(got, []);
    // two ports of one network
    let got = found("twice_a", &[BOTH[0]; 2], closed(&[0, 0], None));
    assert_eq!(got, []);
    // a network without frames, or with none but those the capture host sent
    for (name, idle) in [("idle", Nothing), ("own", OwnArp)] {
        let ports = [(Net::A, Vls), (Net::B, idle)];
        let got = found(name, &ports, closed(&[0, 0], None));
        assert_eq!(got, [], "{name}");
        let got = found(&format!("{name}_open"), &ports, None);
        assert_eq!(got, [Warning::run(NO_COUNTS)], "{name}");
    }
    // any other received frame counts
    let ports = [(Net::A, Vls), (Net::B, Arp)];
    let got = found("arp", &ports, closed(&[0, 0], None));
    assert_eq!(got, [Warning::run(UNCHECKED)]);
}

#[test]
fn without_a_vl_sent_on_both_there_is_no_skew_to_check() {
    // the table of tx_100 sends its VLs on A only
    let on_a = fs::read(sample("tx_100.table.bin")).unwrap();
    for (name, table) in [
        ("on_a", Some(&on_a[..])),
        ("no_table", None),
        ("bad_table", Some(&on_a[..40])),
    ] {
        let run = open(&capture(name, &BOTH, table, closed(&[0, 0], None))).unwrap();
        assert_eq!(run.copy_skew, CopySkew::NotApplicable, "{name}");
        assert_eq!(unchecked(&run), [], "{name}");
        let run = open(&capture(name, &BOTH, table, None)).unwrap();
        assert_eq!(unchecked(&run), [Warning::run(NO_COUNTS)], "{name}");
    }
}

#[test]
fn a_capture_without_a_frame_has_no_counts_either() {
    let ports = [(Net::A, Nothing), (Net::B, Nothing)];
    assert_eq!(found("empty", &ports, None), [Warning::run(NO_COUNTS)]);
    assert_eq!(found("no_ports", &[], None), [Warning::run(NO_COUNTS)]);
}

#[test]
fn a_plain_pcap_has_no_counts_with_and_without_its_trio() {
    let dir = scratch("trio");
    let pcap = dir.join("tx_100.pcap");
    fs::copy(sample("tx_100.pcap"), &pcap).unwrap();
    let alone = open(&pcap).unwrap();
    assert_eq!(unchecked(&alone), [Warning::run(NO_COUNTS)]);
    for ext in ["table.bin", "console.log"] {
        let name = format!("tx_100.{ext}");
        fs::copy(sample(&name), dir.join(name)).unwrap();
    }
    let trio_run = open(&pcap).unwrap();
    assert_eq!(trio_run.warnings, [Warning::run(NO_COUNTS)]);
    // its packed file says the same
    let packed = trio::packed_path(&pcap);
    let src = trio::read(&pcap, None, None).unwrap();
    src.write(&packed, true).unwrap();
    assert_eq!(open(&packed).unwrap().warnings, trio_run.warnings);
}
