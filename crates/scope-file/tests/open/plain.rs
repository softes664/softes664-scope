// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A capture of another program, pcap or pcapng, with a configuration table and no console log.
//! Its pcapng is one of ours without our blocks, or built here byte by byte.

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::RawChannel;
use scope_file::blocks::BLOCK_TYPE;
use scope_file::synth;

use super::*;

/// Nothing says how the clocks of two interfaces of another program are apart.
const APART: FactKind = FactKind::ClocksApart;

/// `file`, a pcapng, without our blocks: as another program writes it.
fn without_ours(file: &[u8]) -> Vec<u8> {
    let word = |p: usize| u32::from_le_bytes(file[p..p + 4].try_into().unwrap());
    let mut kept = Vec::new();
    let mut pos = 0;
    while pos < file.len() {
        let end = pos + word(pos + 4) as usize;
        if word(pos) != BLOCK_TYPE {
            kept.extend_from_slice(&file[pos..end]);
        }
        pos = end;
    }
    kept
}

/// `channels` in a plain pcapng, one interface each, as `run.pcapng` in the scratch folder `name`.
fn pcapng_of(name: &str, channels: Vec<RawChannel>) -> PathBuf {
    let mut src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    src.channels = channels;
    let path = scratch(name).join("run.pcapng");
    fs::write(&path, without_ours(&src.write_to(Vec::new()).unwrap())).unwrap();
    path
}

/// The channel of the `tx_100` pcap.
fn sample() -> RawChannel {
    let mut src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    src.channels.remove(0)
}

/// The stamp and the bytes of each frame of `channel`.
fn frames(channel: &RawChannel) -> Vec<(i64, &[u8])> {
    let bytes = channel.ranges.iter().map(|r| &channel.data[r.clone()]);
    channel.stamps.iter().copied().zip(bytes).collect()
}

/// The VL and the SN of each frame of channel `i`.
fn sent(run: &Run, i: usize) -> Vec<(u16, u8)> {
    run.channels[i]
        .frames
        .iter()
        .map(|f| (f.vl, f.sn))
        .collect()
}

/// Packs `capture` with `table` and no console log, and opens the packed file.
fn packed(capture: &Path, table: &Path) -> Run {
    let out = trio::packed_path(capture);
    let src = trio::read(capture, Some(table), None).unwrap();
    src.write(&out, false).unwrap();
    open(&out).unwrap()
}

#[test]
fn a_pcapng_of_one_interface_gives_the_run_of_the_pcap() {
    let table = data().join("tx_100.table.bin");
    let pcapng = pcapng_of("plain_one", vec![sample()]);
    let src = trio::read(&pcapng, Some(&table), None).unwrap();
    assert_eq!(src.channels.len(), 1);
    assert_eq!(src.channels[0].net, Some(Net::A));
    assert_eq!(frames(&src.channels[0]), frames(&sample()));
    let pcap = scratch("plain_one_pcap").join("run.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    assert_eq!(packed(&pcapng, &table), {
        let mut run = packed(&pcap, &table);
        run.table_file = Some(trio::packed_path(&pcapng));
        run
    });
}

#[test]
fn a_pcapng_of_two_interfaces_gives_both_networks() {
    let a = sample();
    let mut b = RawChannel::new("port2", None);
    for (stamp, bytes) in frames(&a) {
        let mut copy = bytes.to_vec();
        copy[SRC_NET_AT] = SRC_NET_B;
        b.push(stamp + synth::SKEW_B_NS, &copy);
    }
    let pcapng = pcapng_of("plain_two", vec![a.clone(), b.clone()]);
    let table = pcapng.with_file_name("both.bin");
    fs::write(&table, synth::table_bytes()).unwrap();
    let src = trio::read(&pcapng, Some(&table), None).unwrap();
    let nets: Vec<_> = src.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::A), Some(Net::B)]);
    assert_eq!(frames(&src.channels[0]), frames(&a));
    assert_eq!(frames(&src.channels[1]), frames(&b));
    let run = packed(&pcapng, &table);
    let reference = sent(&open(&data().join("tx_100.pcap")).unwrap(), 0);
    assert_eq!(sent(&run, 0), reference);
    assert_eq!(sent(&run, 1), reference);
    assert_eq!(run_facts(&run), [FactKind::NoConsole, NO_COUNTS, APART]);
}

#[test]
fn a_port_is_on_the_network_that_most_of_its_frames_name() {
    // the first frame of each port came from the other network; a third port has no VL frame
    let mut a = sample();
    a.data[a.ranges[0].start + SRC_NET_AT] = SRC_NET_B;
    let mut b = RawChannel::new("port2", None);
    let mut idle = RawChannel::new("port3", None);
    for (i, (stamp, bytes)) in frames(&sample()).into_iter().enumerate() {
        let mut copy = bytes.to_vec();
        copy[SRC_NET_AT] = if i == 0 { copy[SRC_NET_AT] } else { SRC_NET_B };
        b.push(stamp, &copy);
    }
    idle.push(sample().stamps[0], &[0xff; 60]);
    let pcapng = pcapng_of("plain_most", vec![idle, b, a]);
    let run = open(&pcapng).unwrap();
    let nets = |run: &Run| -> Vec<Option<Net>> { run.channels.iter().map(|c| c.net).collect() };
    let want = [Some(Net::A), Some(Net::B), None];
    assert_eq!(nets(&run), want);
    let of_ports: Vec<_> = (run.stats.as_ref().unwrap().ifaces.iter())
        .map(|i| i.net)
        .collect();
    assert_eq!(of_ports, [None, Some(Net::B), Some(Net::A)]);
    // the packed file keeps them
    let table = data().join("tx_100.table.bin");
    assert_eq!(nets(&packed(&pcapng, &table)), want);
}

#[test]
fn a_cut_pcapng_is_read_up_to_the_cut_and_says_so() {
    let pcapng = pcapng_of("plain_cut", vec![sample()]);
    let whole = fs::read(&pcapng).unwrap();
    fs::write(&pcapng, &whole[..whole.len() - 10]).unwrap();
    let table = data().join("tx_100.table.bin");
    let src = trio::read(&pcapng, Some(&table), None).unwrap();
    assert_eq!(frames(&src.channels[0]), frames(&sample())[..2239]);
    let cut = FactKind::FileTruncated { frames: 2239 };
    assert_eq!(
        run_facts(&src.into_run()),
        [FactKind::NoConsole, cut, NO_COUNTS]
    );
}

#[test]
fn file_without_meta_block_has_unknown_console_values() {
    // a file re-saved by Wireshark keeps only the standard blocks: as a pcapng without ours
    let dir = scratch("no_meta");
    let out = dir.join("resaved.pcapng");
    let src = trio::read(&data().join("tx_100.pcap"), None, None).unwrap();
    src.write(&out, true).unwrap();
    let kept = without_ours(&fs::read(&out).unwrap());
    fs::write(&out, kept).unwrap();
    // only `pack` looks for the files beside it
    fs::copy(data().join("tx_100.table.bin"), trio::table_path(&out)).unwrap();
    fs::copy(data().join("tx_100.console.log"), trio::console_path(&out)).unwrap();
    let run = open(&out).unwrap();
    assert_eq!(
        run_facts(&run),
        [FactKind::NoTable, FactKind::NoConsole, NO_COUNTS]
    );
    assert_eq!(run.channels[0].net, Some(Net::A));
    assert_eq!(run.channels[0].frames.len(), 2240);
}

#[test]
fn pack_keeps_the_original_length_of_a_frame_that_its_capture_cut() {
    let dir = scratch("cut_frames");
    let mut cut = fs::read(data().join("tx_100.pcap")).unwrap();
    // the original length of the first record, behind the file header, its stamp and its captured length
    cut[36..40].copy_from_slice(&1514_u32.to_le_bytes());
    let decoded = scope_file::pcap::decode(&cut).unwrap();
    assert_eq!(decoded.records[0].origlen, 1514);
    let pcap = dir.join("run.pcap");
    fs::write(&pcap, &cut).unwrap();
    let source = trio::read(&pcap, None, None).unwrap();
    assert_eq!(source.channels[0].cut, [(0, 1514)].into());
    let packed = scope_file::pcapng::read(&source.write_to(Vec::new()).unwrap()).unwrap();
    assert_eq!(packed.channels[0].cut, source.channels[0].cut);
    assert_eq!(frames(&packed.channels[0]), frames(&source.channels[0]));
    // the frames of the sample are whole
    assert!(sample().cut.is_empty());
}

/// The block `kind` of a pcapng: `fixed`, then the options `(code, value)`.
fn block(kind: u32, fixed: &[u8], options: &[(u16, &[u8])]) -> Vec<u8> {
    let mut body = fixed.to_vec();
    for (code, value) in options {
        body.extend(code.to_le_bytes());
        body.extend(u16::try_from(value.len()).unwrap().to_le_bytes());
        body.extend(*value);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    if !options.is_empty() {
        body.extend([0; 4]); // opt_endofopt
    }
    let len = u32::try_from(body.len() + 12).unwrap().to_le_bytes();
    [&kind.to_le_bytes()[..], &len, &body, &len].concat()
}

/// The high and the low half of a 64-bit time stamp.
fn halves(stamp: u64) -> [u8; 8] {
    let (high, low) = ((stamp >> 32) as u32, stamp as u32);
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&high.to_le_bytes());
    bytes[4..].copy_from_slice(&low.to_le_bytes());
    bytes
}

/// An interface of [`foreign`]: the options of its description, a stamp in ns in its units, and
/// its frames.
type Interface<'a> = (&'a [(u16, &'a [u8])], fn(u64) -> u64, &'a RawChannel);

/// A pcapng written without our [`Writer`]: `interfaces` with their frames in turn, each frame with
/// options, and the statistics of each interface at the end.
fn foreign(interfaces: &[Interface]) -> Vec<u8> {
    let section = [
        &0x1A2B_3C4D_u32.to_le_bytes()[..], // byte-order magic
        &[1, 0, 0, 0],                      // version 1.0
        &[0xFF; 8],                         // section length not given
    ]
    .concat();
    // the Section Header Block, with shb_hardware, shb_os, shb_userappl
    let about: [(u16, &[u8]); 3] = [(2, b"a CPU"), (3, b"an OS"), (4, b"a program")];
    let mut file = block(0x0A0D_0D0A, &section, &about);
    for (options, _, _) in interfaces {
        // an Interface Description Block: Ethernet, snap length 262144
        file.extend(block(1, &[1, 0, 0, 0, 0, 0, 4, 0], options));
    }
    let sent: Vec<_> = interfaces.iter().map(|i| (i.1, frames(i.2))).collect();
    for i in 0..sent[0].1.len() {
        for (id, (units, frames)) in (0u32..).zip(&sent) {
            let (stamp, bytes) = frames[i];
            let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
            let stamp = halves(units(stamp.try_into().unwrap()));
            let mut packet = [&id.to_le_bytes()[..], &stamp, &len, &len, bytes].concat();
            packet.resize(packet.len().next_multiple_of(4), 0);
            // an Enhanced Packet Block, with opt_comment, epb_flags: inbound
            file.extend(block(6, &packet, &[(1, b"seen"), (2, &[1, 0, 0, 0])]));
        }
    }
    for id in 0..u32::try_from(interfaces.len()).unwrap() {
        let at = [&id.to_le_bytes()[..], &halves(1)].concat();
        // an Interface Statistics Block, with isb_ifrecv, isb_ifdrop
        file.extend(block(5, &at, &[(4, &[9; 8]), (5, &[0; 8])]));
    }
    file
}

/// The stamps of each unit an interface may give, two interfaces a file: B has its copies 2 us
/// before A, so the capture starts with B.
#[test]
fn a_pcapng_of_another_writer_gives_the_stamps_and_frames_of_the_pcap() {
    let (a, mut b) = (sample(), RawChannel::new("port2", None));
    for (stamp, bytes) in frames(&a) {
        let mut copy = bytes.to_vec();
        copy[SRC_NET_AT] = SRC_NET_B;
        b.push(stamp - 2_000, &copy);
    }
    let reference = sent(&open(&data().join("tx_100.pcap")).unwrap(), 0);
    let name = (2, &b"port2"[..]);
    let none: Interface = (&[], |s| s / 1_000, &a);
    let micros: Interface = (&[name, (9, &[6])], |s| s / 1_000, &b);
    // units of 2^-30 s, rounded up: just under 1 ns, so no ns is lost
    let binary: Interface = (
        &[(9, &[0x9E])],
        |s| u64::try_from((u128::from(s) << 30).div_ceil(1_000_000_000)).unwrap(),
        &a,
    );
    let tenths: Interface = (&[name, (9, &[10])], |s| s * 10 + 9, &b);
    for (case, interfaces, unit) in [("us", [none, micros], 1_000), ("ns", [binary, tenths], 1)] {
        let kept = |stamp: i64| stamp / unit * unit;
        let file = scratch(&format!("foreign_{case}")).join("run.pcapng");
        fs::write(&file, foreign(&interfaces)).unwrap();
        let table = file.with_file_name("both.bin");
        fs::write(&table, synth::table_bytes()).unwrap();
        let src = trio::read(&file, Some(&table), None).unwrap();
        let read = |c: &RawChannel| (c.iface.clone(), c.net);
        assert_eq!(
            src.channels.iter().map(read).collect::<Vec<_>>(),
            [("if0".into(), Some(Net::A)), ("port2".into(), Some(Net::B))],
            "{case}"
        );
        for (got, sent) in src.channels.iter().zip([&a, &b]) {
            let sent = frames(sent).into_iter();
            let sent: Vec<_> = sent.map(|(s, bytes)| (kept(s), bytes)).collect();
            assert!(frames(got) == sent, "{case}: {}", got.iface);
        }
        assert_eq!(src.meta.start_utc_ns, Some(kept(b.stamps[0])), "{case}");
        let run = src.into_run();
        assert_eq!(sent(&run, 0), reference, "{case}");
        assert_eq!(sent(&run, 1), reference, "{case}");
        assert_eq!(
            run_facts(&run),
            [FactKind::NoConsole, NO_COUNTS, APART],
            "{case}"
        );
    }
}

#[test]
fn a_table_and_log_beside_a_pcapng_are_found_as_beside_a_pcap() {
    let pcapng = pcapng_of("plain_beside", vec![sample()]);
    copy_case(pcapng.parent().unwrap(), &["table.bin", "console.log"]);
    let tx = |ext: &str| pcapng.with_file_name(format!("tx_100.{ext}"));
    fs::rename(tx("table.bin"), trio::table_path(&pcapng)).unwrap();
    fs::rename(tx("console.log"), trio::console_path(&pcapng)).unwrap();
    let src = trio::read(&pcapng, None, None).unwrap();
    assert_eq!(src.table_file, Some(trio::table_path(&pcapng)));
    assert_eq!(src.console_file, Some(trio::console_path(&pcapng)));
    let reference = open(&data().join("tx_100.pcap")).unwrap();
    assert_eq!(same(src.into_run()), same(reference));
}

#[test]
fn a_pcap_without_a_console_log_has_the_frames_of_the_reference() {
    let table = data().join("tx_100.table.bin");
    let pcap = scratch("plain_pcap").join("run.pcap");
    fs::copy(data().join("tx_100.pcap"), &pcap).unwrap();
    let run = packed(&pcap, &table);
    let kinds: Vec<_> = run.facts.iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [FactKind::NoConsole, NO_COUNTS]);
    let reference = open(&data().join("tx_100.pcap")).unwrap();
    assert_eq!(run.channels[0].frames, reference.channels[0].frames);
    // the table beside the pcap: the same run without `pack`
    fs::copy(&table, trio::table_path(&pcap)).unwrap();
    assert_eq!(same(open(&pcap).unwrap()), same(run));
}

#[test]
fn a_pcap_with_us_stamps_opens() {
    let mut bytes = fs::read(data().join("tx_100.pcap")).unwrap();
    let word = |b: &[u8], p: usize| u32::from_le_bytes(b[p..p + 4].try_into().unwrap());
    bytes[..4].copy_from_slice(&0xA1B2_C3D4u32.to_le_bytes());
    let mut pos = 24;
    while pos < bytes.len() {
        let us = word(&bytes, pos + 4) / 1000;
        bytes[pos + 4..pos + 8].copy_from_slice(&us.to_le_bytes());
        pos += 16 + word(&bytes, pos + 8) as usize;
    }
    let pcap = scratch("plain_us").join("run.pcap");
    fs::write(&pcap, bytes).unwrap();
    let table = data().join("tx_100.table.bin");
    let src = trio::read(&pcap, Some(&table), None).unwrap();
    let us: Vec<i64> = sample().stamps.iter().map(|s| s / 1000 * 1000).collect();
    assert_eq!(src.channels[0].stamps, us);
    let run = src.into_run();
    let reference = open(&data().join("tx_100.pcap")).unwrap();
    assert_eq!(sent(&run, 0), sent(&reference, 0));
}
