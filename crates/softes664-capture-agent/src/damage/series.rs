// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Random recordings, judged by TOR-CAPAG-027 to 030 and 034 taken word by word.
//!
//! The judge (`expected`) keeps every read of a recording and looks each loss, window and frame up
//! in the whole list. It calls nothing of the modules it judges. A failure prints the recording.

use super::*;
use crate::losses::Losses;
use crate::test_util::Random;

const MS: u64 = 1_000_000;
const SECOND_NS: u64 = 1_000 * MS;
const RECORDINGS: u32 = 30_000;

/// What happens in the window, in this order.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// A pass that took `frames` and then made this read.
    Pass { read: LinkRead, frames: usize },
    /// A read of the counters.
    Card(CardRead),
}

#[derive(Debug, Clone)]
struct Recording {
    start: CardRead,
    steps: Vec<Step>,
    end: CardRead,
}

/// What a recording gives: the N of each frame written and the totals.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    marks: Vec<u32>,
    ended: Result<Ended, Abort>,
}

#[derive(Debug, PartialEq, Eq)]
struct Ended {
    losses: u32,
    card: CardTotals,
}

/// The host and the card while a random recording is made.
struct Bench {
    random: Random,
    now_ns: u64,
    count: u64,
    carrier: bool,
    counters: [u64; 4],
}

impl Bench {
    /// Lets the time of one call pass.
    fn call(&mut self) -> u64 {
        self.now_ns += self.random.one_of(&[0, 0, 0, 1, MS, 5 * MS]);
        self.now_ns
    }

    /// A read of the link; the count rises before it in `loss_percent` of 100.
    fn link(&mut self, loss_percent: u64) -> LinkRead {
        if self.random.chance(loss_percent) {
            self.count += self.random.one_of(&[1, 1, 1, 2, 3]);
            self.carrier = self.random.chance(40);
        } else if !self.carrier {
            self.carrier = self.random.chance(50);
        }
        let before_ns = self.now_ns;
        let after_ns = self.call();
        LinkRead {
            count: self.count,
            carrier: self.carrier,
            before_ns,
            after_ns,
            carrier_after_ns: self.call(),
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
        let link = self.link(5);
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
    let mut bench = Bench {
        now_ns: random.one_of(&[0, 7 * SECOND_NS]),
        count: random.next() % 5,
        carrier: random.chance(80),
        counters: [3, 5, 7, 11],
        random,
    };
    let start = bench.card(70);
    let mut steps = Vec::new();
    for _ in 0..bench.random.next() % 60 {
        // Short passes, most of which can place a loss, and long gaps on both sides of 1 s.
        let short = bench.random.chance(50);
        let gap_ms = if short {
            bench.random.one_of(&[0, 5, 10, 20])
        } else {
            bench.random.one_of(&[90, 230, 250, 500, 995, 1000])
        };
        bench.now_ns += gap_ms * MS;
        if bench.random.chance(60) {
            let frames = bench.random.one_of(&[0, 0, 1, 2]);
            let read = bench.link(if short { 25 } else { 0 });
            steps.push(Step::Pass { read, frames });
        } else {
            steps.push(Step::Card(bench.card(75)));
        }
    }
    bench.now_ns += bench.random.one_of(&[0, 250, 1000]) * MS;
    let end = bench.card(90);
    Recording { start, steps, end }
}

/// The outcome by the modules, called as a recording calls them.
fn recorded(recording: &Recording) -> Outcome {
    let mut marks = Vec::new();
    let ended = record(recording, &mut marks);
    Outcome { marks, ended }
}

fn record(recording: &Recording, marks: &mut Vec<u32>) -> Result<Ended, Abort> {
    let mut losses = Losses::new(&recording.start.link);
    let mut windows = LossWindows::new(&recording.start).unwrap();
    for step in &recording.steps {
        match step {
            Step::Pass { read, frames } => {
                let raised = losses.pass(read)?;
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

/// The outcome by the text of the requirements.
fn expected(recording: &Recording) -> Outcome {
    let Recording { start, steps, end } = recording;
    // The reads of 027: with the start read, one a pass, with the end read.
    let mut links = vec![start.link];
    // The reads of 028: the start read, those just after a refresh, the end read.
    let mut cards = vec![*start];
    // Each frame with the read that began its pass, a place in `links`.
    let mut frames_begun = Vec::new();
    let mut late = None;
    for step in steps {
        match step {
            Step::Pass { read, frames } => {
                let before = links[links.len() - 1];
                let elapsed_ns = read.after_ns - before.before_ns;
                if read.count > before.count && elapsed_ns > 20 * MS {
                    late = Some(Abort::LossLate { elapsed_ns });
                    break;
                }
                frames_begun.extend(std::iter::repeat_n(links.len() - 1, *frames));
                links.push(*read);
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
    if let Some(abort) = late.or(not_fresh) {
        return Outcome {
            marks,
            ended: Err(abort),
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

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-029 (holds),
/// TOR-CAPAG-030 (holds), TOR-CAPAG-034 (holds)
#[test]
fn random_recordings_as_the_requirements_say() {
    // How many recordings are of the kinds that make the comparison worth something.
    let [
        mut split,
        mut marked,
        mut late,
        mut not_fresh,
        mut from_start,
    ] = [0_u32; 5];
    for seed in 0..RECORDINGS {
        let recording = random_recording(seed.into());
        let expected = expected(&recording);
        assert_eq!(recorded(&recording), expected, "{seed}: {recording:#?}");
        match expected.ended {
            Ok(Ended { card, .. }) => {
                split += u32::from(card.damaged > 0 && card.drops > 0);
                marked += u32::from(expected.marks.iter().filter(|&&n| n > 0).count() > 1);
                from_start += u32::from(recording.start.refresh != Refresh::Done);
            }
            Err(Abort::LossLate { .. }) => late += 1,
            Err(_) => not_fresh += 1,
        }
    }
    for (kind, count) in [
        ("D and drops", split),
        ("several marks", marked),
        ("a loss found late", late),
        ("an end read not fresh", not_fresh),
        ("a start read not fresh", from_start),
    ] {
        assert!(count > RECORDINGS / 50, "only {count} with {kind}");
    }
}
