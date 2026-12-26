// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Checks a file of the capture recorder against the frames that were sent, and measures from the
//! same run how far the card's time stamps are off; the second form measures how far the rate of a
//! card's clock is off. It reads files only.
//!
//! ```text
//! card_check run --recording FILE --status N --sent SCH LOG [--sent SCH LOG]...
//!     [--want-status 0|1] [--config FILE] [--from TAI_NS] [--until TAI_NS]
//!     [--losses N] [--mark K] [--clocks FILE --tx-clock NAME --rx-clock NAME]
//! card_check rate --clocks FILE --ntp FILE [--clock NAME]...
//! ```
//!
//! Exit status: 0 PASS, 1 FAIL, 2 wrong use or an input that cannot be read (the reason is then on
//! standard error and nothing on standard output). A recording that is damaged or not whole is a
//! FAIL. The output has one `KEY VALUE` per line, then a line `fail REASON` for each thing wrong,
//! and last `result PASS` or `result FAIL`. A figure that is not valid is left out, so a script that
//! needs one has to look whether it is there.
//!
//! # `run`: a recording
//!
//! | Option | Value |
//! |---|---|
//! | `--recording` | the recorder's file |
//! | `--status` | the exit status the recorder ended with |
//! | `--sent` | a schedule file and the log `txs` wrote for it (`tools/sender/txs.c`); once per sending, in the order they were sent. `txs` must have ended with exit status 0, since its log does not tell a frame without a stamp from one not sent |
//! | `--want-status` | the exit status expected (0). With 1 the file must have no statistics block, and a last block that is cut is no fault |
//! | `--config` | the recorder's configuration file: the set-up line of the file must hold one of its lines |
//! | `--from` | frames launched before this time may be missing at the start: the last ones before it are recorded without a gap |
//! | `--until` | frames launched after this time may be missing at the end: the first ones after it are recorded without a gap |
//! | `--losses` | link losses expected in the totals (0) |
//! | `--mark` | the one mark of the file stands at the first frame of the K-th `--sent`, with all those losses |
//! | `--clocks` | the readings of the clocks, below; without it no time is compared |
//! | `--tx-clock`, `--rx-clock` | the names there of the clock of the sending and of the recording port |
//!
//! Times of `--from` and `--until` are launch times as in the log of `txs`: ns of `CLOCK_TAI`.
//!
//! PASS: the recorder ended as expected; its file is whole, without a dropped or damaged frame and
//! with the losses expected; the set-up line names the card and mode adapter; the stamps rise; every
//! frame sent is in the file once, byte for byte and in order, and nothing else is; and, with
//! `--clocks`, the figure is valid and below 1 ms.
//!
//! | Key | Value |
//! |---|---|
//! | `card`, `set_up` | what the file says of the card, and its set-up line |
//! | `frames_sent`, `frames_recorded`, `frames_matched` | their numbers; matched are those in order |
//! | `frames_missing`, `frames_twice`, `frames_changed`, `frames_foreign`, `frames_out_of_order` | what is wrong with the others |
//! | `frames_outside` | not recorded, and allowed so by `--from` or `--until` |
//! | `card_drops`, `socket_drops`, `link_losses`, `damaged_frames` | the totals of the file, `-` where it gives none |
//! | `mark` | per mark: the number of its frame in the file, counted from 1, and the losses |
//! | `tx_stamps` | frames matched that have a transmit stamp |
//! | `outside_bursts`, `outside_bursts_stamped` | frames matched that are no part of a burst, and those of them with a transmit stamp |
//! | `stamp_acc_ns` | **the figure**: the largest absolute difference, receive stamp less transmit stamp |
//! | `difference_min_ns`, `difference_median_ns`, `difference_max_ns` | the least, the middle and the greatest difference, with their sign; the median is the constant part |
//! | `spread_ns` | the largest spread within one second: greatest less least distance from the line fitted through the differences of that second |
//! | `reading_error_ns` | half the widest sample of either clock, both added; it is in the figure |
//! | `reading_bend_ns` | the largest distance of a reading from the line between its two neighbours; it is in the figure |
//! | `system_step_ns` | the largest step of the system clock between two readings |
//! | `launch_frames`, `launch_difference_min_ns`, `launch_difference_max_ns` | frames without a transmit stamp, and their receive stamp less their launch time; never in the figure |
//!
//! A frame belongs to a burst when it starts less than 0.5 ms from a neighbour in its schedule: the
//! sending card stamps one frame at a time and leaves the next one out. The figure is valid when at
//! least 90 % of the frames outside the bursts have a transmit stamp, each frame with one has a
//! reading of both clocks at most 2 s before it and at most 2 s after it, no clock went back, and the
//! system clock made no step above 1 ms.
//!
//! The transmit stamp and the launch time are in the clock of the sending port, the receive stamp in
//! that of the recording port. Each is brought to the system clock by the line between the two
//! readings around it.
//!
//! # `rate`: the clocks of the cards
//!
//! The rate of each clock of the file against the system clock, over every stretch of one hour. A
//! stretch counts when the time service said it was synchronised from its beginning to its end
//! and the system clock made no step above 1 ms; three such hours one after another or apart are
//! needed, so the readings go on for some minutes more than three hours. PASS: every clock has them,
//! none jumped, and no rate is above 100000 ppb, the most the recorder's configuration file can say.
//! With `--clock` that clock has to be among the readings, however many others there are: the
//! program that reads them prints nothing for one that it cannot read.
//!
//! | Key | Value |
//! |---|---|
//! | `readings NAME`, `reading_width_max_ns NAME` | the readings of the clock and the widest sample |
//! | `hours NAME` | hours that count and do not overlap |
//! | `rate_min_ppb NAME`, `rate_max_ppb NAME` | the least and the greatest rate, with their sign |
//! | `timebase_ppb NAME` | **the figure**: the largest absolute rate |
//! | `reference_offset_max_ns NAME` | the largest offset the time service reported in the hours that count |
//! | `reference_error_ppb NAME` | the error of the system clock's own rate, by these offsets: the greatest less the least in a stretch, over its length; it is not added to the figure |
//!
//! # The readings of the clocks
//!
//! `--clocks` is what `tools/sender/clocks.c` prints, a line per clock and reading, once a second:
//!
//! ```text
//! NAME SYSTEM_NS OFFSET_NS WIDTH_NS STEP_NS
//! ```
//!
//! - `NAME`: the clock, a word without white space (the name of its port);
//! - `SYSTEM_NS`: the system clock (`CLOCK_REALTIME`) at the reading, ns: the middle of the sample;
//! - `OFFSET_NS`: the clock less the system clock then, ns, with its sign;
//! - `WIDTH_NS`: the width of the sample, ns: from the system time before it to the one after it;
//! - `STEP_NS`: the system clock less the monotonic one (`CLOCK_MONOTONIC`) then, ns. It changes only
//!   when the system clock is set.
//!
//! All are decimal whole numbers with blanks between them (`printf("%s %lld %lld %lld %lld\n", ...)`).
//! The lines of the clocks may come in any order among each other. An empty line and one that begins
//! with `#` are passed over; any other line is an error.
//!
//! `--ntp` is the log of the time service, a line at least every two minutes:
//!
//! ```text
//! SYSTEM_NS SYNCHRONISED OFFSET_NS
//! ```
//!
//! - `SYSTEM_NS`: the system clock (`date +%s%N`);
//! - `SYNCHRONISED`: `1` when the service says that it is synchronised, else `0`;
//! - `OFFSET_NS`: the offset of the system clock it reports, ns, a decimal whole number with its
//!   sign; `-` in a line with `0`.

use std::ffi::OsString;
use std::process::ExitCode;

mod args;
mod clocks;
mod figure;
mod matching;
mod rate;
mod recording;
mod report;
mod run;
mod sent;

use args::Command;
use report::Report;

const USAGE: &str = "usage: card_check run --recording FILE --status N --sent SCH LOG \
                     [--sent SCH LOG]... [--want-status 0|1] [--config FILE] [--from TAI_NS] \
                     [--until TAI_NS] [--losses N] [--mark K] \
                     [--clocks FILE --tx-clock NAME --rx-clock NAME] \
                     | card_check rate --clocks FILE --ntp FILE [--clock NAME]...";

/// Exit status of a check that failed.
const FAILED: u8 = 1;
/// Exit status of wrong use and of an input that cannot be read.
const UNUSABLE: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match check(&args) {
        Ok(report) => {
            print!("{report}");
            if report.passed() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(FAILED)
            }
        }
        Err(why) => {
            eprintln!("card_check: {why}");
            ExitCode::from(UNUSABLE)
        }
    }
}

/// Runs the command line `args` (without the program name); the error says what is wrong with it or
/// with an input.
fn check(args: &[OsString]) -> Result<Report, String> {
    match args::parse(args).map_err(|why| format!("{why}\n{USAGE}"))? {
        Command::Run(options) => run::check(&options),
        Command::Rate {
            clocks,
            ntp,
            wanted,
        } => rate::check(&clocks, &ntp, &wanted),
    }
}

#[cfg(test)]
mod tests;
