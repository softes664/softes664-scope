// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request for the state of an interface and its answer as bytes: `RTM_GETLINK` of
//! rtnetlink(7) (TOR-CAPAG-011, 017).
//!
//! Input: the name of the interface and the answer of the kernel. Output: the request; the index,
//! the up flag, the promiscuity count and whether an XDP program is attached.
//!
//! The flags alone do not do: `IFF_PROMISC` shows only a request made by the flags, and only the
//! attribute `IFLA_XDP` shows a program. An attribute that is missing is therefore an error, never
//! taken for nothing.

use std::io;

use crate::ends::OsError;
use crate::native::{i32_at, u16_at, u32_at};
use crate::request::INTERFACE_NAME_BYTES;
use crate::system::LinkState;

/// The size of `struct nlmsghdr`.
const HEAD_BYTES: usize = 16;
/// The place of `nlmsg_type` in it.
const KIND_AT: usize = 4;
/// The place of `nlmsg_seq` in it.
const SEQUENCE_AT: usize = 8;
/// `NLM_F_REQUEST`.
const REQUEST: u16 = 1;
/// `NLMSG_ERROR`: the body begins with the error, negative.
const ERROR: u16 = 2;
/// `RTM_NEWLINK`: the answer.
const NEW_LINK: u16 = 16;
/// `RTM_GETLINK`: the request.
const GET_LINK: u16 = 18;
/// `ENODEV`: there is no such interface.
const NO_DEVICE: i32 = 19;

/// The size of `struct ifinfomsg`.
const INTERFACE_BYTES: usize = 16;
/// The place of `ifi_index` in the message.
const INDEX_AT: usize = HEAD_BYTES + 4;
/// The place of `ifi_flags` in the message.
const FLAGS_AT: usize = HEAD_BYTES + 8;
/// `IFF_UP`.
const UP: u32 = 1;

/// The size of `struct rtattr`.
const ATTRIBUTE_HEAD_BYTES: usize = 4;
/// Attributes begin at multiples of this (`RTA_ALIGNTO`).
const ATTRIBUTE_ALIGNMENT: usize = 4;
/// The type of an attribute without the marks of a nested one and of the byte order
/// (`NLA_TYPE_MASK`).
const ATTRIBUTE_KIND_MASK: u16 = 0x3FFF;
/// `IFLA_IFNAME`.
const NAME: u16 = 3;
/// `IFLA_PROMISCUITY`.
const PROMISCUITY: u16 = 30;
/// `IFLA_XDP`, a nest of attributes.
const XDP: u16 = 43;
/// `IFLA_XDP_ATTACHED` in it: one byte, 0 when no program is attached.
const XDP_ATTACHED: u16 = 2;

/// An answer that is not as rtnetlink(7) has it.
fn wrong(why: impl Into<String>) -> OsError {
    OsError {
        what: "answer of the kernel: state of the interface".to_owned(),
        why: why.into(),
    }
}

/// The request for the state of the interface `name` (1 to 15 bytes), with the number `sequence`
/// that the answer repeats.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-017
#[must_use]
pub fn link_request(name: &str, sequence: u32) -> Vec<u8> {
    let text: Vec<u8> = name.bytes().take(INTERFACE_NAME_BYTES - 1).collect();
    // The head and the zero at the end count, the padding does not.
    let attribute_bytes = text.len().saturating_add(ATTRIBUTE_HEAD_BYTES + 1);
    let attribute_len = u16::try_from(attribute_bytes).unwrap_or(0);
    let bytes = attribute_bytes
        .next_multiple_of(ATTRIBUTE_ALIGNMENT)
        .saturating_add(HEAD_BYTES + INTERFACE_BYTES);

    let mut request = Vec::with_capacity(bytes);
    request.extend(u32::try_from(bytes).unwrap_or(0).to_ne_bytes());
    request.extend(GET_LINK.to_ne_bytes());
    request.extend(REQUEST.to_ne_bytes());
    request.extend(sequence.to_ne_bytes());
    // The port 0 and `struct ifinfomsg` with nothing in it: the interface is found by its name.
    request.resize(HEAD_BYTES + INTERFACE_BYTES, 0);
    request.extend(attribute_len.to_ne_bytes());
    request.extend(NAME.to_ne_bytes());
    request.extend(text);
    request.resize(bytes, 0);
    request
}

/// The value of the first attribute of `kind` among `attributes`, `None` without one.
fn attribute(attributes: &[u8], kind: u16) -> Result<Option<&[u8]>, OsError> {
    let mut rest = attributes;
    while !rest.is_empty() {
        let cut = || wrong("an attribute is cut short");
        let bytes = usize::from(u16_at(rest, 0).ok_or_else(cut)?);
        let found = u16_at(rest, 2).ok_or_else(cut)? & ATTRIBUTE_KIND_MASK;
        let value = rest.get(ATTRIBUTE_HEAD_BYTES..bytes).ok_or_else(cut)?;
        if found == kind {
            return Ok(Some(value));
        }
        // The last one may come without its padding.
        rest = rest
            .get(bytes.next_multiple_of(ATTRIBUTE_ALIGNMENT)..)
            .unwrap_or_default();
    }
    Ok(None)
}

/// The state of the interface `name` in the answer to the request `sequence`; `None` when the
/// kernel knows no such interface.
///
/// # Errors
/// The answer is another error, is cut short, belongs to another request or interface, or one of
/// the attributes is missing.
///
/// Implements: TOR-CAPAG-011, TOR-CAPAG-017
pub fn link_state(answer: &[u8], name: &str, sequence: u32) -> Result<Option<LinkState>, OsError> {
    let cut = || wrong("it is cut short");
    let bytes = usize::try_from(u32_at(answer, 0).ok_or_else(cut)?).map_err(|_| cut())?;
    let message = answer.get(..bytes).ok_or_else(cut)?;
    let kind = u16_at(message, KIND_AT).ok_or_else(cut)?;
    if u32_at(message, SEQUENCE_AT).ok_or_else(cut)? != sequence {
        return Err(wrong("it answers another request"));
    }
    if kind == ERROR {
        let error = i32_at(message, HEAD_BYTES).ok_or_else(cut)?;
        return match error.checked_neg() {
            Some(NO_DEVICE) => Ok(None),
            Some(errno) if errno > 0 => Err(wrong(io::Error::from_raw_os_error(errno).to_string())),
            _ => Err(wrong(format!("the error {error}"))),
        };
    }
    if kind != NEW_LINK {
        return Err(wrong(format!("a message of the type {kind}")));
    }

    let index = i32_at(message, INDEX_AT).ok_or_else(cut)?;
    let flags = u32_at(message, FLAGS_AT).ok_or_else(cut)?;
    let attributes = message
        .get(HEAD_BYTES + INTERFACE_BYTES..)
        .ok_or_else(cut)?;
    let given = attribute(attributes, NAME)?.ok_or_else(|| wrong("no name"))?;
    if given.strip_suffix(&[0]) != Some(name.as_bytes()) {
        let given = String::from_utf8_lossy(given).into_owned();
        return Err(wrong(format!("the name of the interface is {given:?}")));
    }
    let promiscuity = attribute(attributes, PROMISCUITY)?
        .and_then(|value| u32_at(value, 0))
        .ok_or_else(|| wrong("no promiscuity count"))?;
    let xdp = attribute(attributes, XDP)?.unwrap_or_default();
    let attached = attribute(xdp, XDP_ATTACHED)?
        .and_then(|value| value.first())
        .ok_or_else(|| wrong("no word on an XDP program"))?;
    Ok(Some(LinkState {
        index,
        up: flags & UP != 0,
        promiscuity,
        xdp: *attached != 0,
    }))
}

#[cfg(test)]
mod tests;
