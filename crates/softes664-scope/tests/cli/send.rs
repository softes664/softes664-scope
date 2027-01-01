// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `send` against a traffic sender that says what the test has it say, on a socket of its own.

use std::io::Write as _;
use std::net::Shutdown;
use std::num::NonZeroU64;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::ChildStdin;

use softes664_traffic_sender::proto::{
    self, Answer, Command, Fault, Network, PortAsked, Prepare, SentPort,
};

use super::*;

/// The files that are sent: line feeds and no text, and an empty one.
const FILES: [&[u8]; 2] = [b"{\"cmd\":\"end\"}\n\x00\xff\n", b""];

/// The line of network A when it is right, as it is in [`good`].
const GOOD_A: &str = "sent A frames=2240 sent=2240 least_ahead_us=398912";

/// A folder with the traffic files `a` and `b`, in which `send` runs.
struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        for (name, bytes) in ["a", "b"].into_iter().zip(FILES) {
            fs::write(folder.path(name), bytes).unwrap();
        }
        folder
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// `send` on the socket `s` of the folder, with `args`.
    fn command(&self, args: &[&str]) -> std::process::Command {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_softes664-scope"));
        cmd.args(["send", "--speed", "100", "--socket", "s"])
            .args(args)
            .current_dir(self.0.path());
        cmd
    }

    /// `send` of the file `a` on `tx1` and of `b` on `tx2`, with the records `ra` and `rb`.
    fn both(&self) -> std::process::Command {
        self.command(&["--file", "tx1", "a", "ra", "--file", "tx2", "b", "rb"])
    }

    /// The records there are.
    fn records(&self) -> [Option<String>; 2] {
        ["ra", "rb"].map(|name| fs::read_to_string(self.path(name)).ok())
    }

    /// Asserts that no file but the traffic files, the socket and `more` is there.
    #[track_caller]
    fn holds(&self, more: &[&str]) {
        let entries = fs::read_dir(self.0.path()).unwrap();
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| !["a", "b", "s"].contains(&&**name))
            .collect();
        names.sort();
        assert_eq!(names, more);
    }
}

/// A `send` that runs, and the traffic sender it is connected to.
struct Sending {
    folder: Folder,
    job: Job,
    /// Its input; dropped, it has ended.
    input: Option<ChildStdin>,
    sender: BufReader<UnixStream>,
}

impl Sending {
    /// `send` of both files, which has connected and heard nothing yet.
    fn connected() -> Self {
        let folder = Folder::new();
        let cmd = folder.both();
        Self::by(cmd, folder)
    }

    /// `cmd`, a `send` in `folder`, which has connected and heard nothing yet.
    fn by(cmd: std::process::Command, folder: Folder) -> Self {
        let listener = UnixListener::bind(folder.path("s")).unwrap();
        let (job, input) = Job::with_input(cmd);
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + WAIT;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) => assert!(Instant::now() < deadline, "{e}"),
            }
            thread::sleep(Duration::from_millis(10));
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream.set_write_timeout(Some(WAIT)).unwrap();
        Self {
            folder,
            job,
            input: Some(input),
            sender: BufReader::new(stream),
        }
    }

    /// The same, greeted; its request has been read.
    fn asked() -> Self {
        let mut sending = Self::connected();
        sending.answer(&hello());
        sending.hears_the_request(&FILES);
        sending
    }

    /// The same, `ready`.
    fn ready() -> Self {
        let mut sending = Self::asked();
        sending.answer(&Answer::Ready {});
        sending.says("ready");
        sending
    }

    /// The same, `begun`.
    fn begun() -> Self {
        let mut sending = Self::ready();
        sending.type_line("begin");
        sending.hears(&Command::Begin {});
        sending.answer(&Answer::Begun {});
        sending.says("begun");
        sending
    }

    /// The same, all sent without a fault.
    fn sent() -> Self {
        let mut sending = Self::begun();
        sending.answer(&good());
        sending.says(GOOD_A);
        sending.says("sent B frames=0 sent=0 least_ahead_us=none");
        sending
    }

    /// Has the traffic sender say `answer`.
    fn answer(&mut self, answer: &Answer) {
        proto::write_line(self.sender.get_mut(), answer).unwrap();
    }

    /// The next line that the traffic sender hears is `command`.
    #[track_caller]
    fn hears(&mut self, command: &Command) {
        let mut line = Vec::new();
        self.sender.read_until(b'\n', &mut line).unwrap();
        assert_eq!(line.pop(), Some(b'\n'));
        assert_eq!(proto::read_command(&line).as_ref(), Ok(command));
    }

    /// The next that the traffic sender hears is the request to send `files` on `tx1` and so on.
    #[track_caller]
    fn hears_the_request(&mut self, files: &[&[u8]]) {
        let ports = (1..).zip(files).map(|(n, bytes)| PortAsked {
            port: format!("tx{n}"),
            bytes: bytes.len() as u64,
        });
        self.hears(&Command::Prepare(Prepare {
            speed_mbps: 100,
            ports: ports.collect(),
        }));
        for &file in files {
            let mut bytes = vec![0; file.len()];
            self.sender.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, file);
        }
    }

    /// The traffic sender hears nothing more.
    #[track_caller]
    fn hears_the_end(&mut self) {
        let mut rest = Vec::new();
        self.sender.read_to_end(&mut rest).unwrap();
        assert_eq!(String::from_utf8_lossy(&rest), "");
    }

    fn type_line(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{line}").unwrap();
    }

    /// The next line on standard output is `line`.
    #[track_caller]
    fn says(&self, line: &str) {
        assert_eq!(self.job.stdout.recv_timeout(WAIT).as_deref(), Ok(line));
    }

    /// Waits until it has ended by itself, its input still open unless a test has ended it.
    #[track_caller]
    fn ends(self) -> (Folder, Ended) {
        (self.folder, self.job.end())
    }

    /// Ends the input, which the traffic sender hears and answers with `answers`.
    #[track_caller]
    fn ends_by_its_input(mut self, answers: &[Answer]) -> (Folder, Ended) {
        self.input = None;
        self.hears_the_end();
        for answer in answers {
            self.answer(answer);
        }
        self.ends()
    }
}

fn hello() -> Answer {
    Answer::Hello {
        proto: proto::PROTO,
        version: "0.1.0".to_owned(),
    }
}

/// The digest of the file of the port `n`; the traffic sender alone works it out.
fn sha(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

/// Both files sent as they should be.
fn good() -> Answer {
    let port = |n: u8, network, frames| SentPort {
        port: format!("tx{n}"),
        network,
        file_sha256: sha(n),
        frames,
        sent: Some(frames),
        least_ahead_us: (frames > 0).then_some(398_912),
        faults: [].into(),
        first: None,
        again: None,
    };
    sent(vec![port(1, Network::A, 2240), port(2, Network::B, 0)])
}

/// These `ports`, sent from one time on.
fn sent(ports: Vec<SentPort>) -> Answer {
    Answer::Sent {
        begin_raw_ns: 86_400_400_000_123,
        ports,
    }
}

/// [`good`], but on network B these `faults`, with `first`, and `counted` of 2240 frames.
fn with_faults(faults: &[Fault], counted: u64, first: Option<u64>) -> Answer {
    let Answer::Sent { mut ports, .. } = good() else {
        unreachable!()
    };
    ports[1].frames = 2240;
    ports[1].sent = Some(counted);
    ports[1].least_ahead_us = Some(398_912);
    ports[1].faults = faults.iter().copied().collect();
    ports[1].first = first.and_then(NonZeroU64::new);
    sent(ports)
}

fn ended(left: &[&str]) -> Answer {
    Answer::Ended {
        left: left.iter().map(|&what| what.to_owned()).collect(),
    }
}

/// The record of the port `n`, with `counts` before the begin and `faults` behind it.
fn record(n: u8, network: &str, counts: &str, faults: &str) -> String {
    format!(
        "softes664-sent/2 network={network} file_sha256={} {counts} begin_raw_ns=86400400000123 {faults}\n",
        sha(n)
    )
}

/// That of network A in [`good`].
fn good_a() -> String {
    let counts = "frames=2240 sent=2240 least_ahead_us=398912";
    record(1, "A", counts, "fault=none")
}

/// That of network B in [`good`], whose file has no frame.
fn good_b() -> String {
    let counts = "frames=0 sent=0 least_ahead_us=none";
    record(2, "B", counts, "fault=none")
}

#[test]
fn a_good_run_ends_with_0_and_has_its_records() {
    let mut sending = Sending::sent();
    // Written once `sent` was said, before `end`.
    let deadline = Instant::now() + WAIT;
    while sending.folder.records().contains(&None) {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    sending.type_line("end");
    sending.hears(&Command::End {});
    sending.answer(&ended(&[]));
    sending.says("ended");
    let (folder, end) = sending.ends();
    assert_eq!((end.code, &*end.stdout, &*end.stderr), (Some(0), "", ""));
    assert_eq!(folder.records(), [Some(good_a()), Some(good_b())]);
    folder.holds(&["ra", "rb"]);
}

#[test]
fn one_file_is_enough() {
    let folder = Folder::new();
    let cmd = folder.command(&["--file", "tx1", "a", "ra"]);
    let mut sending = Sending::by(cmd, folder);
    sending.answer(&hello());
    sending.hears_the_request(&FILES[..1]);
    let Answer::Sent { mut ports, .. } = good() else {
        unreachable!()
    };
    ports.truncate(1);
    sending.answer(&Answer::Ready {});
    sending.says("ready");
    sending.type_line("begin");
    sending.hears(&Command::Begin {});
    for answer in [Answer::Begun {}, sent(ports)] {
        sending.answer(&answer);
    }
    let (folder, end) = sending.ends_by_its_input(&[ended(&[])]);
    assert_eq!(end.code, Some(0), "{}", end.stderr);
    assert_eq!(folder.records(), [Some(good_a()), None]);
}

/// What was not put back is on the line `ended` whatever the status is.
#[test]
fn what_is_not_put_back_gives_3_only_after_a_good_sending() {
    for (answer, status) in [(good(), 3), (with_faults(&[Fault::Clock], 2240, None), 1)] {
        let mut sending = Sending::begun();
        sending.answer(&answer);
        sending.type_line("end");
        sending.hears(&Command::End {});
        sending.answer(&ended(&["speed of tx1", "rate of\ntx2"]));
        let (_, end) = sending.ends();
        assert_eq!(end.code, Some(status));
        let last = end.stdout.lines().last();
        assert_eq!(last, Some("ended not put back: speed of tx1; rate of tx2"));
    }
}

/// The line and the record of network B have the same fields in the same order.
#[test]
fn every_cause_is_on_the_line_and_in_the_record_of_its_network() {
    let with = |faults: &[Fault], counted, first, again, least_ahead_us| {
        let mut answer = with_faults(faults, counted, first);
        let Answer::Sent { ports, .. } = &mut answer else {
            unreachable!()
        };
        ports[1].again = NonZeroU64::new(again);
        ports[1].least_ahead_us = least_ahead_us;
        answer
    };
    let three = [Fault::Stopped, Fault::Link, Fault::Clock];
    let all = [Fault::Count, Fault::Late, Fault::Stopped]
        .into_iter()
        .chain(three)
        .collect::<Vec<_>>();
    let ahead = Some(398_912);
    for (answer, counts, faults) in [
        (
            with(&[Fault::Link], 1893, Some(1120), 1467, ahead),
            "frames=2240 sent=1893 least_ahead_us=398912",
            "fault=link first=1120 again=1467",
        ),
        // A cut up to the end of the file.
        (
            with(&[Fault::Link], 1019, Some(1120), 0, ahead),
            "frames=2240 sent=1019 least_ahead_us=398912",
            "fault=link first=1120",
        ),
        (
            with(&three, 7, None, 0, ahead),
            "frames=2240 sent=7 least_ahead_us=398912",
            "fault=link,clock,stopped",
        ),
        (
            with(&all, 7, Some(3), 0, ahead),
            "frames=2240 sent=7 least_ahead_us=398912",
            "fault=link,late,count,clock,stopped first=3",
        ),
        // Handed over too late: it was sent all the same.
        (
            with(&[Fault::Late], 2240, Some(5), 0, Some(-13)),
            "frames=2240 sent=2240 least_ahead_us=-13",
            "fault=late first=5",
        ),
        (
            with(&[Fault::Stopped], 0, Some(1), 0, None),
            "frames=2240 sent=0 least_ahead_us=none",
            "fault=stopped first=1",
        ),
    ] {
        let mut sending = Sending::begun();
        sending.answer(&answer);
        sending.says(GOOD_A);
        sending.says(&format!("sent B {counts} {faults}"));
        let (folder, end) = sending.ends_by_its_input(&[ended(&[])]);
        assert_eq!((end.code, &*end.stdout), (Some(1), "ended"));
        assert!(end.stderr.contains("network B: "), "{}", end.stderr);
        assert!(!end.stderr.contains("network A: "), "{}", end.stderr);
        let of_b = record(2, "B", counts, faults);
        assert_eq!(folder.records(), [Some(good_a()), Some(of_b)]);
    }
}

/// The traffic sender has no word for it, and still not every frame was sent.
#[test]
fn too_few_frames_without_a_cause_give_1() {
    let mut sending = Sending::begun();
    sending.answer(&with_faults(&[], 2239, None));
    sending.says(GOOD_A);
    sending.says("sent B frames=2240 sent=2239 least_ahead_us=398912");
    let (_, end) = sending.ends_by_its_input(&[ended(&[])]);
    assert_eq!((end.code, &*end.stdout), (Some(1), "ended"));
    assert!(end.stderr.contains("2239 of 2240"), "{}", end.stderr);
}

/// Also of a file without a frame, where 0 would look like a good sending.
#[test]
fn a_network_whose_count_is_not_known_has_no_record() {
    let unknown = [
        "sent A frames=2240 sent=unknown least_ahead_us=398912 fault=link,count first=1120 again=1467",
        "sent B frames=0 sent=unknown least_ahead_us=none fault=count",
    ];
    let known = [GOOD_A, "sent B frames=0 sent=0 least_ahead_us=none"];
    let (of_a, of_b) = (Some(good_a()), Some(good_b()));
    for (is_known, records, names) in [
        ([true, false], [of_a, None], &["ra"][..]),
        ([false, true], [None, of_b], &["rb"]),
        ([false, false], [None, None], &[]),
    ] {
        let Answer::Sent { mut ports, .. } = good() else {
            unreachable!()
        };
        let faults = [&[Fault::Link, Fault::Count][..], &[Fault::Count]];
        let places = [[1120, 1467], [0; 2]];
        for (n, port) in ports.iter_mut().enumerate() {
            if !is_known[n] {
                port.sent = None;
                port.faults = faults[n].iter().copied().collect();
                [port.first, port.again] = places[n].map(NonZeroU64::new);
            }
        }
        let mut sending = Sending::begun();
        sending.answer(&sent(ports));
        for n in 0..2 {
            sending.says(if is_known[n] { known[n] } else { unknown[n] });
        }
        let (folder, end) = sending.ends_by_its_input(&[ended(&[])]);
        assert_eq!((end.code, &*end.stdout), (Some(1), "ended"));
        for (network, is_known) in ["A", "B"].into_iter().zip(is_known) {
            let told = format!("network {network}: no record");
            assert_eq!(end.stderr.contains(&told), !is_known, "{}", end.stderr);
        }
        assert_eq!(folder.records(), records);
        folder.holds(names);
    }
}

#[test]
fn a_refusal_gives_2_and_names_the_cause() {
    let refused = Answer::Refused {
        cause: "port tx1: a cause".to_owned(),
    };
    let mut before_ready = Sending::asked();
    before_ready.answer(&refused);
    let mut at_begin = Sending::ready();
    at_begin.type_line("begin");
    at_begin.hears(&Command::Begin {});
    at_begin.answer(&refused);
    for sending in [before_ready, at_begin] {
        let (folder, end) = sending.ends();
        assert_eq!((end.code, &*end.stdout), (Some(2), ""));
        assert!(end.stderr.contains("port tx1: a cause"), "{}", end.stderr);
        folder.holds(&[]);
    }
}

/// The traffic sender refuses before it has read the files, which are more than a connection holds, and
/// is gone.
#[test]
fn a_refusal_is_heard_also_while_the_files_are_passed() {
    let folder = Folder::new();
    fs::write(folder.path("a"), vec![0; 8 << 20]).unwrap();
    let cmd = folder.both();
    let mut sending = Sending::by(cmd, folder);
    let cause = "too large".to_owned();
    for answer in [hello(), Answer::Refused { cause }] {
        sending.answer(&answer);
    }
    sending.sender.get_ref().shutdown(Shutdown::Both).unwrap();
    let (_, end) = sending.ends();
    assert_eq!(end.code, Some(2), "{}", end.stderr);
    assert!(end.stderr.contains("too large"), "{}", end.stderr);
}

/// The end of the input at each point, and what the traffic sender does then.
#[test]
fn the_end_of_the_input_ends_the_sending() {
    let mut greeting = Sending::connected();
    greeting.input = None;
    let (_, end) = greeting.ends();
    assert_eq!((end.code, &*end.stdout), (Some(2), ""), "before `hello`");

    let cause = "the request ended".to_owned();
    let (_, end) = Sending::asked().ends_by_its_input(&[Answer::Refused { cause }]);
    assert_eq!((end.code, &*end.stdout), (Some(2), ""), "before `ready`");

    let (_, end) = Sending::ready().ends_by_its_input(&[ended(&[])]);
    assert_eq!((end.code, &*end.stdout), (Some(2), "ended"), "at `ready`");

    let mut beginning = Sending::ready();
    beginning.type_line("begin");
    beginning.hears(&Command::Begin {});
    let (folder, end) = beginning.ends_by_its_input(&[ended(&[])]);
    assert_eq!((end.code, &*end.stdout), (Some(2), "ended"), "at `begin`");
    folder.holds(&[]);

    let stopped = with_faults(&[Fault::Stopped], 100, Some(101));
    let (folder, end) = Sending::begun().ends_by_its_input(&[stopped, ended(&[])]);
    assert_eq!(end.code, Some(1), "while sending");
    assert!(end.stdout.ends_with("fault=stopped first=101\nended"));
    folder.holds(&["ra", "rb"]);

    let (_, end) = Sending::sent().ends_by_its_input(&[ended(&[])]);
    assert_eq!((end.code, &*end.stderr), (Some(0), ""), "after `sent`");
}

/// `end` before `ready` ends what the traffic sender hears, as the files may still be on their way.
#[test]
fn the_word_end_ends_it_at_each_point() {
    let mut asked = Sending::asked();
    asked.type_line("end");
    asked.hears_the_end();
    asked.answer(&ended(&[]));
    let (_, end) = asked.ends();
    assert_eq!((end.code, &*end.stdout), (Some(2), "ended"));

    for (mut sending, answers, status) in [
        (Sending::ready(), vec![ended(&[])], 2),
        (
            Sending::begun(),
            vec![with_faults(&[Fault::Stopped], 100, Some(101)), ended(&[])],
            1,
        ),
    ] {
        sending.type_line("end");
        sending.hears(&Command::End {});
        for answer in &answers {
            sending.answer(answer);
        }
        let (_, end) = sending.ends();
        assert_eq!(end.code, Some(status), "{}", end.stderr);
    }
}

#[test]
fn a_word_that_does_not_count_is_said_and_not_passed() {
    let mut sending = Sending::asked();
    sending.type_line("begin");
    sending.job.until("after `ready`");
    sending.answer(&Answer::Ready {});
    sending.says("ready");
    sending.type_line("start");
    sending.job.until("\"start\" is neither");
    sending.type_line(" begin\r");
    sending.hears(&Command::Begin {});
    sending.answer(&Answer::Begun {});
    sending.says("begun");
    sending.type_line("begin");
    sending.job.until("counts once");
    sending.type_line("end");
    sending.type_line("end");
    sending.hears(&Command::End {});
    for answer in [good(), ended(&[])] {
        sending.answer(&answer);
    }
    // The second `end` was not passed.
    sending.hears_the_end();
    let (_, end) = sending.ends();
    assert_eq!(end.code, Some(0), "{}", end.stderr);
}

#[test]
fn a_lost_connection_gives_2_before_begin_was_passed_and_1_after_it() {
    let mut beginning = Sending::ready();
    beginning.type_line("begin");
    beginning.hears(&Command::Begin {});
    for (sending, status, records) in [
        (Sending::asked(), 2, &[][..]),
        (Sending::ready(), 2, &[]),
        (beginning, 1, &[]),
        (Sending::begun(), 1, &[]),
        (Sending::sent(), 1, &["ra", "rb"]),
    ] {
        sending.sender.get_ref().shutdown(Shutdown::Both).unwrap();
        let (folder, end) = sending.ends();
        assert_eq!((end.code, &*end.stdout), (Some(status), ""));
        assert!(end.stderr.contains("connection"), "{}", end.stderr);
        let none = end.stderr.contains("no frame was sent");
        assert_eq!(none, status == 2, "{}", end.stderr);
        folder.holds(records);
    }
}

/// Of an older version, which speaks protocol 1, and of a newer one. It is asked for nothing.
#[test]
fn a_traffic_sender_of_another_protocol_is_refused_in_words() {
    for (proto, version) in [(1, "0.1.0"), (3, "9.0.0")] {
        let mut sending = Sending::connected();
        let hello = format!("{{\"ev\":\"hello\",\"proto\":{proto},\"version\":\"{version}\"}}\n");
        sending
            .sender
            .get_mut()
            .write_all(hello.as_bytes())
            .unwrap();
        sending.hears_the_end();
        let (folder, end) = sending.ends();
        assert_eq!((end.code, &*end.stdout), (Some(2), ""));
        let words = format!(
            "no frame was sent: the traffic sender, version {version}, speaks protocol {proto}, and this program \
             2: install both of one version"
        );
        assert!(end.stderr.contains(&words), "{}", end.stderr);
        folder.holds(&[]);
    }
}

#[test]
fn what_is_not_of_the_protocol_ends_it() {
    let mut other_ports = good();
    if let Answer::Sent { ports, .. } = &mut other_ports {
        ports.swap(0, 1);
    }
    let mut no_line = Sending::ready();
    no_line.sender.get_mut().write_all(b"junk\n").unwrap();
    let mut out_of_turn = Sending::ready();
    out_of_turn.answer(&Answer::Begun {});
    let beginning = || {
        let mut sending = Sending::ready();
        sending.type_line("begin");
        sending.hears(&Command::Begin {});
        sending
    };
    // `begin` was passed on: a frame may have gone out.
    let mut no_line_at_begin = beginning();
    no_line_at_begin
        .sender
        .get_mut()
        .write_all(b"junk\n")
        .unwrap();
    let mut out_of_turn_at_begin = beginning();
    out_of_turn_at_begin.answer(&good());
    let mut swapped = Sending::begun();
    swapped.answer(&other_ports);
    for (sending, status, why) in [
        (no_line, 2, "not understood"),
        (out_of_turn, 2, "out of turn"),
        (no_line_at_begin, 1, "not understood"),
        (out_of_turn_at_begin, 1, "out of turn"),
        (swapped, 1, "out of turn"),
    ] {
        let (folder, end) = sending.ends();
        assert_eq!(end.code, Some(status), "{}", end.stderr);
        assert!(end.stderr.contains(why), "{}", end.stderr);
        let none = end.stderr.contains("no frame was sent");
        assert_eq!(none, status == 2, "{}", end.stderr);
        folder.holds(&[]);
    }
}

/// Three causes, three messages.
#[test]
fn no_service_no_right_and_another_sending_are_told_apart() {
    let folder = Folder::new();
    let told = |why: &str| {
        let (job, _input) = Job::with_input(folder.both());
        let end = job.end();
        assert_eq!((end.code, &*end.stdout), (Some(2), ""));
        assert!(end.stderr.contains(why), "{}", end.stderr);
    };
    told("there is no traffic sender");
    let listener = UnixListener::bind(folder.path("s")).unwrap();
    drop(listener);
    told("there is no traffic sender");
    fs::remove_file(folder.path("s")).unwrap();

    let listener = UnixListener::bind(folder.path("s")).unwrap();
    let closing = thread::spawn(move || {
        // `false`: nobody has connected in time.
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + WAIT;
        while Instant::now() < deadline {
            if listener.accept().is_ok() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    });
    told("another sending is under way");
    assert!(closing.join().unwrap());

    let no_right = std::os::unix::fs::PermissionsExt::from_mode(0o000);
    fs::set_permissions(folder.path("s"), no_right).unwrap();
    // The superuser may connect all the same.
    let denied = UnixStream::connect(folder.path("s")).unwrap_err();
    if denied.kind() == std::io::ErrorKind::PermissionDenied {
        told("you may not use the traffic sender");
    }
}

/// Nobody listens: a refusal comes before the connection.
#[test]
fn what_cannot_be_done_is_refused_before_anything_is_sent() {
    let folder = Folder::new();
    fs::write(folder.path("there"), "x").unwrap();
    fs::write(folder.path("half.part"), "x").unwrap();
    let too_large = fs::File::create(folder.path("large")).unwrap();
    too_large.set_len((2 << 30) + 1).unwrap();
    let file = |file, record| ["--file", "tx1", file, record];
    for (args, why) in [
        (vec![file("a", "there")], "there: exists"),
        (vec![file("a", "ra"), file("b", "there")], "there: exists"),
        (vec![file("a", "half")], "half.part: exists"),
        (vec![file("a", "ra"), file("b", "./ra")], "two records"),
        (
            vec![file("a", "1"), file("b", "2"), file("b", "3")],
            "twice",
        ),
        (vec![file("none", "ra")], "none: "),
        (vec![file("large", "ra")], "above 2 GiB"),
    ] {
        let end = Job::spawn(folder.command(&args.concat())).end();
        assert_eq!((end.code, &*end.stdout), (Some(2), ""));
        assert!(end.stderr.contains(why), "{why}: {}", end.stderr);
    }
    for args in [&["--file", "tx1", "a"][..], &[]] {
        assert_eq!(Job::spawn(folder.command(args)).end().code, Some(2));
    }
    assert_eq!(fs::read(folder.path("there")).unwrap(), b"x");
    folder.holds(&["half.part", "large", "there"]);
}

/// Something has taken the name of a record meanwhile: it stays, the other record is written.
#[test]
fn a_record_that_cannot_be_written_gives_1() {
    let mut sending = Sending::begun();
    fs::write(sending.folder.path("ra"), "x").unwrap();
    sending.answer(&good());
    sending.job.until("the record is not written");
    sending.type_line("end");
    sending.hears(&Command::End {});
    sending.answer(&ended(&[]));
    let (folder, end) = sending.ends();
    assert_eq!(end.code, Some(1));
    assert!(end.stdout.ends_with("\nended"), "{}", end.stdout);
    assert_eq!(folder.records(), [Some("x".to_owned()), Some(good_b())]);
    folder.holds(&["ra", "rb"]);
}

/// The traffic sender itself answers, on a port that has no card for it.
#[cfg(target_os = "linux")]
#[test]
fn a_refusal_of_the_traffic_sender_itself() {
    use scope_core::frame::Net;
    use scope_file::traffic::{self, Traffic};
    use softes664_traffic_sender::locks::RunFolder;
    use softes664_traffic_sender::request::{Input, WITHIN};
    use softes664_traffic_sender::serve::{Installed, serve};
    use softes664_traffic_sender::sys::Linux;

    let traffic = Traffic {
        net: Net::A,
        speed_mbps: 100,
        periods: 1,
        tool: "scope-traffic 1".to_owned(),
        table_sha256: [1; 32],
        scenario_sha256: None,
        frames: Vec::new(),
    };
    for (file, cause) in [
        (traffic::write(&traffic).unwrap(), "port lo: "),
        (b"junk".to_vec(), "no traffic file"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join("recorder.conf");
        fs::write(&config, "card=8086:1533 send=launchtime evidence=test\n").unwrap();
        let installed = Installed {
            config,
            ports: vec!["lo".to_owned()],
            run: RunFolder::new(home.path().to_owned()),
        };
        let folder = Folder::new();
        fs::write(folder.path("a"), file).unwrap();
        let cmd = folder.command(&["--file", "lo", "a", "ra"]);
        let mut sending = Sending::by(cmd, folder);
        let input = Input::new(sending.sender.get_ref().try_clone().unwrap());
        let mut host = Linux::new(home.path().to_owned());
        let end = serve(
            input,
            sending.sender.get_mut(),
            &installed,
            &mut host,
            WITHIN,
        );
        let why = end.why.expect("it is refused").to_string();
        assert!(why.contains(cause), "{why}");
        sending.sender.get_ref().shutdown(Shutdown::Both).unwrap();
        let (folder, end) = sending.ends();
        assert_eq!((end.code, &*end.stdout), (Some(2), ""));
        assert!(end.stderr.contains(&why), "{}", end.stderr);
        folder.holds(&[]);
    }
}
