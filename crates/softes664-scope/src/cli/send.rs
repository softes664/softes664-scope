// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `send`: has the traffic sender of this machine send prepared traffic files out of its ports. It passes
//! the bytes of the files, hands on `begin` and `end` from its standard input, and says on its standard
//! output how far the sending is: `ready`, `begun`, a line `sent` per network, `ended`. Causes go to
//! standard error. Once the frames are sent it writes a record per file, but none for a network of which
//! nobody knows how many frames went out.
//!
//! The end of the input ends the sending at any time, and so does the end of this program, however it
//! comes: the traffic sender then sees the end of its connection and puts everything back.

// They panic when the output is gone.
#![deny(clippy::print_stdout, clippy::print_stderr)]

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use softes664_traffic_sender::proto::{
    self, Answer, Command, Fault, PROTO, PortAsked, Prepare, SentPort,
};
use softes664_traffic_sender::request::MOST_BYTES;

use crate::remote::client::{Error, part_path, write_new};

/// The socket of the installed traffic sender.
const DEFAULT_SOCKET: &str = "/run/softes664-traffic-sender.socket";

/// How long the traffic sender may take to its first line: the system starts it for each connection.
const HELLO: Duration = Duration::from_secs(20);

/// Exit status when frames went out, or may have, and something was not right.
const NOT_RIGHT: u8 = 1;
/// Exit status when no frame was sent.
const NOT_SENT: u8 = 2;
/// Exit status when all was sent, but something was not put back.
const NOT_PUT_BACK: u8 = 3;

/// The values of a `--file`.
const PER_FILE: usize = 3;

/// Arguments of `send`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// The speed of the links in Mb/s, that of the files: 10 or 100.
    #[arg(long, value_name = "MBPS")]
    speed: u32,
    /// Send the traffic file FILE out of PORT, and write what was sent to the new file RECORD. Given once or
    /// twice, a network each.
    #[arg(long = "file", required = true, num_args = PER_FILE, value_names = ["PORT", "FILE", "RECORD"])]
    files: Vec<OsString>,
    /// The socket of the traffic sender.
    #[arg(long, value_name = "PATH", default_value = DEFAULT_SOCKET)]
    socket: PathBuf,
}

/// Runs `send`.
pub fn run(args: &Args) -> ExitCode {
    let begun = asked(&args.files).and_then(|files| {
        let stream = connect(&args.socket)?;
        Talk::new(stream, args.speed, files, io::stdin())
    });
    ExitCode::from(match begun {
        Ok(talk) => talk.run(HELLO),
        Err(why) => not_sent(&why),
    })
}

/// Says `what` on standard error.
fn say(what: &str) {
    elog!("softes664-scope send: {what}");
}

/// Says that no frame was sent because of `why`, and gives the exit status of that.
fn not_sent(why: &str) -> u8 {
    say(&format!("no frame was sent: {why}"));
    NOT_SENT
}

/// Says `line` on standard output. Without a reader the sending still goes on to its end.
fn tell(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

/// A traffic file to be sent.
struct Asked {
    port: String,
    bytes: Vec<u8>,
    record: PathBuf,
}

/// The files that the values `given` of all `--file` ask for, read.
fn asked(given: &[OsString]) -> Result<Vec<Asked>, String> {
    let (given, _) = given.as_chunks::<PER_FILE>();
    if given.len() > 2 {
        return Err("--file is given more than twice".to_owned());
    }
    for [_, _, record] in given {
        let record = Path::new(record);
        // `write_new` makes the record through the second one.
        for path in [record, &part_path(record)] {
            if path.symlink_metadata().is_ok() {
                return Err(format!("{}: exists", path.display()));
            }
        }
    }
    if let [[_, _, a], [_, _, b]] = given
        && std::path::absolute(a).ok() == std::path::absolute(b).ok()
    {
        return Err(format!("{}: named for two records", Path::new(a).display()));
    }
    let unread = |file: &OsString, e: &io::Error| format!("{}: {e}", Path::new(file).display());
    let mut all = 0_u64;
    for [_, file, _] in given {
        let size = fs::metadata(file).map_err(|e| unread(file, &e))?.len();
        all = all.saturating_add(size);
    }
    if all > MOST_BYTES {
        let most = MOST_BYTES >> 30;
        return Err(format!("the files are above {most} GiB together"));
    }
    let read = |[port, file, record]: &[OsString; PER_FILE]| {
        let port = port.to_str().ok_or_else(|| {
            let port = Path::new(port).display();
            format!("{port}: no name of a port")
        })?;
        Ok(Asked {
            port: port.to_owned(),
            bytes: fs::read(file).map_err(|e| unread(file, &e))?,
            record: record.into(),
        })
    };
    given.iter().map(read).collect()
}

/// Connects to the traffic sender at `socket`.
fn connect(socket: &Path) -> Result<UnixStream, String> {
    UnixStream::connect(socket).map_err(|e| {
        let shown = socket.display();
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                format!("there is no traffic sender on this machine: {shown}: {e}")
            }
            io::ErrorKind::PermissionDenied => format!(
                "you may not use the traffic sender: {shown}: {e}; the group of the socket may"
            ),
            _ => format!("the traffic sender cannot be reached: {shown}: {e}"),
        }
    })
}

/// What happens while the traffic sender is connected.
enum Heard {
    /// It said this line.
    Line(Vec<u8>),
    /// The connection ended, with this error if any.
    Gone(Option<io::Error>),
    /// This line came on the input.
    Word(String),
    /// The input ended.
    InputEnd,
}

/// How far the sending is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    /// The traffic sender has not said its first line.
    Greeting,
    /// The request is on its way, or the ports are being set.
    Preparing,
    /// Everything waits for `begin`.
    Ready,
    /// `begin` was passed.
    Beginning,
    /// The frames go out.
    Sending,
    /// All is sent, and everything still as it was set.
    Sent,
}

/// The conversation with the traffic sender.
struct Talk {
    stream: UnixStream,
    heard: Receiver<Heard>,
    speed_mbps: u32,
    files: Vec<Asked>,
    phase: Phase,
    /// The sender was told to end.
    ending: bool,
    /// The frames were sent as they had to be, and all records are written.
    good: bool,
}

impl Talk {
    /// Begins to listen to the traffic sender behind `stream` and to the words from `input`.
    fn new(
        stream: UnixStream,
        speed_mbps: u32,
        files: Vec<Asked>,
        input: impl Read + Send + 'static,
    ) -> Result<Talk, String> {
        let (tx, heard) = mpsc::channel();
        let answers = stream.try_clone().map_err(|e| e.to_string())?;
        let words = tx.clone();
        thread::spawn(move || hear_answers(answers, &tx));
        thread::spawn(move || hear_words(input, &words));
        Ok(Talk {
            stream,
            heard,
            speed_mbps,
            files,
            phase: Phase::Greeting,
            ending: false,
            good: false,
        })
    }

    /// Goes on until the sending has ended, whose first line has to come within `hello`; gives the exit
    /// status.
    fn run(mut self, hello: Duration) -> u8 {
        let until = Instant::now() + hello;
        loop {
            let heard = if self.phase == Phase::Greeting {
                let left = until.saturating_duration_since(Instant::now());
                let Ok(heard) = self.heard.recv_timeout(left) else {
                    let secs = hello.as_secs();
                    return not_sent(&format!("the traffic sender said nothing for {secs} s"));
                };
                heard
            } else {
                self.heard.recv().unwrap_or(Heard::Gone(None))
            };
            let status = match heard {
                Heard::Line(line) => match proto::read_answer(&line) {
                    Ok(answer) => self.answer(answer),
                    Err(why) => Some(self.unsure(&format!(
                        "what the traffic sender says is not understood: {why}"
                    ))),
                },
                Heard::Gone(error) => Some(self.lost(error)),
                Heard::Word(word) => self.word(&word),
                Heard::InputEnd => self.input_ended(),
            };
            if let Some(status) = status {
                return status;
            }
        }
    }

    /// Heeds `answer`; gives the exit status when it is the last one.
    fn answer(&mut self, answer: Answer) -> Option<u8> {
        match (self.phase, answer) {
            (Phase::Greeting, Answer::Hello { proto: PROTO, .. }) => {
                self.phase = Phase::Preparing;
                self.pass_request();
            }
            (Phase::Greeting, Answer::Hello { proto, version }) => {
                return Some(self.fail(&format!(
                    "the traffic sender, version {version}, speaks protocol {proto}, and this program \
                     {PROTO}: install both of one version"
                )));
            }
            (Phase::Preparing, Answer::Ready {}) => {
                self.phase = Phase::Ready;
                tell("ready");
            }
            (Phase::Beginning, Answer::Begun {}) => {
                self.phase = Phase::Sending;
                tell("begun");
            }
            (
                Phase::Sending,
                Answer::Sent {
                    begin_raw_ns,
                    ports,
                },
            ) if self.are_ours(&ports) => {
                self.phase = Phase::Sent;
                self.sent(begin_raw_ns, &ports);
            }
            (Phase::Preparing | Phase::Ready | Phase::Beginning, Answer::Refused { cause }) => {
                return Some(self.fail(&cause));
            }
            (
                Phase::Preparing | Phase::Ready | Phase::Beginning | Phase::Sending | Phase::Sent,
                Answer::Ended { left },
            ) => return Some(self.ended(&left)),
            (_, answer) => {
                return Some(self.unsure(&format!(
                    "the traffic sender said something out of turn: {answer:?}"
                )));
            }
        }
        None
    }

    /// Passes the request and the files, in a thread: the answers are heard meanwhile.
    fn pass_request(&mut self) {
        let files = self
            .files
            .iter_mut()
            .map(|file| (file.port.clone(), std::mem::take(&mut file.bytes)));
        let (ports, files): (Vec<_>, Vec<_>) = files
            .map(|(port, file)| {
                let bytes = file.len() as u64;
                (PortAsked { port, bytes }, file)
            })
            .unzip();
        let request = Command::Prepare(Prepare {
            speed_mbps: self.speed_mbps,
            ports,
        });
        let stream = self.stream.try_clone();
        thread::spawn(move || -> io::Result<()> {
            // An error here is heard as the end of the answers, behind what the sender still said.
            let mut stream = stream?;
            proto::write_line(&mut stream, &request)?;
            files.iter().try_for_each(|file| stream.write_all(file))
        });
    }

    /// Heeds a line of the input.
    fn word(&mut self, word: &str) -> Option<u8> {
        match word {
            "begin" if self.phase == Phase::Ready && !self.ending => {
                self.phase = Phase::Beginning;
                self.pass(&Command::Begin {});
            }
            "begin" => say("`begin` counts once, after `ready`: ignored"),
            "end" if self.phase <= Phase::Preparing => return self.end_input(),
            "end" if !self.ending => {
                self.ending = true;
                self.pass(&Command::End {});
            }
            "" | "end" => {}
            other => say(&format!("{other:?} is neither `begin` nor `end`: ignored")),
        }
        None
    }

    /// Heeds the end of the input.
    fn input_ended(&mut self) -> Option<u8> {
        if self.ending {
            return None;
        }
        if self.phase < Phase::Sent {
            say("the input has ended, and the sending ends with it");
        }
        self.end_input()
    }

    /// Ends what the traffic sender hears, by which it ends the sending wherever it is; before its first
    /// line there is nothing to wait for.
    fn end_input(&mut self) -> Option<u8> {
        self.ending = true;
        if self.phase == Phase::Greeting {
            return Some(self.fail("it was ended before the traffic sender answered"));
        }
        // It fails only when the connection is gone, which is heard.
        let _ = self.stream.shutdown(Shutdown::Write);
        None
    }

    /// Passes `command`.
    fn pass(&mut self, command: &Command) {
        // It fails only when the connection is gone, which is heard.
        let _ = proto::write_line(&mut self.stream, command);
    }

    /// `ports` are those asked for, in their order.
    fn are_ours(&self, ports: &[SentPort]) -> bool {
        let asked = self.files.iter().map(|file| &file.port);
        asked.eq(ports.iter().map(|port| &port.port))
    }

    /// Says what was sent and writes the records; the time 0 of the files was `begin_raw_ns`.
    ///
    /// Implements: TOR-CAPAG-043, TOR-CAPAG-044
    fn sent(&mut self, begin_raw_ns: i64, ports: &[SentPort]) {
        self.good = true;
        for port in ports {
            tell(&sent_line(port));
            let faults = faults(port);
            self.good &= faults.is_empty();
            for fault in faults {
                say(&format!("network {:?}: {fault}", port.network));
            }
        }
        for (port, file) in ports.iter().zip(&self.files) {
            if port.sent.is_none() {
                self.good = false;
                say(&format!(
                    "network {:?}: no record is written, since nobody knows how many frames were sent",
                    port.network
                ));
                continue;
            }
            let written = write_new(&file.record, |record, shown| {
                let written = record.write_all(record_line(port, begin_raw_ns).as_bytes());
                written.map_err(|e| Error::Io(format!("{shown}: {e}")))
            });
            if let Err(e) = written {
                self.good = false;
                say(&format!("the record is not written: {e}"));
            }
        }
    }

    /// The last line of the sender, which did not put back `left`.
    fn ended(&self, left: &[String]) -> u8 {
        let left = left.join("; ");
        if left.is_empty() {
            tell("ended");
        } else {
            tell(&format!("ended not put back: {}", one_line(&left)));
        }
        match self.phase {
            Phase::Sent if !self.good => NOT_RIGHT,
            Phase::Sent if left.is_empty() => 0,
            Phase::Sent => NOT_PUT_BACK,
            Phase::Sending => self.fail("the traffic sender ended without a word of what was sent"),
            _ => self.fail("the sending ended before it had begun"),
        }
    }

    /// The connection has ended without a last line, with `error` if any.
    fn lost(&self, error: Option<io::Error>) -> u8 {
        if self.phase == Phase::Greeting {
            return self.fail(
                "another sending is under way; when there is none, the journal of the traffic sender \
                 says why it ended",
            );
        }
        let error = error.map_or_else(String::new, |e| format!(" ({e})"));
        self.unsure(&format!(
            "the connection to the traffic sender is lost{error}; what it has changed is put back without \
             this program"
        ))
    }

    /// The same as [`Talk::fail`] when the traffic sender itself has not said how it ended. Once `begin`
    /// was passed, also when the write of it failed, nobody can tell here whether a frame went out.
    fn unsure(&self, why: &str) -> u8 {
        if self.phase == Phase::Beginning {
            say(&format!("frames may have been sent: {why}"));
            return NOT_RIGHT;
        }
        self.fail(why)
    }

    /// Says why the conversation is over and gives the exit status. The sender says `begun` before the
    /// first frame, so a refusal or an end that it tells before that means that none was sent.
    fn fail(&self, why: &str) -> u8 {
        if self.phase < Phase::Sending {
            return not_sent(why);
        }
        say(why);
        NOT_RIGHT
    }
}

/// Hands every line that comes from `stream` to `to`, then its end.
fn hear_answers(stream: UnixStream, to: &Sender<Heard>) {
    let mut stream = BufReader::new(stream);
    let error = loop {
        let mut line = Vec::new();
        match stream.read_until(b'\n', &mut line) {
            Ok(_) if line.pop() == Some(b'\n') => {
                if to.send(Heard::Line(line)).is_err() {
                    return;
                }
            }
            // Also a line that is cut.
            Ok(_) => break None,
            Err(e) => break Some(e),
        }
    };
    let _ = to.send(Heard::Gone(error));
}

/// Hands every line of `input` to `to`, without the spaces around it, then its end. An input that
/// cannot be read has ended.
fn hear_words(input: impl Read, to: &Sender<Heard>) {
    for line in BufReader::new(input).split(b'\n').map_while(Result::ok) {
        let word = String::from_utf8_lossy(&line).trim().to_owned();
        if to.send(Heard::Word(word)).is_err() {
            return;
        }
    }
    let _ = to.send(Heard::InputEnd);
}

/// The line `sent` of a network. The order of its fields is fixed, as is that of [`record_line`].
///
/// Implements: TOR-CAPAG-043, TOR-CAPAG-044
fn sent_line(port: &SentPort) -> String {
    let mut line = format!("sent {:?} {}", port.network, counts(port));
    if !port.faults.is_empty() {
        let _ = write!(line, " fault={}", causes(port));
    }
    line + &places(port)
}

/// The record of a network whose count is known, a line of form 2. By itself it tells whether all was right,
/// and by `begin_raw_ns` when each frame was due.
///
/// Implements: TOR-CAPAG-043, TOR-CAPAG-044
fn record_line(port: &SentPort, begin_raw_ns: i64) -> String {
    let faults = if port.faults.is_empty() {
        "none".to_owned()
    } else {
        causes(port)
    };
    format!(
        "softes664-sent/2 network={:?} file_sha256={} {} begin_raw_ns={begin_raw_ns} fault={faults}{}\n",
        port.network,
        port.file_sha256,
        counts(port),
        places(port)
    )
}

/// The fields for how many frames there are, how many the card has counted, and the least time by which one was
/// with it before its launch time.
fn counts(port: &SentPort) -> String {
    let least = port.least_ahead_us;
    let least = least.map_or_else(|| "none".to_owned(), |us| us.to_string());
    let (frames, sent) = (port.frames, counted(port));
    format!("frames={frames} sent={sent} least_ahead_us={least}")
}

/// The words of all faults.
fn causes(port: &SentPort) -> String {
    let faults: Vec<String> = port.faults.iter().map(Fault::to_string).collect();
    faults.join(",")
}

/// The fields for the first frame that went wrong and the first one after a cut, with a space before each that
/// is there.
fn places(port: &SentPort) -> String {
    let place = |(name, number): (&str, Option<NonZeroU64>)| Some(format!(" {name}={}", number?));
    let places = [("first", port.first), ("again", port.again)];
    places.into_iter().filter_map(place).collect()
}

/// The frames that the card has counted, or that nobody knows it.
fn counted(port: &SentPort) -> String {
    port.sent
        .map_or_else(|| "unknown".to_owned(), |sent| sent.to_string())
}

/// What was not right on a network, for people: empty when every frame was sent and counted.
fn faults(port: &SentPort) -> Vec<String> {
    let (frames, sent) = (port.frames, counted(port));
    let said = |fault: &Fault| match fault {
        Fault::Link => "the link was lost".to_owned(),
        Fault::Late => {
            "a frame was not with the card in time: it was sent too late, or not at all".to_owned()
        }
        Fault::Count if port.sent.is_none() => {
            "the count of the frames that the card has sent could not be read".to_owned()
        }
        Fault::Count if port.faults.contains(&Fault::Link) => format!(
            "the card counted {sent} frames, which is wrong beside the lost link too, or was read too long \
             before it"
        ),
        Fault::Count => format!("the card counted {sent} frames, not as many as it was given"),
        Fault::Clock => "the clock of the port was not right".to_owned(),
        Fault::Stopped => "the sending was ended before its last frame".to_owned(),
    };
    let mut faults: Vec<String> = port.faults.iter().map(said).collect();
    if faults.is_empty() && (port.sent != Some(frames) || port.first.is_some()) {
        faults.push(format!("the card counted {sent} of {frames} frames"));
    }
    faults
}

/// `text` without control characters, so that it stays on one line.
fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The input stays open: only the silence ends it.
    #[test]
    fn a_sender_that_says_nothing_is_given_up() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let (input, _open) = UnixStream::pair().unwrap();
        let talk = Talk::new(ours, 100, Vec::new(), input).unwrap();
        assert_eq!(talk.run(Duration::from_millis(100)), NOT_SENT);
    }

    /// The socket that the package installs is the one that is connected to without `--socket`.
    #[test]
    fn the_socket_is_that_of_the_installed_unit() {
        let unit = include_str!("../../../../packaging/softes664-traffic-sender.socket");
        let listens = |line: &str| line.strip_prefix("ListenStream=") == Some(DEFAULT_SOCKET);
        assert!(unit.lines().any(listens));
    }
}
