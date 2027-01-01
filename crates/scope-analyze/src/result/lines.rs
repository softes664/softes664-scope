// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The detail lines of a run on one capture before its reasons (TOR-TXCAP-138): the place of each
//! frame of the End System in the schedule, or that it has none; where no placement fits, that of
//! the one that is told (TOR-TXCAP-148).

use std::io::{self, Write};

use crate::checks::{Board, BoardFrame, Certain, Entries, Inputs, Pauses, Placement};
use crate::out::{Hundredths, or_none};

/// Where the ES frames of a run lie in the schedule. The lines are written straight from it.
#[derive(Debug)]
pub(crate) struct Places<'a> {
    /// The ES frames, in file order.
    frames: Vec<BoardFrame<'a>>,
    /// Their places.
    found: Found,
}

/// What a run knows of the places of its frames.
#[derive(Debug)]
enum Found {
    /// Nothing: it ended before a placement was taken.
    Nothing,
    /// Those of its placement.
    Placement(Placement),
    /// Those of the placement that is told, where the one of the run does not fit or none was
    /// taken.
    Told(Placement, Entries),
    /// Those before the first pause of no certain size.
    Several(Certain),
}

impl<'a> Places<'a> {
    /// Those of the run on `inputs`, which are the entries `told` when a placement is told in it.
    pub(crate) fn of(inputs: Inputs<'a>, told: Option<Entries>) -> Places<'a> {
        let placement = inputs.placement;
        Places {
            frames: inputs.board.frames,
            found: match told {
                Some(entries) => Found::Told(placement, entries),
                None => Found::Placement(placement),
            },
        }
    }

    /// Those of the frames `board` of a run that ended before a placement was taken, the places
    /// `certain` known, if there are any.
    pub(crate) fn refused(board: Board<'a>, certain: Option<Certain>) -> Places<'a> {
        Places {
            frames: board.frames,
            found: certain.map_or(Found::Nothing, Found::Several),
        }
    }

    /// Writes the lines.
    ///
    /// # Errors
    /// Those of `out`.
    ///
    /// Implements: TOR-TXCAP-138, TOR-TXCAP-156, TOR-TXCAP-159
    pub(crate) fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let (placement, told) = match &self.found {
            Found::Nothing => (None, None),
            Found::Placement(placement) => (Some(placement), None),
            Found::Told(placement, entries) => (Some(placement), Some(entries)),
            Found::Several(certain) => return self.write_certain(certain, out),
        };
        let fits = match placement {
            Some(Placement::Placed(pauses)) if pauses.fits => {
                return self.write_placed(pauses, out);
            }
            Some(Placement::Placed(_)) => "no",
            Some(Placement::NoFrame | Placement::NotTaken(_)) | None => "none",
        };
        writeln!(out, "placement fits={fits}")?;
        match told {
            Some(entries) => self.write_told(entries, out),
            None => unplaced(self.frames.iter(), out),
        }
    }

    /// The lines of a placement that is told, whose entries are `entries`.
    ///
    /// Implements: TOR-TXCAP-148, TOR-TXCAP-149
    fn write_told(&self, entries: &Entries, out: &mut impl Write) -> io::Result<()> {
        let count = self.frames.len();
        writeln!(out, "part frames={count} openings={}", entries.openings)?;
        let rate = Hundredths(entries.map.rate_hundredths());
        let spread_ns = entries.map.spread().ceil_ns();
        writeln!(
            out,
            "section frames={count} rate_ppb={rate} spread_ns={spread_ns}"
        )?;
        for (frame, named) in self.frames.iter().zip(&entries.frames) {
            let record = frame.record.number;
            match named {
                None => writeln!(out, "stray {record}")?,
                Some(at) => {
                    let (period, entry, delay_ns) = (at.period, at.entry, at.delay_ns);
                    writeln!(out, "frame {record} {period} {entry} {delay_ns}")?;
                }
            }
        }
        for lost in &entries.lost {
            let (period, entry, count) = (lost.period, lost.entry, lost.count);
            let at = or_none(lost.at.as_ref());
            // The frames of a run lie in one part.
            writeln!(out, "lost 1 {period} {entry} {count} {at}")?;
        }
        Ok(())
    }

    /// The lines of the fitting placement `pauses`.
    ///
    /// Implements: TOR-TXCAP-139
    fn write_placed(&self, pauses: &Pauses, out: &mut impl Write) -> io::Result<()> {
        let count = self.frames.len();
        writeln!(out, "placement fits=yes")?;
        writeln!(out, "part frames={count} openings={}", pauses.openings())?;
        let rate = Hundredths(pauses.map.rate_hundredths());
        let spread_ns = pauses.delays.network.spread.ceil_ns();
        writeln!(
            out,
            "section frames={count} rate_ppb={rate} spread_ns={spread_ns}"
        )?;
        for (frame, placed) in self.frames.iter().zip(&pauses.frames) {
            // Both were in range when the frame was placed: always there.
            let period = pauses.period(placed).unwrap_or_default();
            let delay_ns = pauses.delay_ns(placed).unwrap_or_default();
            let (record, entry) = (frame.record.number, placed.entry.index);
            writeln!(out, "frame {record} {period} {entry} {delay_ns}")?;
        }
        Ok(())
    }

    /// The lines of several fitting placements, which agree on the places `certain`.
    ///
    /// Implements: TOR-TXCAP-159
    fn write_certain(&self, certain: &Certain, out: &mut impl Write) -> io::Result<()> {
        let Certain { openings, places } = certain;
        let count = places.len();
        writeln!(out, "placement fits=several")?;
        writeln!(out, "part frames={count} openings={openings}")?;
        writeln!(out, "section frames={count} rate_ppb=none spread_ns=none")?;
        for (frame, (period, entry)) in self.frames.iter().zip(places) {
            writeln!(out, "frame {} {period} {entry} none", frame.record.number)?;
        }
        unplaced(self.frames.iter().skip(count), out)
    }
}

/// Writes that each of `frames` has no place.
///
/// Implements: TOR-TXCAP-138, TOR-TXCAP-156
fn unplaced<'a>(
    frames: impl Iterator<Item = &'a BoardFrame<'a>>,
    out: &mut impl Write,
) -> io::Result<()> {
    for frame in frames {
        writeln!(out, "unplaced {}", frame.record.number)?;
    }
    Ok(())
}
