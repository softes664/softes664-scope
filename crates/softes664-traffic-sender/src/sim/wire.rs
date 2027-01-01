// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated way of the frames through a port: the ring of its card, the card, and the cable at its
//! end. A frame gets into the ring in the call that hands it over, and leaves it at its launch time by the
//! clock of the card.
//!
//! The ring is that of igb (`igb_main.c`, `__dev_direct_xmit` in `dev.c`), the launch time that of the
//! I210 (its data sheet, 7.2.2.2.3).

use std::collections::VecDeque;

use softes664_capture_agent::ends::OsError;

use super::os_error;

/// The places of a frame: its launch time takes one (`igb_tx_ctxtdesc`).
const PLACES: u32 = 2;
/// With fewer free places a frame is refused (`igb_xmit_frame_ring`).
const LEAST_FREE: u32 = 4;
/// With fewer free places after a frame the queue is stopped (`DESC_NEEDED`).
const STOPS_BELOW: u32 = 21;
/// With so many it is woken (`TX_WAKE_THRESHOLD`).
const WAKES_AT: u32 = 2 * STOPS_BELOW;
/// From the time when a frame has left until its places are free again: the longest time between two
/// interrupts that igb has by itself (`IGB_4K_ITR`).
const FREED_AFTER_NS: i64 = 250_000;
/// The steps of a launch time (`igb_tx_ctxtdesc`).
const LAUNCH_STEP_NS: i64 = 32;
const SECOND_NS: i64 = 1_000_000_000;
/// What goes over the wire beside the bytes of a frame and its FCS: preamble and gap.
const BETWEEN_BYTES: usize = 20;

/// The frames of a port.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SimWire {
    /// Whether the sockets are open, and whether one of them takes frames with their FCS.
    open: Option<bool>,
    /// What waits in the ring, in the order in which it came.
    ring: VecDeque<Waiting>,
    /// When the places of the frames are freed that have left the ring.
    freed: VecDeque<i64>,
    /// The queue was stopped, as the ring was nearly full; it is woken when there are places again.
    stopped: bool,
    /// The frame that has left the ring and is in the card, as its time came without a link.
    held: Option<Waiting>,
    /// The end of the last frame on the wire.
    free_ns: i64,
    /// Every hand-over, also one that was refused: the time of the frame, and how long before it, by the clock
    /// of the card.
    pub(crate) handed: Vec<(i64, i64)>,
    /// How long before their times those were in the ring that got into it.
    pub(crate) taken: Vec<i64>,
    /// How many different frames were handed over.
    pub(crate) frames: usize,
    /// The bytes of the last one, if it was refused: the same again are that frame.
    refused: Option<Vec<u8>>,
    /// The frames that went out of the card.
    pub(crate) out: Vec<Out>,
    /// The ends of the frames that are on the wire and not counted yet.
    on_wire: VecDeque<i64>,
    /// What the card has counted since its register was read, which clears that (`E1000_GPTC`).
    register: u64,
    /// The sum of the driver, which it tells and which goes on over a restart (`adapter->stats.gptc`).
    pub(crate) counted: u64,
    /// Which frames the system refuses each time, by their place among the different ones.
    pub(crate) refuses: Vec<usize>,
    /// Which the driver drops without a word (`igb_tx_map`, `skb_put_padto` in `igb_xmit_frame`).
    pub(crate) drops: Vec<usize>,
    /// The card takes the first frame whose time comes without a link out of the ring all the same, and
    /// sends it when the link is back.
    pub(crate) holds: bool,
}

/// A frame that waits for its time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    launch_ns: i64,
    bytes: Vec<u8>,
    /// What it takes on the wire, without the FCS that the card makes.
    wire_bytes: usize,
}

/// A frame that went out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Out {
    /// When it left the card, by the raw clock of the machine.
    pub(crate) left_ns: i64,
    /// Its bytes, with the FCS if it was handed over with one.
    pub(crate) bytes: Vec<u8>,
}

/// The ring as the driver has it at a hand-over.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ring {
    pub(super) places: u32,
    /// The port is switched on and the driver says that it has a link.
    pub(super) is_open: bool,
    /// The time of the call, by the clock of the card ...
    pub(super) called_ns: i64,
    /// ... and that at which the frame gets into the ring.
    pub(super) in_ring_ns: i64,
}

/// A time that passes.
#[derive(Debug)]
pub(super) struct Step {
    /// By the oscillator of the machine.
    pub(super) from_ns: i64,
    pub(super) to_ns: i64,
    /// The clock of the card at its end.
    pub(super) card_ns: i64,
    pub(super) is_linked: bool,
    /// The card heeds the launch times.
    pub(super) has_launch_times: bool,
    pub(super) speed_mbps: u32,
}

impl Step {
    /// When a frame with the time `launch_ns` leaves that the card comes to at `at_ns`. The card compares the
    /// part below a second alone: a time that has passed by less than half a second, or is more than
    /// that away, is one that has come.
    fn leaves_ns(&self, at_ns: i64, launch_ns: i64) -> i64 {
        let card_ns = self.card_ns - (self.to_ns - at_ns);
        let told_ns = launch_ns.div_euclid(LAUNCH_STEP_NS) * LAUNCH_STEP_NS;
        let ahead_ns = (told_ns - card_ns).rem_euclid(SECOND_NS);
        if self.has_launch_times && ahead_ns < SECOND_NS / 2 {
            at_ns + ahead_ns
        } else {
            at_ns
        }
    }
}

impl SimWire {
    pub(super) fn open(&mut self, with_wrong_fcs: bool) -> Result<(), OsError> {
        if self.open.is_some() {
            return Err(os_error());
        }
        self.open = Some(with_wrong_fcs);
        Ok(())
    }

    /// The sockets are open.
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The place among the different frames of the one with these `bytes` that is handed over now.
    pub(super) fn place_of(&self, bytes: &[u8]) -> usize {
        self.frames - usize::from(self.refused.as_deref() == Some(bytes))
    }

    /// The places that are free in a ring of `places` (`igb_desc_unused`, which leaves one out).
    fn free_places(&self, places: u32) -> u32 {
        let frames = u32::try_from(self.ring.len() + self.freed.len()).unwrap();
        places - 1 - PLACES * frames
    }

    /// Nothing is in the ring, nor any place still to be freed.
    pub(crate) fn is_empty(&self) -> bool {
        self.ring.is_empty() && self.freed.is_empty()
    }

    /// The card has a frame that has left the ring without a link.
    pub(crate) fn has_held(&self) -> bool {
        self.held.is_some()
    }

    /// A frame is handed over to `ring`, to go out at `launch_ns` of the clock of the card.
    pub(super) fn take(
        &mut self,
        bytes: &[u8],
        wrong_fcs: Option<[u8; 4]>,
        launch_ns: i64,
        ring: Ring,
    ) -> Result<(), OsError> {
        let with_wrong_fcs = self.open.expect("the sockets are open");
        assert!(with_wrong_fcs || wrong_fcs.is_none(), "no socket for it");
        let place = self.place_of(bytes);
        self.frames = place + 1;
        self.handed.push((launch_ns, launch_ns - ring.called_ns));
        self.refused = None;
        let free = self.free_places(ring.places);
        self.stopped &= free < WAKES_AT;
        let is_full = self.stopped || free < LEAST_FREE;
        if !ring.is_open || is_full || self.refuses.contains(&place) {
            self.refused = Some(bytes.to_vec());
            return Err(os_error());
        }
        if self.drops.contains(&place) {
            return Ok(());
        }
        self.taken.push(launch_ns - ring.in_ring_ns);
        let wire_bytes = bytes.len() + 4 + BETWEEN_BYTES;
        let mut bytes = bytes.to_vec();
        bytes.extend(wrong_fcs.into_iter().flatten());
        self.ring.push_back(Waiting {
            launch_ns,
            bytes,
            wire_bytes,
        });
        self.stopped = self.free_places(ring.places) < STOPS_BELOW;
        Ok(())
    }

    /// The driver adds what the card has counted to its sum (`igb_update_stats`).
    pub(super) fn read_register(&mut self) {
        self.counted += std::mem::take(&mut self.register);
    }

    /// The card restarts and forgets what is in it, its register too, and the driver what is in the ring.
    pub(super) fn forget(&mut self) {
        self.held = None;
        self.on_wire.clear();
        self.register = 0;
        self.ring.clear();
        self.freed.clear();
        self.stopped = false;
        self.free_ns = 0;
    }

    /// `frame` leaves at `left_ns`.
    fn send(&mut self, frame: Waiting, left_ns: i64, speed_mbps: u32) {
        let bits = 8 * i64::try_from(frame.wire_bytes).unwrap();
        self.free_ns = left_ns + bits * 1_000 / i64::from(speed_mbps);
        self.on_wire.push_back(self.free_ns);
        self.out.push(Out {
            left_ns,
            bytes: frame.bytes,
        });
    }

    /// The time goes on by `step`. Without a link the first frame of the ring whose time comes stays there,
    /// or is held by the card.
    pub(super) fn pass(&mut self, step: &Step) {
        if step.is_linked
            && let Some(frame) = self.held.take()
        {
            self.send(frame, step.from_ns.max(self.free_ns), step.speed_mbps);
        }
        while let Some(first) = self.ring.front() {
            let left_ns = step.leaves_ns(step.from_ns.max(self.free_ns), first.launch_ns);
            let stays = !step.is_linked && (!self.holds || self.held.is_some());
            if left_ns > step.to_ns || stays {
                break;
            }
            let frame = self.ring.pop_front().unwrap();
            self.freed.push_back(left_ns + FREED_AFTER_NS);
            if step.is_linked {
                self.send(frame, left_ns, step.speed_mbps);
            } else {
                self.held = Some(frame);
            }
        }
        let freed = self.freed.partition_point(|at| *at <= step.to_ns);
        self.freed.drain(..freed);
        let sent = self.on_wire.partition_point(|end| *end <= step.to_ns);
        self.register += self.on_wire.drain(..sent).len() as u64;
    }
}

#[cfg(test)]
mod tests;
