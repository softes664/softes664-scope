// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole connections on the simulated machine, from `hello` to the last line. However one ends, the
//! machine is as it was ([`Script::play`]).

mod command;
mod ends;
mod words;

use scope_core::frame::Net;

use super::*;
use crate::kernel::Part;
use crate::proto::{Fault, SentPort};
use crate::sim::stage::{CONFIG, Heard, Stage, name, request, traffic};
use crate::sim::{Change, SimHost, os_error};

const MS: Duration = Duration::from_millis(1);
const SECOND: Duration = Duration::from_secs(1);

/// The frames of each file, one every 5 ms: 4 s.
const COUNT: u64 = 800;

/// Both files; the frames of B are 300 us later.
fn files() -> [scope_file::traffic::Traffic; 2] {
    let a = (0..COUNT).map(|n| n * 5_000);
    [
        traffic(Net::A, a.clone()),
        traffic(Net::B, a.map(|us| us + 300)),
    ]
}

/// A connection that is over.
struct Played {
    stage: Stage,
    end: End,
}

/// A caller that says `begin` half a second after `ready`.
fn begins() -> Stage {
    let begin = |stage: &mut Stage| stage.say_command(&Command::Begin {});
    Stage::new().on("ready", 500 * MS, begin)
}

/// The same, which says `end` a second after `sent`.
fn begins_and_ends() -> Stage {
    let end = |stage: &mut Stage| stage.say_command(&Command::End {});
    begins().on("sent", SECOND, end)
}

/// Plays both files; asserts that all is as it was at the end, but for cables that are cut.
#[track_caller]
fn play(stage: Stage) -> Played {
    let played = play_and_leave(stage);
    let mut host = played.stage.host.clone();
    for name in ["tx1", "tx2"] {
        host.port(name).cable = true;
        host.port(name).unread = None;
    }
    assert_eq!(played.end.left, Vec::<String>::new());
    assert_eq!(host.later(), SimHost::new().later());
    played
}

/// The same, without that; but the notes and marks are as they say.
#[track_caller]
fn play_and_leave(mut stage: Stage) -> Played {
    let folder = tempfile::tempdir().unwrap();
    let end = stage.serve(folder.path(), Some(CONFIG), request(&files()));
    let left = |name: &str| folder.path().join(name).exists();
    let noted = left("notes");
    assert_eq!(noted, !end.left.is_empty(), "{end:?}");
    assert!(noted || !left("sending-tx1") && !left("sending-tx2"));
    let run = RunFolder::new(folder.path().to_owned());
    assert!(run.lock().unwrap().is_some(), "the lock is free");
    Played { stage, end }
}

impl Played {
    /// The names of the answers.
    fn heard(&self) -> Vec<&'static str> {
        let heard = self.stage.heard.iter();
        heard.map(|heard| name(&heard.answer)).collect()
    }

    #[track_caller]
    fn first(&self, wanted: &str) -> &Heard {
        let mut heard = self.stage.heard.iter();
        let heard = heard.find(|heard| name(&heard.answer) == wanted);
        heard.unwrap_or_else(|| panic!("no {wanted}: {:?}", self.heard()))
    }

    /// The time from one answer to another.
    #[track_caller]
    fn between(&self, from: &str, to: &str) -> Duration {
        self.first(to).at.saturating_sub(self.first(from).at)
    }

    /// What was said of each network.
    #[track_caller]
    fn sent(&self) -> &[SentPort] {
        match &self.first("sent").answer {
            Answer::Sent { ports, .. } => ports,
            _ => unreachable!(),
        }
    }

    /// The words of each network, as the caller writes them.
    #[track_caller]
    fn words(&self) -> [String; 2] {
        let of_port = |port: &SentPort| {
            let words: Vec<String> = port.faults.iter().map(Fault::to_string).collect();
            words.join(",")
        };
        let words: Vec<String> = self.sent().iter().map(of_port).collect();
        words.try_into().unwrap()
    }

    /// What was changed between `ready` and the put-back. The put-back
    /// begins with the first port, which it switches off, as it does each once.
    #[track_caller]
    fn changed_after_ready(&self) -> Vec<(&str, Change)> {
        let changes = &self.stage.host.changes[self.first("ready").changes..];
        let changes = changes
            .iter()
            .map(|(name, change)| (name.as_str(), *change));
        let is_off = |(_, change): &(&str, Change)| *change == Change::Off;
        assert_eq!(changes.clone().filter(is_off).count(), 2);
        changes.take_while(|change| !is_off(change)).collect()
    }

    /// How many frames were handed over to `port`.
    fn handed(&self, port: &str) -> usize {
        self.stage.host.clone().port(port).wire.handed.len()
    }
}

#[test]
fn a_run_in_its_order() {
    let looks = |stage: &mut Stage| {
        assert_eq!(stage.host.port("tx1").wire.handed, []);
        // Nothing is left to be made behind `begin`.
        assert!(stage.host.port("tx1").wire.is_open());
        assert!(stage.host.port("tx2").wire.is_open());
    };
    let played = play(begins_and_ends().on("ready", 499 * MS, looks));
    assert_eq!(played.heard(), ["hello", "ready", "begun", "sent", "ended"]);
    assert_eq!((played.end.begun, &played.end.why), (true, &None));
    for (port, (name, file)) in played.sent().iter().zip(["tx1", "tx2"].iter().zip(files())) {
        assert_eq!(
            (&*port.port, port.frames, port.sent),
            (*name, COUNT, Some(COUNT))
        );
        assert_eq!((&port.faults, port.first), (&[].into(), None));
        let bytes = scope_file::traffic::write(&file).unwrap();
        let digest = softes664_capture_agent::sha256::digest(&bytes);
        let sha256 = softes664_capture_agent::sha256::hex(&digest);
        assert_eq!(port.file_sha256, sha256);
    }
    assert_eq!(played.words(), ["", ""]);
    // 0.4 s to the first frame, 4 s of frames, and the next look.
    let sending = played.between("begun", "sent");
    assert!((4_390 * MS..4_530 * MS).contains(&sending), "{sending:?}");
    assert_eq!(played.changed_after_ready(), []);

    // One port after the other, both ways.
    let steps = played.stage.host.changes.iter();
    let steps: Vec<_> = steps
        .filter(|(_, change)| [Change::Qdiscs, Change::NoQdiscs].contains(change))
        .map(|(name, change)| (name.as_str(), *change))
        .collect();
    assert_eq!(
        steps,
        [
            ("tx1", Change::Qdiscs),
            ("tx2", Change::Qdiscs),
            ("tx1", Change::NoQdiscs),
            ("tx2", Change::NoQdiscs),
        ]
    );
    assert_eq!(played.stage.journal, [""; 0]);
}

/// The caller is told the time 0 of the files by the raw clock: 0.4 s behind `begun`.
#[test]
fn the_begin_is_told() {
    let note = |stage: &mut Stage| {
        let now_ns = stage.host.system.raw_ns();
        stage.journal.push(now_ns.to_string());
    };
    let played = play(begins_and_ends().on("begun", Duration::ZERO, note));
    let Answer::Sent { begin_raw_ns, .. } = played.first("sent").answer else {
        unreachable!()
    };
    let begun_ns: i64 = played.stage.journal[0].parse().unwrap();
    assert_eq!(begin_raw_ns, begun_ns + 400_000_000);
    let mut host = played.stage.host.clone();
    for (port, behind_ns) in [("tx1", 0), ("tx2", 300_000)] {
        let left_ns = host.port(port).wire.out[0].left_ns;
        assert!((left_ns - begin_raw_ns - behind_ns).abs() < 2_000);
    }
}

/// The processor is with others when the thread asks for its priority: the times begin only when it has it.
#[test]
fn a_thread_that_waits_for_its_priority_makes_no_frame_late() {
    let mut stage = begins_and_ends();
    stage.priority_takes = 444 * MS;
    let played = play(stage);
    assert_eq!(played.words(), ["", ""]);
    for port in played.sent() {
        assert_eq!((port.sent, port.first), (Some(COUNT), None));
        let least_us = port.least_ahead_us.unwrap();
        assert!((399_900..=400_001).contains(&least_us), "{least_us}");
    }
}

/// A sending goes on when its thread is not kept to its core, and says so once. The thread asks for the core first.
#[test]
fn a_thread_that_gets_no_core_of_its_own_sends_all_the_same() {
    for may_keep_to_core in [true, false] {
        let mut stage = begins_and_ends();
        stage.may_keep_to_core = may_keep_to_core;
        let played = play(stage);
        assert_eq!(played.words(), ["", ""]);
        assert_eq!(played.stage.asked, ["core", "priority"]);
        assert_eq!(played.stage.journal.len(), usize::from(!may_keep_to_core));
    }
}

/// As a recording does that is started then: its port cuts the link of the other end.
#[test]
fn a_link_that_is_gone_at_begin_is_awaited() {
    let cut = |stage: &mut Stage| {
        stage.host.cut("tx1");
        stage.host.cut("tx2");
    };
    let join = |stage: &mut Stage| {
        stage.host.join("tx1");
        stage.host.join("tx2");
    };
    let stage = begins_and_ends()
        .on("ready", 400 * MS, cut)
        .on("ready", 1_500 * MS, join);
    let played = play(stage);
    assert_eq!(played.words(), ["", ""]);
    assert_eq!(played.changed_after_ready(), []);
    let waited = played.between("ready", "begun");
    // Up to the link 4.5 s, and two looks at it.
    assert!((4_500 * MS..5 * SECOND).contains(&waited), "{waited:?}");
}

#[test]
fn a_link_that_does_not_come_back_at_begin_refuses() {
    let stage = begins_and_ends().on("ready", 400 * MS, |stage| stage.host.cut("tx2"));
    let played = play(stage);
    assert_eq!(played.heard(), ["hello", "ready", "refused"]);
    let no_link = Refusal::of_port("tx2", PortRefusal::NoLink(100));
    assert_eq!(played.end.why, Some(no_link));
    let waited = played.between("ready", "refused");
    assert!((30 * SECOND..31 * SECOND).contains(&waited), "{waited:?}");
    assert_eq!(played.changed_after_ready(), []);
}

/// The card is restarted, which takes no setting from it, so none is made again.
///
/// Verifies: TOR-CAPAG-045
#[test]
fn a_link_that_is_lost_while_frames_are_sent() {
    // Longer files would do as well; the link comes back sooner here.
    let stage = begins_and_ends()
        .on("begun", 1_500 * MS, |stage| stage.host.cut("tx1"))
        .on("begun", 2_000 * MS, |stage| stage.host.join_at_once("tx1"));
    let played = play(stage);
    assert_eq!(played.words(), ["link", ""]);
    let changed = [("tx1", Change::Restart)];
    assert_eq!(played.changed_after_ready(), changed);
    let [a, b] = played.sent() else { panic!() };
    assert!(a.sent.unwrap() < COUNT && a.first.is_some());
    assert_eq!((b.sent, b.first), (Some(COUNT), None));
}

/// Somebody sets the system time forward by 1 s or back by an hour, or has it corrected as `adjtime` does, or both.
/// No clock of a card follows it, and no frame goes by it.
#[test]
fn a_system_time_that_is_moved_matters_to_no_frame() {
    let forward: fn(&mut Stage) = |stage| stage.host.system.step(1_000_000_000);
    let back: fn(&mut Stage) = |stage| stage.host.system.step(-3_600_000_000_000);
    let faster: fn(&mut Stage) = |stage| stage.host.system.slew_ppb = 500_000;
    let slower: fn(&mut Stage) = |stage| stage.host.system.slew_ppb = -500_000;
    for changes in [
        vec![forward],
        vec![faster],
        vec![forward, faster],
        vec![back, slower],
    ] {
        let mut stage = begins_and_ends();
        for (at, change) in (1..).zip(changes) {
            stage = stage.on("begun", at * 1_300 * MS, change);
        }
        let played = play(stage);
        assert_eq!(played.words(), ["", ""]);
        assert_eq!(played.changed_after_ready(), []);
        assert_eq!(played.stage.journal, [""; 0]);
        let mut host = played.stage.host.clone();
        for sent in played.sent() {
            let least_us = sent.least_ahead_us.unwrap();
            assert!((399_900..=400_001).contains(&least_us), "{least_us}");
            let port = &*sent.port;
            let out = &host.port(port).wire.out;
            assert_eq!(out.len() as u64, COUNT);
            for (frame, one) in (0..).zip(out) {
                let off_ns = one.left_ns - out[0].left_ns - frame * 5_000_000;
                assert!(off_ns.abs() < 4_000, "{port}, {frame}: {off_ns}");
            }
        }
    }
}
