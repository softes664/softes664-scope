// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The fault kinds of a scenario, one function each; those that go by the time of the frames are in
//! `moves`.

use std::collections::BTreeSet;
use std::ops::Range;

use scope_core::frame::Net;
use scope_core::table::Table;
use scope_decode::frame::{
    DST_VL_ID, ETH_HDR, IP_CHECKSUM, IP_DST, IP_FLAGS_FRAG, IP_FRAG_UNITS, IP_HDR, IP_ID, IP_MF,
    IP_PROTOCOL, IP_TOTAL_LEN, UDP_DST, UDP_HDR, UDP_LENGTH, ipv4_checksum_field,
};
use serde::Deserialize;

use super::file::{de_hex, de_ipv4, de_net, de_networks, de_some_net, one};
use super::{Cause, Change, Planned, ScenarioError, Work, field16, moves, on_net, wire_ns};
use crate::synth::{Data, Part, VlFrames, frames_needed, message_len, next_sn};

/// The longest message a port can have, bytes.
pub(super) const MOST_MESSAGE: u16 = 8192;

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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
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
    /// Sends frames `nth..nth + count` a second time, the same bytes, each `ns` after its planned
    /// time (negative: before it). The second ones have no `nth`.
    Repeat {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// First frame sent twice.
        nth: u32,
        /// Frames sent twice, at least 1 (1 when the file leaves it out).
        #[serde(default = "one")]
        count: u32,
        /// Time from the first to the second one, ns.
        ns: i64,
    },
    /// Removes every frame planned at or after `from_ns` and before `to_ns`.
    Silent {
        /// Networks.
        net: Nets,
        /// Begin, ns from T0, not below 0.
        from_ns: i64,
        /// End, ns from T0, after the begin and not after the end of the run.
        to_ns: i64,
    },
    /// The End System restarts: every frame planned at or after `at_ns` on both networks is
    /// removed, and `gap_ns` after `at_ns` the base schedule begins again, all its periods, SNs
    /// and IPv4 identifications from 0; the messages of each port are numbered on. The frames sent
    /// again have no `nth`.
    Restart {
        /// Time of the restart, ns from T0, within the run.
        at_ns: i64,
        /// Time without frames before the schedule begins again, ns, not below 0.
        gap_ns: i64,
        /// Network on which frames are missing after it (`"A"` or `"B"` in a file); only together
        /// with `lost`.
        #[serde(default, deserialize_with = "de_some_net")]
        lost_net: Option<Net>,
        /// The first frames of each VL on `lost_net` that are not sent, at least 1 and at most
        /// those of the VL with the fewest there.
        lost: Option<u32>,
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
    /// Writes bytes over those of the frame.
    Bytes(Bytes),
    /// Gives the messages that begin in frames `nth..nth + count` another length, which must take as
    /// many frames as before; frame `nth` must begin one. All frames of these messages are built anew,
    /// each with its SN and IPv4 identification, those behind the range too.
    Message {
        /// Networks.
        net: Nets,
        /// VL.
        vl: u16,
        /// Frame that begins the first message.
        nth: u32,
        /// Frames in which the messages begin, at least 1 (1 when the file leaves it out).
        #[serde(default = "one")]
        count: u32,
        /// Bytes of each message, 1 to 8192.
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

/// The fields of [`Fault::Bytes`]: `hex` is written over the bytes of frames `nth..nth + count` from
/// offset `at` on. The header checksum is set again (one an earlier fault broke stays broken) unless
/// `keep_checksum`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bytes {
    /// Networks.
    pub net: Nets,
    /// VL.
    pub vl: u16,
    /// First frame.
    pub nth: u32,
    /// Frames, at least 1 (1 when the file leaves it out).
    #[serde(default = "one")]
    pub count: u32,
    /// Offset of the first byte, from the destination MAC; all of them lie before the FCS.
    pub at: u16,
    /// The bytes, at least one (`"00 63"` in a file).
    #[serde(deserialize_with = "de_hex")]
    pub hex: Vec<u8>,
    /// Leaves the header checksum as it is, or as `hex` writes it, which only this allows.
    #[serde(default)]
    pub keep_checksum: bool,
}

impl Fault {
    /// The VL the fault names; `None` for a `restart`, which is of the whole End System, and a
    /// `silent`, which is of a whole network.
    #[must_use]
    pub fn vl(&self) -> Option<u16> {
        match *self {
            Self::Restart { .. } | Self::Silent { .. } => None,
            Self::Drop { vl, .. }
            | Self::Shift { vl, .. }
            | Self::ShiftFrom { vl, .. }
            | Self::Repeat { vl, .. }
            | Self::Extra { vl, .. }
            | Self::Burst { vl, .. }
            | Self::DstVl { vl, .. }
            | Self::SrcMac { vl, .. }
            | Self::Sn { vl, .. }
            | Self::SnFrom { vl, .. }
            | Self::SnSwap { vl, .. }
            | Self::Length { vl, .. }
            | Self::Bytes(Bytes { vl, .. })
            | Self::Message { vl, .. }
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
        Fault::Repeat {
            net,
            vl,
            nth,
            count,
            ns,
        } => moves::repeat(w, at(net, vl, nth), count, ns),
        Fault::Silent {
            net,
            from_ns,
            to_ns,
        } => moves::silent(w, net, from_ns, to_ns),
        Fault::Restart {
            at_ns,
            gap_ns,
            lost_net,
            lost,
        } => moves::restart(w, at_ns, gap_ns, (lost_net, lost)),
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
        Fault::Bytes(ref put) => bytes(w, put),
        Fault::Message {
            net,
            vl,
            nth,
            count,
            len,
        } => message(w, at(net, vl, nth), count, len),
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
    change: impl FnMut(&mut Planned) -> Result<(), Cause>,
) -> Result<(), ScenarioError> {
    edit_range(w, at, 1, change)
}

/// The same for the `count` frames from `at` on.
fn edit_range(
    w: &mut Work,
    at: At,
    count: u32,
    mut change: impl FnMut(&mut Planned) -> Result<(), Cause>,
) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        for i in w.find_range(net, at.vl, at.nth, count)? {
            change(&mut w.frames[i]).map_err(|cause| w.refuse(cause))?;
            w.touch(i, Change::Changed);
        }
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
    for &net in at.net.list() {
        let mut gone = w.find_range(net, at.vl, at.nth, count)?;
        for &i in &gone {
            w.touch(i, Change::Removed);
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
/// frames added and the messages they begin. This is for a VL with one transmit port: with
/// several, the added frames begin the turns of its sub-VLs and ports anew. A frame placed
/// `After` at or past the VL's next frame, or past the last time an `i64` holds, is a `Field`
/// error on `ns`; one placed `BackToBack` past that time, on `count`.
fn insert(w: &mut Work, at: At, count: u32, place: Place) -> Result<(), ScenarioError> {
    let speed = w.parsed.speed_mbps;
    let vl_index = w.vl_index(at.vl)?;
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
        let mut b = VlFrames::new(&w.parsed, vl_index, next_sn(f.sn()), w.data)
            .with_ip_id(f.ip_id().wrapping_add(1));
        let mut messages = 0u16;
        for _ in 0..count {
            let (bytes, message) = b.next_frame(&w.parsed);
            messages = messages.wrapping_add(u16::from(message.at == 0));
            let bytes = on_net(bytes, net);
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
                message,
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
        set_sn(p, value);
        Ok(())
    })
}

/// Gives frame `p` the SN `value`.
pub(super) fn set_sn(p: &mut Planned, value: u8) {
    if let Some(sn) = p.bytes.last_mut() {
        *sn = value;
    }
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

/// `length`: the frame padded or cut to `len` bytes ([`set_length`]).
fn length(w: &mut Work, at: At, len: u16) -> Result<(), ScenarioError> {
    edit(w, at, |p| set_length(p, len))
}

/// Pads or cuts frame `p` to `len` bytes, SN last. The IPv4 total length (and the UDP length of a
/// datagram in one frame) follow the datagram's own size, so only the length is at fault: it grows
/// by the bytes added and is cut only where the frame cuts into it, zero padding before the SN
/// staying padding; `len` must keep the headers whole.
pub(super) fn set_length(p: &mut Planned, len: u16) -> Result<(), Cause> {
    let b = &mut p.bytes;
    let (off, more) = fragment(b);
    let udp = off == 0;
    let min = ETH_HDR + IP_HDR + if udp { UDP_HDR } else { 0 } + 1;
    if usize::from(len) < min {
        return Err(Cause::Field("len"));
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
}

/// `bytes`: the bytes `put.hex` written over those of the frames.
fn bytes(w: &mut Work, put: &Bytes) -> Result<(), ScenarioError> {
    if put.hex.is_empty() {
        return Err(w.field("hex"));
    }
    let places = places(put.at, &put.hex, put.keep_checksum).map_err(|cause| w.refuse(cause))?;
    let &Bytes { net, vl, nth, .. } = put;
    edit_range(w, At { net, vl, nth }, put.count, |p| {
        write_bytes(p, &places, &put.hex, put.keep_checksum)
    })
}

/// The places of the bytes `hex` from offset `at` on; on the header checksum only with
/// `keep_checksum`.
pub(super) fn places(at: u16, hex: &[u8], keep_checksum: bool) -> Result<Range<usize>, Cause> {
    let start = usize::from(at);
    let places = start..start + hex.len();
    let on_checksum = places.start < IP_CHECKSUM.end && places.end > IP_CHECKSUM.start;
    if on_checksum && !keep_checksum {
        return Err(Cause::OnChecksum);
    }
    Ok(places)
}

/// Writes `hex` over the bytes `places` of frame `p`, as many as `hex` has, and sets the header
/// checksum again unless `keep_checksum`.
pub(super) fn write_bytes(
    p: &mut Planned,
    places: &Range<usize>,
    hex: &[u8],
    keep_checksum: bool,
) -> Result<(), Cause> {
    let len = p.bytes.len();
    if places.end > len {
        let (net, frame) = (p.net, (&*p).into());
        return Err(Cause::PastEnd { net, frame, len });
    }
    let write = |b: &mut [u8]| b[places.clone()].copy_from_slice(hex);
    if keep_checksum {
        write(&mut p.bytes);
    } else {
        edit_ip(&mut p.bytes, write);
    }
    Ok(())
}

/// `message`: the messages that begin in the `count` frames from `at` on get `len` bytes. Their
/// frames are built from the table as those of a right sender, so what a fault before this one wrote
/// into them is gone, but for the SN and the IPv4 identification.
fn message(w: &mut Work, at: At, count: u32, len: u16) -> Result<(), ScenarioError> {
    if !(1..=MOST_MESSAGE).contains(&len) {
        return Err(w.field("len"));
    }
    let At { vl, nth, .. } = at;
    let vl_index = w.vl_index(vl)?;
    for &net in at.net.list() {
        let range = w.find_range(net, vl, nth, count)?;
        let mut range = range.iter().map(|&i| w.frames[i].message).peekable();
        if range.peek().is_some_and(|m| m.at != 0) {
            return Err(w.refuse(Cause::NoMessage { net, vl, nth }));
        }
        let begun: BTreeSet<_> = range.filter(|m| m.at == 0).map(|m| (m.port, m.n)).collect();
        for &(port, _) in &begun {
            same_frames(&w.parsed, vl_index, port, len).map_err(|cause| w.refuse(cause))?;
        }
        for i in 0..w.frames.len() {
            let p = &mut w.frames[i];
            // the numbers of added frames are not those of the base schedule
            let of_base = (p.net, p.vl) == (net, vl) && p.nth.is_some();
            if of_base && begun.contains(&(p.message.port, p.message.n)) {
                set_message(p, &w.parsed, vl_index, len, w.data);
                w.touch(i, Change::Changed);
            }
        }
    }
    Ok(())
}

/// Checks that a message of `len` bytes takes as many frames as those of the port at index `port` of
/// `t`, on the VL at index `vl_index`.
pub(super) fn same_frames(
    t: &Table,
    vl_index: usize,
    port: Option<usize>,
    len: u16,
) -> Result<(), Cause> {
    let needs = frames_needed(t, vl_index, len);
    let has = frames_needed(t, vl_index, message_len(t, port));
    if has == needs {
        return Ok(());
    }
    let vl = t.vls[vl_index].vl_id;
    Err(Cause::OtherFrameCount { vl, has, needs })
}

/// Builds frame `p` of the VL at index `vl_index` of `t` anew, its message now of `len` bytes and
/// holding `data`; it keeps its SN and its IPv4 identification.
pub(super) fn set_message(p: &mut Planned, t: &Table, vl_index: usize, len: u16, data: Data) {
    let part = Part {
        vl: vl_index,
        message: p.message,
        len,
        ip_id: p.ip_id(),
        sn: p.sn(),
        data,
    };
    p.bytes = on_net(part.frame(t), p.net);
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
    edit(w, at, |p| {
        let total = i32::from(field16(&p.bytes, IP_TOTAL_LEN));
        let new = total
            .checked_add(delta)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(Cause::Field("delta"))?;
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
    edit(w, at, |p| {
        let b = &mut p.bytes;
        if fragment(b).0 != 0 || b.len() < ETH_HDR + IP_HDR + UDP_HDR + 1 {
            return Err(Cause::NoUdpHeader {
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
