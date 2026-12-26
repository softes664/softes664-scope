// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slots of the ring in which the socket keeps the frames, as bytes: `TPACKET_V2` of
//! `linux/if_packet.h` (TOR-CAPAG-016, 022, 023, 025 to 027).
//!
//! Input: the bytes of a slot, and which slots the kernel has published. Output: the frame in a
//! slot; which slot is the next, how many are taken and in which order they go back.
//!
//! The kernel fills the slots in turn, each processor its own at the same time, so that a later one
//! can be published before an earlier one. The frames are taken in the order of the slots.

use crate::ends::OsError;
use crate::native::{time_ns, u16_at, u32_at};
use crate::system::{Frame, Stamp, Tag};

/// The number of slots (TOR-CAPAG-025).
pub const SLOTS: usize = 32_768;
/// The size of a slot, its head included (TOR-CAPAG-025).
pub const SLOT_BYTES: usize = 2048;
/// The size of a block: the kernel takes the memory of the ring in such pieces, each of whole pages
/// and whole slots.
pub const BLOCK_BYTES: usize = 65_536;

/// The place of `tp_status` in a slot.
const STATUS_AT: usize = 0;
/// The place of `tp_len`, the size of the frame on the wire.
const WIRE_BYTES_AT: usize = 4;
/// The place of `tp_snaplen`, the size of what the slot holds of it.
const HELD_BYTES_AT: usize = 8;
/// The place of `tp_mac`, the place of the frame in the slot.
const FRAME_AT_AT: usize = 12;
/// The place of `tp_sec`.
const SECONDS_AT: usize = 16;
/// The place of `tp_nsec`.
const NS_AT: usize = 20;
/// The place of `tp_vlan_tci`.
const TCI_AT: usize = 24;
/// The place of `tp_vlan_tpid`.
const TPID_AT: usize = 26;
/// `TPACKET2_HDRLEN`: the head of a slot and the address behind it, before any frame.
const HEAD_BYTES: usize = 52;

/// `TP_STATUS_VLAN_VALID`: `tp_vlan_tci` is that of a tag.
const VLAN_VALID: u32 = 1 << 4;
/// `TP_STATUS_VLAN_TPID_VALID`: `tp_vlan_tpid` is that of a tag.
const VLAN_TPID_VALID: u32 = 1 << 6;
/// `TP_STATUS_TS_SOFTWARE`: the time is a stamp of the kernel.
const TS_SOFTWARE: u32 = 1 << 29;
/// `TP_STATUS_TS_RAW_HARDWARE`: the time is a stamp of the card. Without either mark the kernel
/// writes the time of the clock when it filled the slot.
const TS_RAW_HARDWARE: u32 = 1 << 31;

/// A slot that is not as the kernel fills it.
fn wrong(why: String) -> OsError {
    OsError {
        what: "slot of the ring".to_owned(),
        why,
    }
}

/// The stamp in a slot with the status `status`.
///
/// Implements: TOR-CAPAG-016, TOR-CAPAG-023
fn stamp(slot: &[u8], status: u32) -> Result<Stamp, OsError> {
    let kind = if status & TS_RAW_HARDWARE != 0 {
        Stamp::RawHardware
    } else if status & TS_SOFTWARE != 0 {
        Stamp::Software
    } else {
        return Ok(Stamp::None);
    };
    let cut = || wrong("no stamp".to_owned());
    let seconds = u32_at(slot, SECONDS_AT).ok_or_else(cut)?;
    let ns = u32_at(slot, NS_AT).ok_or_else(cut)?;
    time_ns(seconds.into(), ns)
        .and_then(|stamp_ns| u64::try_from(stamp_ns).ok())
        .map(kind)
        .ok_or_else(|| wrong(format!("the stamp {seconds} s and {ns} ns")))
}

/// The frame in `slot`, all bytes of it. The frame is cut when it has more bytes on the wire than
/// here (TOR-CAPAG-022).
///
/// # Errors
/// The slot names a place or a size that lies outside it.
///
/// Implements: TOR-CAPAG-016, TOR-CAPAG-022, TOR-CAPAG-023, TOR-CAPAG-025, TOR-CAPAG-026
pub fn frame(slot: &[u8]) -> Result<Frame<'_>, OsError> {
    let cut = || wrong("it is too small".to_owned());
    let status = u32_at(slot, STATUS_AT).ok_or_else(cut)?;
    let wire_bytes = u32_at(slot, WIRE_BYTES_AT).ok_or_else(cut)?;
    let held_bytes = u32_at(slot, HELD_BYTES_AT).ok_or_else(cut)?;
    let frame_at = u16_at(slot, FRAME_AT_AT).ok_or_else(cut)?;
    let tci = u16_at(slot, TCI_AT).ok_or_else(cut)?;
    let tpid = u16_at(slot, TPID_AT).ok_or_else(cut)?;

    let start = usize::from(frame_at);
    let end = usize::try_from(held_bytes)
        .ok()
        .and_then(|bytes| start.checked_add(bytes));
    let data = end
        .and_then(|end| slot.get(start..end))
        .filter(|_| start >= HEAD_BYTES && held_bytes <= wire_bytes)
        .ok_or_else(|| {
            wrong(format!(
                "{held_bytes} bytes at {frame_at} of a frame of {wire_bytes}"
            ))
        })?;
    let tag = (status & VLAN_VALID != 0)
        .then(|| Tag::of_socket(tci, (status & VLAN_TPID_VALID != 0).then_some(tpid)));
    Ok(Frame {
        stamp: stamp(slot, status)?,
        tag,
        wire_bytes,
        data,
    })
}

/// Whose turn it is in the ring: the slots taken and not yet given back, in their order.
#[derive(Debug, Default)]
pub struct Turn {
    /// The first slot taken, or the next to take when none is.
    first: usize,
    /// How many are taken, at most [`SLOTS`].
    taken: usize,
}

impl Turn {
    /// The slot `ahead` slots behind the first one taken, around the end of the ring.
    ///
    /// Implements: TOR-CAPAG-022
    fn ahead(&self, ahead: usize) -> usize {
        // Both are below or at `SLOTS`, so nothing saturates and `SLOTS` is not 0.
        self.first.saturating_add(ahead) % SLOTS
    }

    /// Takes the slots that `is_published` finds published, in their order up to the first that is
    /// not, at most one lap of the ring; how many are taken now, those of earlier calls included.
    ///
    /// Implements: TOR-CAPAG-022, TOR-CAPAG-027
    pub fn take(&mut self, mut is_published: impl FnMut(usize) -> bool) -> usize {
        while self.taken < SLOTS && is_published(self.ahead(self.taken)) {
            self.taken = self.taken.saturating_add(1);
        }
        self.taken
    }

    /// The slot of the frame at `place` among those taken, from 0; `None` beyond them.
    ///
    /// Implements: TOR-CAPAG-022
    #[must_use]
    pub fn slot(&self, place: usize) -> Option<usize> {
        (place < self.taken).then(|| self.ahead(place))
    }

    /// The first slot taken, which goes back to the kernel; `None` when none is taken.
    ///
    /// Implements: TOR-CAPAG-022
    pub fn give_back(&mut self) -> Option<usize> {
        let slot = self.slot(0)?;
        self.first = self.ahead(1);
        self.taken = self.taken.saturating_sub(1);
        Some(slot)
    }
}

#[cfg(test)]
mod tests;
