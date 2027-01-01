// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The server over its socket: its place at the start, its connections and their limits, and the
//! end at a signal.

use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixListener;

use super::*;

/// Larger than what the socket and the agent buffer, so that its `fetch` stalls unread.
const BIG: u64 = 16 << 20;

const HELLO: &str = r#"{"cmd":"hello"}"#;

/// A recording of `size` zero bytes in `captures/`.
fn put_capture(env: &Env, name: &str, size: u64) {
    fs::create_dir_all(env.captures()).unwrap();
    let f = fs::File::create(env.captures().join(name)).unwrap();
    f.set_len(size).unwrap();
}

/// A socket at `path` that nobody listens on. A child that another test spawns at this moment
/// holds a copy of the listener until it runs its program, hence the wait.
fn stale_socket(path: &Path) {
    drop(UnixListener::bind(path).unwrap());
    until("nobody listens", || UnixStream::connect(path).err());
}

/// A connection that has asked for `capture` and read only the `data` line of the answer.
fn stalled_fetch(server: &Server, file: &str) -> Client {
    let mut c = server.connect();
    assert_eq!(c.cmd(&fetch_line(file)), Event::Data { size: BIG });
    c
}

fn assert_serves(c: &mut Client) {
    let ev = c.cmd(HELLO);
    assert!(matches!(ev, Event::Hello { .. }), "{ev:?}");
}

#[test]
fn two_clients_at_once_get_their_answers() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    for line in [HELLO, r#"{"cmd":"list"}"#] {
        a.send(line);
        b.send(line);
        let (from_b, from_a) = (b.ev(), a.ev());
        assert_eq!(from_a, from_b);
        match from_a {
            Event::Hello { proto, .. } => assert_eq!((line, proto), (HELLO, proto::PROTO)),
            Event::Ports { ports } => assert_eq!(ports.len(), 6),
            other => panic!("{line}: {other:?}"),
        }
    }
}

#[test]
fn the_socket_is_for_its_owner_and_group() {
    let env = Env::new("");
    let _server = env.serve();
    let meta = fs::symlink_metadata(env.socket()).unwrap();
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.permissions().mode() & 0o777, 0o660);
}

#[test]
fn a_stale_socket_is_replaced() {
    let env = Env::new("");
    stale_socket(&env.socket());
    let server = env.serve();
    assert_serves(&mut server.connect());
}

#[test]
fn a_file_at_the_socket_path_is_refused() {
    let env = Env::new("");
    fs::write(env.socket(), b"mine").unwrap();
    let mut server = Server::spawn(env.server_command(&env.socket()), &env.socket());
    let why = server.serves().unwrap_err();
    assert!(
        why.contains("not a socket") && why.contains("agent.sock"),
        "{why}"
    );
    assert_eq!(fs::read(env.socket()).unwrap(), b"mine");
}

#[test]
fn a_second_server_is_refused() {
    let env = Env::new("");
    let first = env.serve();

    let other_socket = env.dir.path().join("other.sock");
    let mut same_data = Server::spawn(env.server_command(&other_socket), &other_socket);
    let why = same_data.serves().unwrap_err();
    assert!(
        why.contains("another agent serves the data folder"),
        "{why}"
    );
    assert!(!other_socket.exists());

    let env2 = Env::new("");
    let mut same_socket = Server::spawn(env2.server_command(&env.socket()), &env.socket());
    let why = same_socket.serves().unwrap_err();
    assert!(why.contains("another agent serves the socket"), "{why}");

    assert_serves(&mut first.connect());
}

#[test]
fn of_two_servers_started_at_once_on_a_stale_socket_one_serves() {
    let (env1, env2) = (Env::new(""), Env::new(""));
    let socket = env1.socket();
    stale_socket(&socket);
    let mut servers = [&env1, &env2].map(|e| Server::spawn(e.server_command(&socket), &socket));
    let refused: Vec<String> = servers
        .iter_mut()
        .filter_map(|s| s.serves().err())
        .collect();
    let [why] = refused.as_slice() else {
        panic!("not one refused: {refused:?}");
    };
    assert!(why.contains("another agent serves the socket"), "{why}");
    assert_serves(&mut servers[0].connect());
}

/// The socket has a listener here: root passes its mode and finds that listener, so the start is
/// refused for every user, and only the reason differs.
#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (geteuid), each block with its SAFETY comment"
)]
fn a_socket_that_may_not_be_opened_is_refused_and_kept() {
    let env = Env::new("");
    let _listener = UnixListener::bind(env.socket()).unwrap();
    fs::set_permissions(env.socket(), fs::Permissions::from_mode(0o000)).unwrap();
    let mut server = Server::spawn(env.server_command(&env.socket()), &env.socket());
    let why = server.serves().unwrap_err();
    // SAFETY: geteuid(2) has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        assert!(why.contains("Permission denied"), "{why}");
    }
    let meta = fs::symlink_metadata(env.socket()).unwrap();
    assert!(meta.file_type().is_socket());
}

#[test]
fn requests_behind_a_stalled_fetch_wait_for_it() {
    let env = Env::new("");
    put_capture(&env, "big-A.pcapng", BIG);
    put_capture(&env, "small-A.pcapng", 3);
    let server = env.serve();
    let mut stalled = stalled_fetch(&server, "big-A.pcapng");
    stalled.send(&delete_line("small-A.pcapng"));
    for _ in 0..50 {
        stalled.send(STATUS);
    }

    let mut other = server.connect();
    for _ in 0..20 {
        assert!(matches!(other.cmd(STATUS), Event::Status { .. }));
    }
    // The agent has not taken the `delete`: the connection's one answer is the fetch.
    assert!(env.captures().join("small-A.pcapng").exists());

    assert_eq!(stalled.payload(BIG).unwrap().len() as u64, BIG);
    assert!(matches!(stalled.ev(), Event::Done { .. }));
    assert_eq!(
        stalled.ev(),
        Event::Deleted {
            file: "small-A.pcapng".into()
        }
    );
    for _ in 0..50 {
        assert!(matches!(stalled.ev(), Event::Status { .. }));
    }
}

#[test]
fn an_unread_fetch_does_not_delay_the_status_of_another() {
    let env = Env::new("");
    put_capture(&env, "big-A.pcapng", BIG);
    let server = env.serve();
    let mut other = server.connect();
    let _stalled = stalled_fetch(&server, "big-A.pcapng");
    let ev = other.cmd(STATUS);
    assert!(matches!(ev, Event::Status { .. }), "{ev:?}");
}

#[test]
fn stop_must_name_the_running_capture() {
    let env = Env::new("cap0=idle");
    let server = env.serve();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["cap0"])));
    let other = "20260101T000000Z-x";
    let msg = error_msg(c.cmd(&stop_line(other)), "stop");
    assert_eq!(msg, format!("{other} is not a running capture"));
    let msg = error_msg(c.cmd(r#"{"cmd":"stop"}"#), "stop");
    assert!(msg.contains("`capture`"), "{msg}");
    assert_eq!(c.running().capture, capture);
    let stop = stop_line(&capture);
    let ev = c.cmd(&stop);
    assert!(matches!(ev, Event::Stopped { .. }), "{ev:?}");
    assert_eq!(error_msg(c.cmd(&stop), "stop"), "no capture runs");
}

#[test]
fn sigterm_removes_the_socket_and_exits_0() {
    let env = Env::new("");
    let mut server = env.serve();
    let mut c = server.connect();
    assert_serves(&mut c);
    assert_eq!(server.terminate().code(), Some(0));
    assert!(!env.socket().exists());
    assert!(proto::read_event(&mut c.r).unwrap().is_none());
    // The place is free again.
    assert_serves(&mut env.serve().connect());
}

#[test]
fn the_17th_connection_is_refused() {
    let env = Env::new("");
    let server = env.serve();
    let mut clients: Vec<Client> = (0..16).map(|_| server.connect()).collect();
    for c in &mut clients {
        assert_serves(c);
    }
    let mut refused = server.connect();
    assert_eq!(refused.ev(), Event::error("", "too many connections"));
    assert!(proto::read_event(&mut refused.r).unwrap().is_none());
    for c in &mut clients {
        assert_serves(c);
    }
    // A closed connection makes room.
    clients.pop();
    until("a free connection", || takes_hello(&server));
}

/// A new connection that gets its `hello` answered; `None` when it is refused.
fn takes_hello(server: &Server) -> Option<Client> {
    let mut c = server.connect();
    // Refused connections are closed at once, maybe before the write.
    let _ = c.r.get_ref().write_all(format!("{HELLO}\n").as_bytes());
    match proto::read_event(&mut c.r) {
        Ok(Some(Event::Hello { .. })) => Some(c),
        Ok(Some(Event::Error { .. })) => None,
        other => panic!("neither served nor refused: {other:?}"),
    }
}

/// More than 64 KiB.
#[test]
fn a_line_too_long_is_skipped_on_its_connection_only() {
    let env = Env::new("");
    let server = env.serve();
    let (mut a, mut b) = (server.connect(), server.connect());
    // spaces before the command: the longest line that is taken
    let hello = format!("{HELLO:>width$}", width = (64 << 10) - 1);
    assert!(matches!(a.cmd(&hello), Event::Hello { .. }));
    let mut w = a.r.get_ref();
    let part = vec![b'x'; 40 << 10];
    w.write_all(&part).unwrap();
    assert_serves(&mut b);
    w.write_all(&part).unwrap();
    a.send("");
    let msg = error_msg(a.ev(), "");
    assert!(msg.contains("longer than"), "{msg}");
    assert_serves(&mut a);
    assert_serves(&mut b);
}

#[test]
fn a_connection_closed_in_a_fetch_frees_its_file_and_its_slot() {
    let env = Env::new("");
    put_capture(&env, "big-A.pcapng", BIG);
    let server = env.serve();
    let mut clients: Vec<Client> = (0..15).map(|_| server.connect()).collect();
    for c in &mut clients {
        assert_serves(c);
    }
    let stalled = stalled_fetch(&server, "big-A.pcapng");
    let delete = delete_line("big-A.pcapng");
    let msg = error_msg(clients[0].cmd(&delete), "delete");
    assert!(msg.contains("in use"), "{msg}");

    drop(stalled);
    until("the file is free", || deleted(&mut clients[0], &delete));
    until("the slot is free", || takes_hello(&server));
    assert_eq!(env.files(), Vec::<String>::new());
}

/// The answer to `delete` was `deleted`; the file may still be in use.
fn deleted(c: &mut Client, delete: &str) -> Option<()> {
    match c.cmd(delete) {
        Event::Deleted { .. } => Some(()),
        ev => {
            let msg = error_msg(ev, "delete");
            assert!(msg.contains("in use"), "{msg}");
            None
        }
    }
}

#[test]
fn a_client_that_stops_reading_is_closed_after_the_write_timeout() {
    let env = Env::new("");
    put_capture(&env, "big-A.pcapng", BIG);
    let socket = env.socket();
    let mut cmd = env.server_command(&socket);
    cmd.env("SCOPE_TEST_WRITE_TIMEOUT_MS", "200");
    let mut server = Server::spawn(cmd, &socket);
    server.serves().unwrap();
    let mut idle = server.connect();
    let mut stalled = stalled_fetch(&server, "big-A.pcapng");

    let delete = delete_line("big-A.pcapng");
    until("the fetch ends", || deleted(&mut idle, &delete));
    let cut = stalled.payload(BIG).unwrap_err();
    assert_eq!(cut.kind(), std::io::ErrorKind::UnexpectedEof, "{cut}");
}

#[test]
fn a_missing_file_has_a_fixed_text() {
    let env = Env::new("");
    let server = env.serve();
    let mut c = server.connect();
    let name = "gone-A.pcapng";
    for (cmd, line) in [("fetch", fetch_line(name)), ("delete", delete_line(name))] {
        assert_eq!(error_msg(c.cmd(&line), cmd), "gone-A.pcapng: no such file");
    }
}
