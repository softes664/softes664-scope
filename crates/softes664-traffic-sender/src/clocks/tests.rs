// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clocks and links of the simulated machine. Its time passes as it waits, so nothing here takes
//! the time that it tells of.

use std::time::Instant;

use super::*;
use crate::sim::{Change, SimHost, TOLD_AFTER, Unread, os_error};

const MS: Duration = Duration::from_millis(1);

const PORTS: [&str; 2] = ["tx1", "tx2"];

/// The looks of a second.
const A_SECOND: usize = 10;

/// The keeper with its machine.
struct Kept {
    host: SimHost,
    keeper: Keeper,
    begun: bool,
}

impl Kept {
    fn new(change: impl FnOnce(&mut SimHost)) -> Kept {
        let mut host = SimHost::new();
        change(&mut host);
        Kept {
            host,
            keeper: Keeper::new(&PORTS),
            begun: false,
        }
    }

    /// Clocks and links are right and the frames have begun.
    fn begun() -> Kept {
        let mut kept = Kept::new(|_| ());
        kept.come_right();
        kept.begun = true;
        kept
    }

    fn look(&mut self) {
        let seen = self.keeper.look(&mut self.host);
        self.keeper.judge(seen, self.begun);
    }

    /// A look and the time to the next.
    fn turn(&mut self) -> State {
        self.look();
        self.host.wait(LOOK_EVERY);
        self.keeper.state()
    }

    /// Some seconds of them; the last state.
    fn seconds(&mut self, seconds: usize) -> State {
        (0..seconds * A_SECOND).map(|_| self.turn()).last().unwrap()
    }

    #[track_caller]
    fn come_right(&mut self) {
        let is_right = (0..5 * A_SECOND).any(|_| self.turn().is_right);
        assert!(is_right, "within 5 s: {:?}", self.keeper);
    }

    /// The faults of both ports.
    fn faults(&self) -> [Vec<Fault>; 2] {
        let of_port = |port: &PortState| port.faults.iter().copied().collect();
        let ports: Vec<_> = self.keeper.state().ports.iter().map(of_port).collect();
        ports.try_into().unwrap()
    }

    /// When a frame of the port `at` leaves that is handed over now to go out 0.4 s from now, by how much later
    /// than that: its clock goes on as it does now.
    fn off_ns(&mut self, at: usize) -> i64 {
        const LEAD: Duration = Duration::from_millis(400);
        let line = self.keeper.state().ports[at].line.expect("a line");
        let mut later = self.host.clone();
        let launch_ns = later.raw_ns() + i64::try_from(LEAD.as_nanos()).unwrap();
        later.wait(LEAD);
        later.port(PORTS[at]).clock.ns() - line.card_ns(launch_ns)
    }
}

/// Which ports have a line.
fn go(state: &State) -> [bool; 2] {
    let ports: Vec<bool> = state.ports.iter().map(|port| port.line.is_some()).collect();
    ports.try_into().unwrap()
}

/// For 5 min both networks go by one time, though the oscillators of their cards are 51 ppm apart. Nothing is done
/// to a clock.
#[test]
fn both_lines_are_there_soon_and_stay_within_5_us() {
    let mut kept = Kept::new(|_| ());
    for look in 1..=7 {
        assert_eq!(kept.turn().is_right, look == 7, "{look}");
    }
    kept.begun = true;
    for _ in 0..300 * A_SECOND {
        let state = kept.turn();
        assert!(state.is_right && !state.end_now && state.unread.is_none());
        assert_eq!(go(&state), [true; 2]);
        let [a, b] = [kept.off_ns(0), kept.off_ns(1)];
        assert!(a.abs() < 2_500 && b.abs() < 2_500, "{a}, {b}");
    }
    assert_eq!(kept.faults(), [vec![], vec![]]);
    assert_eq!(kept.host.changes, []);
}

#[test]
fn what_cannot_be_read_ends_the_wait() {
    let unread = |port: &str| Refusal::Port {
        port: port.to_owned(),
        why: PortRefusal::Unread(os_error()),
    };
    for what in [
        Unread::Clock,
        Unread::HasLink,
        Unread::Losses,
        Unread::Count,
    ] {
        let mut kept = Kept::new(|host| host.port("tx2").unread = Some(what));
        let state = kept.turn();
        assert_eq!(state.unread, Some(unread("tx2")), "{what:?}");
        kept.host.port("tx2").unread = None;
        assert!(!kept.seconds(5).is_right, "{what:?}: it stays so");
    }
}

/// The line goes on, and the port with it.
#[test]
fn a_clock_that_cannot_be_read_any_more_is_a_fault_after_1_s() {
    for back in [true, false] {
        let mut kept = Kept::begun();
        kept.host.port("tx2").unread = Some(Unread::Clock);
        let state = (0..A_SECOND - 1).map(|_| kept.turn()).last().unwrap();
        assert_eq!((state.unread, kept.faults()), (None, [vec![], vec![]]));
        if back {
            kept.host.port("tx2").unread = None;
        }
        let state = kept.seconds(1);
        assert_eq!(go(&state), [true; 2]);
        let faults = if back { vec![] } else { vec![Fault::Clock] };
        assert_eq!(kept.faults(), [vec![], faults]);
    }
}

/// The looks stand still, as they do on a machine with much to do.
#[test]
fn a_look_that_comes_late() {
    for (ms, faults) in [(566, vec![]), (1_100, vec![Fault::Clock])] {
        let mut kept = Kept::begun();
        kept.turn();
        kept.host.wait(ms * MS);
        kept.seconds(1);
        assert_eq!(kept.faults(), [faults.clone(), faults], "{ms}");
    }
}

/// While the link is there, by somebody.
#[test]
fn a_clock_that_is_set_or_steered_is_a_fault() {
    let set: fn(&mut SimHost) = |host| host.port("tx1").clock.step(30_000);
    let steered: fn(&mut SimHost) = |host| {
        host.port("tx1").steer(100 << 16);
    };
    for change in [set, steered] {
        let mut kept = Kept::begun();
        change(&mut kept.host);
        let state = kept.seconds(5);
        assert!(state.is_right && !state.end_now);
        assert_eq!(kept.faults(), [vec![Fault::Clock], vec![]]);
        assert!(kept.off_ns(0).abs() < 2_500);
    }
}

/// Before the frames begin a cut has the clock looked at anew; the other port waits for it.
#[test]
fn a_cut_before_the_beginning_is_no_fault() {
    let mut kept = Kept::new(|_| ());
    kept.come_right();
    kept.host.cut("tx1");
    kept.host.wait(TOLD_AFTER);
    assert!(!kept.turn().is_right);
    assert!(!kept.seconds(30).is_right, "no link");
    kept.host.join("tx1");
    assert!(!(0..29).any(|_| kept.turn().is_right));
    kept.come_right();
    assert_eq!(kept.faults(), [vec![], vec![]]);
    assert_eq!(kept.host.changes, [], "nothing is in the card");
}

/// A cut that restarts the card or does not, as frames wait in it or none do, at any time between two looks.
/// The clock is another one after a restart, and the line that of the new one.
#[test]
fn a_cut_is_the_fault_of_its_port_and_the_line_comes_back() {
    for driver_restarts in [true, false] {
        for ms in [0, 40, 90] {
            let when = format!("{driver_restarts}, {ms} ms after a look");
            let mut kept = Kept::begun();
            kept.look();
            kept.host.wait(ms * MS);
            kept.host.cut("tx1");
            kept.host.wait(TOLD_AFTER);
            if driver_restarts {
                kept.host.restart("tx1");
            }
            assert_eq!(go(&kept.turn()), [false, true], "{when}");
            assert_eq!(kept.host.changes, [], "{when}: too early");
            assert_eq!(go(&kept.seconds(5)), [false, true], "{when}");
            let restart = ("tx1".to_owned(), Change::Restart);
            assert_eq!(kept.host.changes, [restart], "{when}: once");
            kept.host.join_at_once("tx1");
            // The clock was read before the link was looked at, so one look with a link is not enough.
            assert_eq!(go(&kept.turn()), [false, true], "{when}");
            assert_eq!(go(&kept.turn()), [true, true], "{when}");
            assert!(kept.off_ns(0).abs() < 2_500, "{when}");
            kept.seconds(5);
            assert_eq!(kept.faults(), [vec![Fault::Link], vec![]], "{when}");
        }
    }
}

/// Shorter than the time between two looks: only the count of the losses tells it.
#[test]
fn a_cut_between_two_looks_is_seen() {
    let mut kept = Kept::begun();
    kept.turn();
    kept.host.cut("tx2");
    kept.host.join_at_once("tx2");
    let looks = kept.keeper.state().looks;
    let state = kept.turn();
    assert_eq!(state.looks, looks + 1);
    // Told also to one that does not ask before the port goes on.
    let has_ended = |port: &PortState| port.parts.iter().map(|p| p.loss.is_some()).collect();
    let ended: Vec<Vec<bool>> = state.ports.iter().map(has_ended).collect();
    assert_eq!(ended, [[false], [true]]);
    assert_eq!(go(&state), [true, false]);
    // Nothing has restarted the card: its line stands.
    assert_eq!(go(&kept.turn()), [true, true]);
    assert_eq!(kept.faults(), [vec![], vec![Fault::Link]]);
    assert_eq!(kept.host.changes, []);
}

/// Between any two reads of a look, or right behind it, the link is lost and the card restarts, with another clock
/// and another count: that is one lost link, and nothing was wrong with either.
#[test]
fn a_restart_during_a_look() {
    for behind in [
        Unread::Clock,
        Unread::Count,
        Unread::HasLink,
        Unread::Losses,
    ] {
        let mut kept = Kept::begun();
        kept.turn();
        kept.host.lost_behind = Some(("tx1", behind));
        kept.look();
        assert_eq!(kept.host.lost_behind, None);
        // The last read has shown all as it was before.
        let goes = behind == Unread::Losses;
        assert_eq!(go(&kept.keeper.state()), [goes, true], "{behind:?}");
        kept.host.join_at_once("tx1");
        kept.host.wait(LOOK_EVERY);
        assert_eq!(go(&kept.turn()), [false, true], "{behind:?}");
        kept.seconds(2);
        assert_eq!(go(&kept.keeper.state()), [true, true], "{behind:?}");
        assert!(kept.off_ns(0).abs() < 2_500, "{behind:?}");
        assert_eq!(kept.faults(), [vec![Fault::Link], vec![]], "{behind:?}");
    }
}

/// `tx1` is cut, its card restarts, and the link is there again 0.1 s later, while its clock cannot be read.
fn back_without_a_clock() -> Kept {
    let mut kept = Kept::begun();
    kept.turn();
    kept.host.cut("tx1");
    kept.host.wait(TOLD_AFTER);
    kept.host.restart("tx1");
    kept.host.port("tx1").unread = Some(Unread::Clock);
    kept.host.join_at_once("tx1");
    kept
}

/// Its line is that of before the restart: no frame may go by it, however soon the link is back.
#[test]
fn a_clock_that_cannot_be_read_when_the_link_is_back() {
    let mut kept = back_without_a_clock();
    for look in 1..=8 {
        assert_eq!(go(&kept.turn()), [false, true], "{look}");
    }
    kept.host.port("tx1").unread = None;
    let state = kept.seconds(1);
    assert_eq!(go(&state), [true, true]);
    assert!(kept.off_ns(0).abs() < 2_500);
    assert_eq!(kept.faults(), [vec![Fault::Link], vec![]]);
}

/// Then it is no longer the lost link that keeps the port from sending.
#[test]
fn a_clock_that_stays_unread_when_the_link_is_back_is_a_fault_after_1_s() {
    let mut kept = back_without_a_clock();
    // The second look finds the link, the third one that it has stayed.
    for look in 1..=12 {
        assert_eq!(go(&kept.turn()), [false, true], "{look}");
        assert_eq!(kept.faults(), [vec![Fault::Link], vec![]], "{look}");
    }
    kept.seconds(1);
    let faults = vec![Fault::Link, Fault::Clock];
    assert_eq!(kept.faults(), [faults, vec![]]);
    kept.host.port("tx1").unread = None;
    assert_eq!(go(&kept.seconds(1)), [true, true]);
}

/// The driver learns of a loss while the read of the count waits for its lock, and restarts the card: what it has
/// lost then is no count.
#[test]
fn a_count_that_is_read_while_the_link_goes_does_not_count() {
    let mut kept = Kept::begun();
    kept.turn();
    let before = kept.turn().ports[0].parts.clone();
    let [
        Part {
            loss: None, last, ..
        },
    ] = before[..]
    else {
        panic!("{before:?}")
    };
    assert_eq!(last.look, kept.keeper.made);
    kept.host.cut("tx1");
    kept.host.count_waits = [TOLD_AFTER, Duration::ZERO];
    kept.turn();
    let after = &kept.keeper.state().ports[0].parts;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].last, last);
    let look = kept.keeper.made;
    assert_eq!(after[0].loss.map(|loss| loss.look), Some(look));
}

/// A look that lacks the count leaves the one before; until the frames begin that is the one from which on is
/// counted.
#[test]
fn a_part_begins_with_the_last_count_before_the_frames() {
    let mut kept = Kept::new(|_| ());
    kept.come_right();
    kept.host.port("tx1").wire.counted = 7;
    kept.turn();
    kept.begun = true;
    kept.host.port("tx1").wire.counted = 9;
    let parts = &kept.turn().ports[0].parts;
    assert_eq!((parts.len(), parts[0].sent()), (1, 2));
    let last = parts[0].last;
    kept.host.port("tx1").unread = Some(Unread::Count);
    let state = kept.turn();
    assert_eq!(state.ports[0].parts[0].last, last);
    assert!(state.ports[0].line.is_some());
}

/// One that is refused is tried again with the next look.
#[test]
fn a_restart_that_fails() {
    let mut kept = Kept::begun();
    kept.host.cut("tx1");
    kept.host.wait(TOLD_AFTER);
    kept.host.broken = Some(("tx1", Change::Restart));
    kept.turn();
    for tries in 1..=3 {
        kept.turn();
        assert_eq!(kept.host.changes.len(), tries);
    }
    kept.host.broken = None;
    kept.seconds(1);
    assert_eq!(kept.host.changes.len(), 4);
}

/// The state of `clocks` once `is_so`; the thread has 20 s for it.
#[track_caller]
fn wait_for(clocks: &Clocks, is_so: impl Fn(&State) -> bool) -> State {
    let begin = Instant::now();
    loop {
        let state = clocks.state();
        if is_so(&state) {
            return state;
        }
        assert!(begin.elapsed() < Duration::from_secs(20), "{state:?}");
        thread::yield_now();
    }
}

#[test]
fn the_thread_looks_until_the_end() {
    let clocks = Clocks::start(&PORTS, SimHost::new());
    assert_eq!(clocks.state().ports.len(), 2);
    wait_for(&clocks, |state| state.is_right);
    assert!(clocks.begin());
    let state = clocks.state();
    assert!(state.is_right && state.ports.iter().all(|port| port.faults.is_empty()));
    let shared = Arc::clone(&clocks.shared);
    clocks.end();
    assert_eq!(Arc::strong_count(&shared), 1, "the thread has ended");
}

#[test]
fn nothing_begins_before_they_are_right() {
    let mut host = SimHost::new();
    host.port("tx2").unplug();
    let clocks = Clocks::start(&PORTS, host);
    wait_for(&clocks, |state| state.ports[0].line.is_some());
    assert!(!clocks.begin());
    assert!(!clocks.shared.told().begun);
}

/// The simulated machine panics when a port of another name is asked for.
#[test]
fn a_thread_that_has_failed_ends_the_sending() {
    let clocks = Clocks::start(&["no port"], SimHost::new());
    let state = wait_for(&clocks, |state| state.end_now);
    assert!(!state.is_right);
    assert_eq!(state.ports[0].faults, BTreeSet::from([Fault::Clock]));
}
