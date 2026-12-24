// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Drops, refused streams, write failures, commands during a start, and a second agent.

use std::os::unix::process::CommandExt;

use super::*;

#[test]
fn drops_of_both_ports_reach_the_answer_and_the_file() {
    let env = Env::new("pa=idle,drops:3,ifdrops:2;pb=idle,net:B,drops:7");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["pa", "pb"])));
    let proto::Totals { drops, .. } = a.stop(&file).totals;
    assert_eq!((drops["pa"], drops["pb"]), (Some(5), Some(7)));
    let cap = pcapng::read(&fs::read(env.captures().join(&file)).unwrap()).unwrap();
    assert_eq!(cap.stats.unwrap().drops, [5, 7]);
}

#[test]
fn streams_other_than_ns_ethernet_are_refused() {
    for (mode, why) in [
        ("us_magic", "us time stamps"),
        ("linktype:113", "link type 113"),
    ] {
        let env = Env::new(&format!("cap0={mode}"));
        let (_server, mut a) = env.client();
        let msg = error_msg(a.cmd(&start_line(&["cap0"])), "start");
        assert!(
            msg.contains("port cap0") && msg.contains(why),
            "{mode}: {msg}"
        );
        assert!(env.files().is_empty(), "{mode}: {:?}", env.files());
    }
}

#[test]
fn stream_cut_inside_a_record_is_an_error_of_the_capture() {
    let env = Env::new("cap0=cut_record");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    let msg = a.error();
    assert!(
        msg.contains("port cap0") && msg.contains("ended inside a record"),
        "{msg}"
    );
    let proto::Totals { frames, drops, .. } = a.stop(&file).totals;
    assert_eq!((frames["cap0"], drops["cap0"]), (0, None));
    assert!(scope_file::open(&env.captures().join(&file)).is_ok());
}

/// A header just before the 3 s deadline, without a `listening on` line: the port still gets its
/// 500 ms wait for that line, and the start succeeds.
#[test]
fn late_header_gets_its_listening_wait() {
    let env = Env::new("cap0=idle,quiet,header_delay:2500");
    let (_server, mut a) = env.client();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    a.stop(&file);
}

#[test]
fn commands_sent_during_a_start_are_answered_after_it() {
    let env = Env::new("cap0=idle,header_delay:300");
    let (_server, mut a) = env.client();
    a.send(&start_line(&["cap0"]));
    a.send(r#"{"cmd":"hello"}"#);
    let file = started_file(a.ev());
    assert!(matches!(a.ev(), Event::Hello { .. }));
    a.stop(&file);
}

#[test]
fn captures_dir_that_is_a_file_refuses_the_start() {
    let env = Env::new("cap0=idle");
    fs::write(env.captures(), b"not a directory").unwrap();
    let (_server, mut a) = env.client();
    let msg = error_msg(a.cmd(&start_line(&["cap0"])), "start");
    assert!(msg.contains(&env.captures().display().to_string()), "{msg}");
    error_msg(a.cmd(&stop_line(OTHER)), "stop");
}

/// Starts `cmd` with files of at most `bytes`: a write beyond that fails, as on a full disk.
#[expect(
    unsafe_code,
    reason = "pre_exec and libc FFI (signal, setrlimit), each block with its SAFETY comment"
)]
fn with_file_limit(cmd: &mut Command, bytes: libc::rlim_t) {
    let set = move || {
        let limit = libc::rlimit {
            rlim_cur: bytes,
            rlim_max: bytes,
        };
        // SAFETY: signal(2) with SIG_IGN, which installs no handler, and setrlimit(2) on a valid
        // rlimit.
        let done = unsafe {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN) != libc::SIG_ERR
                && libc::setrlimit(libc::RLIMIT_FSIZE, &raw const limit) == 0
        };
        if done {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    };
    // SAFETY: between fork and exec `set` only calls signal(2) and setrlimit(2), system calls that
    // take no lock and no memory.
    unsafe { cmd.pre_exec(set) };
}

/// A full disk: the running capture says so at once, and its stop fails and puts the card back.
/// The frames wait for `started`: a write that fails before it refuses the start.
#[test]
fn a_failed_write_is_an_error_of_the_capture_and_fails_its_stop() {
    full_disk(false);
}

/// A full disk and a card that cannot be put back: the file is not kept, so not `kept`.
#[test]
fn a_failed_write_and_a_card_not_put_back_keep_nothing() {
    full_disk(true);
}

/// A capture of `cap0` on a full disk, stopped; with `card_fails` its card cannot be put back.
fn full_disk(card_fails: bool) {
    let mut env = Env::new("");
    let gate = env.dir.path().join("gate");
    env.fake_modes = format!("cap0=nopace,from:{}", gate.display());
    env.set_sys("cap0", "card", AUTO);
    let socket = env.socket();
    let mut cmd = env.server_command(&socket);
    with_file_limit(&mut cmd, 256 << 10);
    let mut server = Server::spawn(cmd, &socket);
    server.serves().unwrap();
    let mut a = server.connect();
    let file = started_file(a.cmd(&start_line(&["cap0"])));
    fs::write(&gate, "").unwrap();
    let msg = a.error();
    assert!(msg.contains(&format!("writing {file}")), "{msg}");
    assert_eq!(env.card("cap0"), fixed(100), "it still runs");

    if card_fails {
        env.set_sys("cap0", "card.error", &libc::EIO.to_string());
    }
    let error = error_msg(a.cmd(&stop_line(&file)), "stop");
    let aside = format!("{file}.failed");
    assert!(error.contains(&aside), "{error}");
    assert_eq!(error.contains("not back"), card_fails, "{error}");
    let last = proto::Finished {
        file,
        end_system: "es-1".into(),
        outcome: proto::Outcome::Failed { error, kept: false },
    };
    let status = Event::Status {
        captures: Vec::new(),
        last: vec![last],
        reservations: Vec::new(),
    };
    assert_eq!(a.cmd(STATUS), status);
    if !card_fails {
        assert_eq!(env.card("cap0"), AUTO);
    }
    assert_eq!(env.files(), [aside]);
}

/// The data folder of a running capture takes no second agent. Its clients neither see the file
/// being written among the files nor delete it, and may fetch it once it is finished.
#[test]
fn a_second_agent_is_refused_beside_a_capture_and_clients_wait_for_its_file() {
    let env = Env::new("cap0=idle");
    let (server, mut a) = env.client();
    let mut b = server.connect();
    let file = started_file(a.cmd(&start_line(&["cap0"])));

    let socket = env.dir.path().join("other.sock");
    let mut second = Server::spawn(env.server_command(&socket), &socket);
    let why = second.serves().unwrap_err();
    assert!(
        why.contains("another agent serves the data folder"),
        "{why}"
    );

    let files = r#"{"cmd":"files"}"#;
    assert_eq!(b.cmd(files), Event::Files { files: Vec::new() });
    let delete = format!(r#"{{"cmd":"delete","file":"{file}"}}"#);
    let msg = error_msg(b.cmd(&delete), "delete");
    assert!(msg.contains("running capture's file"), "{msg}");
    a.stop(&file);
    let Event::Files { files } = b.cmd(files) else {
        panic!("no files")
    };
    assert_eq!(files.len(), 1);
    let bytes = fs::read(env.captures().join(&file)).unwrap();
    assert_eq!(b.fetch(&file), bytes);
}
