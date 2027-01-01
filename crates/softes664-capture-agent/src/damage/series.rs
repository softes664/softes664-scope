// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Random recordings, judged by TOR-CAPAG-027 to 030, 034 and 046 taken word by word, and by where
//! the losses really were.
//!
//! The judge (`expected`) keeps every read of a recording and looks each loss, window and frame up
//! in the whole list. It calls nothing of the modules it judges. A failure prints the recording.
//!
//! The link of a recording is one as [`Bench::happen`] makes it: the last frame of before a loss is
//! in the socket when the count rises, and a link that is back while the system shows no carrier yet
//! was away for more than 200 ms. The place of a mark is right as far as that holds of a real one.
//! One case the four conditions of 046 do not see is not judged by where the losses were: a link
//! that is back within 200 ms, whose first frames the second look takes, and that is lost again
//! after the second read of the count and before that of the carrier ([`Recording::hidden_return`]).

use super::*;
use crate::losses::Losses;
use crate::test_util::Random;

const MS: u64 = 1_000_000;
const SECOND_NS: u64 = 1_000 * MS;
const RECORDINGS: u32 = 30_000;

/// What happens in the window, in this order.
#[derive(Debug)]
enum Step {
    /// A pass that took `frames` in all and made one read, or two where the first one found a loss.
    Pass {
        read: LinkRead,
        again: Option<LinkRead>,
        frames: usize,
    },
    /// A read of the counters.
    Card(CardRead),
}

#[derive(Debug)]
struct Recording {
    start: CardRead,
    steps: Vec<Step>,
    end: CardRead,
    /// How many frames of the recording came before each loss.
    losses_behind: Vec<usize>,
    /// Whether a second look took frames of after a return that neither of its reads can show.
    hidden_return: bool,
}

/// What a recording gives: the N of each frame written and the totals. `A` is the abort, or those of
/// which one has to come.
#[derive(Debug, PartialEq, Eq)]
struct Outcome<A> {
    marks: Vec<u32>,
    ended: Result<Ended, A>,
}

#[derive(Debug, PartialEq, Eq)]
struct Ended {
    losses: u32,
    card: CardTotals,
}

/// The host, the card and the link while a random recording is made.
#[expect(
    clippy::struct_excessive_bools,
    reason = "states of the link that change each by itself"
)]
struct Bench {
    random: Random,
    now_ns: u64,
    count: u64,
    carrier: bool,
    counters: [u64; 4],
    /// Whether frames arrive.
    flows: bool,
    /// Whether the next return shows in the carrier only some time after the first frame.
    shows_late: bool,
    lost_ns: u64,
    /// The frames that arrived, and those of them not taken yet.
    arrived: usize,
    waiting: usize,
    /// The count after each loss and the frames that arrived before it.
    lost: Vec<(u64, usize)>,
    loss_percent: u64,
    /// How many of 100 losses last longer than 200 ms.
    long_percent: u64,
    hidden_return: bool,
}

impl Bench {
    /// Lets the time of one call pass.
    fn call(&mut self) -> u64 {
        let ns = self.random.one_of(&[0, 0, 0, 1, MS, 5 * MS]);
        self.pass(ns)
    }

    /// Lets `ns` pass, in which something may happen.
    fn pass(&mut self, ns: u64) -> u64 {
        self.now_ns += ns / 2;
        self.happen();
        self.now_ns += ns - ns / 2;
        self.now_ns
    }

    /// Frames, a loss or a return, as the link has it.
    fn happen(&mut self) {
        if self.flows {
            self.arrive();
            if !self.carrier {
                self.carrier = self.random.chance(30);
            } else if self.random.chance(self.loss_percent) {
                self.lose();
                if self.random.chance(50) {
                    self.happen();
                }
            }
        } else if self.shows_late {
            if self.now_ns > self.lost_ns + 200 * MS && self.random.chance(50) {
                self.flows = true;
                self.arrive();
            }
        } else if self.random.chance(60) {
            (self.flows, self.carrier) = (true, true);
            self.arrive();
            // It can go again before anybody looks.
            if self.random.chance(85) {
                self.lose();
            }
        }
    }

    fn lose(&mut self) {
        self.count += 1;
        self.lost.push((self.count, self.arrived));
        (self.flows, self.carrier) = (false, false);
        self.lost_ns = self.now_ns;
        self.shows_late = self.random.chance(self.long_percent);
    }

    fn arrive(&mut self) {
        let frames = self.random.one_of(&[0, 0, 0, 1, 2]);
        self.arrived += frames;
        self.waiting += frames;
    }

    /// Takes the frames that wait; their number.
    fn take(&mut self) -> usize {
        std::mem::take(&mut self.waiting)
    }

    /// A read of the link.
    fn link(&mut self) -> LinkRead {
        let before_ns = self.now_ns;
        self.call();
        let count = self.count;
        let after_ns = self.call();
        // The lock of the kernel, held by another program.
        let held_ns = self.random.one_of(&[0, 0, 0, 0, 0, 0, 50 * MS, 75 * MS]);
        self.pass(held_ns);
        LinkRead {
            count,
            carrier: self.carrier,
            before_ns,
            after_ns,
            carrier_after_ns: self.call(),
        }
    }

    /// A pass after a read that gave `count`.
    fn step(&mut self, count: u64) -> Step {
        let mut frames = self.take();
        self.call();
        let read = self.link();
        let again = (read.count > count).then(|| {
            frames += self.take();
            let is_back = self.carrier;
            self.call();
            let again = self.link();
            let both_absent = !read.carrier && !again.carrier;
            self.hidden_return |= is_back && both_absent && again.count == read.count;
            again
        });
        Step::Pass {
            read,
            again,
            frames,
        }
    }

    /// A read of the counters, fresh in `fresh_percent` of 100.
    fn card(&mut self, fresh_percent: u64) -> CardRead {
        let before_ns = self.now_ns;
        self.call();
        for counter in &mut self.counters {
            *counter += self.random.one_of(&[0, 0, 0, 1, 2, 10]);
        }
        let [missed, errors, rfc, rjc] = self.counters;
        let stale = [
            Refresh::NoCarrier,
            Refresh::CountChanged,
            Refresh::SpeedUnknown,
        ];
        let refresh = if self.random.chance(fresh_percent) {
            Refresh::Done
        } else {
            self.random.one_of(&stale)
        };
        let link = self.link();
        CardRead {
            missed,
            errors,
            rfc: u32::try_from(rfc).unwrap(),
            rjc: u32::try_from(rjc).unwrap(),
            tx_timeouts: 0,
            link,
            refresh,
            before_ns,
            after_ns: self.call(),
        }
    }
}

fn random_recording(seed: u64) -> Recording {
    let mut random = Random(seed);
    let carrier = random.chance(80);
    let mut bench = Bench {
        now_ns: random.one_of(&[0, 7 * SECOND_NS]),
        count: random.next() % 5,
        carrier,
        counters: [3, 5, 7, 11],
        flows: carrier,
        shows_late: false,
        lost_ns: 0,
        arrived: 0,
        waiting: 0,
        lost: Vec::new(),
        loss_percent: random.one_of(&[0, 1, 3, 5]),
        long_percent: random.one_of(&[10, 10, 95]),
        hidden_return: false,
        random,
    };
    let start = bench.card(70);
    // The bind: the frames of before it are not of the recording.
    let before = bench.arrived;
    bench.waiting = 0;
    let mut count = start.link.count;
    let mut steps = Vec::new();
    let (short_percent, pass_percent) = bench.random.one_of(&[(50, 60), (100, 85)]);
    for _ in 0..bench.random.next() % 80 {
        // Short gaps, in which most losses can be placed, and long ones on both sides of 1 s.
        let gap_ms = if bench.random.chance(short_percent) {
            bench.random.one_of(&[0, 5, 5, 20, 100, 180])
        } else {
            bench.random.one_of(&[230, 250, 500, 995, 1000])
        };
        bench.pass(gap_ms * MS);
        if bench.random.chance(pass_percent) {
            let step = bench.step(count);
            if let Step::Pass { read, again, .. } = &step {
                count = again.unwrap_or(*read).count;
            }
            steps.push(step);
        } else {
            steps.push(Step::Card(bench.card(75)));
        }
    }
    let gap_ms = bench.random.one_of(&[0, 250, 1000]);
    bench.pass(gap_ms * MS);
    let end = bench.card(90);
    let in_recording = bench
        .lost
        .iter()
        .filter(|(count, _)| *count > start.link.count);
    let losses_behind = in_recording
        .map(|(_, arrived)| arrived.saturating_sub(before))
        .collect();
    Recording {
        start,
        steps,
        end,
        losses_behind,
        hidden_return: bench.hidden_return,
    }
}

/// The outcome by the modules, called as a recording calls them.
fn recorded(recording: &Recording) -> Outcome<Abort> {
    let mut marks = Vec::new();
    let ended = record(recording, &mut marks);
    Outcome { marks, ended }
}

fn record(recording: &Recording, marks: &mut Vec<u32>) -> Result<Ended, Abort> {
    let mut losses = Losses::new(&recording.start.link);
    let mut windows = LossWindows::new(&recording.start).unwrap();
    for step in &recording.steps {
        match step {
            Step::Pass {
                read,
                again,
                frames,
            } => {
                let mut looks = 1;
                let raised = losses.pass(read, || {
                    looks += 1;
                    Ok(again.expect("a second look that the text does not have"))
                })?;
                assert_eq!(looks, 1 + usize::from(again.is_some()));
                windows.pass(read, raised);
                for _ in 0..*frames {
                    marks.push(losses.mark(1)?);
                }
            }
            Step::Card(read) => {
                losses.card(&read.link)?;
                windows.card(read)?;
            }
        }
    }
    let raised = losses.end(&recording.end.link)?;
    let card = windows.end(&recording.end, raised)?;
    Ok(Ended {
        losses: losses.total()?,
        card,
    })
}

/// The aborts of 046 for a pass with the reads `first` and `second` after the read `before`: one for
/// each part of "unless" that is not so. The text does not say which of them the line names.
fn not_certain(before: &LinkRead, first: &LinkRead, second: &LinkRead) -> Vec<Abort> {
    let losses = first.count - before.count;
    let elapsed_ns = second.after_ns - before.before_ns;
    let parts = [
        (losses != 1, Abort::LossesAtOnce { losses }),
        (second.count != first.count, Abort::LostAgain),
        (first.carrier || second.carrier, Abort::LinkBack),
        (elapsed_ns > 200 * MS, Abort::LossLate { elapsed_ns }),
    ];
    let broken = parts.into_iter().filter(|(is_so, _)| *is_so);
    broken.map(|(_, abort)| abort).collect()
}

/// The outcome by the text of the requirements.
fn expected(recording: &Recording) -> Outcome<Vec<Abort>> {
    let Recording {
        start, steps, end, ..
    } = recording;
    // The reads of 027: with the start read, one or two a pass, with the end read.
    let mut links = vec![start.link];
    // The reads of 028: the start read, those just after a refresh, the end read.
    let mut cards = vec![*start];
    // Each frame with the read that began its pass, a place in `links`.
    let mut frames_begun = Vec::new();
    let mut uncertain = Vec::new();
    for step in steps {
        match step {
            Step::Pass {
                read,
                again,
                frames,
            } => {
                let begun = links.len() - 1;
                links.push(*read);
                if let Some(again) = again {
                    uncertain = not_certain(&links[begun], read, again);
                    if !uncertain.is_empty() {
                        break;
                    }
                    links.push(*again);
                }
                frames_begun.extend(std::iter::repeat_n(begun, *frames));
            }
            Step::Card(read) if read.refresh == Refresh::Done => cards.push(*read),
            Step::Card(_) => {}
        }
    }
    let marks = (0..frames_begun.len())
        .map(|frame| {
            let before = if frame == 0 {
                0
            } else {
                frames_begun[frame - 1]
            };
            u32::try_from(links[frames_begun[frame]].count - links[before].count).unwrap()
        })
        .collect();
    let not_fresh = match end.refresh {
        Refresh::Done => None,
        Refresh::NoCarrier => Some(Abort::NoCarrierAtEnd),
        Refresh::CountChanged => Some(Abort::LossInEndRead),
        Refresh::SpeedUnknown => Some(Abort::NoSpeedAtEnd),
    };
    if uncertain.is_empty() {
        uncertain.extend(not_fresh);
    }
    if !uncertain.is_empty() {
        return Outcome {
            marks,
            ended: Err(uncertain),
        };
    }
    links.push(end.link);
    cards.push(*end);
    let damaged = damage_inside(&cards, &windows_of(&links, &cards));
    let last = cards.len() - 1;
    let increase = (end.missed - start.missed) + (value(&cards[last]) - value(&cards[0]));
    Outcome {
        marks,
        ended: Ok(Ended {
            losses: u32::try_from(end.link.count - start.link.count).unwrap(),
            card: CardTotals {
                drops: increase - damaged,
                damaged: u32::try_from(damaged).unwrap(),
            },
        }),
    }
}

fn value(read: &CardRead) -> u64 {
    read.errors + u64::from(read.rfc) + u64::from(read.rjc)
}

/// Every loss window as the places in `cards` of its first and its last read.
fn windows_of(links: &[LinkRead], cards: &[CardRead]) -> Vec<(usize, usize)> {
    // "to the first of these reads made at least 1 s after the carrier is next read present ...
    // (the end read at the latest)", looked for from the place `from` in `links` on.
    let end_of = |from: usize| {
        let present = links[from..].iter().find(|link| link.carrier);
        present
            .and_then(|link| {
                cards
                    .iter()
                    .position(|card| card.before_ns >= link.carrier_after_ns + SECOND_NS)
            })
            .unwrap_or(cards.len() - 1)
    };
    let mut windows = Vec::new();
    // "from a start read without the carrier", which one without a refresh is; the carrier next
    // read present is that of a later read.
    if cards[0].refresh != Refresh::Done {
        windows.push((0, end_of(1)));
    }
    for found in 1..links.len() {
        if links[found].count > links[found - 1].count {
            // "from the last of these reads made at least 1 s before a read of 027 found the
            // count raised (else the start read)".
            let begin = cards
                .iter()
                .rposition(|card| card.after_ns + SECOND_NS <= links[found].before_ns)
                .unwrap_or(0);
            windows.push((begin, end_of(found)));
        }
    }
    windows
}

/// The increase between two reads that follow each other, wherever some window holds both: "an
/// overlap once".
fn damage_inside(cards: &[CardRead], windows: &[(usize, usize)]) -> u64 {
    (1..cards.len())
        .filter(|&later| {
            windows
                .iter()
                .any(|&(begin, end)| begin < later && later <= end)
        })
        .map(|later| value(&cards[later]) - value(&cards[later - 1]))
        .sum()
}

/// Asserts that before each frame written the marks tell all losses that were before it and no other:
/// none lies before a frame of before its loss, none behind one of after the return.
fn assert_true(recording: &Recording, marks: &[u32], seed: u32) {
    let mut told = 0;
    for (frame, losses) in marks.iter().enumerate() {
        told += usize::try_from(*losses).unwrap();
        let behind = recording.losses_behind.iter().filter(|&&at| at <= frame);
        assert_eq!(
            told,
            behind.count(),
            "frame {frame} of {seed}: {recording:#?}"
        );
    }
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-029 (holds),
/// TOR-CAPAG-030 (holds), TOR-CAPAG-034 (holds), TOR-CAPAG-046 (holds), TOR-CAPAG-046 (fails)
#[test]
fn random_recordings_as_the_requirements_say() {
    // How many recordings are of the kinds that make the comparison worth something.
    let [mut split, mut marked, mut not_fresh, mut from_start] = [0_u32; 4];
    // Those that one condition of 046 alone ends.
    let [mut late, mut at_once, mut again, mut back] = [0_u32; 4];
    // Those whose marks are not held against where the losses were.
    let mut hidden = 0_u32;
    for seed in 0..RECORDINGS {
        let recording = random_recording(seed.into());
        let expected = expected(&recording);
        let recorded = recorded(&recording);
        assert_eq!(recorded.marks, expected.marks, "{seed}: {recording:#?}");
        if recording.hidden_return {
            hidden += 1;
        } else {
            assert_true(&recording, &recorded.marks, seed);
        }
        match (&recorded.ended, &expected.ended) {
            (Err(abort), Err(aborts)) => {
                assert!(aborts.contains(abort), "{abort:?}, {seed}: {recording:#?}");
            }
            (ended, expected) => {
                assert_eq!(
                    ended.as_ref().ok(),
                    expected.as_ref().ok(),
                    "{seed}: {recording:#?}"
                );
            }
        }
        match expected.ended.as_ref().map_err(Vec::as_slice) {
            Ok(Ended { card, .. }) => {
                split += u32::from(card.damaged > 0 && card.drops > 0);
                marked += u32::from(expected.marks.iter().filter(|&&n| n > 0).count() > 1);
                from_start += u32::from(recording.start.refresh != Refresh::Done);
            }
            Err([Abort::LossLate { .. }]) => late += 1,
            Err([Abort::LossesAtOnce { .. }]) => at_once += 1,
            Err([Abort::LostAgain]) => again += 1,
            Err([Abort::LinkBack]) => back += 1,
            Err([_]) => not_fresh += 1,
            Err(_) => {}
        }
    }
    for (kind, count) in [
        ("D and drops", split),
        ("several marks", marked),
        ("a loss found late", late),
        ("two losses at once", at_once),
        ("a loss that is followed by another", again),
        ("a link that is back", back),
        ("an end read not fresh", not_fresh),
        ("a start read not fresh", from_start),
    ] {
        assert!(count > RECORDINGS / 50, "only {count} with {kind}");
    }
    assert!(hidden < RECORDINGS / 100, "{hidden} are not judged by it");
}
