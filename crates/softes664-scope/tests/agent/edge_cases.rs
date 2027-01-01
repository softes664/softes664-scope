// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Drops, a full disk, commands during a start, and a second agent.

use std::os::unix::process::CommandExt;

use super::*;

#[test]
fn drops_of_both_ports_reach_the_answer() {
    let env = Env::new("pa=idle,drops:3,ifdrops:2;pb=idle,net:B,drops:7");
    let (_server, mut a) = env.client();
    let capture = started(a.cmd(&start_line(&["pa", "pb"])));
    let Finished { drops, .. } = a.stop(&capture);
    assert_eq!((drops["pa"], drops["pb"]), (Some(5), Some(7)));
}

#[test]
fn commands_sent_during_a_start_are_answered_after_it() {
    let env = Env::new("cap0=idle,setup_ms:300");
    let (_server, mut a) = env.client();
    a.send(&start_line(&["cap0"]));
    a.send(r#"{"cmd":"hello"}"#);
    let capture = started(a.ev());
    assert!(matches!(a.ev(), Event::Hello { .. }));
    a.stop(&capture);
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

/// Starts `cmd` with files of at most `bytes`: a write beyond that fails, as on a full disk, also
/// in the recorders.
#[expect(
    unsafe_code,
    reason = "pre_exec and libc FFI (signal, setrlimit), each block with its SAFETY comment"
)]
fn with_file_limit(cmd: &mut Command, bytes: libc::rlim_t) {
    let set = move || {
        let limit = libc::rlimit {
            rlim_cur: bytes,
            rlim_max: libc::RLIM_INFINITY,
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

/// A full disk: the running capture says so at once, its stop puts the card back, and the frames until
/// then are kept.
#[test]
fn a_full_disk_is_an_error_of_the_capture_and_keeps_its_frames() {
    full_disk(false);
}

#[test]
fn a_full_disk_and_a_card_not_put_back_are_both_said() {
    full_disk(true);
}

/// A capture of `cap0` on a full disk, stopped; with `card_fails` its card cannot be put back. The frames
/// wait for `started`: a write that fails before it refuses the start.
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
    let capture = started(a.cmd(&start_line(&["cap0"])));
    fs::write(&gate, "").unwrap();
    let msg = a.error();
    assert!(msg.contains("File too large"), "{msg}");
    assert_eq!(env.card("cap0"), fixed(100), "the capture goes on");

    if card_fails {
        env.set_sys("cap0", "card.error", &libc::EIO.to_string());
    }
    let finished = a.stop(&capture);
    assert_eq!(a.status().1, std::slice::from_ref(&finished));
    let cards = finished.cards.as_deref().unwrap_or_default();
    assert_eq!(cards.contains("not back"), card_fails, "{cards}");
    assert!(
        finished.failed["cap0"].contains("File too large"),
        "{finished:?}"
    );
    assert_eq!(finished.drops["cap0"], None);
    let frames = env.frames(&capture, "A").0.len() as u64;
    assert!((1..2240).contains(&frames));
    assert_eq!(finished.frames["cap0"], Some(frames));
    let files = [
        name_of(&capture, "A", ".failed"),
        proto::note_name(&capture),
    ];
    assert_eq!(env.files(), files);
    if !card_fails {
        assert_eq!(env.card("cap0"), AUTO);
    }
}

/// The data folder of a running capture takes no second agent. Its clients neither see the
/// recording being written among the files nor delete it, and may fetch it once it is finished.
#[test]
fn a_second_agent_is_refused_beside_a_capture_and_clients_wait_for_its_recording() {
    let env = Env::new("cap0=idle");
    let (server, mut a) = env.client();
    let mut b = server.connect();
    let capture = started(a.cmd(&start_line(&["cap0"])));

    let socket = env.dir.path().join("other.sock");
    let mut second = Server::spawn(env.server_command(&socket), &socket);
    let why = second.serves().unwrap_err();
    assert!(
        why.contains("another agent serves the data folder") && !why.contains("waiting"),
        "{why}"
    );

    let files = r#"{"cmd":"files"}"#;
    assert_eq!(b.cmd(files), Event::Files { files: Vec::new() });
    let name = name_of(&capture, "A", "");
    let msg = error_msg(b.cmd(&delete_line(&name)), "delete");
    assert_eq!(msg, proto::no_such_file(&name));
    a.stop(&capture);
    let Event::Files { files } = b.cmd(files) else {
        panic!("no files")
    };
    let names: Vec<String> = files.into_iter().map(|f| f.name).collect();
    assert_eq!(names, files_of(&capture, &["A"]));
    let bytes = fs::read(env.captures().join(&name)).unwrap();
    assert_eq!(b.fetch(&name), bytes);
}
