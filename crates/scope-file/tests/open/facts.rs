// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`open`]: the frames of a capture and the facts it has.

use std::collections::BTreeMap;

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{Aligned, Channel};
use scope_file::capture::{Clocks, FORMAT, Note, Port};
use scope_file::{open, synth};
use softes664_capture_agent::pcapng::{
    Packet, Section, Totals, enhanced_packet, first_blocks, statistics,
};
use tempfile::TempDir;

use super::*;

const MS: i64 = 1_000_000;
/// B's real delay after A, ns.
const DELAY: i64 = 3_500;
/// B's port clock minus A's, ns.
const AHEAD: i64 = 2 * MS;
/// Error of the offset between the port clocks, ns.
const CLOCK_ERROR: u64 = 120;

/// The first 60 frames of the sample as they are sent on `net`, by the clock of A's port.
pub(super) fn frames(net: Net) -> Vec<(i64, Vec<u8>)> {
    let sample = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    let ch = &sample.channels[0];
    let sent = ch.stamps.iter().zip(&ch.ranges).take(60);
    sent.map(|(&stamp, range)| {
        let mut frame = ch.data[range.clone()].to_vec();
        if net == Net::A {
            return (stamp, frame);
        }
        frame[SRC_NET_AT] = SRC_NET_B;
        (stamp + DELAY, frame)
    })
    .collect()
}

/// The recorder's file on port `interface` with `frames`, their stamps moved by `ahead`; `drops`
/// frames not recorded, the link lost twice before the fourth frame and `lost` times after the last.
fn recording(
    interface: &str,
    frames: &[(i64, Vec<u8>)],
    ahead: i64,
    drops: u64,
    lost: u32,
) -> Vec<u8> {
    let section = Section {
        interface,
        card: "8086:1521",
        system: "Linux 7.0",
        set_up: "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=1 timebase_ppb=2 \
                 evidence=T agent=0 config_sha256=0",
    };
    let mut file = first_blocks(&section).unwrap();
    let mut marked = 0;
    for (number, (stamp, data)) in (1..).zip(frames) {
        let losses = if lost > 0 && number == 4 { 2 } else { 0 };
        marked += losses;
        let packet = Packet {
            number,
            stamp_ns: u64::try_from(stamp + ahead).unwrap(),
            tag: None,
            data,
            losses,
        };
        enhanced_packet(&packet, &mut file).unwrap();
    }
    let totals = Totals {
        stamp_ns: 1,
        card_drops: drops,
        socket_drops: 0,
        losses: marked + lost,
        damaged: 0,
    };
    file.extend(statistics(&totals).unwrap());
    file
}

/// The agent's note, with the offset of B's clock when its error is given.
fn note(error_ns: Option<u64>) -> Vec<u8> {
    let port = |network, port: &str| Port {
        network,
        port: port.into(),
        started: "2026-12-26T10:15:00.310Z".into(),
        ended: None,
        failed: None,
    };
    let note = Note {
        format: FORMAT,
        agent: "0.3.0".into(),
        end_system: "es-1".into(),
        speed_mbps: 100,
        ports: vec![port(Net::A, "cap0"), port(Net::B, "cap1")],
        clocks: error_ns.map(|error_ns| Clocks {
            first: vec![0, AHEAD],
            last: vec![0, AHEAD],
            error_ns,
        }),
        cards_set: "2026-12-26T10:15:00.120Z".into(),
        cards_back: None,
        reached_max_mb: None,
        agent_toml_sha256: "00".into(),
    };
    serde_json::to_vec(&note).unwrap()
}

/// The capture `x` of A and B without a loss, with a table that sends every VL on both networks.
pub(super) struct Capture {
    pub(super) dir: TempDir,
}

impl Capture {
    pub(super) fn new() -> Self {
        let this = Self {
            dir: TempDir::new().unwrap(),
        };
        this.put("x-A.pcapng", &recording("cap0", &frames(Net::A), 0, 0, 0));
        this.put(
            "x-B.pcapng",
            &recording("cap1", &frames(Net::B), AHEAD, 0, 0),
        );
        this.put("x.capture.json", &note(Some(CLOCK_ERROR)));
        this.put("x.table.bin", &synth::table_bytes());
        this
    }

    pub(super) fn put(&self, name: &str, bytes: &[u8]) {
        fs::write(self.dir.path().join(name), bytes).unwrap();
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("x-A.pcapng")
    }

    fn open(&self) -> Run {
        open(&self.path()).unwrap()
    }
}

/// The facts shown of `run`.
fn shown(run: &Run) -> Vec<Fact> {
    run.shown_facts()
}

#[test]
fn the_sample_has_its_frames_and_nothing_to_say() {
    let pcap = data().join("tx_100.pcap");
    let run = open(&pcap).unwrap();
    assert_eq!(run.channels[0].frames[0].t_ns, 0);
    assert_eq!(run.channels[0].frames.len(), 2240);
    assert!(run.channels[0].frames.iter().any(|f| f.frag_n > 1));
    assert_eq!(shown(&run), []);
}

#[test]
fn a_and_b_lie_on_one_axis_by_the_offset_of_their_clocks() {
    let c = Capture::new();
    let run = c.open();
    let starts = [0, 1].map(|c| run.channels[c].frames[0].t_ns);
    assert_eq!(starts, [0, DELAY]);
    assert_eq!(shown(&run), []);
}

#[test]
fn the_offset_of_the_note_is_used_whatever_its_error() {
    let c = Capture::new();
    for (error_ns, told) in [
        (CLOCK_ERROR, Some(120)),
        (9_000_000, Some(9_000_000)),
        (u64::MAX, None),
    ] {
        c.put("x.capture.json", &note(Some(error_ns)));
        let run = c.open();
        assert_eq!(run.channels[1].frames[0].t_ns, DELAY);
        assert_eq!(run.facts, []);
        assert_eq!(run.aligned, Some(Aligned { error_ns: told }));
    }
}

#[test]
fn clocks_without_an_offset_are_apart() {
    let c = Capture::new();
    c.put("x.capture.json", &note(None));
    let run = c.open();
    assert_eq!(run.facts, [Fact::of_run(FactKind::ClocksApart)]);
    assert_eq!(run.aligned, None);
}

/// The rows of a channel that have a frame, by their VL.
fn rows(channel: &Channel) -> BTreeMap<u16, Vec<u32>> {
    let rows = channel.vls.iter().filter(|r| !r.frames.is_empty());
    rows.map(|r| (r.vl_id, r.frames.clone())).collect()
}

/// The table changes no frame and no place of one, also of a frame that departs from it.
#[test]
fn a_recording_has_the_same_frames_on_the_same_rows_without_its_table() {
    let c = Capture::new();
    let mut a = frames(Net::A);
    // another constant field, a VL that is not in the table, and another first byte
    a[5].1[1] = 0x55;
    a[6].1[4..6].copy_from_slice(&99_u16.to_be_bytes());
    a[7].1[0] = 0x07;
    c.put("x-A.pcapng", &recording("cap0", &a, 0, 0, 0));
    let with = c.open();
    fs::remove_file(c.dir.path().join("x.table.bin")).unwrap();
    let without = c.open();
    assert!(with.table.is_some() && without.table.is_none());
    for (with, without) in with.channels.iter().zip(&without.channels) {
        assert_eq!(with.frames, without.frames);
        assert_eq!(rows(with), rows(without));
    }
    let ch = &with.channels[0];
    for i in [5, 7] {
        let vl = u16::from_be_bytes([a[i].1[4], a[i].1[5]]);
        let i = u32::try_from(i).unwrap();
        assert!(rows(ch)[&vl].contains(&i), "frame {i}: the row of its VL");
    }
    assert_eq!(rows(ch)[&99], [6]);
}

/// The group and the local bit are set in every constant field, its other bits are free.
#[test]
fn a_table_with_another_constant_field_shows_its_frames() {
    const CONSTANT: [u8; 4] = [0x07, 0x11, 0x22, 0x33];
    let usual = Capture::new().open();
    let c = Capture::new();
    let of = |net| {
        let mut frames = frames(net);
        for (_, frame) in &mut frames {
            frame[..4].copy_from_slice(&CONSTANT);
        }
        frames
    };
    c.put("x-A.pcapng", &recording("cap0", &of(Net::A), 0, 0, 0));
    c.put("x-B.pcapng", &recording("cap1", &of(Net::B), AHEAD, 0, 0));
    let mut table = synth::table_bytes();
    table[40..44].copy_from_slice(&CONSTANT);
    c.put("x.table.bin", &table);
    let with = c.open();
    assert_eq!(with.table.as_ref().unwrap().mac_const, CONSTANT);
    fs::remove_file(c.dir.path().join("x.table.bin")).unwrap();
    for run in [with, c.open()] {
        assert_eq!(run.channels.len(), 2);
        for (channel, usual) in run.channels.iter().zip(&usual.channels) {
            assert_eq!(channel.frames, usual.frames);
            assert_eq!(rows(channel), rows(usual));
        }
    }
}

#[test]
fn drops_lost_links_and_a_cut_file_are_facts() {
    let c = Capture::new();
    let b = recording("cap1", &frames(Net::B), AHEAD, 7, 1);
    c.put("x-B.pcapng", &b);
    let run = c.open();
    let of_b = |kind| Fact::of_net(kind, Some(Net::B));
    let lost_3 = of_b(FactKind::LinkLost { n: 3 });
    assert_eq!(shown(&run), [of_b(FactKind::Drops { n: 7 }), lost_3]);
    let lost = [0, 1].map(|c| -> u64 {
        let losses = run.channels[c].link_losses.iter();
        losses.map(|l| l.n).sum()
    });
    assert_eq!(lost, [0, 3]);
    // cut in its last block: the count of the drops is gone, which is no fact
    c.put("x-B.pcapng", &b[..b.len() - 1]);
    let run = c.open();
    let cut = FactKind::FileTruncated { frames: 60 };
    // without the totals only the marks at the frames tell of a lost link
    assert_eq!(run.channels[1].link_losses.len(), 1);
    let lost = of_b(FactKind::LinkLost { n: 2 });
    assert_eq!(shown(&run), [lost, of_b(cut)]);
}

#[test]
fn a_table_that_cannot_be_read_is_a_fact_and_none_is_not() {
    let c = Capture::new();
    c.put("x.table.bin", b"junk");
    let run = c.open();
    let [fact] = shown(&run)[..] else {
        panic!("{:?}", run.facts);
    };
    assert!(matches!(fact.kind, FactKind::TableUnusable(_)));
    fs::remove_file(c.dir.path().join("x.table.bin")).unwrap();
    assert_eq!(shown(&c.open()), []);
}

#[test]
fn a_capture_without_frames_opens() {
    let c = Capture::new();
    c.put("x-A.pcapng", &recording("cap0", &[], 0, 0, 1));
    c.put("x-B.pcapng", &recording("cap1", &[], 0, 0, 0));
    let run = c.open();
    let lost = Fact::of_net(FactKind::LinkLost { n: 1 }, Some(Net::A));
    assert_eq!(shown(&run), [lost, Fact::of_run(FactKind::NoFrames)]);
    let nets: Vec<_> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::A), Some(Net::B)]);
    assert_eq!(run.channels[0].link_losses[0].n, 1);
}

#[test]
fn frames_with_an_impossible_stamp_are_left_out_and_counted() {
    let c = Capture::new();
    let mut a = frames(Net::A);
    a[5].0 = i64::MAX;
    c.put("x-A.pcapng", &recording("cap0", &a, 0, 0, 0));
    let run = c.open();
    let left_out = FactKind::StampsDropped { n: 1 };
    assert_eq!(shown(&run), [Fact::of_run(left_out)]);
    assert_eq!(run.channels[0].frames.len(), 59);
}

#[test]
fn swapped_recordings_keep_the_network_of_their_files() {
    let c = Capture::new();
    c.put("x-A.pcapng", &recording("cap0", &frames(Net::B), 0, 0, 0));
    c.put(
        "x-B.pcapng",
        &recording("cap1", &frames(Net::A), AHEAD, 0, 0),
    );
    let nets = |run: &Run| -> Vec<(Option<Net>, Option<Net>)> {
        let channels = run.channels.iter();
        channels
            .map(|c| (c.net, c.file.as_ref().unwrap().net))
            .collect()
    };
    let run = c.open();
    assert_eq!(nets(&run), [Net::A, Net::B].map(|n| (Some(n), Some(n))));
    assert_eq!(shown(&run), []);
}
