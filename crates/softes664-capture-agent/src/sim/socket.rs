// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated packet socket with its ring, after `net/packet/af_packet.c` of Linux 7.0.
//!
//! Input: the options the program sets and the frames that pass the interface. Output: the slots
//! of the ring, the drops and the error of the socket. A frame that comes before the bind, or that
//! the card filters without promiscuous mode, leaves no trace.

use std::collections::VecDeque;

use super::{Call, failure};
use crate::ends::OsError;
use crate::request::Mode;
use crate::system::{Frame, Stamp, Tag};

/// The most a slot of 2048 bytes holds of a frame: it begins at byte 66.
const SLOT_ROOM_BYTES: usize = 1982;
/// Where the type of a frame begins, or its tag.
const TYPE_AT: usize = 12;

/// The clocks when a frame passes.
#[expect(clippy::struct_field_names, reason = "a time has its unit in its name")]
pub(super) struct Moment {
    /// The stamp of the card, when it makes one.
    pub(super) card_stamp_ns: Option<u64>,
    /// The time of the system.
    pub(super) system_time_ns: u64,
    /// The clock of the program.
    pub(super) now_ns: u64,
}

/// A slot with a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slot {
    stamp: Stamp,
    tag: Option<Tag>,
    wire_bytes: u32,
    data: Vec<u8>,
}

impl Slot {
    /// The frame; an error for a slot with more bytes than the frame had, as in the real ring.
    pub(super) fn frame(&self) -> Result<Frame<'_>, OsError> {
        if self.data.len() > usize::try_from(self.wire_bytes).unwrap() {
            return Err(OsError {
                what: "simulated slot".to_owned(),
                why: format!("{} of {} bytes", self.data.len(), self.wire_bytes),
            });
        }
        Ok(Frame {
            stamp: self.stamp,
            tag: self.tag,
            wire_bytes: self.wire_bytes,
            data: &self.data,
        })
    }
}

/// The socket of the program.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "options that are set each by itself"
)]
pub(crate) struct Socket {
    /// Whether it asked for promiscuous mode.
    pub(super) promiscuous: bool,
    pub(super) ignores_outgoing: bool,
    /// The stamps asked for and from when on they are made.
    pub(crate) stamps: Option<(Mode, u64)>,
    /// The slots of its ring, 0 without one.
    pub(super) slots: usize,
    /// Whether it is bound and receives.
    pub(crate) receives: bool,
    /// The frames waiting, the oldest first.
    pub(super) ring: VecDeque<Slot>,
    /// `tp_drops`.
    pub(super) drops: u32,
    /// `ENETDOWN`, until it is read.
    is_down: bool,
}

impl Socket {
    /// `packet_do_bind`: an interface that is down is only an error of the socket.
    pub(super) fn bind(&mut self, up: bool) {
        self.receives = up;
        self.is_down = !up;
    }

    /// `packet_notifier` at `NETDEV_DOWN`: only a socket that receives gets the error.
    pub(super) fn set_down(&mut self) {
        self.is_down |= self.receives;
        self.receives = false;
    }

    /// Gives the socket the error of [`Socket::set_down`] and nothing else.
    pub(crate) fn fail(&mut self) {
        self.is_down = true;
    }

    /// Makes the waiting frame at `place` one that names fewer bytes than its slot holds.
    pub(crate) fn spoil(&mut self, place: usize) {
        self.ring[place].wire_bytes = 1;
    }

    /// Whether `poll` ends for the socket.
    pub(super) fn is_readable(&self) -> bool {
        self.is_down || !self.ring.is_empty()
    }

    /// The error it holds, which `call` reads and so clears.
    pub(super) fn take_error(&mut self, call: Call) -> Result<(), OsError> {
        if std::mem::take(&mut self.is_down) {
            Err(failure(call, "network is down"))
        } else {
            Ok(())
        }
    }

    /// `tpacket_rcv`: the frame `bytes` passes the interface at `moment`.
    pub(super) fn arrive(&mut self, bytes: &[u8], outgoing: bool, moment: &Moment) {
        let seen = if outgoing {
            !self.ignores_outgoing
        } else {
            self.promiscuous
        };
        if !seen || !self.receives {
            return;
        }
        if self.ring.len() >= self.slots {
            self.drops += 1;
            return;
        }
        let (tag, mut data) = without_tag(bytes);
        let wire_bytes = u32::try_from(data.len()).unwrap();
        data.truncate(SLOT_ROOM_BYTES);
        self.ring.push_back(Slot {
            stamp: self.stamp(moment),
            tag,
            wire_bytes,
            data,
        });
    }

    /// `tpacket_get_timestamp`: only the kind of stamp asked for, and only when there is one.
    fn stamp(&self, moment: &Moment) -> Stamp {
        match self.stamps {
            Some((Mode::Adapter, _)) => {
                moment.card_stamp_ns.map_or(Stamp::None, Stamp::RawHardware)
            }
            Some((Mode::Host, from_ns)) if moment.now_ns >= from_ns => {
                Stamp::Software(moment.system_time_ns)
            }
            _ => Stamp::None,
        }
    }
}

/// The kernel takes the outer tag out of a frame before any packet socket sees it.
fn without_tag(bytes: &[u8]) -> (Option<Tag>, Vec<u8>) {
    let half = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let tpid = half(TYPE_AT);
    if !matches!(tpid, 0x8100 | 0x88A8) {
        return (None, bytes.to_vec());
    }
    let tag = Tag {
        tpid,
        tci: half(TYPE_AT + 2),
    };
    let data = [&bytes[..TYPE_AT], &bytes[TYPE_AT + 4..]].concat();
    (Some(tag), data)
}
