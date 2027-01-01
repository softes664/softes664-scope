// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The maximum size of a capture, at which the agent stops it by itself.

use super::*;

/// `line`, a `start`, with the maximum size `mb`.
fn with_max(line: &str, mb: u32) -> String {
    let open = line.strip_suffix('}').expect("an object");
    format!(r#"{open},"max_mb":{mb}}}"#)
}

/// Waits until the agent has said that the capture `capture` is as large as it may get, 1 MB. It gets
/// no command for this.
fn is_full(server: &mut Server, capture: &str) {
    let line = format!("agent: {capture} has reached the size limit set for it, 1 MB");
    until("the maximum size", || {
        server.log_now().contains(&line).then_some(())
    });
}

/// A capture ends at its maximum with nobody asking anything, in a reservation when it is `reserved`:
/// every command has the agent look at the size, so the test sends none before the agent has seen it.
fn ends_by_itself(reserved: bool) {
    let env = Env::new("cap0=loop");
    env.set_sys("cap0", "card", AUTO);
    let (mut server, mut c) = env.client();
    let id = reserved.then(|| reserve(&mut c, &["es-1"]));
    let mut start = with_max(&start_line(&["cap0"]), 1);
    if let Some(id) = &id {
        start = with_id(&start, id);
    }
    let capture = started(c.cmd(&start));
    is_full(&mut server, &capture);

    let (captures, last) = c.status();
    assert_eq!(captures, []);
    let [ended] = <[Finished; 1]>::try_from(last).unwrap();
    assert_eq!(ended.capture, capture);
    assert_eq!(ended.reached_max_mb, Some(1));
    assert!(ended.failed.is_empty(), "{ended:?}");
    assert!(ended.size() >= 1_000_000, "{ended:?}");
    assert_eq!(env.note(&capture).reached_max_mb, Some(1));
    assert!(finished(&env, &capture), "{:?}", env.files());
    assert_eq!((ended.cards, env.card("cap0")), (None, AUTO.to_owned()));
    let still: Vec<(String, bool)> = id.into_iter().map(|id| (id, false)).collect();
    assert_eq!(held(&mut c), still);
}

#[test]
fn a_capture_in_a_reservation_ends_at_its_maximum_size() {
    ends_by_itself(true);
}

#[test]
fn a_capture_in_no_reservation_ends_at_its_maximum_size() {
    ends_by_itself(false);
}

/// The maximum size of a capture whose `start` names none, as `status` tells it.
fn maximum(c: &mut Client) -> u32 {
    match c.cmd(STATUS) {
        Event::Status { max_capture_mb, .. } => max_capture_mb,
        ev => panic!("expected status, got {ev:?}"),
    }
}

#[test]
fn the_status_tells_the_maximum_size_of_the_configuration() {
    let env = Env::new("");
    let cmd = env.server_command(&env.socket());
    let config = env.dir.path().join("agent.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("max_capture_mb = 500\n{text}")).unwrap();
    let mut server = Server::spawn(cmd, &env.socket());
    server.serves().unwrap();
    assert_eq!(maximum(&mut server.connect()), 500);
}

/// Only the capture that has reached its maximum ends; one stopped by a client has not reached any.
#[test]
fn a_capture_at_its_maximum_size_leaves_the_other_running() {
    let env = Env::new("cap0=loop;pa=loop;pb=loop,net:B");
    let (mut server, mut c) = env.client();
    let two = started(c.cmd(&start_line(&["pa", "pb"])));
    let one = started(c.cmd(&with_max(&start_line(&["cap0"]), 1)));
    is_full(&mut server, &one);

    assert_eq!(maximum(&mut c), 2000, "the default");
    let running = c.running();
    assert_eq!((&running.capture, running.max_mb), (&two, 2000));
    let [ended] = <[Finished; 1]>::try_from(c.status().1).unwrap();
    assert_eq!((ended.capture, ended.reached_max_mb), (one, Some(1)));
    assert_eq!(c.stop(&two).reached_max_mb, None);
    assert_eq!(env.note(&two).reached_max_mb, None);
    assert!(finished(&env, &two), "{:?}", env.files());
}

/// A recorder that outlives the stop at the maximum: result and note come after its end and still say why
/// the capture ended.
#[test]
fn a_recorder_that_goes_on_at_the_maximum_size_is_waited_for() {
    let mut env = Env::new("");
    let go = env.dir.path().join("go");
    env.fake_modes = format!("cap0=loop,stuck,from:{}", go.display());
    let mut server = env.serve_within(&[("SCOPE_TEST_KILL_MS", 300)]);
    let mut c = server.connect();
    let capture = started(c.cmd(&with_max(&start_line(&["cap0"]), 1)));
    kill(env.process("cap0", true));
    // no frame before, so the capture is not full while its guard still runs
    fs::write(&go, b"").unwrap();
    is_full(&mut server, &capture);
    let waiting = c.status().1.remove(0);
    assert!(waiting.waits.is_some(), "{waiting:?}");
    assert_eq!(waiting.reached_max_mb, Some(1));

    kill(env.holder("cap0"));
    env.recorders_end();
    let ended = c.status().1.remove(0);
    assert_eq!(ended.waits, None);
    let noted = env.note(&capture).reached_max_mb;
    assert_eq!((ended.reached_max_mb, noted), (Some(1), Some(1)));
}
