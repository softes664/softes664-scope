// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The put-back on the simulated machine, after an end at every change that a sending makes.

use std::collections::BTreeMap;

use super::*;
use crate::kernel::Part;
use crate::notes::Notes;
use crate::port;
use crate::refuse::Refusal;
use crate::sim::{Change, End, SENDING_QDISCS, SimHost, SimPort, os_error};

const PORTS: [&str; 2] = ["tx1", "tx2"];

/// A machine with a folder of the program.
struct Machine {
    host: SimHost,
    run: RunFolder,
    /// What the ports were like.
    found: BTreeMap<&'static str, SimPort>,
    folder: tempfile::TempDir,
}

impl Machine {
    /// The simulated machine as `change` has changed it.
    fn new(change: impl FnOnce(&mut SimHost)) -> Machine {
        let folder = tempfile::tempdir().unwrap();
        let mut host = SimHost::new();
        change(&mut host);
        host.run = Some(folder.path().to_owned());
        Machine {
            found: host.later(),
            host,
            run: RunFolder::new(folder.path().to_owned()),
            folder,
        }
    }

    /// Sets both ports, up to the first refusal.
    fn set(&mut self) -> Result<(), Refusal> {
        let mut notes = Notes::begin(self.run.notes()).unwrap();
        for name in PORTS {
            let set = port::set(name, 100, &mut self.host, &self.run, &mut notes);
            let port = name.to_owned();
            set.map_err(|why| Refusal::Port { port, why })?;
        }
        Ok(())
    }

    /// Puts back, by another program than the one before.
    fn put_back(&mut self) -> Outcome {
        self.host.next_program();
        put_back(&self.run, &mut self.host).unwrap()
    }

    /// Asserts that the ports are as they were and that nothing in the folder says otherwise.
    #[track_caller]
    fn assert_as_found(&self, when: &str) {
        for (name, port) in self.host.later() {
            assert_eq!(port, self.found[name], "{when}: {name}");
        }
        let left = std::fs::read_dir(self.folder.path()).unwrap().count();
        assert_eq!(left, 0, "{when}: files in the folder");
    }
}

/// The machines that a sending may find.
fn machines() -> [(&'static str, Machine); 4] {
    [
        ("a link of both sides", Machine::new(|_| ())),
        (
            "as after a recording",
            Machine::new(|host| {
                host.port("tx1").set_queues(4, 1);
                host.port("tx1").fix_speed(10);
            }),
        ),
        (
            "off",
            Machine::new(|host| {
                host.port("tx1").on = false;
                host.port("tx2").on = false;
                host.port("tx2").set_queues(4, 1);
            }),
        ),
        (
            "right already",
            Machine::new(|host| host.port("tx2").fix_speed(100)),
        ),
    ]
}

/// How many changes the settings of the machine `number` need.
fn changes_of(number: usize) -> usize {
    let (_, mut machine) = machines().into_iter().nth(number).unwrap();
    machine.set().unwrap();
    machine.host.changes.len()
}

#[test]
fn an_end_at_any_change_leaves_the_ports_as_they_were() {
    for number in 0..machines().len() {
        let changes = changes_of(number);
        for at in 0..=changes {
            for end in [End::Fault, End::Kill] {
                let (name, mut machine) = machines().into_iter().nth(number).unwrap();
                machine.host.end = Some((at, end));
                assert_eq!(
                    machine.set().is_ok(),
                    at == changes,
                    "{name}, {at}, {end:?}"
                );
                let when = format!("{name}, {end:?} at change {at}");
                assert_eq!(machine.put_back(), Outcome::default(), "{when}");
                machine.assert_as_found(&when);

                let host = machine.host.clone();
                assert_eq!(
                    put_back(&machine.run, &mut machine.host),
                    Ok(Outcome::default())
                );
                assert_eq!(machine.host, host, "{when}: a second put-back");
            }
        }
    }
}

/// The mark is there as long as something of its port is not back.
#[test]
fn a_put_back_that_is_killed_is_finished_by_the_next() {
    for at in 0.. {
        let mut machine = Machine::new(|host| host.port("tx1").set_queues(4, 1));
        machine.set().unwrap();
        machine.host.next_program();
        machine.host.end = Some((at, End::Kill));
        let outcome = put_back(&machine.run, &mut machine.host).unwrap();
        if at >= machine.host.changes.len() {
            assert_eq!(outcome, Outcome::default());
            machine.assert_as_found("whole");
            assert!(at > 10, "{at} changes for two ports");
            return;
        }
        let later = machine.host.later();
        for name in PORTS
            .iter()
            .filter(|name| later[*name] != machine.found[*name])
        {
            let marked = machine.run.marked().unwrap();
            assert!(marked.iter().any(|port| port == name), "{at}: {name}");
        }
        assert_eq!(machine.put_back(), Outcome::default(), "{at}");
        machine.assert_as_found(&format!("killed at change {at}"));
    }
}

/// Killed between the notes of the second port: that was not touched yet, and a restart of its card would
/// lose what is not noted.
#[test]
fn a_port_whose_notes_are_not_whole_is_left_alone() {
    let mut whole = Machine::new(|_| ());
    whole.set().unwrap();
    let mut of_tx2 = notes::read(&whole.run.notes()).unwrap();
    of_tx2.retain(|note| note.port == "tx2");
    assert!(of_tx2.len() > 5, "{of_tx2:?}");
    for count in 0..of_tx2.len() {
        let mut machine = Machine::new(|_| ());
        let mut notes = Notes::begin(machine.run.notes()).unwrap();
        port::set("tx1", 100, &mut machine.host, &machine.run, &mut notes).unwrap();
        machine.run.mark("tx2").unwrap();
        for note in &of_tx2[..count] {
            notes.add(note).unwrap();
        }
        assert_eq!(machine.put_back(), Outcome::default(), "{count}");
        let mut changes = machine.host.changes.iter();
        assert!(changes.all(|(name, _)| name == "tx1"), "{count}");
        machine.assert_as_found(&format!("{count} notes"));
    }
}

/// Its link has gone while the first port was set: what it had could not be put back.
#[test]
fn a_fixed_speed_that_is_no_longer_told_is_not_noted() {
    let mut machine = Machine::new(|host| {
        host.port("tx2").fix_speed(10);
        host.port("tx2").unplug();
    });
    let why = crate::refuse::PortRefusal::SpeedNotTold;
    let port = "tx2".to_owned();
    assert_eq!(machine.set(), Err(Refusal::Port { port, why }));
    assert_eq!(machine.put_back(), Outcome::default());
    assert!(machine.host.changes.iter().all(|(name, _)| name == "tx1"));
    machine.assert_as_found("the first port is back");
}

#[test]
fn a_step_that_fails_is_named_and_stays_noted_while_the_rest_is_done() {
    let ethtool = Change::Ethtool;
    for broken in [
        Change::Off,
        ethtool(Part::Channels),
        ethtool(Part::Ring),
        ethtool(Part::Link),
        ethtool(Part::Pause),
        ethtool(Part::Eee),
        Change::NoQdiscs,
        Change::On,
        Change::Rate,
    ] {
        let mut machine = Machine::new(|host| host.port("tx1").set_queues(4, 1));
        machine.set().unwrap();
        machine.host.broken = Some(("tx1", broken));
        let outcome = machine.put_back();
        assert_eq!(outcome.left, [format!("port tx1: {}", os_error())]);
        let tried = |port| {
            let of_port = machine.host.changes.iter().filter(|(name, _)| name == port);
            of_port.count()
        };
        assert_eq!(
            (tried("tx1"), tried("tx2")),
            (9, 8),
            "{broken:?}: all is tried"
        );
        assert_eq!(machine.host.later()["tx2"], machine.found["tx2"]);
        assert_eq!(machine.run.marked().unwrap(), ["tx1"], "{broken:?}");

        machine.host.broken = None;
        assert_eq!(machine.put_back(), Outcome::default());
        machine.assert_as_found(&format!("{broken:?}, once it works again"));
    }
}

/// The failure of a file does not hide what else is left.
#[test]
fn notes_or_marks_that_cannot_be_written_are_named_beside_the_rest() {
    let of_port = format!("port tx1: {}", os_error());
    let left = |blocked: &str, marks: &[&str]| {
        let mut machine = Machine::new(|_| ());
        machine.set().unwrap();
        machine.host.port("tx2").index = None;
        machine.host.broken = Some(("tx1", Change::Rate));
        // A folder is no file to be written or removed.
        std::fs::create_dir(machine.folder.path().join(blocked)).unwrap();
        let outcome = machine.put_back();
        assert_eq!(outcome.gone, ["tx2"], "{blocked}");
        let mut marked = machine.run.marked().unwrap();
        marked.sort_unstable();
        assert_eq!(marked, marks, "{blocked}");
        std::fs::remove_dir(machine.folder.path().join(blocked)).unwrap();
        machine.host.broken = None;
        assert!(machine.put_back().left.is_empty(), "{blocked}");
        assert_eq!(machine.host.later()["tx1"], machine.found["tx1"]);
        outcome.left
    };
    // The old notes stay, so both ports stay marked.
    for (blocked, marks) in [
        ("notes.new", &["tx1", "tx2"][..]),
        ("sending-odd", &["odd", "tx1"]),
    ] {
        let left = left(blocked, marks);
        assert_eq!((left.len(), &left[0]), (2, &of_port), "{left:?}");
    }
}

/// Without a link nothing waits for one.
#[test]
fn a_port_without_a_link_is_put_back() {
    let mut machine = Machine::new(|_| ());
    machine.set().unwrap();
    for name in PORTS {
        machine.host.port(name).unplug();
        machine.found.get_mut(name).unwrap().unplug();
    }
    assert_eq!(machine.put_back(), Outcome::default());
    machine.assert_as_found("no link");
}

#[test]
fn a_port_that_is_gone_is_said_and_dropped() {
    let mut machine = Machine::new(|_| ());
    machine.set().unwrap();
    machine.host.port("tx1").index = None;
    let gone = Outcome {
        left: vec![],
        gone: vec!["tx1".to_owned()],
    };
    assert_eq!(machine.put_back(), gone);
    assert_eq!(machine.host.later()["tx2"], machine.found["tx2"]);
    assert_eq!(machine.run.marked().unwrap(), Vec::<String>::new());
    assert_eq!(machine.put_back(), Outcome::default());
}

/// Set by somebody after ours was taken away by hand, one of our kind among them.
#[test]
fn a_qdisc_of_somebody_else_stays() {
    let of_our_kind = SENDING_QDISCS.replace("100:", "8009:");
    for theirs in ["qdisc fq 8009: root refcnt 2 \n", &of_our_kind] {
        let mut machine = Machine::new(|_| ());
        machine.set().unwrap();
        theirs.clone_into(&mut machine.host.port("tx1").qdiscs);
        assert_eq!(machine.put_back(), Outcome::default());
        assert_eq!(machine.host.port("tx1").qdiscs, theirs);
    }
}

#[test]
fn notes_that_cannot_be_read_change_nothing() {
    let mut machine = Machine::new(|_| ());
    machine.set().unwrap();
    std::fs::write(machine.run.notes(), "junk\n").unwrap();
    machine.host.next_program();
    assert!(put_back(&machine.run, &mut machine.host).is_err());
    assert_eq!(machine.host.changes, []);
    assert_eq!(machine.run.marked().unwrap().len(), 2);
}

/// A program that was killed between the mark and the first note.
#[test]
fn a_mark_without_a_note_goes() {
    let mut machine = Machine::new(|_| ());
    machine.run.mark("tx1").unwrap();
    assert_eq!(machine.put_back(), Outcome::default());
    assert_eq!(machine.host.changes, []);
    machine.assert_as_found("a mark alone");
}
