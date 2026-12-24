// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The fault kinds of a scenario, one function each; those that move frames in time are in
//! `moves`.

use scope_core::frame::Net;
use scope_decode::frame::{
    DST_VL_ID, ETH_HDR, IP_CHECKSUM, IP_DST, IP_FLAGS_FRAG, IP_FRAG_UNITS, IP_HDR, IP_ID, IP_MF,
    IP_PROTOCOL, IP_TOTAL_LEN, UDP_DST, UDP_HDR, UDP_LENGTH, ipv4_checksum_field,
};
use serde::Deserialize;

use super::file::{de_ipv4, de_net, de_networks, one};
use super::{Change, Planned, ScenarioError, Work, field16, moves, on_net, wire_ns};
use crate::synth::{VlFrames, next_sn};

/// Networks a fault applies to: `"A"`, `"B"` or `"both"` in a scenario file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Nets {
    /// Network A only.
    A,
    /// Network B only.
    B,
    /// A and B.
    #[serde(rename = "both")]
    Both,
}

impl Nets {
    /// The networks, A first.
    pub(super) fn list(self) -> &'static [Net] {
        match self {
            Self::A => &[Net::A],
            Self::B => &[Net::B],
            Self::Both => &[Net::A, Net::B],
        }
    }
}

/// One fault. `nth` counts the VL's frames on the network from 0 in the base schedule.
///
/// In a scenario file a fault is an inline table naming its `kind` in `snake_case`
/// (`{ kind = "drop", net = "B", vl = 17, nth = 20 }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fault {
    /// Removes frames `nth..nth + count`.
    Drop {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// First frame removed.
        nth: u32,
        /// Frames removed, at least 1 (1 when the file leaves it out).
        #[serde(default = "one")]
        count: u32,
    },
    /// Moves one frame's planned time by `ns`.
    Shift {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Move, ns (negative: earlier).
        ns: i64,
    },
    /// Moves the planned time of frame `nth` and of every later frame of the VL on that network
    /// by `ns`; the first of them stays after the VL's frame before it.
    ShiftFrom {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// First frame moved.
        nth: u32,
        /// Move, ns (negative: earlier).
        ns: i64,
    },
    /// The End System restarts: every frame planned at or after `at_ns` on both networks is
    /// removed, and `gap_ns` after `at_ns` the base schedule begins again, all its periods, SNs
    /// and IPv4 identifications from 0. The frames sent again have no `nth`.
    Restart {
        /// Time of the restart, ns from T0, within the run.
        at_ns: i64,
        /// Time without frames before the schedule begins again, ns, not below 0.
        gap_ns: i64,
    },
    /// Adds a frame `ns` (above 0) after the start of frame `after_nth`, which must end a
    /// message, and before the VL's next frame on that network: the first frame of the VL's next
    /// message, with the next SN (on a VL whose messages are fragmented, its first fragment
    /// only); the VL's later frames on that network are renumbered.
    Extra {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame the new one follows.
        after_nth: u32,
        /// Its start after that frame's, ns, above 0.
        ns: i64,
    },
    /// Adds `count` frames back to back after frame `after_nth`, which must end a message: the
    /// frames the VL would send next, from a new message, SN continuing (a `count` that is not a
    /// whole number of messages leaves the last message without its last fragments); the VL's
    /// later frames on that network are renumbered.
    Burst {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame the burst follows.
        after_nth: u32,
        /// Frames added, at least 1.
        count: u32,
    },
    /// Writes VL ID `to` into the destination MAC.
    DstVl {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// VL ID written.
        to: u16,
    },
    /// Sets byte `byte` (0 to 5) of the source MAC to `value`.
    SrcMac {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Byte of the source MAC, 0 to 5.
        byte: u8,
        /// Its value.
        value: u8,
    },
    /// Sets one frame's SN; the frames after it keep theirs.
    Sn {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// SN.
        value: u8,
    },
    /// From frame `nth` on, the SN starts at `value` and counts on (255 wraps to 1).
    SnFrom {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// First frame renumbered.
        nth: u32,
        /// Its SN.
        value: u8,
    },
    /// Swaps the SN of frames `nth` and `nth + 1`.
    SnSwap {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// First of the two frames.
        nth: u32,
    },
    /// Pads or cuts the frame to `len` bytes without FCS, the SN kept last; the IPv4 total
    /// length (and the UDP length of a message in one frame) grow by the bytes added and are cut
    /// only where the frame cuts into the datagram.
    Length {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Length without FCS.
        len: u16,
    },
    /// Breaks the IPv4 header checksum.
    IpChecksum {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
    },
    /// Sets the IPv4 total length off by `delta`; the header checksum is set again (one an
    /// earlier `ip_checksum` broke stays broken).
    IpLen {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Change of the total length.
        delta: i32,
    },
    /// Sets the IPv4 destination address; the header checksum is set again (one an earlier
    /// `ip_checksum` broke stays broken).
    IpDst {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Address (`"224.224.0.99"` in a file).
        #[serde(deserialize_with = "de_ipv4")]
        value: [u8; 4],
    },
    /// Sets the UDP destination port of a first fragment.
    UdpDst {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Port.
        value: u16,
    },
    /// Sets the IPv4 protocol number; the header checksum is set again (one an earlier
    /// `ip_checksum` broke stays broken).
    IpProto {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
        /// Protocol number.
        value: u8,
    },
    /// Sends the frame with a wrong FCS.
    FcsBad {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame.
        nth: u32,
    },
    /// Also sends frame `nth` of the VL's other network on network `to`, at the same planned
    /// time, its source MAC naming `to`.
    WrongNet {
        /// VL.
        vl: u16,
        /// Frame on the network other than `to`.
        nth: u32,
        /// Network it is also sent on (`"A"` or `"B"` in a file).
        #[serde(deserialize_with = "de_net")]
        to: Net,
    },
    /// Sets the VL's networks in the table (`NETWORK_A`, `NETWORK_B` bits) before the base
    /// schedule is built.
    VlNetworks {
        /// VL.
        vl: u16,
        /// Network bits (`"A"`, `"B"` or `"AB"` in a file).
        #[serde(deserialize_with = "de_networks")]
        networks: u8,
    },
}

impl Fault {
    /// The VL the fault names; `None` for a `restart`, which is of the whole End System.
    #[must_use]
    pub fn vl(&self) -> Option<u16> {
        match *self {
            Self::Restart { .. } => None,
            Self::Drop { vl, .. }
            | Self::Shift { vl, .. }
            | Self::ShiftFrom { vl, .. }
            | Self::Extra { vl, .. }
            | Self::Burst { vl, .. }
            | Self::DstVl { vl, .. }
            | Self::SrcMac { vl, .. }
            | Self::Sn { vl, .. }
            | Self::SnFrom { vl, .. }
            | Self::SnSwap { vl, .. }
            | Self::Length { vl, .. }
            | Self::IpChecksum { vl, .. }
            | Self::IpLen { vl, .. }
            | Self::IpDst { vl, .. }
            | Self::UdpDst { vl, .. }
            | Self::IpProto { vl, .. }
            | Self::FcsBad { vl, .. }
            | Self::WrongNet { vl, .. }
            | Self::VlNetworks { vl, .. } => Some(vl),
        }
    }
}

/// A frame named by a fault.
#[derive(Debug, Clone, Copy)]
pub(super) struct At {
    pub(super) net: Nets,
    pub(super) vl: u16,
    pub(super) nth: u32,
}

/// Applies `f` to the frames of `w` (a `vl_networks` fault is already in the table).
pub(super) fn apply(w: &mut Work, f: &Fault) -> Result<(), ScenarioError> {
    let at = |net, vl, nth| At { net, vl, nth };
    match *f {
        Fault::Drop {
            net,
            vl,
            nth,
            count,
        } => drop_frames(w, at(net, vl, nth), count),
        Fault::Shift { net, vl, nth, ns } => moves::shift(w, at(net, vl, nth), ns),
        Fault::ShiftFrom { net, vl, nth, ns } => moves::shift_from(w, at(net, vl, nth), ns),
        Fault::Restart { at_ns, gap_ns } => moves::restart(w, at_ns, gap_ns),
        Fault::Extra {
            net,
            vl,
            after_nth,
            ns,
        } => extra(w, at(net, vl, after_nth), ns),
        Fault::Burst {
            net,
            vl,
            after_nth,
            count,
        } => burst(w, at(net, vl, after_nth), count),
        Fault::DstVl { net, vl, nth, to } => dst_vl(w, at(net, vl, nth), to),
        Fault::SrcMac {
            net,
            vl,
            nth,
            byte,
            value,
        } => src_mac(w, at(net, vl, nth), byte, value),
        Fault::Sn {
            net,
            vl,
            nth,
            value,
        } => sn(w, at(net, vl, nth), value),
        Fault::SnFrom {
            net,
            vl,
            nth,
            value,
        } => sn_from(w, at(net, vl, nth), value),
        Fault::SnSwap { net, vl, nth } => sn_swap(w, at(net, vl, nth)),
        Fault::Length { net, vl, nth, len } => length(w, at(net, vl, nth), len),
        Fault::IpChecksum { net, vl, nth } => ip_checksum(w, at(net, vl, nth)),
        Fault::IpLen {
            net,
            vl,
            nth,
            delta,
        } => ip_len(w, at(net, vl, nth), delta),
        Fault::IpDst {
            net,
            vl,
            nth,
            value,
        } => ip_dst(w, at(net, vl, nth), value),
        Fault::UdpDst {
            net,
            vl,
            nth,
            value,
        } => udp_dst(w, at(net, vl, nth), value),
        Fault::IpProto {
            net,
            vl,
            nth,
            value,
        } => ip_proto(w, at(net, vl, nth), value),
        Fault::FcsBad { net, vl, nth } => fcs_bad(w, at(net, vl, nth)),
        Fault::WrongNet { vl, nth, to } => wrong_net(w, vl, nth, to),
        Fault::VlNetworks { .. } => Ok(()),
    }
}

/// Applies `change` to the frame `at` on each of its networks and records it as changed.
fn edit(
    w: &mut Work,
    at: At,
    mut change: impl FnMut(&mut Planned) -> Result<(), ScenarioError>,
) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        change(&mut w.frames[i])?;
        w.touch(i, Change::Changed);
    }
    Ok(())
}

/// Runs `f` on frame `b` to edit its IPv4 header and sets the header checksum again, keeping the
/// bits an earlier fault (`ip_checksum`) flipped in it, so a broken checksum stays broken.
fn edit_ip(b: &mut [u8], f: impl FnOnce(&mut [u8])) {
    let error = field16(b, IP_CHECKSUM) ^ valid_checksum(b);
    f(b);
    let sum = valid_checksum(b) ^ error;
    b[IP_CHECKSUM].copy_from_slice(&sum.to_be_bytes());
}

/// The checksum field that makes the IPv4 header (no options) of frame `b` valid.
fn valid_checksum(b: &[u8]) -> u16 {
    ipv4_checksum_field(&b[ETH_HDR..ETH_HDR + IP_HDR])
}

/// The IPv4 fragment offset of frame `b`, in 8-byte units, and its more-fragments flag.
///
/// # Panics
/// When `b` holds no IPv4 header: the frames the generator builds hold it.
fn fragment(b: &[u8]) -> (u16, bool) {
    let flags_frag = field16(b, IP_FLAGS_FRAG);
    (flags_frag & IP_FRAG_UNITS, flags_frag & IP_MF != 0)
}

/// `drop`: removes frames `nth..nth + count`.
fn drop_frames(w: &mut Work, at: At, count: u32) -> Result<(), ScenarioError> {
    if count == 0 {
        return Err(w.field("count"));
    }
    for &net in at.net.list() {
        let mut gone = Vec::new();
        for k in 0..count {
            // no frame is the `u32::MAX`-th, so a range past it ends in `NoFrame`
            let i = w.find(net, at.vl, at.nth.saturating_add(k))?;
            w.touch(i, Change::Removed);
            gone.push(i);
        }
        gone.sort_unstable_by(|a, b| b.cmp(a));
        for i in gone {
            w.frames.remove(i);
        }
    }
    Ok(())
}

/// Where added frames start.
#[derive(Debug, Clone, Copy)]
enum Place {
    /// This many ns after the frame they follow.
    After(i64),
    /// Each right after the one before it ends on the wire.
    BackToBack,
}

/// `extra`: one frame `ns` (above 0) after frame `at`, before the VL's next frame.
fn extra(w: &mut Work, at: At, ns: i64) -> Result<(), ScenarioError> {
    if ns <= 0 {
        return Err(w.field("ns"));
    }
    insert(w, at, 1, Place::After(ns))
}

/// `burst`: `count` frames back to back after frame `at`.
fn burst(w: &mut Work, at: At, count: u32) -> Result<(), ScenarioError> {
    if count == 0 {
        return Err(w.field("count"));
    }
    insert(w, at, count, Place::BackToBack)
}

/// Adds `count` frames after frame `at` (`nth` is the fault's `after_nth`, a frame that ends a
/// message) on each of its networks: the frames the VL sends from its next message on (IPv4
/// identification one past the frame's, fragmented as the VL's messages), SN continuing. The
/// VL's later frames on that network are renumbered: SN and IPv4 identification move on by the
/// frames added and the messages they begin. A frame placed `After` at or past the VL's next
/// frame, or past the last time an `i64` holds, is a `Field` error on `ns`; one placed
/// `BackToBack` past that time, on `count`.
fn insert(w: &mut Work, at: At, count: u32, place: Place) -> Result<(), ScenarioError> {
    let speed = w.parsed.speed_mbps;
    let vl_index = w
        .parsed
        .vls
        .iter()
        .position(|v| v.vl_id == at.vl)
        .expect("the VL, checked in Scenario::frames");
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        if fragment(&w.frames[i].bytes).1 {
            return Err(w.field("after_nth"));
        }
        let order = w.vl_order(net, at.vl);
        let later: Vec<usize> = order
            .iter()
            .skip_while(|&&j| j != i)
            .skip(1)
            .copied()
            .collect();
        let f = &w.frames[i];
        let (mut t, mut len) = (f.t_ns, f.bytes.len());
        let mut b = VlFrames::new(&w.parsed, vl_index, next_sn(f.sn()))
            .with_ip_id(f.ip_id().wrapping_add(1));
        let mut messages = 0u16;
        for _ in 0..count {
            messages = messages.wrapping_add(u16::from(b.starts_message()));
            let bytes = on_net(b.next_frame(), net);
            t = match place {
                Place::After(ns) => t.checked_add(ns).ok_or_else(|| w.field("ns"))?,
                Place::BackToBack => t
                    .checked_add(wire_ns(len, speed))
                    .ok_or_else(|| w.field("count"))?,
            };
            len = bytes.len();
            w.frames.push(Planned {
                net,
                t_ns: t,
                bytes,
                bad_fcs: false,
                vl: at.vl,
                nth: None,
                due_ns: None,
                run: w.frames[i].run,
            });
            w.touch(w.frames.len() - 1, Change::Added);
        }
        let past_next = later.first().is_some_and(|&j| t >= w.frames[j].t_ns);
        if matches!(place, Place::After(_)) && past_next {
            return Err(w.field("ns"));
        }
        for j in later {
            let b = &mut w.frames[j].bytes;
            let last = b.len() - 1;
            b[last] = (0..count).fold(b[last], |s, _| next_sn(s));
            edit_ip(b, |f| {
                let id = field16(f, IP_ID).wrapping_add(messages);
                f[IP_ID].copy_from_slice(&id.to_be_bytes());
            });
            w.touch(j, Change::Renumbered);
        }
    }
    Ok(())
}

/// `dst_vl`: VL ID `to` in the destination MAC.
fn dst_vl(w: &mut Work, at: At, to: u16) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        p.bytes[DST_VL_ID].copy_from_slice(&to.to_be_bytes());
        Ok(())
    })
}

/// `src_mac`: byte `byte` of the source MAC set to `value`.
fn src_mac(w: &mut Work, at: At, byte: u8, value: u8) -> Result<(), ScenarioError> {
    if byte > 5 {
        return Err(w.field("byte"));
    }
    edit(w, at, |p| {
        p.bytes[6 + usize::from(byte)] = value;
        Ok(())
    })
}

/// `sn`: one frame's SN.
fn sn(w: &mut Work, at: At, value: u8) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        let last = p.bytes.len() - 1;
        p.bytes[last] = value;
        Ok(())
    })
}

/// `sn_from`: from frame `at` on, SN `value` and counting on.
fn sn_from(w: &mut Work, at: At, value: u8) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        let order = w.vl_order(net, at.vl);
        let mut sn = value;
        for j in order.into_iter().skip_while(|&j| j != i) {
            let b = &mut w.frames[j].bytes;
            let last = b.len() - 1;
            b[last] = sn;
            sn = next_sn(sn);
            w.touch(
                j,
                if j == i {
                    Change::Changed
                } else {
                    Change::Renumbered
                },
            );
        }
    }
    Ok(())
}

/// `sn_swap`: SN of frames `nth` and `nth + 1` swapped.
fn sn_swap(w: &mut Work, at: At) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        let j = w.find(net, at.vl, at.nth + 1)?;
        let (li, lj) = (w.frames[i].bytes.len() - 1, w.frames[j].bytes.len() - 1);
        let (a, b) = (w.frames[i].bytes[li], w.frames[j].bytes[lj]);
        w.frames[i].bytes[li] = b;
        w.frames[j].bytes[lj] = a;
        w.touch(i, Change::Changed);
        w.touch(j, Change::Changed);
    }
    Ok(())
}

/// `length`: the frame padded or cut to `len` bytes, SN last. The IPv4 total length (and the
/// UDP length of a datagram in one frame) follow the datagram's own size, so only the length is
/// at fault: it grows by the bytes added and is cut only where the frame cuts into it, zero
/// padding before the SN staying padding; `len` must keep the headers whole.
fn length(w: &mut Work, at: At, len: u16) -> Result<(), ScenarioError> {
    let field = w.field("len");
    edit(w, at, |p| {
        let b = &mut p.bytes;
        let (off, more) = fragment(b);
        let udp = off == 0;
        let min = ETH_HDR + IP_HDR + if udp { UDP_HDR } else { 0 } + 1;
        if usize::from(len) < min {
            return Err(field);
        }
        let total = field16(b, IP_TOTAL_LEN);
        let grown = len.saturating_sub(u16::try_from(b.len()).unwrap_or(u16::MAX));
        let sn = b[b.len() - 1];
        b.resize(usize::from(len) - 1, 0);
        b.push(sn);
        // `len` is at least `min`, so `room` holds the headers and neither length below wraps
        let room = len - 1 - ETH_HDR as u16;
        let headers = (min - 1 - ETH_HDR) as u16;
        let ip_len = total.saturating_add(grown).clamp(headers, room);
        edit_ip(b, |f| {
            f[IP_TOTAL_LEN].copy_from_slice(&ip_len.to_be_bytes());
        });
        if udp && !more {
            let udp_len = ip_len - IP_HDR as u16;
            b[UDP_LENGTH].copy_from_slice(&udp_len.to_be_bytes());
        }
        Ok(())
    })
}

/// `ip_checksum`: the IPv4 header checksum off by one (never its other form of zero).
fn ip_checksum(w: &mut Work, at: At) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        // bit 0 of the checksum's low byte
        p.bytes[IP_CHECKSUM.end - 1] ^= 1;
        Ok(())
    })
}

/// `ip_len`: the IPv4 total length off by `delta`.
fn ip_len(w: &mut Work, at: At, delta: i32) -> Result<(), ScenarioError> {
    let field = w.field("delta");
    edit(w, at, |p| {
        let total = i32::from(field16(&p.bytes, IP_TOTAL_LEN));
        let new = total
            .checked_add(delta)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(field)?;
        edit_ip(&mut p.bytes, |f| {
            f[IP_TOTAL_LEN].copy_from_slice(&new.to_be_bytes());
        });
        Ok(())
    })
}

/// `ip_dst`: another IPv4 destination address.
fn ip_dst(w: &mut Work, at: At, value: [u8; 4]) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        edit_ip(&mut p.bytes, |f| f[IP_DST].copy_from_slice(&value));
        Ok(())
    })
}

/// `udp_dst`: another UDP destination port (the UDP checksum is 0, not used).
fn udp_dst(w: &mut Work, at: At, value: u16) -> Result<(), ScenarioError> {
    let fault = w.fault;
    edit(w, at, |p| {
        let b = &mut p.bytes;
        if fragment(b).0 != 0 || b.len() < ETH_HDR + IP_HDR + UDP_HDR + 1 {
            return Err(ScenarioError::NoUdpHeader {
                fault,
                net: p.net,
                vl: at.vl,
                nth: at.nth,
            });
        }
        b[UDP_DST].copy_from_slice(&value.to_be_bytes());
        Ok(())
    })
}

/// `ip_proto`: another IPv4 protocol number.
fn ip_proto(w: &mut Work, at: At, value: u8) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        edit_ip(&mut p.bytes, |f| f[IP_PROTOCOL.start] = value);
        Ok(())
    })
}

/// `fcs_bad`: sent with a wrong FCS.
fn fcs_bad(w: &mut Work, at: At) -> Result<(), ScenarioError> {
    edit(w, at, |p| {
        p.bad_fcs = true;
        Ok(())
    })
}

/// `wrong_net`: frame `nth` of the other network also sent on `to`.
fn wrong_net(w: &mut Work, vl: u16, nth: u32, to: Net) -> Result<(), ScenarioError> {
    let from = if to == Net::A { Net::B } else { Net::A };
    let i = w.find(from, vl, nth)?;
    let p = &w.frames[i];
    let copy = Planned {
        net: to,
        bytes: on_net(p.bytes.clone(), to),
        nth: None,
        due_ns: None,
        ..p.clone()
    };
    w.frames.push(copy);
    w.touch(w.frames.len() - 1, Change::Added);
    Ok(())
}
