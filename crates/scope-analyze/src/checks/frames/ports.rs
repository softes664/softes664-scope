// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks against the ports of a VL: the IP addresses of each board frame (034), the UDP header
//! of each datagram (035) and the size of its message (043).
//!
//! 034 judges the frames with a VL (a frame without one fails 031 and is no input here); one that
//! ends before its addresses blocks it by 033, which fails at it. 035 and 043 read the datagrams of
//! the run ([`Datagrams`](super::super::Datagrams)); a frame in none fails at its own place by 031,
//! 032 or 033 and blocks neither. A first fragment that ends before its UDP ports blocks 043 by
//! 035, which fails at it. The other frames and datagrams are still judged.

use scope_decode::frame::{Addresses, IP_HDR, UDP_HDR, UdpPorts, addresses_at, udp_at};

use super::super::datagrams::{Datagram, Named, Part, checksum, payload, source};
use super::super::{BoardFrame, Inputs, Outcome};
use super::{Found, Ip, UID_033, UID_034, UID_035, UID_043, at_frame, each_frame, vl_id};
use crate::result::codes::Code;
use crate::result::reasons::Value;

/// 034: fails at each board frame with a VL whose IP addresses are not those of a transmit port
/// of its VL, a later fragment too: each frame by itself. One that does not hold both addresses
/// blocks 034 by 033, which fails at it.
///
/// Implements: TOR-TXCAP-034
pub(in crate::checks) fn check_034(inputs: &Inputs<'_>) -> Outcome {
    each_frame(inputs, UID_034, |_, f, found| {
        let Some(vl) = f.vl else {
            return Ok(());
        };
        let Some(addrs) = addresses_at(f.record.data) else {
            found.reason(Code::Ipv4013, &[]);
            return Err(UID_033);
        };
        if inputs.ports.carries(vl, addrs) {
            return Ok(());
        }
        found.texts.push(format!(
            "addresses {} to {} are not those of a transmit port of VL {}",
            Ip(addrs.0),
            Ip(addrs.1),
            vl_id(&inputs.table, vl)
        ));
        // All ports of a VL send from its partition (TOR-TXCAP-096), so each address is judged by
        // itself.
        if let Some(own) = inputs.table.vls.get(vl) {
            let src = source(inputs.table.user_id, own.src_partition);
            if addrs.0 != src {
                let values = [Value::Ip(addrs.0), Value::Ip(src)];
                found.reason(Code::Ipv4011, &values);
            }
            if !inputs.ports.carries(vl, (src, addrs.1)) {
                found.reason(Code::Ipv4012, &[Value::Ip(addrs.1)]);
            }
        }
        Ok(())
    })
}

/// The fragments of datagram `d`, each with its part and its captured bytes, in file order.
fn fragments<'i>(inputs: &'i Inputs<'_>, d: &Datagram) -> Vec<(Part, &'i [u8])> {
    let of = |&i: &usize| {
        Some((
            inputs.datagrams.part(i)?,
            inputs.board.frames.get(i)?.record.data,
        ))
    };
    d.frames.iter().filter_map(of).collect()
}

/// A datagram with its first and its last fragment, the same one for a datagram of one fragment.
struct Ends<'i> {
    /// The datagram.
    datagram: &'i Datagram,
    /// The first fragment and the bytes it holds.
    first: (&'i BoardFrame<'i>, Part),
    /// The last fragment and the bytes it holds.
    last: (&'i BoardFrame<'i>, Part),
}

/// The datagrams of the run, by their first fragments.
fn datagrams<'i>(inputs: &'i Inputs<'_>) -> impl Iterator<Item = Ends<'i>> {
    let fragment = |&i: &usize| Some((inputs.board.frames.get(i)?, inputs.datagrams.part(i)?));
    let ends = move |datagram: &'i Datagram| {
        Some(Ends {
            datagram,
            first: fragment(datagram.frames.first()?)?,
            last: fragment(datagram.frames.last()?)?,
        })
    };
    inputs.datagrams.list.iter().filter_map(ends)
}

/// 035: fails at the first fragment (offset 0) of a datagram that holds no whole UDP header, whose
/// IP addresses and UDP ports are not those of one transmit port of its VL, or that has more
/// fragments set and a UDP length not above its data, and of a complete datagram also when the UDP
/// length is not that of its payload or the checksum is neither 0 nor correct.
///
/// Implements: TOR-TXCAP-035
pub(in crate::checks) fn check_035(inputs: &Inputs<'_>) -> Outcome {
    let mut out = Outcome::of(inputs);
    for ends in datagrams(inputs) {
        at_frame(&mut out, UID_035, ends.first.0, |found| {
            udp_header(inputs, &ends, found);
            Ok(())
        });
    }
    out
}

/// What is wrong with the UDP header of a datagram; nothing without the fragment of offset 0.
fn udp_header(inputs: &Inputs<'_>, ends: &Ends<'_>, found: &mut Found<'_>) {
    let d = ends.datagram;
    let ((frame, first), (_, last)) = (ends.first, ends.last);
    if first.start > 0 {
        return;
    }
    let len = first.len();
    let Some(udp) = udp_at(frame.record.data).filter(|_| len >= UDP_HDR) else {
        let text = format!(
            "IP total length {}: {len} bytes after the IPv4 header, below the {UDP_HDR} of a UDP \
             header",
            IP_HDR.saturating_add(len)
        );
        found.fails(Code::Udp001, &[Value::count(len)], text);
        return;
    };
    let ports = (udp.src_port, udp.dst_port);
    let port = inputs.ports.by_quintuplet(d.vl, d.addresses, ports);
    if port.is_none() {
        let text = format!(
            "{} are not those of a transmit port of VL {}",
            quintuplet(d.addresses, Some(ports)),
            vl_id(&inputs.table, d.vl)
        );
        let (src, dst) = d.addresses;
        let addresses = [Value::Ip(src), Value::Ip(dst)];
        let [src, dst] = addresses;
        let values = [udp.src_port.into(), udp.dst_port.into(), src, dst];
        found.fails(Code::Udp002, &values, text);
    }
    let length = usize::from(udp.length);
    // The text of the length or of the checksum is the first one that holds; a reason each.
    let mut texts = Vec::new();
    if first.more && length <= len {
        found.reason(Code::Udp003, &[udp.length.into(), Value::count(len)]);
        texts.push(format!(
            "more fragments set and UDP length {length}, not above the {len} bytes after the IPv4 \
             header"
        ));
    }
    if d.complete && length != last.end {
        found.reason(Code::Udp004, &[udp.length.into(), Value::count(last.end)]);
        if udp.checksum != 0 {
            found.reason(Code::Udp006, &[]);
        }
        texts.push(format!(
            "UDP length {length} is not the length of the datagram, {} bytes",
            last.end
        ));
    } else if d.complete && udp.checksum != 0 && (texts.is_empty() || found.reasons.wanted()) {
        let want = checksum(d.addresses, udp.length, &payload(&fragments(inputs, d)));
        if udp.checksum != want {
            found.reason(Code::Udp005, &[udp.checksum.into(), want.into()]);
            texts.push(format!(
                "UDP checksum {:#06x} is neither 0 nor correct over the {length} bytes of the \
                 datagram",
                udp.checksum
            ));
        }
    }
    found.texts.extend(texts.into_iter().next());
}

/// The addresses and, when known, the UDP ports of a datagram as a failure text names them.
fn quintuplet((src, dst): Addresses, udp: Option<UdpPorts>) -> String {
    let addresses = format!("addresses {} to {}", Ip(src), Ip(dst));
    match udp {
        Some((src, dst)) => format!("{addresses} and UDP ports {src} to {dst}"),
        None => addresses,
    }
}

/// 043: fails at the last frame of a datagram that no transmit port of its VL allows, of those with
/// its IP addresses and, when its first fragment is in the capture, its UDP ports: `max_msg` is
/// below the message, or the datagram is in fragments and the port not queuing. A first fragment
/// that ends before its UDP ports blocks 043 by 035.
///
/// Implements: TOR-TXCAP-043
pub(in crate::checks) fn check_043(inputs: &Inputs<'_>) -> Outcome {
    let mut out = Outcome::of(inputs);
    for ends in datagrams(inputs) {
        at_frame(&mut out, UID_043, ends.last.0, |found| {
            message_size(inputs, &ends, found)
        });
    }
    out
}

/// What is wrong with the size of the message in a datagram.
///
/// # Errors
/// 035, whose failure leaves the datagram without its UDP ports.
fn message_size(inputs: &Inputs<'_>, ends: &Ends<'_>, found: &mut Found<'_>) -> Result<(), u16> {
    let (vl, addresses) = (ends.datagram.vl, ends.datagram.addresses);
    let ((frame, first), (_, last)) = (ends.first, ends.last);
    // A first fragment without more fragments is the whole datagram.
    let in_fragments = first.start > 0 || first.more;
    let head = [
        frame.record.number.into(),
        Value::count(ends.datagram.frames.len()),
    ];
    let (udp, ports) = if first.start == 0 {
        let Some(udp) = first.udp_ports(frame.record.data) else {
            found.reason(Code::Msg010, &head);
            return Err(UID_035);
        };
        let port = inputs.ports.by_quintuplet(vl, addresses, udp);
        (Some(udp), port.map(Named::largest))
    } else {
        (None, inputs.ports.largest(vl, addresses))
    };
    let [first_record, frames] = head;
    // Below 0 for a datagram that ends within a UDP header.
    let size = i128::try_from(last.end)
        .unwrap_or(i128::MAX)
        .saturating_sub(8);
    let values = [first_record, frames, Value::Number(size)];
    let of = || {
        let vl = vl_id(&inputs.table, vl);
        format!("VL {vl} with {}", quintuplet(addresses, udp))
    };
    let Some(ports) = ports else {
        let text = format!("no transmit port of {}", of());
        found.fails(Code::Msg007, &values, text);
        return Ok(());
    };
    let is_below = |max_msg: u16| i128::from(max_msg) < size;
    if is_below(ports.any) {
        let values = [first_record, frames, Value::Number(size), ports.any.into()];
        found.reason(Code::Msg008, &values);
    } else if in_fragments && ports.queuing.is_none_or(is_below) {
        found.reason(Code::Msg009, &values);
    }
    let allowing = if in_fragments {
        ports.queuing
    } else {
        Some(ports.any)
    };
    let Some(max_msg) = allowing else {
        let text = format!("a datagram in fragments and no queuing port of {}", of());
        found.texts.push(text);
        return Ok(());
    };
    let kind = if in_fragments { "queuing" } else { "transmit" };
    let most = usize::from(max_msg).saturating_add(UDP_HDR);
    if last.end > most {
        found.texts.push(format!(
            "the datagram reaches byte {}, above {most} = {UDP_HDR} + max_msg {max_msg}, the \
             largest of the {kind} ports of {}",
            last.end,
            of()
        ));
    }
    Ok(())
}
