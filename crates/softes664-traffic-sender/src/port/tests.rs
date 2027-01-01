// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The settings on the simulated machine: what is there at the end of [`set`], and what stops it.

use super::*;
use crate::refuse::QUEUES_NEEDED;
use crate::sim::{Change, SimHost, Unread, os_error};

/// The folder of the program, gone at the end of the test.
struct Folder {
    folder: tempfile::TempDir,
    run: RunFolder,
}

/// `host`, whose changes are watched from now on, with the folder.
fn watched(host: &mut SimHost) -> Folder {
    let folder = tempfile::tempdir().unwrap();
    host.run = Some(folder.path().to_owned());
    Folder {
        run: RunFolder::new(folder.path().to_owned()),
        folder,
    }
}

/// Sets `tx1` of `host` for 100 Mb/s; gives the answer and what is noted.
fn set_tx1(host: &mut SimHost) -> (Result<(), PortRefusal>, Vec<Was>) {
    let Folder { run, folder } = watched(host);
    let mut notes = Notes::begin(run.notes()).unwrap();
    let answer = set("tx1", 100, host, &run, &mut notes);
    let noted = crate::notes::read(&run.notes()).unwrap();
    assert!(noted.iter().all(|note| note.port == "tx1"));
    drop(folder);
    let was = noted.into_iter().map(|note| note.was);
    (answer, was.collect())
}

/// The changes of `host` so far, all of them of `tx1`.
fn changes(host: &SimHost) -> Vec<Change> {
    let of_tx1 = |(port, change): &(String, Change)| {
        assert_eq!(port, "tx1");
        *change
    };
    host.changes.iter().map(of_tx1).collect()
}

/// Asserts that `tx1` is as a sending needs it, also after what the changes cause later.
#[track_caller]
fn assert_ready(host: &SimHost) {
    let mut later = SimHost::new();
    *later.port("tx1") = host.later()["tx1"].clone();
    assert_eq!(later.has_link("tx1"), Ok(true));
    let link = later.link_settings("tx1").unwrap();
    assert!(link.fixed && link.full_duplex);
    assert_eq!(link.speed_mbps, Some(100));
    assert_eq!(later.ethtool("tx1", Part::Pause).unwrap()[1..], [0, 0, 0]);
    assert_eq!(later.ethtool("tx1", Part::Eee).unwrap()[5], 0);
    assert_eq!(later.ethtool("tx1", Part::Ring).unwrap()[8], 4096);
    assert!(later.ethtool("tx1", Part::Channels).unwrap()[8] >= QUEUES_NEEDED);
    assert_eq!(has_our_qdisc("tx1", &mut later), Ok(true));
}

/// Everything is made while the port is off.
#[test]
fn a_port_is_set_with_one_restart() {
    let mut host = SimHost::new();
    let (answer, noted) = set_tx1(&mut host);
    assert_eq!(answer, Ok(()));
    assert_ready(&host);
    let ethtool = Change::Ethtool;
    let made = [
        Change::Off,
        ethtool(Part::Ring),
        ethtool(Part::Link),
        ethtool(Part::Pause),
        ethtool(Part::Eee),
        Change::Qdiscs,
        Change::On,
    ];
    assert_eq!(changes(&host), made);
    let mut before = SimHost::new();
    let was = |part, host: &mut SimHost| Was::Ethtool {
        part,
        words: host.ethtool("tx1", part).unwrap(),
    };
    let expected = [
        Was::On(true),
        was(Part::Ring, &mut before),
        was(Part::Link, &mut before),
        was(Part::Pause, &mut before),
        was(Part::Eee, &mut before),
        Was::Qdiscs {},
        Was::Rate(before.clock_rate("tx1").unwrap()),
    ];
    assert_eq!(noted, expected);
}

#[test]
fn what_is_right_already_is_neither_made_nor_noted() {
    let mut host = SimHost::new();
    let port = host.port("tx1");
    port.fix_speed(100);
    port.parts.get_mut(&Part::Ring).unwrap()[8] = 4096;
    port.parts.insert(Part::Pause, vec![0x12, 0, 0, 0]);
    port.parts.get_mut(&Part::Eee).unwrap()[5] = 0;
    let (answer, noted) = set_tx1(&mut host);
    assert_eq!(answer, Ok(()));
    assert_ready(&host);
    let made = [Change::Off, Change::Qdiscs, Change::On];
    assert_eq!(changes(&host), made);
    let is_ethtool = |was: &Was| matches!(was, Was::Ethtool { .. });
    assert!(!noted.iter().any(is_ethtool), "{noted:?}");
}

#[test]
fn a_card_gets_the_largest_ring_that_it_has() {
    for (most, now, then) in [(4096, 2048, 4096), (512, 256, 512), (512, 512, 512)] {
        let mut host = SimHost::new();
        let ring = vec![0x10, 4096, 0, 0, most, 200, 0, 0, now];
        host.port("tx1").parts.insert(Part::Ring, ring.clone());
        let (answer, noted) = set_tx1(&mut host);
        assert_eq!(answer, Ok(()));
        let mut expected = ring.clone();
        expected[8] = then;
        assert_eq!(host.ethtool("tx1", Part::Ring), Ok(expected));
        let words = ring;
        let part = Part::Ring;
        assert_eq!(noted.contains(&Was::Ethtool { part, words }), now != then);
    }
}

/// As a recording leaves it; the kernel learns of the others only while the port is on.
#[test]
fn a_port_with_one_queue_gets_all_that_its_card_has() {
    for on in [true, false] {
        let mut host = SimHost::new();
        host.port("tx1").set_queues(4, 1);
        host.port("tx1").on = on;
        assert_eq!(set_tx1(&mut host).0, Ok(()), "{on}");
        assert_ready(&host);
        assert_eq!(host.ethtool("tx1", Part::Channels).unwrap()[8], 4);
    }
}

#[test]
fn a_port_that_is_being_recorded_is_marked_and_not_changed() {
    let mut host = SimHost::new();
    host.port("tx1").recorded = true;
    let (answer, noted) = set_tx1(&mut host);
    assert_eq!(answer, Err(PortRefusal::Recorded));
    assert_eq!((changes(&host), noted), (vec![], vec![]));
}

#[test]
fn a_link_that_does_not_come_ends_the_wait() {
    let mut host = SimHost::new();
    host.port("tx1").unplug();
    assert_eq!(set_tx1(&mut host).0, Err(PortRefusal::NoLink(100)));
}

/// Nothing is changed when the machine does not tell what there is to be put back.
#[test]
fn what_cannot_be_read_or_noted_is_not_changed() {
    let parts = Part::ALL.map(Unread::Ethtool);
    let others = [Unread::IsRecorded, Unread::IsOn, Unread::Rate];
    for unread in parts.into_iter().chain(others) {
        let mut host = SimHost::new();
        host.port("tx1").unread = Some(unread);
        let (answer, noted) = set_tx1(&mut host);
        assert_eq!(answer, Err(PortRefusal::Unread(os_error())), "{unread:?}");
        assert_eq!((changes(&host), noted), (vec![], vec![]), "{unread:?}");
    }
    let mut host = SimHost::new();
    let Folder { run, folder } = watched(&mut host);
    let mut notes = Notes::begin(run.notes()).unwrap();
    let none = RunFolder::new(folder.path().join("none"));
    let answer = set("tx1", 100, &mut host, &none, &mut notes);
    assert!(
        matches!(answer, Err(PortRefusal::NotNoted(_))),
        "{answer:?}"
    );
    assert_eq!(changes(&host), []);
}
