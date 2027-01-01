// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::{Frame, FrameKind, Proto, Unparsed};
use crate::model::{Channel, Meta, Run, VlRow};

mod find;
mod parse;

/// A frame at `t_ns` of `captured` bytes on the wire for `wire_ns`.
fn frame(t_ns: i64, kind: FrameKind, captured: u16, wire_ns: Option<i64>) -> Frame {
    Frame {
        t_ns,
        wire_ns,
        captured,
        bytes: 0..0,
        kind,
        net: None,
        net_from_iface: false,
        vl: 0,
        sn: 0,
        ip_id: 0,
        frag_off: 0,
        more_frags: false,
        frag_k: 0,
        frag_n: 0,
        udp: None,
        from_host: false,
        record: 0,
    }
}

/// A VL frame of `vl` with `sn`, 1000 ns on the wire.
fn data(t_ns: i64, vl: u16, sn: u8, captured: u16) -> Frame {
    Frame {
        vl,
        sn,
        ..frame(t_ns, FrameKind::Data, captured, Some(1000))
    }
}

/// A frame of other traffic, sent by the capturing host when `host`.
fn other(t_ns: i64, proto: Proto, captured: u16, host: bool) -> Frame {
    Frame {
        from_host: host,
        ..frame(t_ns, FrameKind::Other(proto), captured, Some(500))
    }
}

/// A VL row with its frames.
fn row(vl: u16, frames: &[u32]) -> VlRow {
    VlRow {
        vl_id: vl,
        bag_ns: None,
        lmax: None,
        frames: frames.to_vec(),
    }
}

fn channel(net: Net, frames: Vec<Frame>, vls: Vec<VlRow>) -> Channel {
    Channel {
        net: Some(net),
        iface: net.name().to_lowercase(),
        frames,
        vls,
        data: Vec::new(),
        link_losses: Vec::new(),
        file: None,
    }
}

/// Two channels, A (0) and B (1):
///
/// - A: 0 VL 17 SN 1 at 0 (100 B), 1 ARP from the host at 500 (60 B), 2 VL 18 SN 2 at 2000
///   (200 B), 3 VL 17 SN 3 at 3000 (300 B, wire time unknown), 4 unparsed at 4000 (40 B),
///   5 TFTP from the host at 5000 (80 B).
/// - B: 0 VL 17 SN 1 at 10, 1 VL 17 SN 2 at 2000 (100 B each), 2 ICMP from the host at 2500
///   (70 B), 3 TCP at 2600 (66 B), 4 UDP at 2700 (90 B); a row of VL 19 without frames.
fn two_nets() -> Run {
    let mut a_3 = data(3000, 17, 3, 300);
    a_3.wire_ns = None;
    let unparsed = frame(4000, FrameKind::Unparsed(Unparsed::Short), 40, Some(300));
    let a = channel(
        Net::A,
        vec![
            data(0, 17, 1, 100),
            other(500, Proto::Arp, 60, true),
            data(2000, 18, 2, 200),
            a_3,
            unparsed,
            other(5000, Proto::Tftp, 80, true),
        ],
        vec![row(17, &[0, 3]), row(18, &[2])],
    );
    let b = channel(
        Net::B,
        vec![
            data(10, 17, 1, 100),
            data(2000, 17, 2, 100),
            other(2500, Proto::Icmp, 70, true),
            other(2600, Proto::Tcp, 66, false),
            other(2700, Proto::Udp, 90, false),
        ],
        vec![row(17, &[0, 1]), row(19, &[])],
    );
    Run {
        meta: Meta::default(),
        table: None,
        channels: vec![a, b],
        facts: Vec::new(),
        aligned: None,
        stats: None,
        table_file: None,
        table_sha256: None,
    }
}

/// Frame target `(channel, frame)` of `run`.
fn fr(run: &Run, channel: usize, frame: u32) -> Target {
    Target::Frame {
        channel,
        frame,
        t_ns: run.channels[channel].frames[frame as usize].t_ns,
    }
}

/// The matches of query `s` in `run`; the query must parse and match.
fn matches(run: &Run, s: &str) -> Vec<Target> {
    let q = parse(s).unwrap_or_else(|e| panic!("`{s}`: {e}"));
    find(run, &q).unwrap_or_else(|e| panic!("`{s}`: {e}"))
}
