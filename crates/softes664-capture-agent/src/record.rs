// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A recording from the request to its end: the passes that take the frames from the socket and
//! write them to the output file, the reads that count what is not in the file, and the one way out.
//!
//! Input: the request, the system, the output file. Output: the capture and the end of the run.
//!
//! One thread does everything. A pass counts the frames that wait, reads the loss count, both once
//! more when it finds a loss, and only then writes them: so a frame from before a loss is written
//! before its mark (TOR-CAPAG-027). In mode adapter the readings of the clock of the card go into
//! the file between the frames of two passes, each when no frame from before it can come any more
//! (TOR-CAPAG-036). Whatever fails after the set-up is an abort, which leaves the frames before it
//! and no statistics block, unless the file cannot be cut back to take that block off again.
//!
//! (TOR-CAPAG-001, 003 to 005, 012, 016, 018 to 023, 027 to 030, 032 to 036, 046.)

use std::path::Path;

use crate::clock::{CardClock, read_at_once};
use crate::damage::LossWindows;
use crate::driver::KnownDriver;
use crate::drops::Drops;
use crate::ends::{Abort, End, OsError};
use crate::losses::Losses;
use crate::output::Output;
use crate::pcapng::{self, Packet, Totals};
use crate::readings::Readings;
use crate::request::{Mode, Request};
use crate::setup::{self, Recording};
use crate::system::{Refresh, Stamp, System};

/// The longest wait for a frame, in ms (TOR-CAPAG-027: at most 5 ms).
const WAIT_MS: u32 = 4;
/// The bytes after which a pass writes what it has and looks whether a read is due, so that a
/// whole ring does not hold the reads up.
const PART_BYTES: usize = 1_048_576;
/// The time after which the drops of the socket are read again (TOR-CAPAG-019: at most 60 s).
const DROPS_EVERY_NS: u64 = 10_000_000_000;
/// The time after which the counters and the clock of the card are read again (TOR-CAPAG-028,
/// TOR-CAPAG-032: at most 500 ms).
const CARD_EVERY_NS: u64 = 250_000_000;
/// How long after the last read of the drops the end read is made (TOR-CAPAG-020), far longer
/// than the card takes to count a frame it dropped.
const END_READ_AFTER_NS: u64 = 1_000_000_000;

/// Runs the recorder: the set-up, then the recording until the stop request or an abort.
///
/// Implements: TOR-CAPAG-001, TOR-CAPAG-003, TOR-CAPAG-004, TOR-CAPAG-005
pub fn run(request: &Request, system: &mut impl System, output: &mut impl Output) -> End {
    let recording = match setup::make(request, system, output) {
        Ok(recording) => recording,
        Err(cause) => return End::Refused(cause),
    };
    let mut file = CaptureFile {
        output,
        path: &request.output,
        bytes: 0,
        cut_at: None,
        closed: false,
    };
    match write_capture(recording, system, &mut file) {
        Ok(()) => End::Recorded,
        Err(cause) => {
            file.give_up();
            End::Aborted(cause)
        }
    }
}

/// Writes the whole capture and closes it.
///
/// Implements: TOR-CAPAG-005, TOR-CAPAG-012, TOR-CAPAG-033, TOR-CAPAG-036
fn write_capture(
    recording: Recording,
    system: &mut impl System,
    file: &mut CaptureFile<'_, impl Output>,
) -> Result<(), Abort> {
    file.append(&recording.first_blocks)?;
    let mut window = Window {
        mode: recording.mode,
        driver: recording.driver,
        drops: recording.drops,
        losses: recording.losses,
        windows: recording.windows,
        clock: recording.clock,
        // The boot can be known in mode host too, which has neither.
        readings: recording
            .clock
            .and(recording.boot)
            .map(|boot| Readings::new(boot, recording.carrier_absent)),
        drops_read_ns: system.now_ns(),
        counters_read_ns: recording.start_read_ns,
        clock_read_ns: None,
        carrier: false,
        stopping: false,
        frames: 0,
        stamp_ns: 0,
        system,
        file,
    };
    window.read_clock_first()?;
    while !window.pass()? {}
    let totals = window.end()?;
    file.finish(&pcapng::statistics(&totals)?)
}

/// The output file during the recording window.
struct CaptureFile<'a, O> {
    output: &'a mut O,
    /// Its path, for the line of an abort.
    path: &'a Path,
    /// The bytes written.
    bytes: u64,
    /// Its length before the statistics block, once that block is begun.
    cut_at: Option<u64>,
    /// Whether the close was called.
    closed: bool,
}

impl<O: Output> CaptureFile<'_, O> {
    /// Writes `bytes` at the end.
    ///
    /// Implements: TOR-CAPAG-033
    fn append(&mut self, bytes: &[u8]) -> Result<(), Abort> {
        let answer = self.output.append(bytes);
        self.checked("write of", answer)?;
        // A slice is shorter than 2^63 bytes, and no storage holds 2^64.
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.bytes = self.bytes.saturating_add(count);
        Ok(())
    }

    /// Ends a whole capture: everything before the statistics block is in the storage before that
    /// block is written, so a file with the block has all of it.
    ///
    /// Implements: TOR-CAPAG-005, TOR-CAPAG-033
    fn finish(&mut self, statistics: &[u8]) -> Result<(), Abort> {
        self.sync()?;
        self.cut_at = Some(self.bytes);
        self.append(statistics)?;
        self.sync()?;
        self.closed = true;
        let answer = self.output.close();
        self.checked("close of", answer)
    }

    /// The one way out of an abort: no statistics block stays, and the file is closed. What fails
    /// here changes nothing, the abort has its cause already.
    ///
    /// Implements: TOR-CAPAG-004, TOR-CAPAG-005, TOR-CAPAG-033
    fn give_up(&mut self) {
        if let Some(bytes) = self.cut_at {
            let _ = self.output.cut_back(bytes);
        }
        if !self.closed {
            self.closed = true;
            let _ = self.output.close();
        }
    }

    /// Brings what is written to the storage.
    ///
    /// Implements: TOR-CAPAG-033
    fn sync(&mut self) -> Result<(), Abort> {
        let answer = self.output.sync();
        self.checked("sync of", answer)
    }

    /// The abort for an error of the step `what`.
    ///
    /// Implements: TOR-CAPAG-033
    fn checked(&self, what: &str, answer: std::io::Result<()>) -> Result<(), Abort> {
        answer.map_err(|error| Abort::Output(OsError::of_file(what, self.path, &error)))
    }
}

/// The recording window: what the passes carry on from one to the next.
struct Window<'a, 'f, S, O> {
    system: &'a mut S,
    file: &'a mut CaptureFile<'f, O>,
    /// The stamp every frame must have.
    mode: Mode,
    /// The driver of the card.
    driver: KnownDriver,
    drops: Drops,
    losses: Losses,
    windows: LossWindows,
    /// None in mode host.
    clock: Option<CardClock>,
    /// None in mode host.
    readings: Option<Readings>,
    /// The clock after the last read of the drops, or at the begin of the window.
    drops_read_ns: u64,
    /// The clock before the last read of the counters of the card, from which the next is due. A
    /// read with the carrier that was not fresh does not move it, so that the next pass reads again.
    counters_read_ns: u64,
    /// The clock before the last good read of the clock of the card in the window; `None` before the
    /// first, which is due at once.
    clock_read_ns: Option<u64>,
    /// Whether the carrier was present in this pass.
    carrier: bool,
    /// Whether the stop request was found.
    stopping: bool,
    /// The frames written.
    frames: u64,
    /// The stamp of the last of them.
    stamp_ns: u64,
}

impl<S: System, O: Output> Window<'_, '_, S, O> {
    /// Makes the first reading of the clock of the card, before any frame is taken, unless the stop
    /// request has come. Nothing in mode host.
    ///
    /// Implements: TOR-CAPAG-036
    fn read_clock_first(&mut self) -> Result<(), Abort> {
        if self.clock.is_some() && !self.system.stop_requested().map_err(Abort::Unread)? {
            self.read_clock()?;
        }
        Ok(())
    }

    /// Makes one pass. Returns whether it was the last one: the first that finds the stop request,
    /// but not before every reading of the clock is in the file. The request is looked for before the
    /// frames are counted, so the pass that finds it takes every frame that came before it. The
    /// frames of a second look, made where the first found a loss, belong to the same take, which
    /// began with the first look.
    ///
    /// Implements: TOR-CAPAG-018, TOR-CAPAG-019, TOR-CAPAG-021, TOR-CAPAG-027, TOR-CAPAG-032,
    /// TOR-CAPAG-035, TOR-CAPAG-036, TOR-CAPAG-046
    fn pass(&mut self) -> Result<bool, Abort> {
        let was_stopping = self.stopping;
        self.stopping = self.system.stop_requested().map_err(Abort::Unread)?;
        if self.stopping
            && !was_stopping
            && let Some(clock) = &mut self.clock
        {
            clock.stop(self.system.now_ns())?;
        }
        // The begin of the take, which only the readings need.
        let take_ns = match self.readings {
            Some(_) => self.system.raw_ns().map_err(Abort::Unread)?,
            None => 0,
        };
        let mut ready = self.system.ready();
        let link = self.system.link().map_err(Abort::Unread)?;
        let raised = self.losses.pass(&link, || {
            ready = self.system.ready();
            self.system.link().map_err(Abort::Unread)
        })?;
        // The first read is the one that found the loss; the second had the carrier absent as well.
        self.windows.pass(&link, raised);
        self.carrier = link.carrier;
        if !link.carrier {
            self.note_absent_carrier();
        }
        self.write_frames(ready)?;
        self.write_readings(take_ns)?;
        let is_over = |readings: &Readings| readings.end_with(take_ns);
        if self.stopping && self.readings.as_ref().is_none_or(is_over) {
            self.read_drops()?;
            return Ok(true);
        }
        self.read_due()?;
        if ready == 0 {
            self.system.wait(WAIT_MS).map_err(Abort::Socket)?;
        }
        Ok(false)
    }

    /// Writes the `ready` frames of the pass, part by part, with the reads that fall due between.
    ///
    /// Implements: TOR-CAPAG-019, TOR-CAPAG-022, TOR-CAPAG-028, TOR-CAPAG-032
    fn write_frames(&mut self, ready: usize) -> Result<(), Abort> {
        let mut left = ready;
        while left > 0 {
            left = left.saturating_sub(self.write_part(left)?);
            if left > 0 {
                self.read_due()?;
            }
        }
        Ok(())
    }

    /// Writes the readings of the clock of the card that go behind the frames of the take begun at
    /// `take_ns`, in one write.
    ///
    /// Implements: TOR-CAPAG-036
    fn write_readings(&mut self, take_ns: u64) -> Result<(), Abort> {
        let mut blocks = Vec::new();
        if let Some(readings) = &mut self.readings {
            while let Some(block) = readings.next_due(take_ns) {
                blocks.extend(pcapng::clock_block(&block)?);
            }
        }
        if blocks.is_empty() {
            return Ok(());
        }
        self.file.append(&blocks)
    }

    /// Notes for the next reading of the clock of the card that the carrier was absent.
    ///
    /// Implements: TOR-CAPAG-035
    fn note_absent_carrier(&mut self) {
        if let Some(readings) = &mut self.readings {
            readings.carrier_absent();
        }
    }

    /// Writes the next frames, at most `most` and at most the one that fills the part, and gives
    /// their slots back. Returns their number. The frames before one that aborts are written.
    ///
    /// Implements: TOR-CAPAG-004, TOR-CAPAG-022
    fn write_part(&mut self, most: usize) -> Result<usize, Abort> {
        let mut blocks = Vec::new();
        let mut count = 0;
        while count < most && blocks.len() < PART_BYTES {
            if let Err(cause) = self.add_frame(count, &mut blocks) {
                // The frame is the first cause, whatever becomes of this write.
                let _ = self.file.append(&blocks);
                return Err(cause);
            }
            count = count.saturating_add(1);
        }
        self.file.append(&blocks)?;
        self.system.release(count);
        Ok(count)
    }

    /// Appends the block of the waiting frame at `place` to `blocks`, or nothing when it aborts.
    ///
    /// Implements: TOR-CAPAG-016, TOR-CAPAG-022, TOR-CAPAG-023, TOR-CAPAG-029
    fn add_frame(&mut self, place: usize, blocks: &mut Vec<u8>) -> Result<(), Abort> {
        let number = self.frames.saturating_add(1);
        let frame = self
            .system
            .frame(place)
            .map_err(|error| Abort::FrameUnread {
                frame: number,
                error,
            })?;
        let delivered_bytes = u32::try_from(frame.data.len()).unwrap_or(u32::MAX);
        if delivered_bytes != frame.wire_bytes {
            return Err(Abort::FrameCut {
                frame: number,
                wire_bytes: frame.wire_bytes,
                delivered_bytes,
            });
        }
        let stamp_ns = match (self.mode, frame.stamp) {
            (Mode::Adapter, Stamp::RawHardware(ns)) | (Mode::Host, Stamp::Software(ns)) => ns,
            (mode, _) => {
                return Err(Abort::NoStamp {
                    frame: number,
                    mode,
                });
            }
        };
        let packet = Packet {
            number,
            stamp_ns,
            tag: frame.tag,
            data: frame.data,
            losses: self.losses.mark(number)?,
        };
        pcapng::enhanced_packet(&packet, blocks)?;
        self.frames = number;
        self.stamp_ns = stamp_ns;
        Ok(())
    }

    /// Makes the reads whose time has come; none of the clock of the card once the stop request was
    /// found.
    ///
    /// Implements: TOR-CAPAG-019, TOR-CAPAG-028, TOR-CAPAG-032, TOR-CAPAG-036
    fn read_due(&mut self) -> Result<(), Abort> {
        let now_ns = self.system.now_ns();
        if let Some(clock) = &mut self.clock {
            clock.look(now_ns);
        }
        if now_ns.saturating_sub(self.drops_read_ns) >= DROPS_EVERY_NS {
            self.read_drops()?;
        }
        if now_ns.saturating_sub(self.counters_read_ns) >= CARD_EVERY_NS {
            self.read_counters()?;
        }
        let clock_is_due = self
            .clock_read_ns
            .is_none_or(|read_ns| now_ns.saturating_sub(read_ns) >= CARD_EVERY_NS);
        if clock_is_due && !self.stopping {
            self.read_clock()?;
        }
        Ok(())
    }

    /// Reads the drops of the socket and the error it holds.
    ///
    /// Implements: TOR-CAPAG-019, TOR-CAPAG-021
    fn read_drops(&mut self) -> Result<(), Abort> {
        let before_ns = self.system.now_ns();
        let drops = self.system.drops().map_err(Abort::Unread)?;
        let after_ns = self.system.now_ns();
        self.drops.read(drops, before_ns, after_ns)?;
        self.drops_read_ns = after_ns;
        self.system.socket_error().map_err(Abort::Socket)
    }

    /// Reads the counters of the card; without the carrier, when they are not fresh, only the count
    /// of transmit timeouts. A read that was not fresh is made again in the next pass.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-028, TOR-CAPAG-032, TOR-CAPAG-034,
    /// TOR-CAPAG-035
    fn read_counters(&mut self) -> Result<(), Abort> {
        let before_ns = self.system.now_ns();
        if self.carrier {
            let card = self.system.card(self.driver).map_err(Abort::Unread)?;
            self.losses.card(&card.link)?;
            self.check_tx_timeouts(card.tx_timeouts)?;
            self.windows.card(&card)?;
            if card.refresh == Refresh::NoCarrier {
                self.note_absent_carrier();
            }
            if card.refresh != Refresh::Done {
                return Ok(());
            }
        } else if self.clock.is_some() {
            let count = self
                .system
                .tx_timeouts(self.driver)
                .map_err(Abort::Unread)?;
            self.check_tx_timeouts(count)?;
        }
        self.counters_read_ns = before_ns;
        Ok(())
    }

    /// Reads the clock of the card in mode adapter, again in the next pass when no sample was good.
    ///
    /// Implements: TOR-CAPAG-032, TOR-CAPAG-036
    fn read_clock(&mut self) -> Result<(), Abort> {
        if let Some(clock) = &mut self.clock {
            let before_ns = self.system.now_ns();
            let answer = self.system.clock();
            if let Some(reading) = clock.read(answer, before_ns, self.system.now_ns())? {
                self.clock_read_ns = Some(before_ns);
                if let Some(readings) = &mut self.readings {
                    readings.made(reading);
                }
            }
        }
        Ok(())
    }

    /// Compares the count of transmit timeouts with that of the start read, in mode adapter.
    ///
    /// Implements: TOR-CAPAG-032
    fn check_tx_timeouts(&self, count: u64) -> Result<(), Abort> {
        self.clock
            .as_ref()
            .map_or(Ok(()), |clock| clock.tx_timeouts(count))
    }

    /// Makes the end read after the last pass and gives the totals.
    ///
    /// Implements: TOR-CAPAG-018, TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-030, TOR-CAPAG-032,
    /// TOR-CAPAG-034
    fn end(mut self) -> Result<Totals, Abort> {
        let end_read_ns = self.drops_read_ns.saturating_add(END_READ_AFTER_NS);
        loop {
            let left_ns = end_read_ns.saturating_sub(self.system.now_ns());
            if left_ns == 0 {
                break;
            }
            self.system.sleep_ns(left_ns);
        }
        let card = self.system.card(self.driver).map_err(Abort::Unread)?;
        let raised = self.losses.end(&card.link)?;
        self.check_tx_timeouts(card.tx_timeouts)?;
        let of_card = self.windows.end(&card, raised)?;
        if let Some(clock) = &mut self.clock {
            let reading =
                read_at_once(self.driver, || self.system.clock()).map_err(Abort::Unread)?;
            clock.follow(reading)?;
        }
        self.system.socket_error().map_err(Abort::Socket)?;
        Ok(Totals {
            stamp_ns: self.stamp_ns,
            card_drops: of_card.drops,
            socket_drops: self.drops.sum(),
            losses: self.losses.total()?,
            damaged: of_card.damaged,
        })
    }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times and numbers of the frames"
)]
mod tests;
