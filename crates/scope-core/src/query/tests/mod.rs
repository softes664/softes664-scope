// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::{Frame, FrameKind, Proto, Unparsed};
use crate::model::{Channel, CopySkew, Meta, Run, Slot, VlRow, Warning};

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
        slot: None,
        late_ns: None,
        twin: None,
        copy_skew_ns: None,
        from_host: false,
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

/// A VL row with its frames and slots `(t_ns, frame)`.
fn row(vl: u16, frames: &[u32], slots: &[(i64, Option<u32>)]) -> VlRow {
    VlRow {
        vl_id: vl,
        bag_ns: 0,
        lmax: 0,
        slots: slots
            .iter()
            .map(|&(t_ns, frame)| Slot {
                t_ns,
                period: 0,
                entry: 0,
                frame,
                outside: false,
            })
            .collect(),
        frames: frames.to_vec(),
    }
}

fn channel(net: Net, frames: Vec<Frame>, vls: Vec<VlRow>) -> Channel {
    Channel {
        net,
        iface: net.name().to_lowercase(),
        fit: None,
        frames,
        vls,
        data: Vec::new(),
        twins: None,
        ends: crate::model::Ends::default(),
    }
}

fn on_frame(kind: WarningKind, net: Net, c: usize, run: &[Channel], i: u32) -> Warning {
    let t = run[c].frames[i as usize].t_ns;
    Warning::at(kind, net, c, t, Some(i))
}

fn on_slot(kind: WarningKind, net: Net, c: usize, run: &[Channel], s: (u16, u32)) -> Warning {
    let t = run[c].vls[s.0 as usize].slots[s.1 as usize].t_ns;
    Warning {
        slot: Some(s),
        ..Warning::at(kind, net, c, t, None)
    }
}

/// Two channels, A (0) and B (1):
///
/// - A: 0 VL 17 SN 1 at 0 (100 B), 1 ARP from the host at 500 (60 B), 2 VL 18 SN 2 at 2000
///   (200 B), 3 VL 17 SN 3 at 3000 (300 B, wire time unknown), 4 unparsed at 4000 (40 B),
///   5 TFTP from the host at 5000 (80 B); VL 17 slots at 0, 2000 (empty), 3000; VL 18 slot at
///   2000.
/// - B: 0 VL 17 SN 1 at 10, 1 VL 17 SN 2 at 2000 (100 B each), 2 ICMP from the host at 2500
///   (70 B), 3 TCP at 2600 (66 B), 4 UDP at 2700 (90 B); VL 17 slots at 10, 2000, 3000
///   (empty); VL 19 slot at 4000 (empty), no frames.
///
/// Warnings: copy missing on A's empty VL 17 slot; copies too far apart on B 0; missing on B's two
/// empty slots; late and unmatched on A 3; unmatched on A 2; host frame on A 1 and B 2; other on
/// every other-traffic frame; unparsed on A 4; incomplete message on B 0; network from the
/// interface on B 1; and the run-wide no table.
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
        vec![
            row(17, &[0, 3], &[(0, Some(0)), (2000, None), (3000, Some(3))]),
            row(18, &[2], &[(2000, Some(2))]),
        ],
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
        vec![
            row(17, &[0, 1], &[(10, Some(0)), (2000, Some(1)), (3000, None)]),
            row(19, &[], &[(4000, None)]),
        ],
    );
    let ch = [a, b];
    use WarningKind as K;
    let (na, nb) = (Net::A, Net::B);
    let mut warnings = vec![
        Warning {
            other: Some((1, 1)),
            ..on_slot(K::CopyMissing, na, 0, &ch, (0, 1))
        },
        Warning {
            other: Some((0, 0)),
            ..on_frame(K::CopySkew, nb, 1, &ch, 0)
        },
        on_slot(K::Missing, nb, 1, &ch, (0, 2)),
        on_slot(K::Missing, nb, 1, &ch, (1, 0)),
        on_frame(K::Late, na, 0, &ch, 3),
        on_frame(K::Unmatched, na, 0, &ch, 3),
        on_frame(K::Unmatched, na, 0, &ch, 2),
        on_frame(K::HostFrame, na, 0, &ch, 1),
        on_frame(K::HostFrame, nb, 1, &ch, 2),
        on_frame(K::Unparsed, na, 0, &ch, 4),
        on_frame(K::IncompleteMessage, nb, 1, &ch, 0),
        on_frame(K::NetworkFromInterface, nb, 1, &ch, 1),
        Warning::run(K::NoTable),
    ];
    for (c, i) in [(0, 1), (0, 5), (1, 2), (1, 3), (1, 4)] {
        let net = ch[c].net;
        warnings.push(on_frame(K::Other, net, c, &ch, i));
    }
    Run {
        meta: Meta::default(),
        table: None,
        channels: ch.into(),
        warnings,
        stats: None,
        table_file: None,
        origin_channel: None,
        copy_skew: CopySkew::NotApplicable,
        periods_used: false,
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

/// Slot target `(channel, vl_row, slot)` of `run`.
fn sl(run: &Run, channel: usize, vl_row: u16, slot: u32) -> Target {
    Target::Slot {
        channel,
        vl_row,
        slot,
        t_ns: run.channels[channel].vls[vl_row as usize].slots[slot as usize].t_ns,
    }
}

/// The matches of query `s` in `run`; the query must parse and match.
fn matches(run: &Run, s: &str) -> Vec<Target> {
    let q = parse(s).unwrap_or_else(|e| panic!("`{s}`: {e}"));
    find(run, &q).unwrap_or_else(|e| panic!("`{s}`: {e}"))
}
