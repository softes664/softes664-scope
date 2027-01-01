// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! An agent whose ports the recorder cannot record on does not start: it looks again for a while,
//! then ends with status 2, every fault on stderr, nothing touched. What is judged is tested in the
//! modules `agent::faults` and `agent::access`.

use super::*;
use test_data::pci_card;

/// The end of the line of a port with [`wrong_card`].
const NOT_SUPPORTED: &str =
    ": this network card is not supported (8086:10d3): its driver is e1000e";

/// Gives `port` a card with a driver that the recorder does not know.
fn wrong_card(env: &Env, port: &str) {
    let dir = env.dir.path().join("sys/class/net").join(port);
    pci_card(&dir, "e1000e", ("8086", "10d3"));
}

/// The clock of `port`, taken away: the agent cannot open it.
fn no_clock(env: &Env, port: &str) {
    let clock = env.dir.path().join("sys/class/net").join(port);
    fs::remove_dir_all(clock.join("device/ptp/ptp0")).unwrap();
}

/// Has the server of `cmd` look again for `ms` ms.
fn looking_for(cmd: &mut Command, ms: u32) -> &mut Command {
    cmd.env("SCOPE_TEST_READY_MS", ms.to_string())
}

/// Nothing of `env` was touched: no data folder, no socket or its lock, no card asked.
#[track_caller]
fn untouched(env: &Env) {
    assert!(!env.home().exists(), "a data folder");
    let of_the_socket = |e: &fs::DirEntry| e.file_name().to_string_lossy().contains("agent.sock");
    let made = fs::read_dir(env.dir.path()).unwrap().map(Result::unwrap);
    assert_eq!(
        made.filter(of_the_socket).count(),
        0,
        "a socket or its lock"
    );
    for port in ["cap0", "pa", "pb", "down"] {
        let card = env.dir.path().join("sys/class/net").join(port);
        assert!(
            !card.join("card.log").exists(),
            "{port}: the card was asked"
        );
    }
}

/// What `lines` say of `env`'s configuration: each has to begin with its path.
fn of_the_file(env: &Env, lines: &[String]) -> Vec<String> {
    let start = format!("agent: {}: ", env.dir.path().join("agent.toml").display());
    lines
        .iter()
        .map(|l| match l.strip_prefix(&start) {
            Some(rest) => rest.to_owned(),
            None => panic!("{l}"),
        })
        .collect()
}

/// `down` has no link and is judged all the same; `pa` and the others are good, `gone` is not there.
#[test]
fn an_agent_with_wrong_cards_does_not_start_and_touches_nothing() {
    let env = Env::new("");
    fs::remove_dir(env.home()).unwrap();
    for port in ["pb", "down"] {
        wrong_card(&env, port);
    }
    let recorder_config = env.dir.path().join("recorder.conf");
    let mut cmd = env.server_command(&env.socket());
    fs::write(&recorder_config, "junk\n").unwrap();
    looking_for(&mut cmd, 700);
    let mut server = Server::spawn(cmd, &env.socket());
    let log = server.refuses();
    let (first, last) = log.split_at(log.len() / 2);
    assert!(first[3].contains("looking again for 0.7 s"), "{log:?}");
    assert!(last[0].contains("still not ready"), "{log:?}");
    assert_eq!(first[..3], last[1..]);
    let said = of_the_file(&env, &last[1..]);
    assert_eq!(said.len(), 3, "{said:?}");
    for (line, port) in said.iter().zip(["pb", "down"]) {
        let start = format!("port {port}{NOT_SUPPORTED}");
        assert!(line.starts_with(&start), "{line}");
    }
    let start = format!("{}: ", recorder_config.display());
    assert!(said[2].starts_with(&start), "{said:?}");

    untouched(&env);

    // `--check` says the same at once, and prints no port.
    cmd = env.server_command(&env.socket());
    fs::write(&recorder_config, "junk\n").unwrap();
    let out = cmd.arg("--check").stdout(Stdio::piped()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "{out:?}");
    let lines: Vec<String> = String::from_utf8(out.stderr)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(of_the_file(&env, &lines), said);
}

/// With good cards `--check` prints every port, the one that is not there too. What only the agent's
/// own access decides is a note on stderr, never a refusal.
#[test]
fn check_prints_the_ports_of_good_cards() {
    let env = Env::new("");
    let queue = env.dir.path().join("sys/class/net/pa/queues/rx-0");
    fs::create_dir_all(&queue).unwrap();
    fs::write(queue.join("rps_cpus"), "f\n").unwrap();
    no_clock(&env, "pb");
    let mut cmd = env.server_command(&env.socket());
    let out = cmd.arg("--check").stdout(Stdio::piped()).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let notes = String::from_utf8(out.stderr).unwrap();
    let notes: Vec<&str> = notes.lines().collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("port pa: rps_cpus "), "{notes:?}");
    assert!(notes[1].contains("at the start of the agent"), "{notes:?}");
    let ports = String::from_utf8(out.stdout).unwrap();
    assert_eq!(ports.lines().count(), 6, "{ports}");
    assert!(ports.contains("gone  spare-2  A\n"), "{ports}");
}

/// A card is judged at the start of the agent alone: one that changes later does not end it, and its
/// other ports go on.
#[test]
fn a_card_that_changes_later_does_not_end_the_agent() {
    let env = Env::new("pa=idle");
    let (_server, mut c) = env.client();
    wrong_card(&env, "pb");
    let capture = started(c.cmd(&start_line(&["pa"])));
    c.stop(&capture);
}

/// A clock that comes while the agent looks again lets it start; until then it has touched nothing.
#[test]
fn a_fault_that_goes_away_lets_the_agent_start() {
    let env = Env::new("pa=idle");
    no_clock(&env, "pa");
    let home = env.home();
    let moved = env.dir.path().join("home-of-later");
    fs::rename(&home, &moved).unwrap();
    let mut server = Server::spawn(env.server_command(&env.socket()), &env.socket());
    let first = server.log.recv_timeout(WAIT).unwrap();
    assert!(first.starts_with("agent: port pa: its clock "), "{first}");
    let again = server.log.recv_timeout(WAIT).unwrap();
    assert!(again.contains("looking again for 20 s"), "{again}");
    untouched(&env);
    fs::rename(&moved, &home).unwrap();
    recordable_card(&env.dir.path().join("sys/class/net/pa"));
    server.serves().unwrap();
    let mut c = server.connect();
    let capture = started(c.cmd(&start_line(&["pa"])));
    c.stop(&capture);
}

/// A signal ends the wait at once, as it ends an agent that serves.
#[test]
fn a_signal_ends_the_wait() {
    for sig in [libc::SIGTERM, libc::SIGINT] {
        let env = Env::new("");
        fs::remove_dir(env.home()).unwrap();
        wrong_card(&env, "pa");
        let mut server = Server::spawn(env.server_command(&env.socket()), &env.socket());
        while !server.log.recv_timeout(WAIT).unwrap().contains("again") {}
        let t0 = Instant::now();
        server.signal(sig);
        assert_eq!(server.wait_exit(WAIT).code(), Some(0), "signal {sig}");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        untouched(&env);
    }
}

/// A mistake in `agent.toml` itself does not go away by waiting.
#[test]
fn a_mistake_in_the_file_ends_the_agent_at_once() {
    let env = Env::new("");
    wrong_card(&env, "pa");
    let cmd = env.server_command(&env.socket());
    let config = env.dir.path().join("agent.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("no_such_key = 1\n{text}")).unwrap();
    let t0 = Instant::now();
    let said = Server::spawn(cmd, &env.socket()).refuses();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    let said = said.join(" ");
    assert!(said.contains("no_such_key"), "{said}");
    assert!(!said.contains("port pa"), "{said}");
}
