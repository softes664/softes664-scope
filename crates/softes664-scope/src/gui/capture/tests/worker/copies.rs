// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Copies that fail, after a Stop and after a Connect that found the capture ended: what is said,
//! what becomes of the agent's file, and what the next Connect does.

use super::super::live::copies;
use super::*;

const NOT_COPIED: &str = "The file was not copied.";
const STAYS: &str = "The file was not copied. It stays on the capture machine.";
const OVER: &str = "Capture stopped. Connect to get its file.";
const DAMAGED: &str = "It arrived damaged.";

/// Up to the `release` after a Stop: the file of the capture is asked for next.
fn stopped_here() -> Script {
    let runs = status(Some(cap0_running(10, 1, &[])), None);
    let end = vec![runs, stopped(4), released()];
    [greeting(None), started(), end].concat()
}

/// Up to `files` after a Connect that finds the capture ended.
fn found_ended() -> Script {
    let last = Some(done(4));
    coming_back(over(), vec![status(None, last)])
}

/// The answers to a copy whose recording does not match its sum.
fn damaged() -> Script {
    copying(sent(b"file", "0".repeat(64)))
}

/// Connects to the agent in `dir`, captures and presses Stop; until the session has ended.
fn stop_a_capture(dir: &Path) -> Machine {
    let (w, mut m) = connect(dir);
    start(&w, &mut m);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    m
}

/// The next Connect of `m`, until the session has ended.
fn come_back(dir: &Path, m: &mut Machine) -> Vec<Report> {
    let w = begin_again(dir, m, &Arc::default());
    until_ended(&w, m)
}

/// The capture has not come: `lines` say so, nothing but its table is in its folder here, and the next
/// Connect asks for it again when it is `kept`.
#[track_caller]
fn assert_not_copied(dir: &Path, m: &mut Machine, lines: &[&str], kept: bool) {
    assert_eq!((told(m), &m.phase), (texts(lines), &Phase::Idle));
    assert_eq!(m.take_opened(), None);
    assert_eq!(m.back().own.is_some(), kept, "{lines:?}");
    assert_eq!(here(dir), KEPT, "{lines:?}");
}

fn texts(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| (*l).to_owned()).collect()
}

/// Wherever the connection is lost, as often as it is: the next Connect fetches the file, and says
/// only that the capture has ended, which the user knows. The files come into the folder of the table.
#[test]
fn a_copy_that_a_lost_connection_ended_is_tried_again() {
    let all = whole(&recorded()).1;
    let cut = |bytes: &[u8]| ("fetch", bytes.to_vec());
    for (n, last) in [
        // the note does not come
        vec![cut(b"")],
        copying(cut(b"")),
        copying(cut(b"{\"ev\":\"da")),
        copying(half()),
        copying(cut(&all[..all.len() - 1])),
    ]
    .into_iter()
    .enumerate()
    {
        let tmp = tempfile::tempdir().unwrap();
        let lost = || [last.clone(), vec![CLOSE]].concat();
        let scripts = vec![
            [stopped_here(), lost()].concat(),
            [found_ended(), lost()].concat(),
            [found_ended(), fetched()].concat(),
        ];
        let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
        let peer = scripted_each(tmp.path(), scripts);
        let mut m = stop_a_capture(tmp.path());
        let lines = [NOT_COPIED, OVER, "The connection was lost."];
        assert_not_copied(tmp.path(), &mut m, &lines, true);
        come_back(tmp.path(), &mut m);
        assert_not_copied(tmp.path(), &mut m, &lines, true);

        let seen = come_back(tmp.path(), &mut m);
        let sentence = seen.iter().find_map(|r| match r {
            Report::Connected {
                found: Found::Ended { line, .. },
                ..
            } => Some(line.clone()),
            _ => None,
        });
        assert_eq!(sentence, Some(Line::good(words::ENDED)), "{n}");
        assert_here(tmp.path(), &mut m);
        assert_eq!(here(tmp.path()), WHOLE);
        assert_eq!(
            m.back(),
            Back {
                dir: m.back().dir,
                ..Back::default()
            }
        );
        assert_eq!(peer.join().unwrap(), expected, "{n}");
    }
}

/// The agent has forgotten how the capture ended, and the connection goes before the list of its
/// files; at the next Connect again. That counts as no failed copy.
#[test]
fn a_connection_lost_before_the_copy_begins_keeps_the_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let no_list = || vec![("files", Vec::new()), CLOSE];
    let end = vec![status(None, None), released()];
    let scripts = vec![
        [greeting(None), started(), end, no_list()].concat(),
        coming_back(over(), [vec![status(None, None)], no_list()].concat()),
    ];
    let peer = scripted_each(tmp.path(), scripts);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let lines = [NOT_COPIED, OVER, "The connection was lost."];
    assert_not_copied(tmp.path(), &mut m, &lines, true);
    come_back(tmp.path(), &mut m);
    assert_not_copied(tmp.path(), &mut m, &lines, true);
    assert!(!m.back().copy_failed);
    peer.join().unwrap();
}

/// The agent keeps the only good copy. The next Connect tries once more; a second failure says
/// where the file is, and then the form comes, in which a new capture can be started.
#[test]
fn a_damaged_copy_deletes_nothing_and_does_not_hold_up_the_next_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let scripts = vec![
        [stopped_here(), damaged()].concat(),
        [found_ended(), damaged()].concat(),
        [greeting(None), started()].concat(),
    ];
    let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
    let peer = scripted_each(tmp.path(), scripts);
    let mut m = stop_a_capture(tmp.path());
    assert_not_copied(tmp.path(), &mut m, &[NOT_COPIED, OVER, DAMAGED], true);
    come_back(tmp.path(), &mut m);
    let lines = [words::ENDED, STAYS, DAMAGED];
    assert_not_copied(tmp.path(), &mut m, &lines, false);

    let w = again(tmp.path(), &mut m);
    assert_eq!((&m.phase, told(&m)), (&Phase::Ready, Vec::new()));
    start(&w, &mut m);
    disconnect(&w, &mut m);
    let got = peer.join().unwrap();
    assert_eq!(got[..2], expected[..2], "no delete");
    assert!(got[2].starts_with(&expected[2]), "{:?}", got[2]);
}

/// A lost connection between two damaged copies changes nothing.
#[test]
fn a_damaged_copy_is_tried_once_more_over_a_lost_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let scripts = vec![
        [stopped_here(), damaged()].concat(),
        [found_ended(), copying(half()), vec![CLOSE]].concat(),
        [found_ended(), damaged()].concat(),
    ];
    let peer = scripted_each(tmp.path(), scripts);
    let mut m = stop_a_capture(tmp.path());
    let lost = "The connection was lost.";
    come_back(tmp.path(), &mut m);
    assert_not_copied(tmp.path(), &mut m, &[NOT_COPIED, OVER, lost], true);
    come_back(tmp.path(), &mut m);
    let lines = [words::ENDED, STAYS, DAMAGED];
    assert_not_copied(tmp.path(), &mut m, &lines, false);
    peer.join().unwrap();
}

/// The folder of the captures cannot be made, not at the start either; once it can, the next Connect
/// brings the files and writes the table.
#[test]
fn a_fault_of_this_computer_can_be_put_right() {
    let tmp = tempfile::tempdir().unwrap();
    let scripts = vec![stopped_here(), [found_ended(), fetched()].concat()];
    let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
    let peer = scripted_each(tmp.path(), scripts);
    let mac = tmp.path().join("mac");
    fs::write(&mac, b"in the way").unwrap();
    let mut m = stop_a_capture(tmp.path());
    let why = format!("{}: File exists.", mac.display());
    let lines = [NOT_COPIED, OVER, &why];
    assert_eq!((told(&m), &m.phase), (texts(&lines), &Phase::Idle));
    assert!(m.back().own.is_some());

    fs::remove_file(&mac).unwrap();
    come_back(tmp.path(), &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(here(tmp.path()), WHOLE);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The copy after the minute: only a Cancel ends it for good.
#[test]
fn the_copy_of_a_capture_that_ended_away() {
    let lost = "The connection was lost.";
    for (what, fetch, cancels, lines) in [
        (
            "lost",
            [copying(half()), vec![CLOSE]].concat(),
            false,
            &[NOT_COPIED, OVER, lost][..],
        ),
        ("damaged", damaged(), false, &[NOT_COPIED, OVER, DAMAGED]),
        (
            "cancelled",
            copying(half()),
            true,
            &[words::ENDED_AWAY, words::COPY_CANCELLED],
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let first = [greeting(None), started(), vec![CLOSE]].concat();
        let second = [found_ended(), fetch].concat();
        let expected = names(&second);
        let peer = scripted_each(tmp.path(), vec![first, second]);
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until_ended(&w, &mut m);

        let cancel = Arc::new(AtomicBool::new(false));
        let w = begin_again(tmp.path(), &mut m, &cancel);
        until(&w, &mut m, |m| matches!(m.phase, Phase::Fetching { .. }));
        assert_eq!(said(&m), words::ENDED_AWAY, "{what}");
        if cancels {
            let deadline = Instant::now() + LIMIT;
            while copies(tmp.path()) != [2] {
                assert!(Instant::now() < deadline, "half the file does not come");
                thread::sleep(Duration::from_millis(5));
            }
            cancel.store(true, Ordering::SeqCst);
        }
        until_ended(&w, &mut m);
        let kept = lines.contains(&OVER);
        assert_not_copied(tmp.path(), &mut m, lines, kept);
        assert_eq!(peer.join().unwrap()[1], expected, "{what}: no delete");
    }
}

/// The refusal of `cmd` because of `why`.
fn refused(cmd: &'static str, why: &str) -> (&'static str, Vec<u8>) {
    (cmd, line(&Event::error(cmd, why)))
}

/// The agent cannot open the recording now: it is not said to be gone, and it comes once the agent can.
#[test]
fn a_file_that_the_agent_cannot_read_now_is_not_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let why = format!("{RECORDING}: Permission denied (os error 13)");
    let scripts = vec![
        [stopped_here(), copying(refused("fetch", &why))].concat(),
        [found_ended(), fetched()].concat(),
    ];
    let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
    let peer = scripted_each(tmp.path(), scripts);
    let mut m = stop_a_capture(tmp.path());
    let why = format!("{why}.");
    assert_not_copied(tmp.path(), &mut m, &[NOT_COPIED, OVER, &why], true);
    come_back(tmp.path(), &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// Nobody knows how the capture ended, and the agent leaves out of its list what it cannot open now: that
/// proves nothing, so the next Connect looks once more, and nobody says where the file is.
#[test]
fn a_list_without_the_recording_proves_nothing() {
    let unlisted = || vec![status(None, None), files(&["other-A.pcapng"])];
    let nobody_knows = || coming_back(over(), unlisted());
    let end = vec![status(None, None), released(), files(&[])];
    let first = [greeting(None), started(), end].concat();
    let why = "The capture machine lists no recording of it.";
    for listed in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let second = if listed {
            let found = vec![status(None, None), files(&[RECORDING])];
            [coming_back(over(), found), fetched()].concat()
        } else {
            nobody_knows()
        };
        let scripts = vec![first.clone(), second];
        let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
        let peer = scripted_each(tmp.path(), scripts);
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until_ended(&w, &mut m);
        assert_not_copied(tmp.path(), &mut m, &[NOT_COPIED, OVER, why], true);
        come_back(tmp.path(), &mut m);
        if listed {
            assert_here(tmp.path(), &mut m);
        } else {
            let lines = [words::ENDED, NOT_COPIED, why];
            assert_not_copied(tmp.path(), &mut m, &lines, false);
        }
        assert_eq!(peer.join().unwrap(), expected);
    }
}

/// The agent cannot list its files, or answers the question with something else: that counts as a
/// failed copy, so the second one gives up the capture and the form comes.
#[test]
fn a_list_of_files_that_always_fails_does_not_hold_up_the_next_capture() {
    let why = "/data/captures: Permission denied (os error 13)";
    let refused = vec![refused("files", why)];
    let other_answer = vec![("files", line(&Event::Released { id: "r-1".into() }))];
    for fails in [refused, other_answer] {
        let tmp = tempfile::tempdir().unwrap();
        let found = || {
            let found = coming_back(over(), vec![status(None, None)]);
            [found, fails.clone()].concat()
        };
        let scripts = vec![
            [greeting(None), started(), vec![CLOSE]].concat(),
            found(),
            found(),
            greeting(None),
        ];
        let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
        let peer = scripted_each(tmp.path(), scripts);
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until_ended(&w, &mut m);

        come_back(tmp.path(), &mut m);
        assert_eq!(told(&m)[..2], texts(&[NOT_COPIED, OVER]));
        assert!(m.back().own.is_some());
        come_back(tmp.path(), &mut m);
        assert_eq!(told(&m)[..2], texts(&[words::ENDED, STAYS]));
        assert_eq!(m.back().own, None);

        let w = again(tmp.path(), &mut m);
        assert_eq!((&m.phase, told(&m)), (&Phase::Ready, Vec::new()));
        disconnect(&w, &mut m);
        assert_eq!(peer.join().unwrap()[1..], expected[1..]);
    }
}
