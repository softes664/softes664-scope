// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::PathBuf;

use scope_core::model::{LinkLoss, Run};
use softes664_capture_agent::clock::Reading;
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};
use tempfile::TempDir;

use super::*;
use crate::{open, trio};

const SET_UP: &str = "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=1 \
                      timebase_ppb=2 evidence=T agent=0 config_sha256=0";
const MS: i64 = 1_000_000;
/// Byte of the source MAC that tells the network, and its value on A and on B.
const NET_BYTE: usize = 11;
const ON_A: u8 = 0x20;
const ON_B: u8 = 0x40;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
}

/// The first frames of the sample, stamped by the clock of a port `ahead` ns ahead of A's.
fn frames(net: Net, ahead: i64) -> Vec<(i64, Vec<u8>)> {
    let sample = pcap::read(&fs::read(data("tx_100.pcap")).unwrap()).unwrap();
    let ch = sample.channel;
    let all = ch.stamps.iter().zip(&ch.ranges).take(60);
    all.map(|(stamp, range)| {
        let mut frame = ch.data[range.clone()].to_vec();
        if net == Net::B {
            frame[NET_BYTE] = ON_B;
        }
        (stamp + ahead, frame)
    })
    .collect()
}

/// The recorder's first two blocks, with the comment `set_up`.
fn head(interface: &str, set_up: &str) -> Vec<u8> {
    first_blocks(&Section {
        interface,
        card: "8086:1521",
        system: "Linux 7.0",
        set_up,
    })
    .unwrap()
}

/// The recorder's block of a frame, `losses` of the link before it.
fn block(stamp_ns: i64, data: &[u8], losses: u32) -> Vec<u8> {
    let packet = Packet {
        number: 1,
        stamp_ns: u64::try_from(stamp_ns).unwrap(),
        tag: None,
        data,
        losses,
    };
    let mut out = Vec::new();
    enhanced_packet(&packet, &mut out).unwrap();
    out
}

/// The recorder's last block: 3 and 4 frames dropped, `losses` of the link with 5 damaged frames.
fn end(losses: u32) -> Vec<u8> {
    statistics(&Totals {
        stamp_ns: 1,
        card_drops: 3,
        socket_drops: 4,
        losses,
        damaged: 5,
    })
    .unwrap()
}

/// The recorder's block of a reading of the clock of the card at `card_ns`.
fn reading(card_ns: u64) -> Vec<u8> {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
    let reading = Reading {
        card_ns,
        read_ns: card_ns + 8,
        before_ns: card_ns,
        after_ns: card_ns + 2000,
    };
    clock_block(&ClockBlock {
        reading,
        link_down: false,
        boot: &boot,
    })
    .unwrap()
}

/// A recording without its last block; `marks` are the losses before a frame, by its index.
fn open_end(iface: &str, frames: &[(i64, Vec<u8>)], marks: &[(usize, u32)]) -> Vec<u8> {
    let mut file = head(iface, SET_UP);
    for (i, (stamp, data)) in frames.iter().enumerate() {
        let losses = marks.iter().find(|m| m.0 == i).map_or(0, |m| m.1);
        file.extend(block(*stamp, data, losses));
    }
    file
}

/// A whole recording of [`frames`] without a loss.
fn whole(net: Net, ahead: i64) -> Vec<u8> {
    let iface = if net == Net::A { "cap0" } else { "cap1" };
    [open_end(iface, &frames(net, ahead), &[]), end(0)].concat()
}

/// A folder with the files `files`.
fn folder(files: &[(&str, &[u8])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        fs::write(dir.path().join(name), bytes).unwrap();
    }
    dir
}

/// The agent's note with the ports in the order `nets`; B's clock is 2 ms ahead of A's.
fn note(nets: [Net; 2]) -> Vec<u8> {
    let port = |network| Port {
        network,
        port: "cap".into(),
        started: match network {
            Net::A => "2026-12-26T10:15:00.310Z".into(),
            Net::B => "2026-12-26T10:15:00.312Z".into(),
        },
        ended: Some(match network {
            Net::A => "2026-12-26T10:16:02.040Z".into(),
            Net::B => "2026-12-26T10:15:40.100Z".into(),
        }),
        failed: None,
    };
    let b = if nets[0] == Net::A { 2 * MS } else { -2 * MS };
    serde_json::to_vec(&Note {
        format: FORMAT,
        agent: "0.3.0".into(),
        end_system: "es-1".into(),
        speed_mbps: 100,
        ports: nets.map(port).to_vec(),
        clocks: Some(Clocks {
            first: vec![0, b],
            last: vec![0, b + 100],
            error_ns: 120,
        }),
        cards_set: "2026-12-26T10:15:00.120Z".into(),
        cards_back: None,
        reached_max_mb: None,
        agent_toml_sha256: "00".into(),
    })
    .unwrap()
}

/// Kinds of the facts of the file, with their networks.
fn facts(source: &Source) -> Vec<(FactKind, Option<Net>)> {
    source.facts.iter().map(|w| (w.kind, w.net)).collect()
}

fn losses(run: &Run) -> Vec<Vec<LinkLoss>> {
    let channels = run.channels.iter();
    channels.map(|c| c.link_losses.clone()).collect()
}

#[test]
fn a_recording_alone_opens_with_its_counts() {
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0))]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    assert_eq!(source.meta, Meta::default());
    let [channel] = &source.channels[..] else {
        panic!("{} channels", source.channels.len());
    };
    assert_eq!(
        (channel.net, channel.iface.as_str()),
        (Some(Net::A), "cap0")
    );
    let read = channel.stamps.iter().zip(&channel.ranges);
    let read: Vec<_> = read
        .map(|(&stamp, r)| (stamp, channel.data[r.clone()].to_vec()))
        .collect();
    assert!(read == frames(Net::A, 0), "other frames");
    let stats = IfaceStats {
        iface: "cap0".into(),
        net: Some(Net::A),
        frames: Some(60),
        drops: Some(7),
        link_losses: Some(0),
        damaged: Some(5),
    };
    assert_eq!(source.stats.as_ref().unwrap().ifaces, [stats]);
    let want = [
        (FactKind::NoTable, None),
        (FactKind::Drops { n: 7 }, Some(Net::A)),
    ];
    assert_eq!(facts(&source), want);
}

#[test]
fn either_recording_opens_the_whole_capture() {
    let user = br#"{"format": 1, "note": "cable swapped", "periods": 24, "later": true}"#;
    let table = fs::read(data("tx_100.table.bin")).unwrap();
    let dir = folder(&[
        ("x-A.pcapng", &whole(Net::A, 0)),
        ("x-B.pcapng", &whole(Net::B, 2 * MS)),
        ("x.capture.json", &note([Net::A, Net::B])),
        ("x.user.json", user),
        ("x.table.bin", &table),
        ("x-A.console.log", b"not of a recording"),
        ("y-B.pcapng", b"of another capture"),
    ]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    assert_eq!(source, open::read(&dir.path().join("x-B.pcapng")).unwrap());
    let start = 1_798_280_100_310 * MS;
    let want = Meta {
        start_utc_ns: Some(start),
        board: Some("es-1".into()),
        note: Some("cable swapped".into()),
        periods: Some(24),
        speed_mbps: Some(100),
        ..Meta::default()
    };
    assert_eq!(source.meta, want);
    let stop = source.stats.as_ref().unwrap().stop_utc_ns;
    assert_eq!(stop, Some(start + 61_730 * MS));
    assert_eq!(source.table_bytes, Some(table));
    let run = source.into_run();
    assert_eq!(run.table_file, Some(dir.path().join("x.table.bin")));
    let nets: Vec<_> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::A), Some(Net::B)]);
}

/// `capture --periods` refuses 0, a file written by hand can have it.
#[test]
fn periods_of_0_count_as_not_given() {
    let user = br#"{"format": 1, "periods": 0}"#;
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), ("x.user.json", user)]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    assert_eq!(source.meta.periods, None);
}

#[test]
fn without_a_note_clocks_and_times_are_unknown() {
    let dir = folder(&[
        ("x-A.pcapng", &whole(Net::A, 0)),
        ("x-B.pcapng", &whole(Net::B, 0)),
    ]);
    let source = open::read(&dir.path().join("x-B.pcapng")).unwrap();
    let clocks: Vec<_> = source.channels.iter().map(|c| c.clock).collect();
    assert_eq!(clocks, [None, None]);
    assert_eq!(source.meta, Meta::default());
    assert_eq!(source.stats.unwrap().stop_utc_ns, None);
}

#[test]
fn the_offsets_go_by_the_network_in_the_note() {
    for nets in [[Net::A, Net::B], [Net::B, Net::A]] {
        let dir = folder(&[
            ("x-A.pcapng", &whole(Net::A, 0)),
            ("x-B.pcapng", &whole(Net::B, 2 * MS)),
            ("x.capture.json", &note(nets)),
        ]);
        let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
        let offsets: Vec<_> = (source.channels.iter())
            .map(|c| c.clock.unwrap().offset_ns)
            .collect();
        // the mean of the two readings; read from the other side, the drift counts the other way
        let drift = if nets[0] == Net::A { 50 } else { -50 };
        assert_eq!(offsets, [0, 2 * MS + drift], "{nets:?}");
    }
}

#[test]
fn a_recording_without_the_other_has_no_offset() {
    let dir = folder(&[
        ("x-B.pcapng", &whole(Net::B, 0)),
        ("x.capture.json", &note([Net::A, Net::B])),
    ]);
    let source = open::read(&dir.path().join("x-B.pcapng")).unwrap();
    assert_eq!(source.channels.len(), 1);
    assert_eq!(source.channels[0].clock, None);
    assert_eq!(source.meta.board.as_deref(), Some("es-1"));
}

/// The note names A and B, and one of them has no recording here: its file is missing, or was cut off
/// before its first block. The other one opens and says so, whatever is known of its own drops.
#[test]
fn a_port_of_the_note_without_a_recording_is_named() {
    let unknown = |net| (FactKind::DropsUnknown { partly: true }, Some(net));
    let a = whole(Net::A, 0);
    let no_end = open_end("cap0", &frames(Net::A, 0), &[]);
    let note = note([Net::A, Net::B]);
    let of_a = [(FactKind::Drops { n: 7 }, Some(Net::A))];
    let of_none = [(FactKind::DropsUnknown { partly: false }, None)];
    for (a, b, about_a, drops) in [
        (&a, None, of_a, "A 7, B unknown"),
        (&a, Some(b""), of_a, "A 7, B unknown"),
        (&no_end, None, of_none, "unknown"),
    ] {
        let dir = folder(&[("x-A.pcapng", a), ("x.capture.json", &note)]);
        if let Some(b) = b {
            fs::write(dir.path().join("x-B.pcapng"), b).unwrap();
        }
        let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
        assert_eq!(source.channels.len(), 1);
        let want = [
            &[(FactKind::NoTable, None)],
            &about_a[..],
            &[unknown(Net::B)],
        ];
        assert_eq!(facts(&source), want.concat(), "{b:?}");
        let stats = source.stats.unwrap();
        assert_eq!(stats.drops_text(", "), drops);
        let missing = &stats.ifaces[1];
        assert_eq!((missing.iface.as_str(), missing.net), ("cap", Some(Net::B)));
        assert_eq!((missing.frames, missing.drops), (None, None));
        assert_eq!((missing.link_losses, missing.damaged), (None, None));
    }
    let dir = folder(&[("x-B.pcapng", &whole(Net::B, 0)), ("x.capture.json", &note)]);
    let source = open::read(&dir.path().join("x-B.pcapng")).unwrap();
    assert!(facts(&source).contains(&unknown(Net::A)));
    let stats = source.stats.unwrap();
    assert_eq!(stats.drops_text(", "), "A unknown, B 7", "A first");
}

#[test]
fn a_capture_of_one_network_misses_none() {
    let mut note = Note::from_json(&note([Net::A, Net::B])).unwrap();
    note.ports.truncate(1);
    note.clocks = None;
    let note = serde_json::to_vec(&note).unwrap();
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), ("x.capture.json", &note)]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    let want = [
        (FactKind::NoTable, None),
        (FactKind::Drops { n: 7 }, Some(Net::A)),
    ];
    assert_eq!(facts(&source), want);
    assert_eq!(source.stats.unwrap().ifaces.len(), 1);
}

#[test]
fn a_renamed_recording_opens_alone_on_the_network_of_its_frames() {
    let dir = folder(&[
        ("renamed.pcapng", &whole(Net::B, 0)),
        ("renamed-A.pcapng", &whole(Net::A, 0)),
        ("renamed.user.json", br#"{"format": 1, "note": "n"}"#),
    ]);
    // its first frame names the other network
    let mut frames = frames(Net::B, 0);
    frames[0].1[NET_BYTE] = ON_A;
    let file = [open_end("cap1", &frames, &[]), end(0)].concat();
    fs::write(dir.path().join("renamed.pcapng"), file).unwrap();
    let source = open::read(&dir.path().join("renamed.pcapng")).unwrap();
    let nets: Vec<_> = source.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::B)]);
    assert_eq!(source.stats.unwrap().ifaces[0].net, Some(Net::B));
    assert_eq!(source.meta.note.as_deref(), Some("n"));
}

#[test]
fn a_whole_name_goes_before_a_failed_one() {
    let names = ["x-A.pcapng", "x-B.pcapng", "x-B.pcapng.failed"];
    let dir = folder(&names.map(|name| (name, &b""[..])));
    let path = |name: &str| dir.path().join(name);
    let files = Files::of(&path("x-A.pcapng"));
    assert_eq!(files.name(), "x");
    let want = [
        (Some(Net::A), path("x-A.pcapng")),
        (Some(Net::B), path("x-B.pcapng")),
    ];
    assert_eq!(files.recordings, want);
    // the one that was chosen is opened
    let chosen = path("x-B.pcapng.failed");
    let files = Files::of(&chosen);
    assert_eq!(files.name(), "x");
    assert_eq!(files.recordings[1], (Some(Net::B), chosen));
    fs::remove_file(path("x-B.pcapng")).unwrap();
    let files = Files::of(&path("x-A.pcapng"));
    assert_eq!(files.recordings[1].1, path("x-B.pcapng.failed"));
}

#[test]
fn another_programs_file_is_no_part_of_a_capture() {
    let foreign = [head("eth0", "a comment"), end(0)].concat();
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), ("x-B.pcapng", &foreign)]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    assert_eq!(source.channels.len(), 1);
    let source = open::read(&dir.path().join("x-B.pcapng")).unwrap();
    assert!(facts(&source).contains(&(FactKind::NoConsole, None)));
}

#[test]
fn recordings_merged_by_another_program_open_as_its_file() {
    let a = head("cap0", SET_UP);
    let interface = &a[a.len() - second_block_len(&a)..];
    let merged = [&a[..], interface, &block(1, &[0; 60], 0)].concat();
    let dir = folder(&[("merged.pcapng", &merged)]);
    let source = open::read(&dir.path().join("merged.pcapng")).unwrap();
    assert_eq!(source.channels.len(), 2);
}

/// The length of the block that ends `file`.
fn second_block_len(file: &[u8]) -> usize {
    u32::from_le_bytes(*file.last_chunk().unwrap()) as usize
}

#[test]
fn the_marks_and_the_total_tell_where_the_link_was_lost() {
    let (a, b) = (frames(Net::A, 0), frames(Net::B, 2 * MS));
    let on_a = [open_end("cap0", &a, &[(0, 1), (5, 2)]), end(3)].concat();
    let on_b = [open_end("cap1", &b, &[(7, 1)]), end(4)].concat();
    let dir = folder(&[
        ("x-A.pcapng", &on_a),
        ("x-B.pcapng", &on_b),
        ("x.capture.json", &note([Net::A, Net::B])),
    ]);
    let run = open::open(&dir.path().join("x-A.pcapng")).unwrap();
    let loss = |c: usize, from: Option<usize>, to: Option<usize>, n| {
        let at = |i: usize| run.channels[c].frames[i].t_ns;
        LinkLoss {
            from_ns: from.map(at),
            to_ns: to.map(at),
            n,
        }
    };
    let want = [
        vec![loss(0, None, Some(0), 1), loss(0, Some(4), Some(5), 2)],
        vec![loss(1, Some(6), Some(7), 1), loss(1, Some(59), None, 3)],
    ];
    assert_eq!(losses(&run), want);
    let stats = run.stats.unwrap().ifaces;
    let totals: Vec<_> = stats.iter().map(|i| (i.link_losses, i.damaged)).collect();
    assert_eq!(totals, [(Some(3), Some(5)), (Some(4), Some(5))]);
}

#[test]
fn drops_are_unknown_for_the_port_without_a_good_count() {
    let unknown = (FactKind::DropsUnknown { partly: true }, Some(Net::B));
    let no_end = open_end("cap1", &frames(Net::B, 0), &[(3, 1)]);
    // the last block of a recorder that failed counts for nothing
    let failed = [&no_end[..], &end(1)].concat();
    for (name, b) in [("x-B.pcapng", &no_end), ("x-B.pcapng.failed", &failed)] {
        let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), (name, b)]);
        let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
        let want = [
            (FactKind::NoTable, None),
            (FactKind::Drops { n: 7 }, Some(Net::A)),
            unknown,
        ];
        assert_eq!(facts(&source), want, "{name}");
        let b = &source.stats.as_ref().unwrap().ifaces[1];
        assert_eq!((b.frames, b.drops), (Some(60), None), "{name}");
        assert_eq!((b.link_losses, b.damaged), (None, None), "{name}");
        // the mark stands in the file all the same
        assert_eq!(source.channels[1].losses.len(), 1, "{name}");
    }
}

/// Something else than the agent ended the recorder of B: its file is whole and has its normal name, and
/// only the note tells.
#[test]
fn drops_are_unknown_for_the_port_that_failed_by_the_note() {
    let mut note = Note::from_json(&note([Net::A, Net::B])).unwrap();
    note.ports[1].failed = Some("the recorder ended with exit status 0".into());
    let dir = folder(&[
        ("x-A.pcapng", &whole(Net::A, 0)),
        ("x-B.pcapng", &whole(Net::B, 2 * MS)),
        ("x.capture.json", &serde_json::to_vec(&note).unwrap()),
    ]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    let want = [
        (FactKind::NoTable, None),
        (FactKind::Drops { n: 7 }, Some(Net::A)),
        (FactKind::DropsUnknown { partly: true }, Some(Net::B)),
    ];
    assert_eq!(facts(&source), want);
    assert_eq!(source.stats.unwrap().drops_text(", "), "A 7, B unknown");
}

/// The maximum size that ended a capture goes into its note and back, and no other note has a word of it.
#[test]
fn the_note_keeps_the_maximum_size_that_ended_the_capture() {
    let mut note = Note::from_json(&note([Net::A, Net::B])).unwrap();
    for (mb, written) in [(None, false), (Some(2000), true)] {
        note.reached_max_mb = mb;
        let json = serde_json::to_string(&note).unwrap();
        assert_eq!(json.contains("reached_max_mb"), written, "{json}");
        let back = Note::from_json(json.as_bytes()).unwrap();
        assert_eq!(back.reached_max_mb, mb);
    }
}

/// The readings of the clock among the frames change nothing that is shown.
#[test]
fn readings_of_the_clock_change_nothing() {
    let frames = frames(Net::A, 0);
    let mut file = [head("cap0", SET_UP), reading(1)].concat();
    for (stamp, data) in &frames {
        file.extend(block(*stamp, data, 0));
        file.extend(reading(u64::try_from(*stamp).unwrap()));
    }
    let cut = file.clone();
    file.extend(end(0));
    let dir = folder(&[
        ("with-A.pcapng", &file),
        ("without-A.pcapng", &whole(Net::A, 0)),
        ("cut-A.pcapng", &cut),
    ]);
    let go = AtomicBool::new(false);
    let [with, without, cut] = ["with", "without", "cut"].map(|name| {
        let path = dir.path().join(format!("{name}-A.pcapng"));
        assert!(is_recording_at(&path).unwrap(), "{name}");
        let mut pcap = Vec::new();
        assert_eq!(to_pcap(&path, &mut pcap, &go).unwrap(), (60, None));
        let source = open::read(&path).unwrap();
        let ports = source.stats.as_ref().unwrap().ifaces.iter();
        let counts: Vec<_> = ports
            .map(|p| (p.frames, p.drops, p.link_losses, p.damaged))
            .collect();
        (pcap, facts(&source), counts)
    });
    assert_eq!(with, without);
    assert_eq!(with.2, [(Some(60), Some(7), Some(0), Some(5))]);
    // its last block is a reading: no totals
    assert_eq!(cut.0, without.0);
    assert_eq!(cut.2, [(Some(60), None, None, None)]);
}

#[test]
fn a_recording_cut_inside_a_block_gives_the_frames_before() {
    let mut cut = open_end("cap1", &frames(Net::B, 0), &[]);
    cut.truncate(cut.len() - 5);
    let dir = folder(&[
        ("x-A.pcapng", &whole(Net::A, 0)),
        ("x-B.pcapng.failed", &cut),
    ]);
    let source = open::read(&dir.path().join("x-B.pcapng.failed")).unwrap();
    let kind = FactKind::FileTruncated { frames: 59 };
    assert!(facts(&source).contains(&(kind, Some(Net::B))));
    let lens: Vec<usize> = source.channels.iter().map(|c| c.stamps.len()).collect();
    assert_eq!(lens, [60, 59]);
}

#[test]
fn a_damaged_block_ends_its_recording_alone() {
    let b = frames(Net::B, 0);
    let mut damaged = open_end("cap1", &b[..10], &[]);
    damaged.extend(block(b[10].0, &b[10].1, 0));
    // the second length of the block
    *damaged.last_mut().unwrap() = 0xFF;
    damaged.extend(end(0));
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), ("x-B.pcapng", &damaged)]);
    let source = open::read(&dir.path().join("x-A.pcapng")).unwrap();
    let kind = FactKind::FileTruncated { frames: 10 };
    assert!(facts(&source).contains(&(kind, Some(Net::B))));
    let lens: Vec<usize> = source.channels.iter().map(|c| c.stamps.len()).collect();
    assert_eq!(lens, [60, 10]);
    assert_eq!(source.stats.unwrap().ifaces[1].drops, None);
}

#[test]
fn a_note_that_cannot_be_read_is_an_error_that_names_it() {
    let good = String::from_utf8(note([Net::A, Net::B])).unwrap();
    let format = good.replace("\"format\":1", "\"format\":2");
    let time = good.replace("10:16:02.040Z", "10:16:02.040+01:00");
    let error = |name: &str, text: &str| {
        let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0)), (name, text.as_bytes())]);
        let e = open::read(&dir.path().join("x-A.pcapng")).unwrap_err();
        assert_eq!(e.file, dir.path().join(name));
        match e.kind {
            OpenErrorKind::Note(kind) => kind,
            kind => panic!("{kind:?}"),
        }
    };
    let e = error("x.capture.json", &format);
    assert!(matches!(e, NoteError::Format(2)), "{e:?}");
    let e = error("x.capture.json", &time);
    assert!(matches!(e, NoteError::Time(_)), "{e:?}");
    let e = error("x.capture.json", "{\"format\": 1");
    assert!(matches!(e, NoteError::Json(_)), "{e:?}");
    let e = error("x.user.json", "{\"format\": 7, \"note\": 3}");
    assert!(matches!(e, NoteError::Format(7)), "{e:?}");
}

#[test]
fn the_times_of_a_note_are_utc() {
    let started = |time: &str| {
        let text = String::from_utf8(note([Net::A, Net::B])).unwrap();
        let text = text.replace("2026-12-26T10:15:00.310Z", time);
        Note::from_json(text.as_bytes()).map(|n| n.started_ns())
    };
    for (time, secs) in [
        ("1970-01-01T00:00:00Z", 0),
        ("2024-02-29T23:59:59Z", 1_709_251_199),
        ("2025-03-01T00:00:00Z", 1_740_787_200),
    ] {
        assert_eq!(started(time).unwrap(), Some(secs * 1000 * MS), "{time}");
    }
    for time in [
        "2026-12-26",
        "10:15:00Z",
        "2026-12-26T10:15:00",
        "9999-01-01T00:00:00Z",
    ] {
        assert!(matches!(started(time), Err(NoteError::Time(_))), "{time}");
    }
}

#[test]
fn a_recording_is_not_packed() {
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0))]);
    let e = trio::read(&dir.path().join("x-A.pcapng"), None, None).unwrap_err();
    assert!(matches!(e.kind, OpenErrorKind::Recording), "{e:?}");
}

#[test]
fn a_pcap_has_the_frames_of_the_recording() {
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0))]);
    let mut out = Vec::new();
    let go = AtomicBool::new(false);
    let made = to_pcap(&dir.path().join("x-A.pcapng"), &mut out, &go).unwrap();
    assert_eq!(made, (60, None));
    let made = pcap::decode(&out).unwrap();
    assert!(!made.truncated);
    let made = made.records.iter().map(|r| (r.stamp_ns, r.data.to_vec()));
    assert!(made.eq(frames(Net::A, 0)), "other frames");
}

#[test]
fn a_pcap_of_a_cut_recording_has_the_frames_before() {
    let mut cut = open_end("cap0", &frames(Net::A, 0), &[]);
    cut.truncate(cut.len() - 5);
    let mut damaged = whole(Net::A, 0);
    *damaged.last_mut().unwrap() = 0xFF;
    let dir = folder(&[("cut", &cut), ("damaged", &damaged)]);
    let go = AtomicBool::new(false);
    for (name, frames) in [("cut", 59), ("damaged", 60)] {
        let mut out = Vec::new();
        let (n, why) = to_pcap(&dir.path().join(name), &mut out, &go).unwrap();
        assert_eq!(n, frames, "{name}");
        let why = why.unwrap();
        let want = format!("the recording is {name} after {frames} frames");
        assert!(why.starts_with(&want), "{why}");
        assert_eq!(
            pcap::decode(&out).unwrap().records.len() as u64,
            frames,
            "{name}"
        );
    }
    let e = to_pcap(&dir.path().join("none"), Vec::new(), &go).unwrap_err();
    assert!(
        matches!(e, ToPcapError::Read(OpenErrorKind::Io(_))),
        "{e:?}"
    );
}

#[test]
fn a_cancelled_pcap_ends_at_once() {
    let dir = folder(&[("x-A.pcapng", &whole(Net::A, 0))]);
    let stop = AtomicBool::new(true);
    let e = to_pcap(&dir.path().join("x-A.pcapng"), Vec::new(), &stop).unwrap_err();
    assert!(matches!(e, ToPcapError::Cancelled), "{e:?}");
}
