// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slots of the ring: whose they are in which order, and a frame in one, its bytes laid out by
//! hand from `linux/if_packet.h` as `tpacket_rcv` fills them (Linux 7.0).

use super::*;

/// The places and marks are those of the C header as libc has them.
#[cfg(target_os = "linux")]
const _: () = {
    use std::mem::offset_of;

    use libc::tpacket2_hdr;

    assert!(offset_of!(tpacket2_hdr, tp_status) == STATUS_AT);
    assert!(offset_of!(tpacket2_hdr, tp_len) == WIRE_BYTES_AT);
    assert!(offset_of!(tpacket2_hdr, tp_snaplen) == HELD_BYTES_AT);
    assert!(offset_of!(tpacket2_hdr, tp_mac) == FRAME_AT_AT);
    assert!(offset_of!(tpacket2_hdr, tp_sec) == SECONDS_AT);
    assert!(offset_of!(tpacket2_hdr, tp_nsec) == NS_AT);
    assert!(offset_of!(tpacket2_hdr, tp_vlan_tci) == TCI_AT);
    assert!(offset_of!(tpacket2_hdr, tp_vlan_tpid) == TPID_AT);
    assert!(libc::TPACKET2_HDRLEN == HEAD_BYTES);
    assert!(libc::TP_STATUS_VLAN_VALID == VLAN_VALID);
    assert!(libc::TP_STATUS_VLAN_TPID_VALID == VLAN_TPID_VALID);
    assert!(libc::TP_STATUS_TS_SOFTWARE == TS_SOFTWARE);
    assert!(libc::TP_STATUS_TS_RAW_HARDWARE == TS_RAW_HARDWARE);
};

/// `TP_STATUS_USER` with `TP_STATUS_CSUM_VALID`, which says nothing of a frame of an End System.
const READY: u32 = 1 | 1 << 7;
/// `TP_STATUS_VLAN_VALID`.
const VLAN_VALID: u32 = 1 << 4;
/// `TP_STATUS_VLAN_TPID_VALID`.
const VLAN_TPID_VALID: u32 = 1 << 6;
/// `TP_STATUS_TS_SOFTWARE`.
const TS_SOFTWARE: u32 = 1 << 29;
/// `TP_STATUS_TS_RAW_HARDWARE`.
const TS_RAW_HARDWARE: u32 = 1 << 31;

/// What the kernel writes into a slot.
struct Filled {
    status: u32,
    wire_bytes: u32,
    delivered_bytes: u32,
    frame_at: u16,
    tci: u16,
    tpid: u16,
}

impl Filled {
    /// A frame of `bytes` bytes, stamped by the card, at byte 66 as Ethernet has it.
    fn whole(bytes: u32) -> Filled {
        Filled {
            status: READY | TS_RAW_HARDWARE,
            wire_bytes: bytes,
            delivered_bytes: bytes,
            frame_at: 66,
            tci: 0,
            tpid: 0,
        }
    }

    /// The slot: `struct tpacket2_hdr` of 32 bytes, the address, then every byte its place.
    fn slot(&self) -> Vec<u8> {
        let mut slot = Vec::new();
        for word in [self.status, self.wire_bytes, self.delivered_bytes] {
            slot.extend(word.to_ne_bytes());
        }
        for half in [self.frame_at, 80] {
            slot.extend(half.to_ne_bytes());
        }
        for word in [3_000_000_000_u32, 999_999_999] {
            slot.extend(word.to_ne_bytes());
        }
        for half in [self.tci, self.tpid, 0, 0] {
            slot.extend(half.to_ne_bytes());
        }
        assert_eq!(slot.len(), 32);
        slot.extend((32..SLOT_BYTES).map(|place| u8::try_from(place % 251).unwrap()));
        slot
    }
}

/// Verifies: TOR-CAPAG-025 (holds), TOR-CAPAG-022 (holds)
#[test]
fn a_frame_is_the_bytes_the_kernel_put_into_its_slot() {
    // The largest is 2048 - 66: above the 1518 of a tagged frame with its tag in it.
    for bytes in [0, 14, 60, 1514, 1518, 1982] {
        let slot = Filled::whole(bytes).slot();
        let frame = frame(&slot).unwrap();
        let end = 66 + usize::try_from(bytes).unwrap();
        assert_eq!(frame.data, &slot[66..end], "{bytes}");
        assert_eq!(frame.wire_bytes, bytes);
        assert_eq!(frame.tag, None);
    }
}

/// Verifies: TOR-CAPAG-016 (holds), TOR-CAPAG-023 (holds)
#[test]
fn the_stamp_is_of_the_kind_the_status_names() {
    let stamp = |bits| {
        let slot = Filled {
            status: READY | bits,
            ..Filled::whole(60)
        }
        .slot();
        frame(&slot).unwrap().stamp
    };
    // The seconds have 32 bits without a sign.
    let ns = 3_000_000_000_999_999_999;
    assert_eq!(stamp(TS_RAW_HARDWARE), Stamp::RawHardware(ns));
    assert_eq!(stamp(TS_SOFTWARE), Stamp::Software(ns));
}

/// Verifies: TOR-CAPAG-016 (fails), TOR-CAPAG-023 (fails)
#[test]
fn a_time_without_a_mark_is_no_stamp() {
    let slot = Filled {
        status: READY,
        ..Filled::whole(60)
    }
    .slot();
    assert_eq!(frame(&slot).unwrap().stamp, Stamp::None);
}

/// The kernel fills no slot so: the first byte that is missing or wrong is an error, not a frame.
///
/// Verifies: TOR-CAPAG-022 (fails), TOR-CAPAG-016 (fails)
#[test]
fn a_slot_cut_short_or_with_a_time_that_is_none_is_an_error() {
    let slot = Filled::whole(60).slot();
    frame(&slot[..66 + 60]).unwrap();
    for length in 0..66 + 60 {
        assert!(frame(&slot[..length]).is_err(), "{length} bytes");
    }
    let mut slot = slot;
    slot[20..24].copy_from_slice(&1_000_000_000_u32.to_ne_bytes());
    let error = frame(&slot).unwrap_err().to_string();
    assert!(error.contains("1000000000 ns"), "{error}");
}

/// Verifies: TOR-CAPAG-026 (holds)
#[test]
fn a_tag_comes_with_its_tpid_where_the_kernel_marks_it() {
    let tag = |status, tpid| {
        let slot = Filled {
            status: READY | status,
            tci: 0xA00B,
            tpid,
            ..Filled::whole(60)
        }
        .slot();
        frame(&slot).unwrap().tag
    };
    let of = |tpid| Some(Tag { tpid, tci: 0xA00B });
    assert_eq!(tag(VLAN_VALID | VLAN_TPID_VALID, 0x8100), of(0x8100));
    assert_eq!(tag(VLAN_VALID | VLAN_TPID_VALID, 0x88A8), of(0x88A8));
    assert_eq!(tag(VLAN_VALID, 0x88A8), of(0x8100));
    assert_eq!(tag(0, 0x88A8), None);
    assert_eq!(tag(VLAN_TPID_VALID, 0x88A8), None);
}

/// Verifies: TOR-CAPAG-022 (fails)
#[test]
fn a_frame_above_the_slot_has_fewer_bytes_than_on_the_wire() {
    let slot = Filled {
        delivered_bytes: 1982,
        ..Filled::whole(2500)
    }
    .slot();
    let frame = frame(&slot).unwrap();
    assert_eq!((frame.wire_bytes, frame.data.len()), (2500, 1982));
}

/// Verifies: TOR-CAPAG-022 (fails)
#[test]
fn a_frame_beyond_its_slot_is_an_error() {
    let wrong = [
        // Its end one byte beyond the slot, its start in the head, its start beyond the slot.
        Filled::whole(1983),
        Filled {
            frame_at: 51,
            ..Filled::whole(60)
        },
        Filled {
            frame_at: 2049,
            ..Filled::whole(0)
        },
        Filled::whole(u32::MAX),
        // More bytes delivered than there were.
        Filled {
            wire_bytes: 59,
            ..Filled::whole(60)
        },
    ];
    for filled in wrong {
        frame(&filled.slot()).unwrap_err();
    }
    frame(&Filled::whole(60).slot()[..31]).unwrap_err();
}

/// A ring whose slots are ready or not, with the turn of the program in it.
struct Ring {
    ready: Vec<bool>,
    turn: Turn,
}

impl Ring {
    fn new() -> Ring {
        Ring {
            ready: vec![false; SLOTS],
            turn: Turn::default(),
        }
    }

    fn take(&mut self) -> usize {
        let ready = &self.ready;
        self.turn.take(|slot| ready[slot])
    }

    /// Gives back `count` slots; the kernel has them then.
    fn give_back(&mut self, count: usize) -> Vec<usize> {
        let mut given = Vec::new();
        for _ in 0..count {
            let slot = self.turn.give_back().unwrap();
            self.ready[slot] = false;
            given.push(slot);
        }
        given
    }
}

/// Verifies: TOR-CAPAG-027 (holds)
#[test]
fn the_take_ends_at_a_slot_reserved_and_not_yet_published() {
    let mut ring = Ring::new();
    assert_eq!(ring.take(), 0);
    ring.ready[..5].fill(true);
    // The kernel still fills slot 3 on one processor and has finished 4 on another.
    ring.ready[3] = false;
    assert_eq!(ring.take(), 3);
    assert_eq!(ring.turn.slot(2), Some(2));
    assert_eq!(ring.turn.slot(3), None);
    ring.ready[3] = true;
    assert_eq!(ring.take(), 5);
}

/// Verifies: TOR-CAPAG-022 (holds), TOR-CAPAG-027 (holds)
#[test]
fn slots_go_back_in_their_order_and_the_next_take_begins_behind_them() {
    let mut ring = Ring::new();
    ring.ready[..5].fill(true);
    assert_eq!(ring.take(), 5);
    assert_eq!(ring.give_back(2), [0, 1]);
    // The frames kept count from 0 again.
    assert_eq!(ring.turn.slot(0), Some(2));
    assert_eq!(ring.turn.slot(3), None);
    assert_eq!(ring.take(), 3);
    assert_eq!(ring.give_back(3), [2, 3, 4]);
    assert_eq!(ring.turn.give_back(), None);
    assert_eq!(ring.take(), 0);
}

/// Verifies: TOR-CAPAG-027 (holds)
#[test]
fn a_take_goes_around_the_end_of_the_ring_and_takes_one_lap_at_most() {
    let mut ring = Ring::new();
    ring.ready.fill(true);
    assert_eq!(ring.take(), SLOTS);
    assert_eq!(ring.turn.slot(SLOTS - 1), Some(SLOTS - 1));
    assert_eq!(ring.turn.slot(SLOTS), None);
    ring.give_back(SLOTS - 1);
    // The last slot is still taken; the kernel has filled the first two again.
    ring.ready[..2].fill(true);
    assert_eq!(ring.take(), 3);
    assert_eq!(ring.turn.slot(1), Some(0));
    assert_eq!(ring.give_back(3), [SLOTS - 1, 0, 1]);
    ring.ready.fill(true);
    assert_eq!(ring.take(), SLOTS);
    assert_eq!(ring.turn.slot(SLOTS - 1), Some(1));
}

/// Verifies: TOR-CAPAG-025 (holds)
#[test]
fn the_ring_has_the_size_the_installation_record_names() {
    assert_eq!(SLOTS * SLOT_BYTES, 67_108_864);
    // What the kernel asks of a ring (`packet_set_ring`): blocks of whole pages, slots that begin
    // at multiples of 16 bytes and fill their block.
    assert_eq!(BLOCK_BYTES % 4096, 0);
    assert_eq!(SLOT_BYTES % 16, 0);
    assert_eq!(BLOCK_BYTES % SLOT_BYTES, 0);
}
