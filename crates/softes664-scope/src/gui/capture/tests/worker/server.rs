// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread against a test server with the stand-in recorder.

use super::*;

#[test]
fn a_capture_from_start_to_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    assert_eq!(m.end_system.as_deref(), Some("es-1"));
    assert!(m.channels()[0].link);
    start(&w, &mut m);
    let file = file_on(tmp.path());
    // until the fake has sent all of tx_100
    until(&w, &mut m, |m| m.frames.get("cap0") == Some(&2240));
    let Phase::Running { elapsed, .. } = m.phase else {
        panic!("{:?}", m.phase)
    };
    assert!(!elapsed.is_zero());
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    let dest = tmp.path().join("mac").join(&file);
    assert_copied(&mut m, &dest);
    assert_eq!(m.frames["cap0"], 2240);
    let run = scope_file::open(&dest).unwrap();
    assert_eq!(run.channels[0].frames.len(), 2240);
    assert!(
        !tmp.path().join("home/captures").join(&file).exists(),
        "the agent's copy is deleted after the verified fetch"
    );
}

#[test]
fn a_port_that_ends_shows_and_the_capture_goes_on() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=exit_after:10");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until(&w, &mut m, |m| !m.channel_lines.is_empty());
    let line = &m.channel_lines[0];
    assert!(
        line.tone == Tone::Error && line.text.contains("cap0"),
        "{line:?}"
    );
    assert!(is_running(&m), "{:?}", m.phase);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_eq!(m.frames["cap0"], 10);
    assert!(m.take_opened().is_some(), "{:?}", m.address_lines);
}

/// A stop the agent fails (a full disk): the file is set aside, and the message says so rather than
/// offering it for a fetch.
#[test]
fn a_failed_stop_shows_the_agents_message() {
    let tmp = tempfile::tempdir().unwrap();
    sysfs(tmp.path());
    let _server = test_bins::serve_on_a_full_disk(tmp.path(), PORT, "cap0=nopace");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until(&w, &mut m, |m| !m.channel_lines.is_empty());
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    let text = told(&m).join(" ");
    assert!(
        text.contains(".failed") && !text.contains("stays on the capture machine"),
        "{text}"
    );
}

/// The file is whole, only a card was not put back: the capture is copied as after a good stop,
/// whoever ends it, and the port is named.
#[test]
fn a_card_that_was_not_put_back_does_not_lose_the_capture() {
    for by_other in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "");
        negotiating(tmp.path());
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        let file = file_on(tmp.path());
        until(&w, &mut m, |m| m.frames.get("cap0") == Some(&2240));
        break_the_card(tmp.path());
        if by_other {
            let id = reservation_on(tmp.path()).id;
            other_client(tmp.path()).release(&id, None).unwrap();
        } else {
            w.send(m.stop().unwrap());
        }
        until_ended(&w, &mut m);
        let dest = tmp.path().join("mac").join(&file);
        assert_eq!(m.take_opened(), Some(dest.clone()), "{}", said(&m));
        let lines = [card_left(), vec![Line::good(words::SAVED)]].concat();
        assert_eq!((&m.phase, &m.address_lines[..]), (&Phase::Idle, &lines[..]));
        let run = scope_file::open(&dest).unwrap();
        assert_eq!(run.channels[0].frames.len(), 2240);
        let left = fs::read_dir(tmp.path().join("home/captures")).unwrap();
        assert_eq!(left.count(), 0, "the agent's copy is deleted");
    }
}

/// A cable pulled and put back shows at the next reading, also while a capture runs.
#[test]
fn a_link_that_changes_shows() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=speed:1");
    let (w, mut m) = connect(tmp.path());
    let operstate = tmp.path().join("sys/class/net/cap0/operstate");
    let see = |m: &mut Machine, state: &str, link: bool| {
        fs::write(&operstate, state).unwrap();
        w.send(Job::Links);
        until(&w, m, |m| m.channels()[0].link == link);
    };
    see(&mut m, "down\n", false);
    see(&mut m, "up\n", true);
    start(&w, &mut m);
    see(&mut m, "down\n", false);
    // the readings do not hold up the status
    until(&w, &mut m, |m| m.frames["cap0"] > 0);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert!(m.take_opened().is_some(), "{:?}", m.address_lines);
}

/// A table of the machine is read when it is chosen: its speed and its errors show before Start.
#[test]
fn a_table_of_the_machine_is_read_when_chosen() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=idle");
    let tables = tmp.path().join("home/tables");
    fs::create_dir_all(&tables).unwrap();
    fs::write(tables.join("t100.bin"), table_of(100)).unwrap();
    fs::write(tables.join("t1000.bin"), table_of(1000)).unwrap();
    // listed, as it begins like a table
    fs::write(tables.join("large.bin"), table_of(100)).unwrap();
    let large = fs::File::options()
        .write(true)
        .open(tables.join("large.bin"));
    large.unwrap().set_len(33 << 20).unwrap();
    let path = |name: &str| tables.join(name).display().to_string();

    let (w, mut m) = connect(tmp.path());
    let state = |m: &Machine| m.table.as_ref().unwrap().state.clone();
    for (name, why) in [
        (
            "t1000.bin",
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
        ("none.bin", "This file cannot be read."),
        ("large.bin", "This file cannot be read."),
    ] {
        w.send(m.choose_table(&path(name)));
        until(&w, &mut m, |m| state(m) != TableState::Reading);
        match state(&m) {
            TableState::Bad(lines) => assert_eq!(lines[0], Line::error(why)),
            state => panic!("{state:?}"),
        }
        assert!(m.connected() && !m.can_start());
    }
    w.send(m.choose_table(&path("t100.bin")));
    until(&w, &mut m, |m| m.speed_mbps() == Some(100));
    w.send(m.start().unwrap());
    until(&w, &mut m, is_running);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    let run = scope_file::open(&m.take_opened().unwrap()).unwrap();
    assert_eq!(run.meta.speed_mbps, Some(100));
}

/// Cancel after `hello` but before the lists are in: the session ends.
#[test]
fn cancel_counts_until_the_lists_are_in() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let connect = connector(address(tmp.path()));
    let w = Worker::spawn(
        Box::new(move |cancel| {
            let s = connect(cancel)?;
            cancel.store(true, Ordering::SeqCst);
            Ok(s)
        }),
        Back::default(),
        Arc::new(AtomicBool::new(false)),
        Box::new(|| {}),
    );
    let mut m = connecting();
    until_ended(&w, &mut m);
    assert_eq!((&m.phase, said(&m)), (&Phase::Idle, ""));
}

#[test]
fn a_failed_connect_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let w = spawn(tmp.path(), Back::default(), &Arc::default());
    let mut m = connecting();
    until_ended(&w, &mut m);
    let why = "Cannot connect: nothing is running at this address.";
    assert_eq!(m.address_lines, error(why));
}
