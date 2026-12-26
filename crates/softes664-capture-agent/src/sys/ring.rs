// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The memory of the ring, shared with the kernel (TOR-CAPAG-022, 025, 027).
//!
//! A slot belongs to the kernel until its status word says otherwise, and to the program from then
//! on until it writes 0 there. The kernel writes the status last, so a load that acquires it sees
//! the whole frame; the program stores it with release, so that no read of the frame comes later.
//! No reference to the memory of a slot exists while the kernel may write to it, but for that word.
//! `unsafe` is in `map`, `slot`, `status`, `take`, `frame` and `drop`.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::ends::OsError;
use crate::slots::{self, SLOT_BYTES, SLOTS, Turn};
use crate::system::Frame;

/// `TP_STATUS_KERNEL`: the slot belongs to the kernel.
const STATUS_KERNEL: u32 = 0;
/// `TP_STATUS_USER`: the bit of a slot that belongs to the program.
const STATUS_USER: u32 = 1;
const _: () = {
    assert!(libc::TP_STATUS_KERNEL == STATUS_KERNEL);
    assert!(libc::TP_STATUS_USER == STATUS_USER);
};
/// The size of the ring.
const RING_BYTES: usize = SLOTS * SLOT_BYTES;

/// The ring of a socket, mapped.
#[derive(Debug)]
pub(super) struct Ring {
    /// The first of [`RING_BYTES`] bytes.
    memory: NonNull<u8>,
    turn: Turn,
}

impl Ring {
    /// Maps the ring that `socket` has.
    ///
    /// Implements: TOR-CAPAG-025
    #[expect(unsafe_code, reason = "std maps no memory")]
    pub(super) fn map(socket: &OwnedFd) -> io::Result<Ring> {
        // SAFETY: the kernel chooses the place, so no memory of the program is touched. It maps the
        // ring only when the size is that of the ring made.
        let memory = unsafe {
            libc::mmap(
                ptr::null_mut(),
                RING_BYTES,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                socket.as_raw_fd(),
                0,
            )
        };
        if memory == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let memory = NonNull::new(memory.cast()).ok_or_else(|| io::Error::other("no memory"))?;
        Ok(Ring {
            memory,
            turn: Turn::default(),
        })
    }

    /// The first byte of `slot`, a slot of the ring.
    ///
    /// Implements: TOR-CAPAG-022
    #[expect(unsafe_code, reason = "the ring is memory outside every Rust object")]
    fn slot(&self, slot: usize) -> NonNull<u8> {
        let place = (slot % SLOTS).saturating_mul(SLOT_BYTES);
        // SAFETY: `slot % SLOTS` is below `SLOTS`, so nothing saturates and the place lies within
        // the `RING_BYTES` bytes mapped, which are fewer than `isize::MAX`.
        unsafe { self.memory.add(place) }
    }

    /// The status word of `slot`, its first 4 bytes.
    ///
    /// Implements: TOR-CAPAG-022, TOR-CAPAG-027
    #[expect(unsafe_code, reason = "the kernel writes the word at the same time")]
    fn status(&self, slot: usize) -> &AtomicU32 {
        let word = self.slot(slot).cast::<AtomicU32>();
        // SAFETY: the word lies within the mapped memory, which lives as long as `self`, and at a
        // multiple of `SLOT_BYTES` from the begin of a page, so it is aligned. Program and kernel
        // both use it only as one whole word, the program always as an atomic one while the kernel
        // may write to it.
        unsafe { word.as_ref() }
    }

    /// Takes the frames that wait, in the order of their slots, at most one lap; how many are taken.
    ///
    /// Implements: TOR-CAPAG-022, TOR-CAPAG-027
    pub(super) fn take(&mut self) -> usize {
        let mut turn = std::mem::take(&mut self.turn);
        let taken = turn.take(|slot| self.status(slot).load(Ordering::Acquire) & STATUS_USER != 0);
        self.turn = turn;
        taken
    }

    /// The frame at `place` among those taken, from 0.
    ///
    /// Implements: TOR-CAPAG-022
    #[expect(unsafe_code, reason = "the ring is memory outside every Rust object")]
    pub(super) fn frame(&self, place: usize) -> Result<Frame<'_>, OsError> {
        let slot = self.turn.slot(place).ok_or_else(|| OsError {
            what: "ring".to_owned(),
            why: format!("there is no frame {place}"),
        })?;
        // SAFETY: the slot lies within the mapped memory. `Turn` counts only slots whose status an
        // acquiring load has found to be the program's, so the kernel has written it whole and does
        // not write to it before `release` gives it back, which needs `&mut self` and so ends the
        // borrow of this slice first.
        let bytes = unsafe { std::slice::from_raw_parts(self.slot(slot).as_ptr(), SLOT_BYTES) };
        slots::frame(bytes)
    }

    /// Gives the slots of the first `count` frames taken back to the kernel.
    ///
    /// Implements: TOR-CAPAG-022
    pub(super) fn release(&mut self, count: usize) {
        for _ in 0..count {
            let Some(slot) = self.turn.give_back() else {
                return;
            };
            self.status(slot).store(STATUS_KERNEL, Ordering::Release);
        }
    }
}

impl Drop for Ring {
    #[expect(unsafe_code, reason = "std unmaps no memory")]
    fn drop(&mut self) {
        // SAFETY: the memory was mapped with this size by `map` and nowhere unmapped; every
        // reference into it borrowed `self`, so none is left.
        // A failure would leave the memory mapped until the end of the program and nothing else.
        let _ = unsafe { libc::munmap(self.memory.as_ptr().cast(), RING_BYTES) };
    }
}
