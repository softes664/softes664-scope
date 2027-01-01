// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Inputs of the checks' unit tests, built here: a table of format version 6, the frames the End
//! System sends by its schedule (LLR-TX-041 to 047, 063) and a capture of the capture agent of
//! them; and what the tests of several modules share: the CRC of an edited table, the text of a
//! report, random numbers.
//!
//! The builders compute every value themselves (the table's sizes, offsets and CRC, the IPv4
//! checksum, the payload pattern) and write it at the places the crate's table constants name, so a
//! test that decodes their output also checks the decoder's reading of those values. The checks get
//! their inputs through [`crate::inputs`], as a run does: a table or a capture a run refuses fails
//! the test.
//! [`sample`] is a small table a run can have: three transmit VLs of network A (one-frame messages
//! on VL 17 and 18, two fragments on VL 19), a receive VL and a transmit VL of network B only.

use scope_decode::crc::crc32;
use scope_decode::table::{
    self, ACT_TX, DIR_RX, DIR_TX, DST_MULTICAST, DST_UNICAST, DecodedTable, ENTRY_LEN, Entry,
    H_BSP_ID, H_CONFIG_ID, H_HEADER_SIZE, H_LATE_REACTION, H_MAC_CONST, H_PORT_COUNT, H_PORT_OFF,
    H_SCHED_COUNT, H_SPEED, H_TOS, H_TOTAL_SIZE, H_TTL, H_USER_ID, H_VERSION, H_VL_COUNT, H_VL_OFF,
    HEADER_LEN, MAGIC, MODE_QUEUING, MODE_SAMPLING, NAME_LEN, NETWORK_A, NETWORK_B, PORT_LEN,
    PortDef, Table, VERSION, VL_LEN, VlDef,
};

use crate::agent_capture::{AgentCapture, Opt, Order, Packet, SETUP, set_comment};
use crate::checks::{Board, Inputs, Placement, PlacementError, Refusal, board, pauses};
use crate::cli::{Net, Options, Role};
use crate::inputs;
use crate::limits::Limits;
use crate::out::{Identification, Place, Report, Results, Stamp};
use crate::pcapng::{Capture, Resolution};
use crate::result::reasons::Reasons;
use crate::rules::rules;

/// The stamp of the first period's start, ns.
pub(crate) const T0_NS: i64 = 1_000_000_000;

/// A period, ns.
pub(super) const PERIOD_NS: i64 = 128_000_000;

/// An hour, ns.
pub(crate) const HOUR_NS: i64 = 3_600_000_000_000;

/// The `EtherType` of IPv6.
pub(super) const IPV6: [u8; 2] = [0x86, 0xDD];

/// The more fragments flag in the flags and offset field.
pub(super) const MF: u16 = 0x2000;

/// The receive VL of [`sample`].
pub(crate) const RECEIVE_VL: usize = 3;

/// The transmit VL of network B only of [`sample`].
pub(crate) const NETWORK_B_ONLY: usize = 4;

/// The interface byte of network A in the source MAC (`Interface_ID` 001, HLR-TX-015).
pub(super) const NET_A_BYTE: u8 = 0x20;

/// That of network B (`Interface_ID` 010).
const NET_B_BYTE: u8 = 0x40;

/// splitmix64, arithmetic modulo 2^64.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    /// The next number.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n` - 1, `n` at least 1.
    pub(crate) fn below(&mut self, n: u32) -> u32 {
        u32::try_from(self.next() % u64::from(n)).unwrap()
    }
}

/// What `body` gives and how long it took, printed under the name `what`.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "a test that measures the time"
)]
pub(crate) fn timed<T>(what: &str, body: impl FnOnce() -> T) -> (T, std::time::Duration) {
    let start = std::time::Instant::now();
    let made = body();
    let took = start.elapsed();
    eprintln!("{what}: {:.3} s", took.as_secs_f64());
    (made, took)
}

/// The small table of the tests (see the module's text); its sizes, offsets and CRC are those
/// [`encode`] writes.
pub(crate) fn sample() -> Table {
    let vl = |vl_id, lmax, dir, networks, src_partition| VlDef {
        vl_id,
        lmax,
        dir,
        bag_ms: 128,
        networks,
        sub_vl_count: u8::from(dir == DIR_TX),
        src_partition,
        rx_slots: u8::from(dir == DIR_RX),
        skew_max_ms: u16::from(dir == DIR_RX),
        integrity: u8::from(dir == DIR_RX),
        redundancy: u8::from(dir == DIR_RX),
    };
    let port = |vl, max_msg, udp: (u16, u16), dir, partition, dst_kind| PortDef {
        max_msg,
        depth: 0,
        vl,
        src_udp: udp.0,
        dst_udp: udp.1,
        dst_user_id: if dst_kind == DST_UNICAST { 0x0304 } else { 0 },
        mode: MODE_SAMPLING,
        dir,
        partition,
        sub_vl: 0,
        dst_kind,
        dst_partition: if dst_kind == DST_UNICAST { 5 } else { 0 },
        rx_network: 0,
        name: name(b"PORT"),
    };
    let entry = |time_us, vl| Entry {
        time_us,
        vl,
        action: ACT_TX,
    };
    let mut t = Table {
        header_size: 0,
        total_size: 0,
        crc32: 0,
        config_id: 0x2026_1221,
        bsp_id: 1,
        late_reaction: 1,
        late_m: 3,
        accident_limit: 3,
        speed_mbps: 100,
        mac_const: [0x03, 0, 0, 0],
        user_id: 0x0102,
        ttl: 1,
        tos: 0,
        vl_off: 0,
        port_off: 0,
        vls: vec![
            vl(17, 128, DIR_TX, NETWORK_A | NETWORK_B, 1),
            vl(18, 64, DIR_TX, NETWORK_A, 2),
            vl(19, 200, DIR_TX, NETWORK_A, 3),
            vl(20, 128, DIR_RX, NETWORK_A, 0),
            vl(21, 128, DIR_TX, NETWORK_B, 1),
        ],
        ports: vec![
            port(0, 40, (1001, 2001), DIR_TX, 1, DST_MULTICAST),
            port(1, 8, (1002, 2002), DIR_TX, 2, DST_UNICAST),
            port(2, 200, (1003, 2003), DIR_TX, 3, DST_MULTICAST),
            port(3, 40, (0, 2004), DIR_RX, 1, DST_MULTICAST),
            port(4, 40, (1005, 2005), DIR_TX, 1, DST_MULTICAST),
        ],
        entries: vec![
            entry(1000, 0),
            entry(2000, 1),
            entry(3000, 2),
            entry(4000, 4),
            entry(67_000, 2),
        ],
    };
    // VL 19 has two entries in a period; its messages need two frames, so its port is queuing.
    t.vls[2].bag_ms = 64;
    (t.ports[2].mode, t.ports[2].depth) = (MODE_QUEUING, 1);
    decoded(&t).table
}

/// [`sample`] with VL 17 sent every ms: the entry distance of network A is 1 000 000 ns and J is
/// 76 160 ns, 40 000 and the (148 + 84 + 220) bytes of its three VLs at 80 ns.
pub(crate) fn sample_every_ms() -> Table {
    let mut t = sample();
    t.vls[0].bag_ms = 1;
    let others = t.entries.split_off(1);
    let every_ms = (0..128).map(|ms| Entry {
        time_us: 1000 * ms,
        ..t.entries[0]
    });
    // Between the entries of VL 17.
    let others = others.into_iter().map(|e| Entry {
        time_us: e.time_us + 500,
        ..e
    });
    t.entries = every_ms.chain(others).collect();
    t.entries.sort_by_key(|e| e.time_us);
    decoded(&t).table
}

/// [`sample_every_ms`] at 10 Mb/s with VL 17 of an Lmax of 1518: J is 500 000 ns, the largest.
pub(crate) fn sample_most_jitter() -> Table {
    let mut t = sample_every_ms();
    t.speed_mbps = 10;
    t.vls[0].lmax = 1518;
    decoded(&t).table
}

/// Table `t` with the transmit port of VL record `vl`, of the same index, made one for each of
/// `sub_vls`, of that `sub_vl`: the port itself, then ports after all others. They differ in their
/// UDP source port, 3000 and the index of the port.
pub(crate) fn with_sub_vls(mut t: Table, vl: usize, sub_vls: &[u8]) -> Table {
    let port = t.ports[vl];
    for (k, &sub_vl) in sub_vls.iter().enumerate() {
        let at = if k == 0 { vl } else { t.ports.len() };
        let new = PortDef {
            sub_vl,
            src_udp: 3000 + u16::try_from(at).unwrap(),
            ..port
        };
        if k == 0 {
            t.ports[at] = new;
        } else {
            t.ports.push(new);
        }
    }
    t.vls[vl].sub_vl_count = sub_vls.iter().max().unwrap() + 1;
    decoded(&t).table
}

/// [`sample`] with a port on VL 19 for each of `sub_vls` ([`with_sub_vls`]).
pub(super) fn sample_of_sub_vls(sub_vls: &[u8]) -> Table {
    with_sub_vls(sample(), 2, sub_vls)
}

/// The first transmit port of `t` on VL record `vl` with `sub_vl`.
pub(super) fn port_of(t: &Table, vl: usize, sub_vl: u8) -> usize {
    let of = |p: &PortDef| usize::from(p.vl) == vl && p.dir == DIR_TX && p.sub_vl == sub_vl;
    t.ports.iter().position(of).unwrap()
}

/// A port name: `text`, then zero bytes.
fn name(text: &[u8]) -> [u8; NAME_LEN] {
    let mut n = [0; NAME_LEN];
    n[..text.len()].copy_from_slice(text);
    n
}

/// The bytes of table `t`: its header fields, records and entries, with the header size 64, the
/// total size and offsets of the layout and the CRC over bytes 16 on written in place of the
/// values `t` holds.
pub(crate) fn encode(t: &Table) -> Vec<u8> {
    let count16 = |n: usize| u16::try_from(n).unwrap().to_be_bytes();
    let vl_off = HEADER_LEN;
    let port_off = vl_off + VL_LEN * t.vls.len();
    let total = port_off + PORT_LEN * t.ports.len() + ENTRY_LEN * t.entries.len();
    let mut b = vec![0_u8; total];
    let mut put = |at: usize, bytes: &[u8]| b[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &MAGIC.to_be_bytes());
    put(H_VERSION, &VERSION.to_be_bytes());
    put(H_HEADER_SIZE, &count16(HEADER_LEN));
    put(H_TOTAL_SIZE, &u32::try_from(total).unwrap().to_be_bytes());
    put(H_CONFIG_ID, &t.config_id.to_be_bytes());
    put(H_BSP_ID, &t.bsp_id.to_be_bytes());
    put(
        H_LATE_REACTION,
        &[t.late_reaction, t.late_m, t.accident_limit],
    );
    put(H_SPEED, &t.speed_mbps.to_be_bytes());
    put(H_MAC_CONST, &t.mac_const);
    put(H_USER_ID, &t.user_id.to_be_bytes());
    put(H_TTL, &[t.ttl]);
    put(H_TOS, &[t.tos]);
    put(H_VL_COUNT, &count16(t.vls.len()));
    put(H_PORT_COUNT, &count16(t.ports.len()));
    put(
        H_SCHED_COUNT,
        &u32::try_from(t.entries.len()).unwrap().to_be_bytes(),
    );
    put(H_VL_OFF, &u32::try_from(vl_off).unwrap().to_be_bytes());
    put(H_PORT_OFF, &u32::try_from(port_off).unwrap().to_be_bytes());
    for (i, v) in t.vls.iter().enumerate() {
        let at = vl_off + VL_LEN * i;
        put(at, &v.vl_id.to_be_bytes());
        put(at + 2, &v.lmax.to_be_bytes());
        put(at + 4, &v.skew_max_ms.to_be_bytes());
        put(at + 6, &[v.dir, v.bag_ms, v.networks, v.sub_vl_count]);
        put(at + 10, &[v.src_partition, v.rx_slots]);
        put(at + 12, &[v.integrity, v.redundancy]);
    }
    for (i, p) in t.ports.iter().enumerate() {
        let at = port_off + PORT_LEN * i;
        for (off, v) in [
            p.max_msg,
            p.depth,
            p.vl,
            p.src_udp,
            p.dst_udp,
            p.dst_user_id,
        ]
        .into_iter()
        .enumerate()
        {
            put(at + 2 * off, &v.to_be_bytes());
        }
        put(at + 12, &[p.mode, p.dir, p.rx_network]);
        put(
            at + 15,
            &[p.partition, p.sub_vl, p.dst_kind, p.dst_partition],
        );
        put(at + 24, &p.name);
    }
    let entries = port_off + PORT_LEN * t.ports.len();
    for (i, e) in t.entries.iter().enumerate() {
        let at = entries + ENTRY_LEN * i;
        put(at, &e.time_us.to_be_bytes());
        put(at + 4, &e.vl.to_be_bytes());
        put(at + 6, &[e.action]);
    }
    renew_crc(&mut b);
    b
}

/// Writes the CRC-32 of the table bytes `b` (offset 12) again, over bytes 16 to
/// `min(total_size, length) - 1` (HLR-CFG-009), so an edit of them raises only its own diagnostic.
/// The offsets are written out, not the decoder's constants.
pub(crate) fn renew_crc(b: &mut [u8]) {
    let total = u32::from_be_bytes(b[8..12].try_into().unwrap()) as usize;
    let crc = crc32(&b[16..total.clamp(16, b.len())]);
    b[12..16].copy_from_slice(&crc.to_be_bytes());
}

/// The text `report` writes, which must hold no carriage return: `str::lines`, by which the tests
/// read it, would drop one before a line feed.
pub(crate) fn text(report: &Report) -> String {
    let mut out = Vec::new();
    report.write(&mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains('\r'), "{text:?}");
    text
}

/// The failure lines and the verdict of `results`, without the value lines.
pub(super) fn lines(mut results: Results) -> Vec<String> {
    results.values.clear();
    let text = text(&Report::checked(Identification::default(), results));
    // The first line is the `tool` line.
    text.lines().skip(1).map(str::to_owned).collect()
}

/// Table `t` as [`table::decode`] reads [`encode`]'s bytes of it, which must be a table a run can
/// have: no diagnostic of its form or of the rules between its records.
pub(super) fn decoded(t: &Table) -> DecodedTable {
    let d = table::decode(&encode(t)).unwrap();
    assert_eq!(d.diagnostics, [], "{t:?}");
    assert_eq!(rules(&d.table), [], "{t:?}");
    d
}

/// The source MAC of the End System of `user_id` on network A.
pub(super) fn src_mac(user_id: u16) -> [u8; 6] {
    let [high, low] = user_id.to_be_bytes();
    [0x02, 0, 0, high, low, NET_A_BYTE]
}

/// The IPv4 destination of port `p` of `t`: 224.224.(`vl_id`) or
/// 10.(`dst_user_id`).(`dst_partition`).
pub(super) fn dst_ip(t: &Table, p: &PortDef) -> [u8; 4] {
    if p.dst_kind == DST_UNICAST {
        let [high, low] = p.dst_user_id.to_be_bytes();
        [10, high, low, p.dst_partition]
    } else {
        let [high, low] = t.vls[usize::from(p.vl)].vl_id.to_be_bytes();
        [224, 224, high, low]
    }
}

/// The IPv4 header checksum over the 20 bytes `h` (RFC 791, 3.1): the ones' complement of the
/// ones' complement sum of its words, its own field read as it stands.
pub(crate) fn checksum(h: &[u8]) -> u16 {
    let mut sum: u32 = h
        .chunks(2)
        .map(|w| u32::from(u16::from_be_bytes([w[0], w[1]])))
        .sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !u16::try_from(sum).unwrap()
}

/// The frame of port `port` of `t` carrying `ip_data` (the IPv4 payload of this frame), with
/// identification `id`, flags and fragment offset `flags_off` and SN `sn`: MAC header, IPv4
/// header and its checksum, the data, zero padding to a MAC payload of 46 bytes, the SN last.
pub(crate) fn frame(
    t: &Table,
    port: usize,
    ip_data: &[u8],
    id: u16,
    flags_off: u16,
    sn: u8,
) -> Vec<u8> {
    let p = &t.ports[port];
    let [vh, vlo] = t.vls[usize::from(p.vl)].vl_id.to_be_bytes();
    let [uh, ul] = t.user_id.to_be_bytes();
    let mut out = Vec::new();
    out.extend_from_slice(&t.mac_const);
    out.extend_from_slice(&[vh, vlo]);
    out.extend_from_slice(&src_mac(t.user_id));
    out.extend_from_slice(&[0x08, 0x00]);
    let total = u16::try_from(20 + ip_data.len()).unwrap();
    let mut h = [0_u8; 20];
    h[0] = 0x45;
    h[1] = t.tos;
    h[2..4].copy_from_slice(&total.to_be_bytes());
    h[4..6].copy_from_slice(&id.to_be_bytes());
    h[6..8].copy_from_slice(&flags_off.to_be_bytes());
    h[8] = t.ttl;
    h[9] = 17;
    h[12..16].copy_from_slice(&[10, uh, ul, p.partition]);
    h[16..20].copy_from_slice(&dst_ip(t, p));
    let c = checksum(&h);
    h[10..12].copy_from_slice(&c.to_be_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(ip_data);
    out.resize(out.len().max(14 + 46 - 1), 0);
    out.push(sn);
    out
}

/// The payload the test program sends in a message of `len` bytes with counter `c`: `c` most
/// significant byte first, then byte k (from 4 on) `(c + k) mod 256`.
pub(super) fn payload(c: u32, len: usize) -> Vec<u8> {
    let head = c.to_be_bytes();
    (0..len)
        .map(|k| head.get(k).copied().unwrap_or_else(|| counter_byte(c, k)))
        .collect()
}

/// Byte `k` of the counter pattern of counter `c`: `(c + k) mod 256`.
pub(super) fn counter_byte(c: u32, k: usize) -> u8 {
    let [.., low] = c.to_be_bytes();
    low.wrapping_add(u8::try_from(k % 256).unwrap())
}

/// The UDP datagram of a message of port `port` of `t` with counter `c`: the port's UDP ports,
/// length 8 + `max_msg`, checksum 0, the payload of `max_msg` bytes.
pub(crate) fn datagram(t: &Table, port: usize, c: u32) -> Vec<u8> {
    let p = &t.ports[port];
    let mut d = Vec::new();
    for v in [p.src_udp, p.dst_udp, 8 + p.max_msg, 0] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend(payload(c, usize::from(p.max_msg)));
    d
}

/// The UDP datagram `d` of port `port` of `t` with its checksum right by RFC 768: over the
/// addresses, the protocol, the UDP length, its bytes and a zero byte when they are odd.
pub(super) fn with_udp_checksum(t: &Table, port: usize, mut d: Vec<u8>) -> Vec<u8> {
    let p = &t.ports[port];
    let [uh, ul] = t.user_id.to_be_bytes();
    let mut summed = vec![10, uh, ul, p.partition];
    summed.extend_from_slice(&dst_ip(t, p));
    summed.extend_from_slice(&[0, 17, d[4], d[5]]);
    d[6..8].fill(0);
    summed.extend_from_slice(&d);
    summed.resize(summed.len().next_multiple_of(2), 0);
    let sum = checksum(&summed);
    d[6..8].copy_from_slice(&if sum == 0 { 0xFFFF } else { sum }.to_be_bytes());
    d
}

/// The flags and offset field of a fragment whose data begin at byte `from` of the datagram, a
/// multiple of 8, `more` fragments to follow or not.
pub(crate) fn flags(from: usize, more: bool) -> u16 {
    u16::try_from(from / 8).unwrap() | if more { MF } else { 0 }
}

/// The IPv4 data and the flags and offset field of each frame of datagram `d` on a VL of `lmax`:
/// one frame when 47 + its payload fits in `lmax`, else fragments of F bytes (the largest multiple
/// of 8 not above lmax - 39), more fragments set on all but the last.
pub(super) fn fragments(d: &[u8], lmax: u16) -> Vec<(Vec<u8>, u16)> {
    let lmax = usize::from(lmax);
    if 39 + d.len() <= lmax {
        return vec![(d.to_vec(), 0)];
    }
    let f = (lmax - 39) / 8 * 8;
    let n = d.len().div_ceil(f);
    d.chunks(f)
        .enumerate()
        .map(|(i, part)| (part.to_vec(), flags(i * f, i + 1 < n)))
        .collect()
}

/// One frame the End System sent, as the kit planned it.
#[derive(Debug, Clone)]
pub(crate) struct Sent {
    /// The frame's bytes, without FCS.
    pub data: Vec<u8>,
    /// Its stamp, ns (a whole us).
    pub stamp_ns: i64,
    /// Its VL record.
    pub vl: usize,
    /// The port of its message.
    pub port: usize,
    /// The counter of its message.
    pub counter: u32,
    /// The identification of its message.
    pub id: u16,
    /// Its index among the frames of its message.
    pub frag: usize,
    /// The number of frames of its message.
    pub frags: usize,
    /// Its SN.
    pub sn: u8,
}

/// What the End System has left to send on one VL.
#[derive(Default)]
struct VlState {
    /// Frames of the message being sent, from the next one: data and flags.
    queue: Vec<(Vec<u8>, u16)>,
    /// Its port, counter, identification and number of frames.
    message: (usize, u32, u16, usize),
    /// Messages begun on this VL.
    messages: usize,
    /// SN of the next frame.
    sn: u8,
}

/// The frames [`run_on`] gives on network A.
pub(crate) fn run(t: &Table, periods: u32) -> Vec<Sent> {
    run_on(t, Net::A, periods)
}

/// The frames of `periods` periods of `t`'s schedule from [`T0_NS`]: at each transmit entry of a
/// VL of network `net` the next frame of that VL, a message taken whole before the next. The
/// messages of a VL go to its transmit ports in turn; each port counts its messages from 0; the
/// identification counts every message from 0 (LLR-TX-045), both wrapping; the SN of a VL runs 0,
/// 1, ..., 255, 1, ...
pub(crate) fn run_on(t: &Table, net: Net, periods: u32) -> Vec<Sent> {
    let (network, net_byte) = match net {
        Net::A => (NETWORK_A, NET_A_BYTE),
        Net::B => (NETWORK_B, NET_B_BYTE),
    };
    let mut vls: Vec<VlState> = t.vls.iter().map(|_| VlState::default()).collect();
    let mut counters = vec![0_u32; t.ports.len()];
    let mut id = 0_u16;
    let mut out = Vec::new();
    for period in 0..i64::from(periods) {
        for e in &t.entries {
            let vl = usize::from(e.vl);
            if !e.is_tx() || t.vls[vl].networks & network == 0 {
                continue;
            }
            let s = &mut vls[vl];
            if s.queue.is_empty() {
                let ports: Vec<usize> = (0..t.ports.len())
                    .filter(|&p| usize::from(t.ports[p].vl) == vl && t.ports[p].dir == DIR_TX)
                    .collect();
                let port = ports[s.messages % ports.len()];
                s.messages += 1;
                let counter = counters[port];
                counters[port] = counter.wrapping_add(1);
                s.queue = fragments(&datagram(t, port, counter), t.vls[vl].lmax);
                s.queue.reverse();
                s.message = (port, counter, id, s.queue.len());
                id = id.wrapping_add(1);
            }
            let (data, flags_off) = s.queue.pop().unwrap();
            let (port, counter, id, frags) = s.message;
            let mut data = frame(t, port, &data, id, flags_off, s.sn);
            data[11] = net_byte;
            out.push(Sent {
                data,
                stamp_ns: T0_NS + period * PERIOD_NS + i64::from(e.time_us) * 1000,
                vl,
                port,
                counter,
                id,
                frag: frags - s.queue.len() - 1,
                frags,
                sn: s.sn,
            });
            s.sn = if s.sn == 255 { 1 } else { s.sn + 1 };
        }
    }
    out
}

/// One record of a capture the kit writes.
#[derive(Debug, Clone)]
pub(crate) struct Rec {
    /// Its stamp, ns (truncated to whole us in a file of us stamps).
    pub stamp_ns: i64,
    /// Its frame, whole.
    pub data: Vec<u8>,
}

/// A record of `data` at `stamp_ns`.
pub(super) fn rec(stamp_ns: i64, data: &[u8]) -> Rec {
    Rec {
        stamp_ns,
        data: data.to_vec(),
    }
}

/// The records of `frames`, 1 ms apart.
pub(super) fn every_ms(frames: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Vec<Rec> {
    let stamps = (T0_NS..).step_by(1_000_000);
    let record = |(stamp_ns, frame): (i64, _)| rec(stamp_ns, AsRef::as_ref(&frame));
    stamps.zip(frames).map(record).collect()
}

/// The records of the frames `sent`, in their order.
pub(crate) fn recs(sent: &[Sent]) -> Vec<Rec> {
    sent.iter().map(|s| rec(s.stamp_ns, &s.data)).collect()
}

/// `if_tsresol` (draft-ietf-opsawg-pcapng-06, 4.2).
const IF_TSRESOL: u16 = 9;

/// A capture of `recs` in ns stamps with losses on some of them, each given by the index of its
/// record and their number, and no other loss.
pub(crate) fn marked_file(recs: &[Rec], marks: &[(usize, u32)]) -> Vec<u8> {
    marked_capture(recs, marks).bytes()
}

/// The capture [`marked_file`] writes.
pub(crate) fn marked_capture(recs: &[Rec], marks: &[(usize, u32)]) -> AgentCapture {
    let mut capture = agent_capture(recs, true);
    for &(record, losses) in marks {
        capture.packets[record].mark(losses);
    }
    capture.set_totals(marks.iter().map(|m| m.1).sum(), 0);
    capture
}

/// Makes the set-up line of `capture` that of a clock whose stamps are off by at most `acc_ns` and
/// whose rate by at most `t_ppb`.
pub(crate) fn set_clock(capture: &mut AgentCapture, acc_ns: i64, t_ppb: i64) {
    let line = SETUP
        .replace("stamp_acc_ns=2000", &format!("stamp_acc_ns={acc_ns}"))
        .replace("timebase_ppb=5000", &format!("timebase_ppb={t_ppb}"));
    set_comment(&mut capture.interface.options, &line);
}

/// The least step of two stamps that J, `acc_ns` and `t_ppb` allow for `apart_ns` of the table, by
/// the text of TOR-TXCAP-091 and 109: the least s with (s + J + 2 x acc) x (10^9 + 10^5) not below
/// `apart_ns` x (10^9 - t).
pub(crate) fn least_step_ns(apart_ns: i64, j_ns: i64, (acc_ns, t_ppb): (i64, i64)) -> i64 {
    let shortest = i128::from(apart_ns) * i128::from(1_000_000_000 - t_ppb);
    let rounded_up = (shortest + 1_000_099_999) / 1_000_100_000;
    i64::try_from(rounded_up).unwrap() - j_ns - 2 * acc_ns
}

/// The place of the record of index `record` of [`marked_file`] of `recs`.
pub(super) fn place(recs: &[Rec], record: usize) -> Place {
    Place::Frame {
        record: u64::try_from(record + 1).unwrap(),
        stamp: Stamp {
            ns: recs[record].stamp_ns,
            resolution: Resolution::Nanos,
        },
    }
}

/// A little-endian capture of the capture agent of `recs`, its stamps in ns (`nanos`) or us, of an
/// accuracy of 2000 ns.
pub(super) fn capture_file(recs: &[Rec], nanos: bool) -> Vec<u8> {
    agent_capture(recs, nanos).bytes()
}

/// The capture [`capture_file`] writes.
pub(super) fn agent_capture(recs: &[Rec], nanos: bool) -> AgentCapture {
    let (digits, unit_ns) = if nanos { (9, 1) } else { (6, 1000) };
    let packets = recs
        .iter()
        .map(|r| Packet::at(u64::try_from(r.stamp_ns).unwrap() / unit_ns, &r.data))
        .collect();
    let mut capture = AgentCapture::new(Order::Little, packets);
    for o in &mut capture.interface.options {
        if o.code == IF_TSRESOL {
            *o = Opt::bytes(IF_TSRESOL, [digits]);
        }
    }
    capture
}

/// The options of the kit's runs: network A.
pub(super) fn options() -> Options {
    Options { net: Net::A }
}

/// The options, the table, the capture and the limits of a run on the files `table` and `capture`,
/// which must be files a run takes.
fn read<'a>(table: &[u8], capture: &'a [u8]) -> (Options, Table, Capture<'a>, Limits) {
    let options = options();
    let table = inputs::table(table).unwrap();
    let capture = inputs::capture(capture, Role::Capture, &table).unwrap();
    let limits = inputs::limits(&table, options.net, &capture.setup).unwrap();
    (options, table, capture, limits)
}

/// What `body` makes of the inputs of table `t` and the capture `file` without a placement: that of
/// a capture without an ES frame, whatever the capture holds. So a capture of a few frames, which a
/// run refuses, serves the checks that do not read the placement.
pub(super) fn with_inputs<T>(t: &Table, file: &[u8], body: impl FnOnce(&Inputs<'_>) -> T) -> T {
    with_placement(t, file, |_, _, _| Placement::NoFrame, body)
}

/// The capture [`marked_file`] gives of `recs` with a loss at each of `pauses`, each given by the
/// index of the record after it and the TX entries that go by in it, and these sizes.
pub(super) fn paused_file(recs: &[Rec], pauses: &[(usize, u64)]) -> (Vec<u8>, Vec<u64>) {
    let marks: Vec<(usize, u32)> = pauses.iter().map(|&(after, _)| (after, 1)).collect();
    let sizes = pauses.iter().map(|&(_, size)| size).collect();
    (marked_file(recs, &marks), sizes)
}

/// What `body` makes of the inputs of table `t` and the records `recs`, with `pauses` as
/// [`paused_file`] takes them and the first ES frame on the first TX entry ([`with_given`]).
pub(super) fn with_pauses<T>(
    t: &Table,
    recs: &[Rec],
    pauses: &[(usize, u64)],
    body: impl FnOnce(&Inputs<'_>) -> T,
) -> T {
    let (file, sizes) = paused_file(recs, pauses);
    with_given(t, &file, (0, &sizes), body)
}

/// What `body` makes of the inputs of table `t` and the capture `file` with the placement given:
/// the first ES frame on the TX entry at position `opening` and `sizes`, the TX entries that go by
/// in each pause. So a capture of a few frames, which a run refuses, serves every check.
pub(super) fn with_given<T>(
    t: &Table,
    file: &[u8],
    (opening, sizes): (usize, &[u64]),
    body: impl FnOnce(&Inputs<'_>) -> T,
) -> T {
    let given = |t: &Table, c: &Capture<'_>, b: &Board<'_>| {
        pauses::as_given(t, options().net, c, b, opening, sizes)
    };
    with_placement(t, file, given, body)
}

/// What `body` makes of the inputs of table `t` and the capture `file` with the placement `given`
/// makes of the table, the capture and its ES frames.
fn with_placement<T>(
    t: &Table,
    file: &[u8],
    given: impl FnOnce(&Table, &Capture<'_>, &Board<'_>) -> Placement,
    body: impl FnOnce(&Inputs<'_>) -> T,
) -> T {
    let table = encode(t);
    let (options, table, capture, limits) = read(&table, file);
    let board = board::select(&table, &capture, options.net);
    let placement = given(&table, &capture, &board);
    body(&Inputs::new(
        options, table, capture, limits, board, placement,
    ))
}

/// The inputs of a run on the files `table` and `capture`, or the input error of its placement.
fn placed_files<'a>(table: &[u8], capture: &'a [u8]) -> Result<Inputs<'a>, PlacementError> {
    let (options, table, capture, limits) = read(table, capture);
    let board = board::select(&table, &capture, options.net);
    let mut refusal = Refusal {
        reasons: Reasons::default(),
        certain: None,
    };
    let placement = pauses::of_run(&table, options.net, &capture, &limits, &board, &mut refusal)?;
    Ok(Inputs::new(
        options, table, capture, limits, board, placement,
    ))
}

/// The inputs of a run on table `t` and the capture `file`, or the input error of its placement.
pub(super) fn inputs_of<'a>(t: &Table, file: &'a [u8]) -> Result<Inputs<'a>, PlacementError> {
    placed_files(&encode(t), file)
}

/// What `body` makes of the inputs of a run on the files `table` and `capture`, which the run must
/// take.
fn with_files<T>(table: &[u8], capture: &[u8], body: impl FnOnce(&Inputs<'_>) -> T) -> T {
    body(&placed_files(table, capture).unwrap())
}

/// What `body` makes of the inputs of a run on table `t` and the capture `file`, which the run must
/// take: each segment long enough to be judged, or two frames closer than the BAG allows.
pub(super) fn with_placed<T>(t: &Table, file: &[u8], body: impl FnOnce(&Inputs<'_>) -> T) -> T {
    with_files(&encode(t), file, body)
}

/// The `tx_100` configuration table.
const TX100_TABLE: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// The `tx_100` capture, a classic pcap file.
const TX100_PCAP: &[u8] = include_bytes!("../../../../tests/data/tx_100.pcap");

/// What `body` makes of the inputs of a run on the `tx_100` table and a capture of the capture
/// agent of the `tx_100` records.
pub(super) fn with_tx100<T>(body: impl FnOnce(&Inputs<'_>) -> T) -> T {
    let capture = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    with_files(TX100_TABLE, &capture.bytes(), body)
}

#[cfg(test)]
mod tests {
    use scope_decode::frame::{self, ETHERTYPE_IPV4, IPPROTO_UDP};

    use super::*;
    use crate::pcapng;

    #[test]
    fn the_sample_table_decodes_as_built() {
        let t = sample();
        assert_eq!((t.header_size, t.vl_off, t.port_off), (64, 64, 144));
        assert_eq!(t.total_size, 64 + 5 * 16 + 5 * 56 + 5 * 8);
        assert_eq!((t.vls.len(), t.ports.len(), t.entries.len()), (5, 5, 5));
        assert_eq!(t.ports[1].dst_user_id, 0x0304);
        assert_eq!(t.entries[4].time_us, 67_000);
    }

    #[test]
    fn a_small_run_decodes_with_the_fields_the_builder_says() {
        let t = sample();
        let sent = run(&t, 3);
        // Per period VL 17 and 18 one frame each, VL 19 two fragments, VL 21 none (network B).
        assert_eq!(sent.len(), 12);
        for (nanos, resolution) in [(false, Resolution::Micros), (true, Resolution::Nanos)] {
            let bytes = capture_file(&recs(&sent), nanos);
            let c = pcapng::decode(&bytes).unwrap();
            assert_eq!(c.resolution, resolution);
            assert_eq!(c.records.len(), sent.len());
            for (r, s) in c.records.iter().zip(&sent) {
                assert_eq!((r.stamp_ns, r.data), (s.stamp_ns, s.data.as_slice()));
                frame_as_sent(&t, s);
            }
        }
        let sns: Vec<u8> = sent.iter().filter(|s| s.vl == 2).map(|s| s.sn).collect();
        assert_eq!(sns, [0, 1, 2, 3, 4, 5]);
        let ids: Vec<u16> = sent.iter().map(|s| s.id).collect();
        assert_eq!(ids, [0, 1, 2, 2, 3, 4, 5, 5, 6, 7, 8, 8]);
        assert_eq!(sent[2].stamp_ns, T0_NS + 3_000_000);
        assert_eq!(sent[7].stamp_ns, T0_NS + PERIOD_NS + 67_000_000);
    }

    /// Asserts the fields of frame `s` of a run of `t`.
    fn frame_as_sent(t: &Table, s: &Sent) {
        let d = frame::decode(&s.data);
        let p = &t.ports[s.port];
        let vl = &t.vls[s.vl];
        let eth = d.eth.unwrap();
        assert_eq!(eth.dst[..4], t.mac_const);
        assert_eq!(u16::from_be_bytes([eth.dst[4], eth.dst[5]]), vl.vl_id);
        assert_eq!(eth.src, [2, 0, 0, 1, 2, 0x20]);
        assert_eq!(eth.ethertype, ETHERTYPE_IPV4);
        let ip = d.ipv4.unwrap();
        assert_eq!((ip.version, ip.ihl, ip.tos, ip.ttl), (4, 5, t.tos, t.ttl));
        assert_eq!(
            (ip.protocol, ip.id, ip.df, ip.reserved_flag),
            (IPPROTO_UDP, s.id, false, false)
        );
        assert_eq!(frame::ipv4_checksum(&s.data[14..34]), 0);
        assert_eq!(ip.src, [10, 1, 2, p.partition]);
        assert_eq!(ip.dst, dst_ip(t, p));
        assert_eq!(ip.mf, s.frag + 1 < s.frags);
        let total = usize::from(ip.total_len);
        assert_eq!(s.data.len(), 14 + 46.max(total + 1));
        assert!(s.data[14 + total..s.data.len() - 1].iter().all(|&b| b == 0));
        assert_eq!(d.sn, Some(s.sn));
        let dgram = datagram(t, s.port, s.counter);
        let f = (usize::from(vl.lmax) - 39) / 8 * 8;
        let from = if s.frags == 1 { 0 } else { s.frag * f };
        assert_eq!(usize::from(ip.frag_units) * 8, from);
        assert_eq!(&s.data[34..14 + total], &dgram[from..from + total - 20]);
        if s.frag == 0 {
            let udp = d.udp.unwrap();
            assert_eq!((udp.src_port, udp.dst_port), (p.src_udp, p.dst_udp));
            assert_eq!((udp.length, udp.checksum), (8 + p.max_msg, 0));
        }
        let pay = &dgram[8..];
        assert_eq!(pay[..4], s.counter.to_be_bytes());
        assert!((4..pay.len()).all(|k| pay[k] == counter_byte(s.counter, k)));
    }

    #[test]
    fn the_payload_is_the_counter_then_its_pattern() {
        // Written out: the counter most significant byte first, then (c + k) mod 256.
        assert_eq!(payload(0x0102_0304, 7), [1, 2, 3, 4, 8, 9, 10]);
        let p = payload(1, 300);
        assert_eq!((p[4], p[254], p[255], p[256]), (5, 255, 0, 1));
    }

    #[test]
    fn the_two_fragments_hold_f_bytes_then_the_rest() {
        let t = sample();
        let parts = fragments(&datagram(&t, 2, 1), t.vls[2].lmax);
        // F = (200 - 39) rounded down to 8: 160; the datagram is 208 bytes.
        let lens: Vec<(usize, u16)> = parts.iter().map(|(d, f)| (d.len(), *f)).collect();
        assert_eq!(lens, [(160, 0x2000), (48, 20)]);
        assert_eq!(fragments(&datagram(&t, 0, 1), t.vls[0].lmax).len(), 1);
    }
}
