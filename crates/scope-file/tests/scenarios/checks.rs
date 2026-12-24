// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frame rules of the trace: which warnings on its length and header fields a planned frame
//! should have, stated from its bytes and the scenario's table apart from scope's own checks
//! (ARINC 664 P7-1, 3.2.5.2, 3.3.3.1, 3.3.3.2.1, 3.4.1.4.2, 3.4.1.5 and 4.1.1.2; RFC 791, 3.1).
//! A warning of these kinds must be true of its frame, payload included, and a frame that should
//! have one must have it. The table rules apply only when scope had the table.
//!
//! These rules and the IPv4 header checksum (`word`, `right_checksum`) are stated here once more
//! on purpose, independent of the `frame` module of `scope-decode`: the oracle judges the checks
//! built on that module, and an oracle that called the code it judges could not find that code's
//! error; so it never calls the predicates of that module.

use super::*;
use scope_core::model::{Frame, FrameKind};
use scope_core::table;

/// Where the IPv4 header checksum sits in a frame.
const CHECKSUM_AT: usize = ETH_HDR + 10;

/// Whether a warning of `kind` is about the length or a header field of its frame.
pub(super) fn is_check(kind: WarningKind) -> bool {
    matches!(
        kind,
        WarningKind::FrameShort
            | WarningKind::FrameLong { .. }
            | WarningKind::SourceMac { .. }
            | WarningKind::IpChecksum { .. }
            | WarningKind::IpLength { .. }
            | WarningKind::IpDestination { .. }
            | WarningKind::UdpPorts
    )
}

/// The 16-bit word at `at` of `b`.
fn word(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// The header checksum IPv4 frame `b` should have. Ones' complement addition of 16-bit words is
/// addition modulo 65,535, so the right checksum is what brings the other words to a multiple.
fn right_checksum(b: &[u8]) -> u16 {
    let end = ETH_HDR + header_len(b);
    let others: u64 = (ETH_HDR..end)
        .step_by(2)
        .filter(|&at| at != CHECKSUM_AT)
        .map(|at| u64::from(word(b, at)))
        .sum();
    u16::try_from((0xFFFF - others % 0xFFFF) % 0xFFFF).unwrap()
}

/// Sets the IPv4 header checksum of frame `b` again, after an edit of its header.
pub(super) fn set_checksum(b: &mut [u8]) {
    let sum = right_checksum(b);
    b[CHECKSUM_AT..CHECKSUM_AT + 2].copy_from_slice(&sum.to_be_bytes());
}

/// One transmit port of a VL, as the frame rules see it.
struct Port {
    /// UDP source port.
    src: u16,
    /// UDP destination port; `None` for a SAP port, whose partition gives it.
    dst: Option<u16>,
    /// IPv4 destination; `None` when any is allowed (a SAP port, an unknown kind).
    addr: Option<[u8; 4]>,
}

/// What the table says of a VL it sends: Lmax and transmit ports of its first transmit record.
pub(super) struct TxVl {
    lmax: u16,
    ports: Vec<Port>,
}

/// The VLs the scenario's table `bytes` sends, by VL ID.
pub(super) type TxVls = BTreeMap<u16, TxVl>;

/// The VLs the scenario's table `bytes` sends ([`TxVls`]). A port record holds its kind of
/// destination at byte 17 (1 multicast to `224.224.<VL ID>`, 2 unicast to
/// `10.<User_Defined_ID>.<partition>`) and its mode at byte 12 (3 for SAP).
pub(super) fn tx_vls(bytes: &[u8]) -> TxVls {
    const TX: u8 = 1;
    let t = table::parse(bytes).expect("the scenario's table");
    let mut out = TxVls::new();
    for (i, v) in t.vls.iter().enumerate().filter(|(_, v)| v.dir == TX) {
        let [vh, vl] = v.vl_id.to_be_bytes();
        let ports = t
            .ports
            .iter()
            .filter(|p| p.dir == TX && usize::from(p.vl) == i);
        let ports = ports.map(|p| {
            let sap = p.mode == 3;
            let [uh, ul] = p.dst_user_id.to_be_bytes();
            let addr = match p.dst_kind {
                1 => Some([224, 224, vh, vl]),
                2 => Some([10, uh, ul, p.dst_partition]),
                _ => None,
            };
            Port {
                src: p.src_udp,
                dst: (!sap).then_some(p.dst_udp),
                addr: addr.filter(|_| !sap),
            }
        });
        let ports = ports.collect();
        out.entry(v.vl_id).or_insert(TxVl {
            lmax: v.lmax,
            ports,
        });
    }
    out
}

/// Bytes of the IPv4 header of frame `b`: as its header length field says, or 20 when that is
/// under 20 or runs into the SN, the frame's last byte.
fn header_len(b: &[u8]) -> usize {
    let words = usize::from(b[ETH_HDR] & 0x0F);
    if words >= 5 && ETH_HDR + 4 * words < b.len() {
        4 * words
    } else {
        20
    }
}

/// The UDP ports of frame `b` where scope reads them: a first fragment of protocol 17 (UDP)
/// with a 20-byte IPv4 header and room for a UDP header.
fn udp_ports_of(b: &[u8]) -> Option<(u16, u16)> {
    let offset = word(b, ETH_HDR + 6) & 0x1FFF;
    let first = offset == 0;
    let is_udp = b[ETH_HDR + 9] == 17;
    let udp = ETH_HDR + 20;
    let read = first && is_udp && header_len(b) == 20 && b.len() >= udp + 8;
    read.then(|| (word(b, udp), word(b, udp + 2)))
}

/// The table's warnings of these kinds that frame `b` of VL `vl` should have.
fn table_rules(b: &[u8], vl: &TxVl) -> Vec<WarningKind> {
    let mut out = Vec::new();
    if b.len() + 4 > usize::from(vl.lmax) {
        out.push(WarningKind::FrameLong { lmax: vl.lmax });
    }
    if vl.ports.is_empty() {
        return out;
    }
    let udp = udp_ports_of(b);
    let fit = |p: &Port, (src, dst): (u16, u16)| p.src == src && p.dst.is_none_or(|d| d == dst);
    let fitting: Vec<&Port> = vl
        .ports
        .iter()
        .filter(|p| udp.is_some_and(|u| fit(p, u)))
        .collect();
    let candidates = if fitting.is_empty() {
        vl.ports.iter().collect()
    } else {
        fitting.clone()
    };
    let addr: [u8; 4] = b[ETH_HDR + 16..ETH_HDR + 20].try_into().unwrap();
    if !candidates.iter().any(|p| p.addr.is_none_or(|a| a == addr)) {
        out.push(WarningKind::IpDestination { addr });
    }
    if udp.is_some() && fitting.is_empty() {
        out.push(WarningKind::UdpPorts);
    }
    out
}

/// The warnings of these kinds that VL frame `b` (without FCS) should have, with `vls` the VLs
/// of the table scope had (`None`: no table).
fn rules(b: &[u8], vls: Option<&TxVls>) -> Vec<WarningKind> {
    let mut out = Vec::new();
    let on_wire = b.len() + 4;
    if on_wire < 64 {
        out.push(WarningKind::FrameShort);
    }
    let vl = u16::from_be_bytes([b[4], b[5]]);
    if let Some(vl) = vls.and_then(|v| v.get(&vl)) {
        out.extend(table_rules(b, vl));
    }
    // Figure 3-11: 24 constant bits, User_Defined_ID (16), Interface_ID (3), 5 zero bits
    let mac: [u8; 6] = b[6..12].try_into().unwrap();
    let bits = mac.iter().fold(0u64, |n, &x| n << 8 | u64::from(x));
    if bits & 0xFFFF_FF00_001F != 0x0200_0000_0000 {
        out.push(WarningKind::SourceMac { mac });
    }
    let (found, expected) = (word(b, CHECKSUM_AT), right_checksum(b));
    // 0 and 0xFFFF are the two forms of zero
    if found % 0xFFFF != expected {
        out.push(WarningKind::IpChecksum { found, expected });
    }
    let total = word(b, ETH_HDR + 2);
    let room = u16::try_from(b.len() - ETH_HDR - 1).unwrap();
    let least = if on_wire == 64 { 21 } else { room.max(21) };
    if !(least..=room).contains(&total) {
        out.push(WarningKind::IpLength {
            total,
            room: room.into(),
        });
    }
    out
}

/// The warnings of these kinds that planned frame `p`, which scope read as `f`, should have
/// under the table VLs `vls` ([`rules`]): none for a frame that scope did not parse as VL data or
/// that the host sent.
fn due(f: &Frame, p: &Planned, vls: Option<&TxVls>) -> Vec<WarningKind> {
    if f.kind == FrameKind::Data && !f.from_host {
        rules(&p.bytes, vls)
    } else {
        Vec::new()
    }
}

/// Whether warning `w` on planned frame `p` is true of it, payload included, under the table
/// VLs `vls` ([`rules`]).
pub(super) fn holds(run: &Run, w: &Warning, p: &Planned, vls: Option<&TxVls>) -> bool {
    w.channel.zip(w.frame).is_some_and(|(c, i)| {
        let f = &run.channels[c].frames[i as usize];
        due(f, p, vls).contains(&w.kind)
    })
}

/// Whether a frame of `touched` explains a warning of these kinds on planned frame `p`: a fault
/// set that very frame (one only renumbered keeps its fields right).
pub(super) fn explained(p: &Planned, touched: &[Touched]) -> bool {
    touched.iter().any(|t| {
        let set = !matches!(t.change, Change::Renumbered | Change::Removed);
        set && (t.net, t.vl, t.t_ns) == (p.net, p.vl, p.t_ns)
    })
}

/// The warnings of these kinds that the frames of `run` should have and have none of; `planned`
/// are the planned frames of each channel, in the channel's frame order, `vls` the table VLs
/// ([`rules`]).
pub(super) fn missing(run: &Run, planned: &[Vec<&Planned>], vls: Option<&TxVls>) -> Vec<Warning> {
    let mut out = Vec::new();
    for (c, (ch, list)) in run.channels.iter().zip(planned).enumerate() {
        for ((f, p), i) in ch.frames.iter().zip(list).zip(0u32..) {
            for kind in due(f, p, vls) {
                let given = run
                    .warnings
                    .iter()
                    .any(|w| (w.channel, w.frame) == (Some(c), Some(i)) && w.kind.same_kind(kind));
                if !given {
                    out.push(Warning::at(kind, p.net, c, f.t_ns, Some(i)));
                }
            }
        }
    }
    out
}

mod tests {
    use super::*;
    use catalogue::{check, check_with};
    use negatives::{forged, forged_entry, frame_at};
    use trace::trace;

    /// The scenarios of the general checks, each with one fault on frame 20 of VL 17 on A, and
    /// their warning's key.
    const GENERAL: [(&str, &str); 4] = [
        ("FS-13", "source_mac"),
        ("FS-25", "frame_short"),
        ("FS-27", "ip_checksum"),
        ("FS-28", "ip_length"),
    ];

    /// The scenarios of the table checks, their warning's key and its count: FS-24's fault is on
    /// frame 20 of VL 17 on A and B, the others' on A only.
    const TABLE: [(&str, &str, usize); 3] = [
        ("FS-24", "frame_long", 2),
        ("FS-29", "udp_ports", 1),
        ("FS-30", "ip_destination", 1),
    ];

    /// Every scenario of these kinds with its key and count.
    fn all() -> impl Iterator<Item = (&'static str, &'static str, usize)> {
        let general = GENERAL.into_iter().map(|(id, key)| (id, key, 1));
        general.chain(TABLE)
    }

    /// `fault` of one of [`all`] on frame 21 instead.
    fn on_the_next(fault: Fault) -> Fault {
        let mut fault = fault;
        match &mut fault {
            Fault::SrcMac { nth, .. }
            | Fault::Length { nth, .. }
            | Fault::IpChecksum { nth, .. }
            | Fault::IpLen { nth, .. }
            | Fault::UdpDst { nth, .. }
            | Fault::IpDst { nth, .. } => *nth += 1,
            other => panic!("{other:?}"),
        }
        fault
    }

    #[test]
    fn a_frame_without_the_warning_it_should_have_fails() {
        for (id, key, n) in all() {
            let o = forged(id, |run, _| {
                assert_eq!(run.warnings.len(), n, "{id}");
                run.warnings.clear();
            });
            assert_eq!(o.stray, n, "{id}: {:?}", o.lines);
            for line in &o.lines {
                assert!(line.starts_with(&format!("{key} net ")), "{line}");
                assert!(line.ends_with("<- missing"), "{line}");
            }
        }
    }

    #[test]
    fn a_check_warning_on_another_frame_fails() {
        for (id, ..) in all() {
            let o = forged(id, |run, planned| {
                let net = run.warnings[0].net.unwrap();
                let (c, i) = frame_at(planned, net, 17, 21);
                run.warnings[0].frame = Some(i);
                run.warnings[0].t_ns = run.channels[c].frames[i as usize].t_ns;
            });
            // the one moved, and the one frame 20 lacks now
            assert_eq!(o.stray, 2, "{id}: {:?}", o.lines);
            let marks = |end: &str| o.lines.iter().filter(|l| l.ends_with(end)).count();
            assert_eq!(marks("<- not explained"), 1, "{:?}", o.lines);
            assert_eq!(marks("<- missing"), 1, "{:?}", o.lines);
        }
    }

    #[test]
    fn a_check_warning_with_another_payload_fails() {
        type Forge = fn(&mut WarningKind);
        let edits: [(&str, Forge); 7] = [
            ("FS-13", |k| {
                if let WarningKind::SourceMac { mac } = k {
                    mac[1] = 0x54;
                }
            }),
            ("FS-27", |k| {
                if let WarningKind::IpChecksum { found, .. } = k {
                    *found ^= 2;
                }
            }),
            ("FS-27", |k| {
                if let WarningKind::IpChecksum { expected, .. } = k {
                    *expected ^= 2;
                }
            }),
            ("FS-28", |k| {
                if let WarningKind::IpLength { total, .. } = k {
                    *total += 1;
                }
            }),
            ("FS-28", |k| {
                if let WarningKind::IpLength { room, .. } = k {
                    *room += 1;
                }
            }),
            ("FS-24", |k| {
                if let WarningKind::FrameLong { lmax } = k {
                    *lmax += 1;
                }
            }),
            ("FS-30", |k| {
                if let WarningKind::IpDestination { addr } = k {
                    addr[3] = 17;
                }
            }),
        ];
        for (id, edit) in edits {
            let o = forged(id, |run, _| {
                let before = run.warnings[0].kind;
                edit(&mut run.warnings[0].kind);
                assert_ne!(run.warnings[0].kind, before, "{id}");
            });
            assert_eq!(o.stray, 1, "{id}: {:?}", o.lines);
        }
    }

    #[test]
    fn a_check_warning_is_not_explained_by_its_fault_on_another_frame() {
        for (id, key, n) in all() {
            let e = by_id(id);
            check(&e).unwrap();
            let next = e.scenario.faults.iter().copied().map(on_the_next);
            let other = with_faults(id, next.collect());
            let err = check_with(&e, &other).unwrap_err();
            assert!(
                err.contains(&format!("not explained by the fault: {n}")),
                "{err}"
            );
            assert!(err.contains(&format!("{key} net A")), "{err}");
        }
    }

    #[test]
    fn a_smaller_total_length_is_right_only_in_a_64_byte_frame() {
        // frame 20 cut to `len` bytes without FCS, its IPv4 total length one under what it holds
        for (len, warned) in [(59, 1), (60, 0), (61, 1)] {
            let (net, vl, nth) = (Nets::A, 17, 20);
            let cut = Fault::Length { net, vl, nth, len };
            let delta = -1;
            let short = Fault::IpLen {
                net,
                vl,
                nth,
                delta,
            };
            let o = forged_entry(&with_faults("FS-28", vec![cut, short]), |_, _| {});
            let lengths = o.counts.get("ip_length").copied().unwrap_or(0);
            assert_eq!((o.stray, lengths), (0, warned), "{len}: {:?}", o.lines);
        }
    }

    #[test]
    fn a_header_that_ends_at_the_sn_is_read_whole() {
        // 12 words: up to the SN of a 63-byte frame, one byte into it in a 62-byte one
        for (len, want) in [(63, 48), (62, 20)] {
            let mut b = vec![0u8; len];
            b[ETH_HDR] = 0x4C;
            assert_eq!(header_len(&b), want, "{len}");
        }
    }

    #[test]
    fn udp_ports_are_read_only_in_a_udp_frame() {
        // a 64-byte frame without FCS: 20-byte IPv4 header, ports 1100 -> 2999
        let mut b = vec![0u8; 60];
        b[ETH_HDR] = 0x45;
        b[ETH_HDR + 20..ETH_HDR + 24].copy_from_slice(&[0x04, 0x4c, 0x0b, 0xb7]);
        b[ETH_HDR + 9] = 17;
        assert_eq!(udp_ports_of(&b), Some((1100, 2999)));
        // ICMP and TCP: no UDP ports, as scope reads them
        for protocol in [1, 6] {
            b[ETH_HDR + 9] = protocol;
            assert_eq!(udp_ports_of(&b), None, "{protocol}");
        }
    }

    /// Byte offsets in a port record of the table: UDP destination port, destination
    /// `User_Defined_ID`, kind of destination and destination partition.
    const DST_UDP: usize = 8;
    const DST_USER_ID: usize = 10;
    const DST_KIND: usize = 17;
    const DST_PARTITION: usize = 18;

    /// FS-30 with a second transmit port of VL 17 in its table, source port 1100 as its first
    /// and to UDP port 2200 at `10.1.2.5`, and frame 20 on A sent to `10.1.2.5` with the first
    /// port's UDP ports.
    fn second_port_of_one_source_port() -> Entry {
        let mut e = by_id("FS-30");
        let b = &mut e.scenario.table;
        let be32 = |at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        let n = usize::from(u16::from_be_bytes([b[50], b[51]]));
        let first = be32(60);
        let end = first + n * 56;
        let mut port = b[first..first + 56].to_vec();
        assert_eq!(u16::from_be_bytes([port[4], port[5]]), 0, "a port of VL 17");
        port[DST_UDP..DST_UDP + 2].copy_from_slice(&2200u16.to_be_bytes());
        port[DST_USER_ID..DST_USER_ID + 2].copy_from_slice(&[1, 2]);
        port[DST_KIND] = 2;
        port[DST_PARTITION] = 5;
        b.splice(end..end, port);
        b[50..52].copy_from_slice(&u16::try_from(n + 1).unwrap().to_be_bytes());
        let (net, vl, nth) = (Nets::A, 17, 20);
        let value = [10, 1, 2, 5];
        e.scenario.faults = vec![Fault::IpDst {
            net,
            vl,
            nth,
            value,
        }];
        e
    }

    #[test]
    fn the_address_of_another_port_of_its_source_port_is_warned() {
        let e = second_port_of_one_source_port();
        check(&e).unwrap();
        let o = forged_entry(&e, |run, _| run.warnings.clear());
        assert_eq!(o.stray, 1, "{:?}", o.lines);
        assert!(
            o.lines[0].starts_with("ip_destination net A"),
            "{:?}",
            o.lines
        );
        assert!(o.lines[0].ends_with("<- missing"), "{:?}", o.lines);
        // to the second port's UDP port that address is right, and a warning on it fails
        let mut right = e;
        let (net, vl, nth) = (Nets::A, 17, 20);
        let value = 2200;
        right.scenario.faults.push(Fault::UdpDst {
            net,
            vl,
            nth,
            value,
        });
        right.scope = Some(BTreeMap::new());
        check(&right).unwrap();
        let o = forged_entry(&right, |run, planned| {
            let (c, i) = frame_at(planned, Net::A, 17, 20);
            let t_ns = run.channels[c].frames[i as usize].t_ns;
            let addr = [10, 1, 2, 5];
            let kind = WarningKind::IpDestination { addr };
            run.warnings
                .push(Warning::at(kind, Net::A, c, t_ns, Some(i)));
        });
        assert_eq!(o.stray, 1, "{:?}", o.lines);
        assert!(o.lines[0].ends_with("<- not explained"), "{:?}", o.lines);
    }

    /// Scenario `id` as the oracle sees it in a capture written again without its table, into
    /// a folder of its own, and scope's run of it and of the capture with its table.
    fn without_table(id: &str) -> (trace::Outcome, Run, Run) {
        let e = by_id(id);
        let f = e.scenario.frames().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let with_table = open_capture(dir.path(), &e, &f);
        let mut src =
            scope_file::open::read(&dir.path().join(format!("{id}.scope.pcapng"))).unwrap();
        src.table_bytes = None;
        // a folder of its own: no table file beside the capture
        let bare = tempfile::tempdir().unwrap();
        let path = bare.path().join("run.scope.pcapng");
        src.write(&path, false).unwrap();
        let run = scope_file::open(&path).unwrap();
        assert!(run.table.is_none(), "{id}");
        (trace(&run, &f, &f.touched), run, with_table)
    }

    /// The warnings of these kinds in `run`, with their frames.
    fn found(run: &Run) -> Vec<(WarningKind, Option<usize>, Option<u32>)> {
        let of_frames = run.warnings.iter().filter(|w| is_check(w.kind));
        of_frames.map(|w| (w.kind, w.channel, w.frame)).collect()
    }

    #[test]
    fn without_its_table_a_capture_has_the_same_general_check_warnings() {
        for (id, key) in GENERAL {
            let (o, run, with_table) = without_table(id);
            assert_eq!(o.stray, 0, "{id}: {:?}", o.lines);
            // the file written again has no count of lost frames
            let want = ["no_table", key, "drops_unknown"].map(|k| (k.to_owned(), 1));
            assert_eq!(o.counts, BTreeMap::from(want), "{id}");
            assert_eq!(found(&run), found(&with_table), "{id}");
        }
    }

    #[test]
    fn without_its_table_a_capture_has_no_table_check_warning() {
        for (id, _, n) in TABLE {
            let (o, run, with_table) = without_table(id);
            assert_eq!(o.stray, 0, "{id}: {:?}", o.lines);
            let want = ["no_table", "drops_unknown"].map(|k| (k.to_owned(), 1));
            assert_eq!(o.counts, BTreeMap::from(want), "{id}");
            assert_eq!(
                (found(&run).len(), found(&with_table).len()),
                (0, n),
                "{id}"
            );
        }
    }
}
