// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The summary of a run and its warning chips: texts and the search a chip starts. Pure;
//! `app.rs` lays them out.

use std::net::Ipv4Addr;

use egui::Color32;
use scope_core::frame::fmt_vl;
use scope_core::model::{
    Channel, CopySkew, Frame, FrameKind, MAX_COPY_SKEW_NS, MIN_IP_TOTAL, MIN_WIRE_FRAME, Net, Run,
    Warning, WarningKind, other_list,
};
use scope_core::text;
use scope_core::wire::FCS_BYTES;

use super::details::{fmt_skew, net_and_sn};
use super::markers::fmt_diff;
use super::timeline::tone_look;

/// One item of the summary: a small key over its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub value: String,
}

fn item(key: &str, value: String) -> Item {
    Item {
        key: key.to_owned(),
        value,
    }
}

/// Networks of the run's channels, A first, each once.
fn nets(run: &Run) -> Vec<Net> {
    let mut n: Vec<Net> = run.channels.iter().map(|c| c.net).collect();
    n.sort();
    n.dedup();
    n
}

/// `A 195.000 us · B 38.000 us` for the run's networks, `—` for an unknown value; `None` when no
/// network has one.
fn per_net(run: &Run, value: impl Fn(Net) -> Option<i64>) -> Option<String> {
    let values: Vec<(Net, Option<i64>)> = nets(run).into_iter().map(|n| (n, value(n))).collect();
    values.iter().any(|(_, v)| v.is_some()).then(|| {
        values
            .iter()
            .map(|(net, v)| format!("{net:?} {}", v.map_or_else(|| "—".to_owned(), fmt_diff)))
            .collect::<Vec<_>>()
            .join(" · ")
    })
}

/// One part of a value per channel of the run, joined; `None` without a channel.
fn per_channel(run: &Run, part: impl Fn(&Channel) -> String) -> Option<String> {
    let parts: Vec<String> = run.channels.iter().map(part).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The summary of a run: End System, channels, link, clock fit, allowed jitter, the board's Lb and
/// `late_max`, frames, drops, A/B skew and the note. A field without any value is left out; one
/// that has a value on one network only, or says why there is none, is not.
#[must_use]
pub fn summary(run: &Run) -> Vec<Item> {
    let text = |t: &Option<String>| t.clone().filter(|t| !t.is_empty());
    let has_fit = run.channels.iter().any(|c| c.fit.is_some());
    [
        ("End System", text(&run.meta.board)),
        (
            "Channels",
            per_channel(run, |c| format!("{:?}: {}", c.net, c.iface)),
        ),
        ("Link", Some(link_text(run))),
        (
            "Clock fit",
            has_fit.then(|| per_channel(run, fit_text)).flatten(),
        ),
        ("Allowed jitter", per_net(run, |n| run.allowed_jitter_ns(n))),
        (run.meta.lb_name(), per_net(run, |n| run.meta.lb_ns(n))),
        (
            "late_max (board)",
            per_net(run, |n| run.meta.late_max_ns(n)),
        ),
        (
            "Frames",
            per_channel(run, |c| format!("{:?} {}", c.net, c.frames.len())),
        ),
        ("Drops", run.stats.as_ref().map(|st| st.drops_text(" · "))),
        ("A/B skew", run_skew_text(run.copy_skew)),
        ("Note", text(&run.meta.note)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(item(key, value?)))
    .collect()
}

/// `100 Mb/s · 3 TX VLs`, `speed unknown · no table`: the link speed and the VLs the table sends.
fn link_text(run: &Run) -> String {
    let speed = run
        .speed_mbps()
        .map_or_else(|| "speed unknown".to_owned(), |s| format!("{s} Mb/s"));
    if run.table.is_none() {
        return format!("{speed} · no table");
    }
    let mut ids: Vec<u16> = run
        .channels
        .iter()
        .flat_map(|c| c.vls.iter())
        .filter(|v| v.bag_ns > 0)
        .map(|v| v.vl_id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    format!("{speed} · {} TX VLs", ids.len())
}

/// `A drift −0.16 ppm · spread 1570 ns`, or `A none`: the clock fit of channel `c`.
fn fit_text(c: &Channel) -> String {
    c.fit.map_or_else(
        || format!("{:?} none", c.net),
        |f| {
            format!(
                "{:?} drift {} ppm · spread {} ns",
                c.net,
                text::fmt_ppm(f.drift_ppm),
                f.spread_ns
            )
        },
    )
}

/// The largest A/B skew of a run, or why there is none; `None` when the run has no copies to
/// compare.
fn run_skew_text(skew: CopySkew) -> Option<String> {
    match skew {
        CopySkew::Measured {
            error_ns,
            max_ns: Some(max),
            ..
        } => Some(format!("max {}", fmt_skew(max, error_ns))),
        _ => skew.why_no_max().map(str::to_owned),
    }
}

/// Warnings of one kind on one network: one chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: WarningKind,
    pub net: Option<Net>,
    /// Indices into `Run::warnings`, in time order.
    pub items: Vec<usize>,
}

/// The run's warnings grouped by (kind, network), groups in the order of their first warning.
#[must_use]
pub fn groups(run: &Run) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for (i, w) in run.warnings.iter().enumerate() {
        let same = |g: &Group| g.kind.same_kind(w.kind) && g.net == w.net;
        match out.iter_mut().find(|g| same(g)) {
            Some(g) => g.items.push(i),
            None => out.push(Group {
                kind: w.kind,
                net: w.net,
                items: vec![i],
            }),
        }
    }
    out
}

/// A chip of `kind` is red (capture drops, a table that cannot be read, no frame captured,
/// frames of both networks on one port, a port whose frames name the other network, an SN out
/// of sequence, a wrong length or header field of a frame), not orange.
#[must_use]
pub fn is_red(kind: WarningKind) -> bool {
    kind.is_frame_check()
        || matches!(
            kind,
            WarningKind::Drops { .. }
                | WarningKind::TableUnusable(_)
                | WarningKind::NoFrames { .. }
                | WarningKind::NetworksMixed { .. }
                | WarningKind::PortNetworkDiffers { .. }
                | WarningKind::SnRejected { .. }
                | WarningKind::SnRestart
        )
}

/// Colour family of a warning chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipTone {
    Orange,
    Red,
    /// Copies too far apart, as their frames on the timeline.
    Pink,
    /// Frames not parsed as VL (unparsed, other traffic) or sent by the capturing host, and checks
    /// that were not done: no fault of the End System.
    Grey,
}

impl ChipTone {
    /// (ground, text) colours: the chip is drawn as a frame of its family, filled with the
    /// frame's main colour and lettered in the frame's text colour.
    #[must_use]
    pub fn colours(self) -> (Color32, Color32) {
        let (_, main, text) = tone_look(self).colours();
        (main, text)
    }
}

/// Colour family of a chip of `kind`, the colour of the frames its warnings name: grey for
/// unparsed frames, other traffic, the host's frames and checks not done, pink for copies too far
/// apart or with different SNs, red where [`is_red`], else orange.
#[must_use]
pub fn chip_tone(kind: WarningKind) -> ChipTone {
    match kind {
        WarningKind::Unparsed
        | WarningKind::Other
        | WarningKind::HostFrame
        | WarningKind::DropsUnknown { .. }
        | WarningKind::CopySkewUnchecked => ChipTone::Grey,
        WarningKind::CopySkew | WarningKind::CopySnDiffers => ChipTone::Pink,
        k if is_red(k) => ChipTone::Red,
        _ => ChipTone::Orange,
    }
}

/// The search query of the chip of `kind` on `net`: `host net A`, `other net A`,
/// `unparsed net A`, else `warn <key> net A` (no `net` term without a network); `None` for a
/// chip whose warning names no frame or slot ([`WarningKind::names_target`]).
#[must_use]
pub fn chip_query(kind: WarningKind, net: Option<Net>) -> Option<String> {
    if !kind.names_target() {
        return None;
    }
    let what = match kind {
        WarningKind::HostFrame => "host".to_owned(),
        WarningKind::Other => "other".to_owned(),
        WarningKind::Unparsed => "unparsed".to_owned(),
        k => format!("warn {}", k.key()),
    };
    Some(match net {
        Some(n) => format!("{what} net {}", n.name()),
        None => what,
    })
}

/// `0.500 ms`: a time on the axis rounded to 3 decimals (integer arithmetic: no `-0.000`).
fn ms3(t_ns: i64) -> String {
    let us = (t_ns + t_ns.signum() * 500) / 1_000;
    format!("{} ms", super::axis::fixed_ms(us * 1_000, 3))
}

/// `<file name>: ` of the run's table file, or nothing.
fn table_file(run: &Run) -> String {
    run.table_file
        .as_deref()
        .and_then(|p| p.file_name())
        .map_or_else(String::new, |n| format!("{}: ", n.to_string_lossy()))
}

/// Text of warning `w`: `A · VL 18 SN5 late 37.210 us`, `A · VL 17 slot 72.500 ms:
/// no frame`, `B · VL 19 slot 84.000 ms: copy missing`, `B · VL 17 SN5: 1.250 000 ms after A,
/// limit 500.000 us`, `A · VL 17 SN20: after SN 20, a receiver drops it`, `B · VL 17 SN21: SN 20
/// on A`, `A · VL 17 SN20: IPv4 checksum 0x1235, should be 0x1234`, `link speed unknown`, ….
#[must_use]
pub fn describe(run: &Run, w: &Warning) -> String {
    let ch = w.channel.and_then(|c| run.channels.get(c));
    let net = w.net.map_or_else(String::new, |n| format!("{n:?} · "));
    let frame = ch
        .zip(w.frame)
        .and_then(|(ch, f)| ch.frames.get(f as usize));
    let vl_sn = frame.map_or_else(String::new, |f| format!("{} SN{}", fmt_vl(f.vl), f.sn));
    let slot_vl = ch
        .zip(w.slot)
        .and_then(|(ch, (r, _))| ch.vls.get(usize::from(r)))
        .map_or_else(String::new, |v| format!("{} ", fmt_vl(v.vl_id)));
    match w.kind {
        WarningKind::Late => format!("{net}{vl_sn} late{}", late_text(run, w, frame)),
        WarningKind::Missing => format!("{net}{slot_vl}slot {}: no frame", ms3(w.t_ns)),
        WarningKind::CopyMissing => format!("{net}{slot_vl}slot {}: copy missing", ms3(w.t_ns)),
        WarningKind::CopySkew => {
            let skew = frame
                .and_then(|f| f.copy_skew_ns)
                .map_or_else(String::new, |s| fmt_diff(s.saturating_abs()));
            let earlier = w
                .other
                .and_then(|(c, _)| run.channels.get(c))
                .map_or_else(String::new, |c| format!(" after {}", c.net.name()));
            let limit = fmt_diff(MAX_COPY_SKEW_NS);
            format!("{net}{vl_sn}: {skew}{earlier}, limit {limit}")
        }
        WarningKind::CopySnDiffers => copy_sn_text(run, w, &net, &vl_sn),
        WarningKind::SnRejected { psn } => {
            format!("{net}{vl_sn}: after SN {psn}, a receiver drops it")
        }
        WarningKind::SnRestart => format!("{net}{vl_sn}: SN 0, the sender restarted"),
        WarningKind::FrameShort
        | WarningKind::FrameLong { .. }
        | WarningKind::SourceMac { .. }
        | WarningKind::IpChecksum { .. }
        | WarningKind::IpLength { .. }
        | WarningKind::IpDestination { .. }
        | WarningKind::UdpPorts => {
            format!("{net}{vl_sn}: {}", check_text(w.kind, frame))
        }
        WarningKind::Unmatched => format!("{net}{vl_sn}: no slot"),
        WarningKind::IncompleteMessage => format!("{net}{vl_sn}: incomplete message"),
        WarningKind::Unparsed => format!("{net}frame at {}: not parsed", ms3(w.t_ns)),
        WarningKind::Other => {
            let proto = frame.map_or_else(String::new, |f| match f.kind {
                FrameKind::Other(p) => p.name(),
                _ => String::new(),
            });
            format!("{net}frame at {}: {proto}", ms3(w.t_ns))
        }
        WarningKind::HostFrame | WarningKind::DropsUnknown { .. } => {
            format!("{net}{}", w.kind.label())
        }
        WarningKind::NetworkFromInterface => {
            format!("{net}network from the interface (source MAC names none)")
        }
        WarningKind::NetworksMixed { frames } => {
            let port = w
                .channel
                .and_then(|c| run.channels.get(c))
                .map_or("", |c| c.iface.as_str());
            let other = if w.net == Some(Net::A) { "B" } else { "A" };
            format!("{net}port {port}: {frames} frames of network {other}")
        }
        WarningKind::PortNetworkDiffers { port } => {
            let iface = w
                .channel
                .and_then(|c| run.channels.get(c))
                .map_or("", |c| c.iface.as_str());
            format!(
                "{net}port {iface} is set as network {}: cables swapped?",
                port.name()
            )
        }
        WarningKind::NoFit => format!("{net}no clock fit"),
        WarningKind::PhaseAmbiguous => format!("{net}phase ambiguous: no A/B twins"),
        WarningKind::SpeedUnknown => "link speed unknown: frames 2 px wide".to_owned(),
        WarningKind::ConsoleUnusable => {
            "console log unusable: the board's Lb and late_max unknown".to_owned()
        }
        WarningKind::NoTable => "no table: no slots".to_owned(),
        WarningKind::TableUnusable(e) => format!("{}{e}: no slots", table_file(run)),
        WarningKind::NoConsole => "no console log: the board's Lb and late_max unknown".to_owned(),
        WarningKind::PeriodsDropped { .. }
        | WarningKind::FileTruncated { .. }
        | WarningKind::StampsDropped { .. }
        | WarningKind::ClockOffsetUnusable { .. }
        | WarningKind::CopySkewUnchecked
        | WarningKind::LimitsImplausible
        | WarningKind::NoFrames { .. } => w.kind.label(),
        WarningKind::Drops { n } => format!("{net}capture dropped {n} frames"),
    }
}

/// How late `frame` of the `Late` warning `w` is and the limit: ` 37.210 us > allowed jitter
/// 196.960 us`, each only when known.
fn late_text(run: &Run, w: &Warning, frame: Option<&Frame>) -> String {
    let late = frame
        .and_then(|f| f.late_ns)
        .map_or_else(String::new, |l| format!(" {}", fmt_diff(l)));
    let allowed = w.net.and_then(|n| run.allowed_jitter_ns(n));
    let over = allowed.map_or_else(String::new, |a| {
        format!(" > allowed jitter {}", fmt_diff(a))
    });
    format!("{late}{over}")
}

/// Text of a `CopySnDiffers` warning `w`, whose network and frame read `net` and `vl_sn`:
/// `B · VL 17 SN21: SN 20 on A`, the SN of the other copy.
fn copy_sn_text(run: &Run, w: &Warning, net: &str, vl_sn: &str) -> String {
    let other = w.other.and_then(|o| net_and_sn(run, o));
    let other = other.map_or_else(String::new, |(n, sn)| format!(": SN {sn} on {}", n.name()));
    format!("{net}{vl_sn}{other}")
}

/// What a warning of `kind` found wrong in the length or a header field of `frame`:
/// `54 bytes with FCS, under 64`, `IPv4 total length 96, the frame holds 92`, …; the label of any
/// other kind.
fn check_text(kind: WarningKind, frame: Option<&Frame>) -> String {
    let wire = |f: &Frame| i64::from(f.captured) + FCS_BYTES;
    match (kind, frame) {
        (WarningKind::FrameShort, Some(f)) => {
            format!("{} bytes with FCS, under {MIN_WIRE_FRAME}", wire(f))
        }
        (WarningKind::FrameLong { lmax }, Some(f)) => {
            format!("{} bytes with FCS, over Lmax {lmax}", wire(f))
        }
        (WarningKind::SourceMac { mac }, _) => {
            format!("source MAC {}, constant field wrong", text::fmt_mac(mac))
        }
        (WarningKind::IpChecksum { found, expected }, _) => {
            format!("IPv4 checksum 0x{found:04x}, should be 0x{expected:04x}")
        }
        (WarningKind::IpLength { total, .. }, _) if total < MIN_IP_TOTAL => {
            format!("IPv4 total length {total}, under {MIN_IP_TOTAL}")
        }
        (WarningKind::IpLength { total, room }, _) => {
            format!("IPv4 total length {total}, the frame holds {room}")
        }
        (WarningKind::IpDestination { addr }, _) => {
            format!("IPv4 destination {} not in the table", Ipv4Addr::from(addr))
        }
        (
            WarningKind::UdpPorts,
            Some(&Frame {
                udp: Some((src, dst)),
                ..
            }),
        ) => {
            format!("UDP ports {src} → {dst} not in the table")
        }
        _ => kind.label(),
    }
}

/// Text of the chip of group `g`: its first warning, then `· 12` when the group has more than
/// one. The host-frame chip never gets the count.
#[must_use]
pub fn chip_text(run: &Run, g: &Group) -> String {
    if g.kind == WarningKind::Other {
        return other_chip_text(run, g);
    }
    let Some(&i) = g.items.first() else {
        return String::new();
    };
    let text = describe(run, &run.warnings[i]);
    if g.items.len() > 1 && g.kind != WarningKind::HostFrame {
        format!("{text} · {}", g.items.len())
    } else {
        text
    }
}

/// Text of the other-traffic chip of network `g.net`: `A · other traffic: ARP 6, TFTP 73` (the
/// counts over all interfaces of the network).
fn other_chip_text(run: &Run, g: &Group) -> String {
    let net = g
        .net
        .map_or_else(String::new, |n| format!("{} · ", n.name()));
    let list = g.net.map_or_else(String::new, |n| other_list(run, n));
    format!("{net}other traffic: {list}")
}

#[cfg(test)]
mod tests;
