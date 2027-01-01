// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The datagrams of a run and the sub-VLs of its frames ([`Datagrams`]; TOR-TXCAP-036, 037, 038,
//! 100), the bytes of a complete datagram ([`payload()`]; TOR-TXCAP-035) and the transmit ports the
//! ES frames of a VL may be of ([`Ports`]), by what a frame shows of its port (TOR-TXCAP-034, 035,
//! 043, 100), with the sub-VLs of a VL (TOR-TXCAP-101). The datagrams and the ports are made once
//! per run, before the checks, which only read them.
//!
//! A fragment is an ES frame of a VL whose header can be read as that of one: IPv4 version 4,
//! header length 5, protocol 17, a total length of 20 or more and the captured length that goes
//! with it. Any other frame fails at its own place by 031, 032 or 033 and is in no datagram, whose
//! VL, addresses and identification it may carry.

use std::collections::BTreeMap;

use scope_decode::bytes::be16;
use scope_decode::frame::{
    Addresses, FRAG_UNIT, IP_HDR, IP_IHL, IP_VERSION, IPPROTO_UDP, UDP_DST, UDP_SRC, UdpPorts,
    captured_len, ipv4_at,
};

use super::board::{Board, BoardFrame};
use super::pauses::{Passed, Pauses, Placement, passed_unplaced};

mod payload;
mod ports;

pub(super) use payload::{checksum, payload};
pub(super) use ports::source;
pub(crate) use ports::{Named, Ports};

/// Bytes of the two UDP ports, which begin the UDP header.
const UDP_PORTS: usize = 4;

/// The bytes of the IP payload of its datagram a fragment holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Part {
    /// The first byte: the fragment offset x 8.
    pub start: usize,
    /// The byte after the last one.
    pub end: usize,
    /// Whether more fragments follow.
    pub more: bool,
}

impl Part {
    /// The number of the bytes.
    pub fn len(self) -> usize {
        // The end is the start and a length: never below 0.
        self.end.saturating_sub(self.start)
    }

    /// The UDP source and destination ports in frame `data`, a first fragment of these bytes;
    /// `None` when its IP data end before them.
    pub fn udp_ports(self, data: &[u8]) -> Option<UdpPorts> {
        if self.len() < UDP_PORTS {
            return None;
        }
        Some((be16(data, UDP_SRC.start)?, be16(data, UDP_DST.start)?))
    }
}

/// A fragment in its datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Member {
    /// The datagram, an index into [`Datagrams::list`].
    pub datagram: usize,
    /// The bytes it holds.
    pub part: Part,
    /// The fragment before it in the datagram, an index of an ES frame; `None` for the first one.
    pub before: Option<usize>,
}

/// A datagram by its fragments in the capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Datagram {
    /// Its VL record.
    pub vl: usize,
    /// Its IP source and destination addresses.
    pub addresses: Addresses,
    /// Its identification.
    pub id: u16,
    /// Its fragments, indices of ES frames in file order; never empty.
    pub frames: Vec<usize>,
    /// The datagram in progress whose VL, addresses and identification its first fragment took
    /// (037), an index into [`Datagrams::list`].
    pub repeats: Option<usize>,
    /// Whether its fragments run from offset 0 to one with more fragments clear without a hole.
    pub complete: bool,
}

/// The datagrams of the ES frames of a run and the sub-VLs of the frames; in a run without a
/// placement only `passed` has frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct Datagrams {
    /// The place of each ES frame in its datagram, in file order; `None` for a frame in none.
    pub members: Vec<Option<Member>>,
    /// The sub-VL of each ES frame, in file order; `None` for one whose sub-VL is not known.
    pub sub_vls: Vec<Option<u8>>,
    /// The datagrams, by their first fragments.
    pub list: Vec<Datagram>,
    /// What lies in the pauses before each ES frame.
    pub passed: Vec<Passed>,
}

/// What the fragments of a datagram have in common besides the protocol, always 17: the VL
/// record, the IP addresses and the identification.
type Key = (usize, Addresses, u16);

/// A datagram in progress: its last fragment has more fragments set.
#[derive(Debug, Clone, Copy)]
struct Open {
    /// The datagram, an index into [`Datagrams::list`].
    datagram: usize,
    /// The TX entries of its VL lost before its last fragment.
    lost: u64,
}

/// Frame `data` of VL record `vl` as a fragment; `None` when it is none.
fn fragment(vl: Option<usize>, data: &[u8]) -> Option<(Key, Part)> {
    let ip = ipv4_at(data)?;
    let readable = (ip.version, ip.ihl, ip.protocol) == (IP_VERSION, IP_IHL, IPPROTO_UDP);
    if !readable || data.len() != captured_len(ip.total_len) {
        return None;
    }
    let len = usize::from(ip.total_len).checked_sub(IP_HDR)?;
    // At most 0x1FFF x 8, and the end 65 535 more: neither saturates.
    let start = usize::from(ip.frag_units).saturating_mul(FRAG_UNIT);
    let part = Part {
        start,
        end: start.saturating_add(len),
        more: ip.mf,
    };
    Some(((vl?, (ip.src, ip.dst), ip.id), part))
}

/// Whether the fragments `parts` of a datagram, in file order, run from byte 0 to one with more
/// fragments clear, none of them starting above the end of the one before it.
fn complete(parts: impl Iterator<Item = Part>) -> bool {
    let mut end = 0;
    let mut more = true;
    for part in parts {
        if part.start > end {
            return false;
        }
        (end, more) = (part.end, part.more);
    }
    !more
}

/// The sub-VL of each of `frames`, whose places in the datagrams `list` are `members`: that of all
/// transmit ports of its VL where they have one, else that of the port the first fragment of its
/// datagram names, whatever check fails at that fragment.
///
/// Implements: TOR-TXCAP-100
fn sub_vls(
    frames: &[BoardFrame<'_>],
    members: &[Option<Member>],
    list: &[Datagram],
    ports: &Ports,
) -> Vec<Option<u8>> {
    let named = |d: &Datagram| {
        let first = *d.frames.first()?;
        let part = members.get(first).copied().flatten()?.part;
        let frame = frames.get(first).filter(|_| part.start == 0)?;
        let port = ports.by_quintuplet(d.vl, d.addresses, part.udp_ports(frame.record.data)?)?;
        Some(port.sub_vl)
    };
    let of_datagrams: Vec<Option<u8>> = list.iter().map(named).collect();
    let of_frame = |(f, member): (&BoardFrame<'_>, &Option<Member>)| match ports.cycle(f.vl?) {
        [one] => Some(*one),
        _ => of_datagrams.get((*member)?.datagram).copied().flatten(),
    };
    frames.iter().zip(members).map(of_frame).collect()
}

impl Datagrams {
    /// Those of the ES frames of `board`, which may be of `ports`, placed by `placement`.
    ///
    /// Where a datagram ends and which sub-VL has its turn follow from the entries that went by in
    /// the pauses, so without a placement there are neither datagrams nor sub-VLs, whose checks are
    /// not judged then (TOR-TXCAP-114). The pauses before each frame are known all the same: the
    /// check of the sequence numbers is judged and reads them.
    ///
    /// Implements: TOR-TXCAP-114
    pub(super) fn of_run(board: &Board<'_>, ports: &Ports, placement: &Placement) -> Datagrams {
        match placement {
            Placement::NoFrame => Datagrams::default(),
            Placement::NotTaken(pauses) => Datagrams {
                passed: passed_unplaced(pauses, board.frames.len()),
                ..Datagrams::default()
            },
            Placement::Placed(pauses) => Datagrams::new(&board.frames, ports, pauses),
        }
    }

    /// Those of the ES frames `frames`, in file order, which lie in the schedule as `pauses` has
    /// them and may be of `ports`.
    ///
    /// A datagram in progress goes on with the next fragment of its key, unless an entry of its VL
    /// went by in a pause between or that fragment has offset 0 (037). No pause is looked at once
    /// per datagram: what was lost before the two fragments differs or not. Where that is not
    /// known, which no placement gives, no datagram goes on, and 038 fails at the frame.
    fn new(frames: &[BoardFrame<'_>], ports: &Ports, pauses: &Pauses) -> Datagrams {
        let vls: Vec<Option<usize>> = frames.iter().map(|f| f.vl).collect();
        let passed = pauses.passed(&vls);
        let mut in_progress: BTreeMap<Key, Open> = BTreeMap::new();
        let mut members = Vec::with_capacity(frames.len());
        let mut list: Vec<Datagram> = Vec::new();
        for (i, (f, &Passed { lost, .. })) in frames.iter().zip(&passed).enumerate() {
            let Some((key, part)) = fragment(f.vl, f.record.data) else {
                members.push(None);
                continue;
            };
            let open = in_progress
                .remove(&key)
                .filter(|open| Some(open.lost) == lost);
            let open = open.map(|open| open.datagram);
            let goes_on = open.filter(|_| part.start > 0);
            let datagram = goes_on.unwrap_or(list.len());
            let before = if let Some(d) = list.get_mut(datagram) {
                let before = d.frames.last().copied();
                d.frames.push(i);
                before
            } else {
                let (vl, addresses, id) = key;
                list.push(Datagram {
                    vl,
                    addresses,
                    id,
                    frames: vec![i],
                    repeats: open,
                    complete: false,
                });
                None
            };
            if let (true, Some(lost)) = (part.more, lost) {
                in_progress.insert(key, Open { datagram, lost });
            }
            members.push(Some(Member {
                datagram,
                part,
                before,
            }));
        }
        for d in &mut list {
            let of = |&frame: &usize| Some(members.get(frame).copied().flatten()?.part);
            d.complete = complete(d.frames.iter().filter_map(of));
        }
        let sub_vls = sub_vls(frames, &members, &list, ports);
        Datagrams {
            members,
            sub_vls,
            list,
            passed,
        }
    }

    /// The place of ES frame `frame` in its datagram; `None` for a frame in none.
    pub fn member(&self, frame: usize) -> Option<Member> {
        self.members.get(frame).copied().flatten()
    }

    /// The bytes ES frame `frame` holds of its datagram; `None` for a frame in none.
    pub fn part(&self, frame: usize) -> Option<Part> {
        Some(self.member(frame)?.part)
    }

    /// The first fragment of the datagram `datagram` and the number of its fragments up to ES frame
    /// `until`, one of them.
    pub fn head(&self, datagram: usize, until: usize) -> Option<(usize, usize)> {
        let frames = &self.list.get(datagram)?.frames;
        // The frames lie in file order.
        let count = frames.partition_point(|&frame| frame <= until);
        Some((*frames.first()?, count))
    }

    /// The fragment before ES frame `frame` in its datagram and the byte where it ends; `None` for
    /// the first one and for a frame in no datagram.
    pub fn end_before(&self, frame: usize) -> Option<(usize, usize)> {
        let before = self.member(frame)?.before?;
        Some((before, self.part(before)?.end))
    }
}

#[cfg(test)]
mod tests;
