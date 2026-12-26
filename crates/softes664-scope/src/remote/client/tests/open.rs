// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `Session::open`: a session with a server on its socket, and through the ssh tunnel.

use std::os::unix::net::UnixListener;
use std::process::Command;

use super::*;
use crate::remote::address::{Address, SshTarget};
use crate::remote::proto::{Finished, Outcome};

const NAME: &str = "x.scope.pcapng";

fn unix(env: &Env) -> Address {
    Address::parse(&format!("unix://{}", env.socket().display())).unwrap()
}

/// The server of `env` on the host `bench`.
fn bench(env: &Env) -> SshTarget {
    let text = format!("ssh://me@bench:2222{}", env.socket().display());
    match Address::parse(&text) {
        Ok(Address::Ssh(target)) => target,
        other => panic!("{other:?}"),
    }
}

fn open(addr: &Address) -> Result<Session, Error> {
    Session::open(addr, quick(), &AtomicBool::new(false))
}

fn open_ssh(env: &Env, ssh: &Ssh) -> Result<Session, Error> {
    Session::open_ssh(&bench(env), ssh, quick(), &AtomicBool::new(false))
}

/// Asks for everything a session can, with a finished capture file on the agent.
fn exercise(env: &Env, s: &mut Session) {
    let bytes = vec![7u8; 300_000];
    let host = env.path("home/captures").join(NAME);
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(&host, &bytes).unwrap();

    assert_eq!(s.version(), env!("CARGO_PKG_VERSION"));
    let status = s.status(None).unwrap();
    assert_eq!((status.captures, status.last), (Vec::new(), Vec::new()));
    assert_eq!(s.list(None).unwrap()[0].name, "cap0");
    assert_eq!(s.files().unwrap()[0].name, NAME);
    let dest = env.path("mac/out.scope.pcapng");
    let got = s.fetch(NAME, &dest, &AtomicBool::new(false)).unwrap();
    assert_eq!(got.sha256, sha256_hex(&bytes));
    assert_eq!(fs::read(&dest).unwrap(), bytes);
    s.discard(NAME).unwrap();
    assert!(!host.exists());
}

#[test]
fn a_unix_address_opens_a_session() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = open(&unix(&env)).unwrap();
    exercise(&env, &mut s);
    drop(s);
}

#[test]
fn a_capture_is_seen_by_the_next_session() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = open(&unix(&env)).unwrap();
    let file = s.start(start(), None).unwrap();
    drop(s);
    let mut s = open(&unix(&env)).unwrap();
    let captures = s.status(None).unwrap().captures;
    let [running] = <[_; 1]>::try_from(captures).expect("one capture runs");
    assert_eq!(running.file, file);
    assert_eq!(
        (running.end_system.as_str(), &running.ports[..]),
        ("es-1", &["cap0".to_owned()][..])
    );
    drop(s);
}

#[test]
fn an_ssh_address_reaches_the_server_and_leaves_nothing() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = open_ssh(&env, &env.ssh("", None)).unwrap();
    assert_eq!(fs::read_dir(env.path("tmp")).unwrap().count(), 1);
    exercise(&env, &mut s);
    drop(s);
    env.assert_no_ssh_left(2);
}

#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (getpgid), the block with its SAFETY comment"
)]
fn the_tunnel_is_in_its_own_process_group() {
    let env = Env::new();
    let _server = env.serve();
    let s = open_ssh(&env, &env.ssh("", None)).unwrap();
    let pid = libc::pid_t::try_from(s.pid()).unwrap();
    // SAFETY: getpgid(2) only reads the group of a process.
    assert_eq!(unsafe { libc::getpgid(pid) }, pid);
    drop(s);
    env.assert_no_ssh_left(2);
}

#[test]
fn a_failed_login_shows_the_message_of_ssh() {
    let env = Env::new();
    let ssh = env.ssh("fail=me@bench: Permission denied (publickey).", None);
    let err = open_ssh(&env, &ssh).err().expect("refused");
    let msg = err.to_string();
    assert!(matches!(err, Error::Unreachable { .. }), "{msg}");
    for part in ["ssh://me@bench:2222", "Permission denied (publickey)."] {
        assert!(msg.contains(part), "no {part:?} in {msg}");
    }
    env.assert_no_ssh_left(2);
}

/// The forwarded socket accepts, then ends: the agent's socket is missing on the host.
/// How soon a dead connection is noticed is up to the session: both runs of ssh get its pause.
#[test]
fn ssh_asks_a_silent_machine_as_often_as_the_session_wants() {
    let env = Env::new();
    let ssh = Ssh {
        command: Box::new(|| {
            let mut cmd = Command::new("/bin/sh");
            let script = "echo \"$@\" >&2; [ \"$1\" != -G ] || case \"$*\" in \
                          *ServerAliveInterval=7*) exit 0;; esac; exit 255";
            cmd.args(["-c", script, "ssh"]);
            cmd
        }),
        ..env.ssh("", None)
    };
    let t = Timeouts {
        alive: Duration::from_secs(7),
        ..quick()
    };
    let failed = Session::open_ssh(&bench(&env), &ssh, t, &AtomicBool::new(false));
    let said = failed.err().expect("no tunnel").to_string();
    assert!(
        said.contains(" -L "),
        "the look at the configuration: {said}"
    );
    assert!(said.contains(" -o ServerAliveInterval=7 "), "{said}");
}

#[test]
fn a_missing_remote_socket_shows_the_message_of_ssh() {
    let env = Env::new();
    let err = open_ssh(&env, &env.ssh("nobind", None))
        .err()
        .expect("refused");
    let msg = err.to_string();
    for part in ["ssh://me@bench:2222", "open failed", "No such file"] {
        assert!(msg.contains(part), "no {part:?} in {msg}");
    }
    env.assert_no_ssh_left(2);
}

#[test]
fn a_lost_tunnel_ends_the_session() {
    let env = Env::new();
    let _server = env.serve();
    let mut s = open_ssh(&env, &env.ssh("", None)).unwrap();
    test_bins::kill_group(s.pid());
    // Until it has died it may still carry an answer.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !test_bins::exited(s.pid()) {
        assert!(Instant::now() < deadline, "ssh survives SIGKILL");
        thread::sleep(Duration::from_millis(5));
    }
    let err = s.status(None).unwrap_err();
    assert!(matches!(err, Error::Closed { .. }), "{err}");
    assert!(err.to_string().contains("ssh://me@bench:2222"), "{err}");
    assert!(s.status(None).is_err());
    drop(s);
    env.assert_no_ssh_left(2);
}

/// ssh stays in the foreground whatever the host's configuration says, also one that is too old for
/// the option.
#[test]
fn ssh_is_kept_out_of_the_background() {
    for mode in ["fork", "old"] {
        let env = Env::new();
        let _server = env.serve();
        let mut s = open_ssh(&env, &env.ssh(mode, None)).unwrap_or_else(|e| panic!("{mode}: {e}"));
        assert_eq!(s.status(None).unwrap().captures, []);
        drop(s);
        env.assert_no_ssh_left(2);
    }
}

/// ssh reads the configuration for the session of the tunnel, not for a login shell.
#[test]
fn a_forward_for_sessions_without_a_command_is_refused() {
    let env = Env::new();
    let config = env.path("ssh_config");
    fs::write(
        &config,
        "Match sessiontype none\n  RemoteForward 18080 127.0.0.1:80\n",
    )
    .unwrap();
    let known = Command::new("ssh")
        .args(["-G", "-F"])
        .arg(&config)
        .arg("bench")
        .output();
    if !known.is_ok_and(|o| o.status.success()) {
        eprintln!("skipped: no ssh here, or one without `Match sessiontype`");
        return;
    }
    let err = open_ssh(&env, &env.ssh("", Some(&config)))
        .err()
        .expect("refused");
    assert!(err.to_string().contains("remoteforward 18080"), "{err}");
    env.assert_no_ssh_left(1);
}

/// The real `ssh -G` reads a configuration of the test and does not connect; every other ssh
/// here is the fake.
#[test]
fn a_host_with_a_forward_of_its_own_is_refused() {
    if Command::new("ssh").arg("-V").output().is_err() {
        eprintln!("skipped: this machine has no ssh");
        return;
    }
    let env = Env::new();
    let _server = env.serve();
    let config = env.path("ssh_config");
    let host = "Host bench\n  HostName bench.invalid\n";

    fs::write(&config, host).unwrap();
    let mut s = open_ssh(&env, &env.ssh("", Some(&config))).unwrap();
    assert_eq!(s.status(None).unwrap().captures, []);
    drop(s);
    env.assert_no_ssh_left(2);

    fs::write(
        &config,
        format!("{host}  LocalForward 18080 127.0.0.1:80\n"),
    )
    .unwrap();
    let err = open_ssh(&env, &env.ssh("", Some(&config)))
        .err()
        .expect("refused");
    for part in ["ssh://me@bench:2222", "localforward 18080"] {
        assert!(err.to_string().contains(part), "no {part:?} in {err}");
    }
    // One more `ssh -G`, no tunnel.
    env.assert_no_ssh_left(3);
}

#[test]
fn a_refused_connection_shows_the_error_of_the_agent() {
    let env = Env::new();
    let _server = env.serve();
    let mut open_ones: Vec<Session> = (0..16).map(|_| open(&unix(&env)).unwrap()).collect();
    let err = open(&unix(&env)).err().expect("refused");
    assert!(matches!(err, Error::Agent { .. }), "{err}");
    assert_eq!(err.to_string(), "agent: too many connections");
    assert!(open_ones[0].status(None).is_ok());
}

/// The agent has closed the connection before `hello` is sent: its `error` is still read.
#[test]
fn an_error_sent_before_the_close_is_read() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    proto::write_event(&mut theirs, &Event::error("", "too many connections")).unwrap();
    drop(theirs);
    let err = Session::over(ours, None, "here".into(), quick(), &AtomicBool::new(false))
        .err()
        .expect("refused");
    assert_eq!(err.to_string(), "agent: too many connections");
}

#[test]
fn a_socket_without_an_agent_is_unreachable() {
    let env = Env::new();
    let err = open(&unix(&env)).err().expect("refused");
    assert!(matches!(err, Error::Unreachable { .. }), "{err}");
    assert!(err.to_string().contains(&unix(&env).to_string()), "{err}");
}

/// A listener of the test that gives each connection to `serve`.
fn peer(env: &Env, serve: impl Fn(UnixStream) + Send + 'static) {
    let listener = UnixListener::bind(env.socket()).unwrap();
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        serve(stream);
    });
}

#[test]
fn a_peer_that_is_no_agent_is_refused() {
    let env = Env::new();
    peer(&env, |mut s| s.write_all(b"220 ready\r\n").unwrap());
    let err = open(&unix(&env)).err().expect("refused");
    assert!(matches!(err, Error::Protocol(_)), "{err}");
    assert!(err.to_string().contains("220 ready"), "{err}");
}

/// The connection ends in the middle of `hello`: that says nothing of the agent's version.
#[test]
fn a_hello_cut_short_is_a_lost_connection() {
    let env = Env::new();
    peer(&env, |mut s| s.write_all(b"{\"ev\":\"hel").unwrap());
    let err = open(&unix(&env)).err().expect("refused");
    assert!(matches!(err, Error::Closed { .. }), "{err}");
}

#[test]
fn another_protocol_is_refused() {
    for other in [PROTO + 1, 3] {
        let env = Env::new();
        peer(&env, move |mut s| {
            let hello = Event::Hello {
                version: "9.0.0".into(),
                proto: other,
            };
            proto::write_event(&mut s, &hello).unwrap();
        });
        let err = open(&unix(&env)).err().expect("refused").to_string();
        let want = format!("agent 9.0.0 speaks proto {other}, this client proto {PROTO}");
        assert!(err.contains(&want), "{err}");
    }
}

#[test]
fn a_silent_agent_is_given_up_or_cancelled() {
    let hold = |mut s: UnixStream| {
        let _ = io::copy(&mut s, &mut io::sink());
    };
    let env = Env::new();
    peer(&env, hold);
    let t = Timeouts {
        hello: Duration::from_millis(300),
        ..quick()
    };
    let err = Session::open(&unix(&env), t, &AtomicBool::new(false))
        .err()
        .expect("refused");
    assert!(matches!(err, Error::Unreachable { .. }), "{err}");

    // Cancelled during the wait.
    let env = Env::new();
    peer(&env, hold);
    let cancel = Arc::new(AtomicBool::new(false));
    set_soon(&cancel);
    let t0 = Instant::now();
    let err = Session::open(&unix(&env), quick(), &cancel)
        .err()
        .expect("refused");
    assert_eq!(err, Error::Aborted);
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
}

/// A file name in `status` becomes a local path, so it must be a bare one.
#[test]
fn file_names_in_status_must_be_bare() {
    let mut s = answered(vec![Event::Status {
        captures: Vec::new(),
        last: vec![Finished {
            file: "../x.scope.pcapng".into(),
            end_system: "es-1".into(),
            outcome: Outcome::Failed {
                error: "x".into(),
                kept: None,
                recorded: None,
            },
        }],
        reservations: Vec::new(),
        owed: Vec::new(),
    }]);
    let err = s.status(None).unwrap_err();
    assert!(
        err.to_string().contains("not a bare capture file name"),
        "{err}"
    );
}
