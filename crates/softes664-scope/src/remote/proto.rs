// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent protocol (`docs/agent-protocol.md`): one JSON object per line, commands to the
//! agent (`"cmd"`), events from it (`"ev"`). Binary data only in the answers to `fetch` and
//! `table`: a `data` event line, exactly `size` raw bytes, then a `done` event line.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
#[cfg(test)]
use std::io::BufRead;
use std::io::{self, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Protocol version sent in `hello`; the client refuses another.
pub const PROTO: u32 = 4;

/// Suffix of every capture file name.
pub const CAPTURE_SUFFIX: &str = ".scope.pcapng";

/// What the name of a file that did not become whole ends in, after its own suffix.
pub const FAILED_SUFFIX: &str = ".failed";

/// Largest table the agent sends, in bytes: with base64 it still fits into the line of a `start`.
pub const MAX_TABLE: u64 = 32 << 20;

/// The speeds a capture may run at, Mb/s; the agent knows the link mode of each.
pub const SPEEDS: [u32; 2] = [10, 100];

/// [`SPEEDS`] for a message: `10 and 100 Mb/s`.
#[must_use]
pub fn speeds_text() -> String {
    format!("{} Mb/s", SPEEDS.map(|s| s.to_string()).join(" and "))
}

/// Longest End System name (`[A-Za-z0-9_-][A-Za-z0-9_.-]{0,39}`).
pub const MAX_END_SYSTEM_LEN: usize = 40;

/// Longest `who` and `why` of a reservation, in characters.
pub const MAX_RESERVE_TEXT: usize = 200;

/// A holder that sends no command for this long loses its reservations, and the captures started in
/// them end.
pub const SILENCE: Duration = Duration::from_secs(60);

/// Longest capture file name (a Linux file name).
const MAX_FILE_NAME_LEN: usize = 255;

/// A command line to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    /// Asks for the agent's version and protocol.
    Hello,
    /// Asks for the capture ports.
    List,
    /// Asks for the configuration tables under the table roots.
    Tables,
    /// Sends a configuration table.
    Table {
        /// Its path on the host, under a table root.
        path: String,
    },
    /// Starts a capture.
    Start(Start),
    /// Asks for the running captures, the last capture of each End System that ended and the
    /// reservations.
    Status,
    /// Stops the running capture `file`.
    Stop {
        file: String,
        /// The reservation the client holds, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reservation: Option<String>,
    },
    /// Sends a capture file.
    Fetch { file: String },
    /// Lists the capture files.
    Files,
    /// Deletes a capture file.
    Delete { file: String },
    /// Reserves End Systems for this connection.
    Reserve(Reserve),
    /// Moves the resumable reservation `id` to this connection.
    Resume { id: String },
    /// Ends the reservation `id`.
    Release { id: String },
}

impl Command {
    /// The `cmd` value of this command.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Command::Hello => "hello",
            Command::List => "list",
            Command::Tables => "tables",
            Command::Table { .. } => "table",
            Command::Start(_) => "start",
            Command::Status => "status",
            Command::Stop { .. } => "stop",
            Command::Fetch { .. } => "fetch",
            Command::Files => "files",
            Command::Delete { .. } => "delete",
            Command::Reserve(_) => "reserve",
            Command::Resume { .. } => "resume",
            Command::Release { .. } => "release",
        }
    }
}

/// Arguments of `start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// Capture ports of one End System (names in the agent's configuration).
    pub ports: Vec<String>,
    /// The bytes of the configuration table, base64 (standard alphabet, padded); absent = a
    /// capture without a table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_b64: Option<String>,
    /// The speed to set the ports to, 10 or 100: the table's, or the one asked for without one.
    pub speed_mbps: u32,
    /// Free text written to the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Expected periods of the run, at least 1, written to the file's meta; absent = unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub periods: Option<u32>,
    /// The reservation the client holds, if any; a capture started in one ends with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation: Option<String>,
    /// Also keep the frames of each port as a classic pcap ([`Beside::Pcap`]); absent = no.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pcap: bool,
    /// Also keep the recorder's own file of each port ([`Beside::Recording`]); absent = no.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recording: bool,
}

/// Arguments of `reserve`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reserve {
    /// The End Systems, at least one, each once.
    pub end_systems: Vec<String>,
    /// Who holds it: 1 to [`MAX_RESERVE_TEXT`] characters, no control character.
    pub who: String,
    /// Why, as `who`.
    pub why: String,
    /// It outlives its connection, until a `release` or the silence, and `resume` moves it to
    /// another one; absent = false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumable: bool,
}

/// An event line from the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "lowercase")]
pub enum Event {
    /// Answer to `hello`.
    Hello { version: String, proto: u32 },
    /// Answer to `list`.
    Ports { ports: Vec<PortInfo> },
    /// Answer to `tables`.
    Tables { tables: Vec<TableInfo> },
    /// The capture runs; `file` is its name in `captures/`.
    Started { file: String },
    /// Answer to `status`.
    Status {
        /// The running captures, one per End System, in the order of their names.
        captures: Vec<Running>,
        /// The last capture of each End System that ended since the agent started, in the order
        /// of their names.
        last: Vec<Finished>,
        /// The reservations, oldest first.
        reservations: Vec<Reservation>,
        /// The End Systems of captures that have ended but whose cards are not put back yet; absent
        /// without any.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        owed: Vec<Owed>,
    },
    /// Answer to `reserve` and `resume`: the End Systems are held for the connection under `id`.
    Reserved { id: String },
    /// Answer to `release`.
    Released { id: String },
    /// The capture is finished.
    Stopped(Stopped),
    /// Start of the payload of a `fetch` or `table`: exactly `size` raw bytes follow the line.
    Data { size: u64 },
    /// End of such a payload, with the sha256 (lowercase hex) of its bytes.
    Done { sha256: String },
    /// Answer to `files`.
    Files { files: Vec<FileInfo> },
    /// Answer to `delete`.
    Deleted { file: String },
    /// A command failed.
    Error {
        cmd: String,
        msg: String,
        /// The port that is the reason, in the same JSON object; only for a `start`.
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        refused: Option<RefusedPort>,
    },
}

/// The port because of which a `start` was refused: the recorder refused it, or it is `gone`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedPort {
    pub port: String,
    /// It is not on the machine; absent = false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

impl Event {
    /// An `error` event.
    #[must_use]
    pub fn error(cmd: &str, msg: impl Into<String>) -> Event {
        Event::Error {
            cmd: cmd.to_string(),
            msg: msg.into(),
            refused: None,
        }
    }
}

/// The `stopped` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    /// The capture file.
    pub file: String,
    /// What it holds, in the same JSON object as `file`.
    #[serde(flatten)]
    pub totals: Totals,
}

/// What a finished capture file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Frames per port.
    pub frames: BTreeMap<String, u64>,
    /// Drops per port; `None`: unknown.
    pub drops: BTreeMap<String, Option<u64>>,
    /// Bytes of the file.
    pub size: u64,
    /// The pcap of each port, in the order of the ports; absent without `pcap`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pcap: Vec<FileInfo>,
    /// Why a port failed, by port: its recorder ended before the stop or not well, or its file could
    /// not be read; absent when none did.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub failed: BTreeMap<String, String>,
    /// Those ports of `failed` that recorded until the stop and failed only then, in the order of
    /// the ports: every frame before the stop was taken. Absent when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_at_stop: Vec<String>,
    /// The recorders' files and what a run record needs, in the same JSON object; only when the
    /// `start` asked for the recordings.
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    pub recorded: Option<Box<Recorded>>,
}

/// What the result of a capture has besides when its `start` had `recording`, whether its own file
/// was finished or not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    /// The recorder's own file of each port, in the order of the ports ([`Beside::Recording`]): only
    /// that of a recorder that ended with exit status 0 has a name without [`FAILED_SUFFIX`].
    pub recording: Vec<FileInfo>,
    /// Why a port has no file in `recording`, by port; absent when each has one, and when a recorder
    /// may still run, as the error says then.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recording_missing: BTreeMap<String, String>,
    /// The sha256 (lowercase hex) of the agent's configuration file as it was read at its start.
    pub agent_toml_sha256: String,
    pub steps: Steps,
}

/// When the agent did or saw the steps of a capture, by its computer's clock ([`utc_time`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Steps {
    /// Every card had the speed of the capture and was on, before the first recorder started.
    pub cards_set: String,
    /// The recorder of a port was seen to record, by port: the first blocks of its file were read. One
    /// that was gone before that has the time of `ended` here too.
    pub started: BTreeMap<String, String>,
    /// The recorder of a port and its guard were seen to be gone, by port, before the rest of its file
    /// was read; without one that was not seen so.
    pub ended: BTreeMap<String, String>,
    /// Every card was put back; absent when that failed or is still to be done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_back: Option<String>,
}

/// A running capture in `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// Its file name in `captures/`.
    pub file: String,
    /// The End System of its ports.
    pub end_system: String,
    /// Its ports, in the order of its `start`.
    pub ports: Vec<String>,
    /// Time since every port had started, by the agent's clock.
    pub elapsed_ms: u64,
    /// Frames per port so far.
    pub frames: BTreeMap<String, u64>,
    /// Bytes written to the file so far.
    pub bytes: u64,
    /// Ports that failed and the failed file write so far, in order.
    pub errors: Vec<String>,
}

/// A capture that ended, in `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// Its file name in `captures/`.
    pub file: String,
    /// The End System of its ports.
    pub end_system: String,
    /// Its result, in the same JSON object as `file`.
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// A reservation in `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub id: String,
    /// Its End Systems, in the order of the `reserve`.
    pub end_systems: Vec<String>,
    pub who: String,
    pub why: String,
    /// Time since it was taken, by the agent's clock.
    pub held_ms: u64,
    /// It is resumable and its connection has closed; absent = false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
}

/// An End System that is not free though no capture of it runs, in `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    pub end_system: String,
    /// What is still to do, for people.
    pub why: String,
}

/// How a capture ended; the fields present tell the two forms apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Outcome {
    /// The file is complete.
    Done(Totals),
    /// The stop failed: the file could not be written in full and is no longer a capture file,
    /// or (`kept`) it is finished and whole but a card could not be put back.
    Failed {
        error: String,
        /// What the file holds, when it is finished and kept whole: it can be fetched as after a
        /// good stop. Absent when it is not.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<Totals>,
        /// As in [`Totals`], for a capture without `kept`, which has it in there.
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        recorded: Option<Box<Recorded>>,
    },
}

impl Outcome {
    /// What the capture file holds; `None` when there is none to fetch.
    #[must_use]
    pub fn totals(&self) -> Option<&Totals> {
        match self {
            Self::Done(totals) => Some(totals),
            Self::Failed { kept, .. } => kept.as_ref(),
        }
    }

    /// The recorders' files and what a run record needs; `None` when the `start` did not ask for the
    /// recordings.
    #[must_use]
    pub fn recorded(&self) -> Option<&Recorded> {
        match self {
            Self::Failed { recorded, .. } if recorded.is_some() => recorded.as_deref(),
            _ => self.totals()?.recorded.as_deref(),
        }
    }
}

/// The message of a refused `fetch` or `delete` of a file that is not there; a client knows by it
/// that the file is gone.
#[must_use]
pub fn no_such_file(file: &str) -> String {
    format!("{file}: no such file")
}

/// The start of the message of a `fetch` or `delete` refused because a capture writes the file or
/// another client fetches or deletes it.
#[must_use]
pub fn in_use(file: &str) -> String {
    format!("{file} is in use")
}

/// What stands before the recorder's own words in the reason of a port that failed: it refused the
/// port, or stopped.
pub const REFUSED: &str = "the recorder refused: ";
/// See [`REFUSED`].
pub const STOPPED: &str = "the recorder stopped: ";

/// The error of a stop that finished the capture `file` and kept it whole, but could not put back
/// a card: `why` names each such port. Its outcome is [`Outcome::Failed`] with `kept`.
#[must_use]
pub fn kept_but(file: &str, why: &str) -> String {
    format!("{file} is finished and kept, but {why}")
}

/// What the agent could not do when it put a card back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardFault {
    /// Give it its former setting.
    Restore,
    /// Switch it off again, as it was before the capture.
    SwitchOff,
    /// Read its setting, to see whether it is still the former one.
    Read,
}

impl CardFault {
    /// Every fault, in declaration order.
    #[cfg(any(feature = "gui", test))]
    pub const ALL: [Self; 3] = [Self::Restore, Self::SwitchOff, Self::Read];

    /// The words between the port and the system's error.
    fn phrase(self) -> &'static str {
        match self {
            Self::Restore => "its former setting is not back",
            Self::SwitchOff => "not switched off again",
            Self::Read => "reading the setting of its card",
        }
    }
}

/// A card that was not put back after a capture; written as `port NAME: WHAT FAILED: ERROR`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardLeft {
    pub port: String,
    pub fault: CardFault,
    /// The system's error.
    pub error: String,
}

impl fmt::Display for CardLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { port, fault, error } = self;
        write!(f, "port {port}: {}: {error}", fault.phrase())
    }
}

/// Between two cards in [`cards_left`].
const CARDS_SEPARATOR: &str = "; ";

/// All of `cards` in one message, for [`kept_but`]; [`read_cards_left`] reads it.
#[must_use]
pub fn cards_left(cards: &[CardLeft]) -> String {
    let cards: Vec<String> = cards.iter().map(ToString::to_string).collect();
    cards.join(CARDS_SEPARATOR)
}

/// The cards of a message that [`cards_left`] made; `None` when any part of it has another form.
#[cfg(any(feature = "gui", test))]
#[must_use]
pub fn read_cards_left(message: &str) -> Option<Vec<CardLeft>> {
    message.split(CARDS_SEPARATOR).map(read_card_left).collect()
}

/// `message` without the cards that [`cards_left`] put at its end, and those.
#[cfg(feature = "gui")]
#[must_use]
pub fn split_cards_left(message: &str) -> (&str, Vec<CardLeft>) {
    let mut ends = message.match_indices(CARDS_SEPARATOR);
    let split = ends.find_map(|(at, _)| {
        let cards = read_cards_left(&message[at + CARDS_SEPARATOR.len()..])?;
        Some((&message[..at], cards))
    });
    split.unwrap_or((message, Vec::new()))
}

/// Reads what the `Display` of [`CardLeft`] writes.
#[cfg(any(feature = "gui", test))]
fn read_card_left(text: &str) -> Option<CardLeft> {
    let (port, rest) = text.strip_prefix("port ")?.split_once(": ")?;
    let (fault, error) = CardFault::ALL.into_iter().find_map(|fault| {
        let error = rest.strip_prefix(fault.phrase())?.strip_prefix(": ")?;
        Some((fault, error))
    })?;
    if port.is_empty() || port.contains(char::is_whitespace) || error.is_empty() {
        return None;
    }
    Some(CardLeft {
        port: port.to_owned(),
        fault,
        error: error.to_owned(),
    })
}

/// `cap0 0, cap1 unknown`: drops per port for people.
#[must_use]
pub fn fmt_drops(drops: &BTreeMap<String, Option<u64>>) -> String {
    let parts: Vec<String> = drops
        .iter()
        .map(|(p, d)| match d {
            Some(d) => format!("{p} {d}"),
            None => format!("{p} unknown"),
        })
        .collect();
    parts.join(", ")
}

/// Network of a capture port: `"A"` or `"B"` (in `ports` and in the agent's configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Network {
    A,
    B,
}

impl Network {
    /// Every network, in the order of the channels.
    pub const ALL: [Self; 2] = [Self::A, Self::B];
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::A => "A",
            Self::B => "B",
        })
    }
}

/// A capture port in `ports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortInfo {
    pub name: String,
    /// The End System it is cabled to.
    pub end_system: String,
    pub network: Network,
    /// The interface is there and its operstate is `up`.
    pub link: bool,
}

/// A configuration table in `tables`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableInfo {
    /// Absolute host path.
    pub path: String,
    pub size: u64,
    /// Modification time, seconds since the Unix epoch.
    pub mtime: i64,
}

/// A file in `files`, or one beside a capture file in its totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Bare file name in `captures/`.
    pub name: String,
    pub size: u64,
}

/// Parses a command line; a malformed line or an unknown command gives the `error` event to send.
///
/// # Errors
/// The `error` event that answers the line.
#[expect(
    clippy::result_large_err,
    reason = "the error is the one `error` event that answers a refused line, sent as it is"
)]
pub fn parse_command(line: &str) -> Result<Command, Event> {
    let value: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| Event::error("", format!("not a JSON line: {e}")))?;
    let name = match value.get("cmd") {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(_) => return Err(Event::error("", "`cmd` is not a string")),
        None if value.is_object() => return Err(Event::error("", "no `cmd`")),
        None => return Err(Event::error("", "not a JSON object")),
    };
    if !COMMANDS.contains(&name.as_str()) {
        return Err(Event::error(&name, format!("unknown command `{name}`")));
    }
    let fields = value.as_object().map_or(0, serde_json::Map::len);
    let cmd: Command = serde_json::from_value(value)
        .map_err(|e| Event::error(&name, format!("bad `{name}`: {e}")))?;
    // serde ignores extra fields of unit variants; refuse them like those of the others.
    let unit = matches!(
        cmd,
        Command::Hello | Command::List | Command::Tables | Command::Status | Command::Files
    );
    if unit && fields > 1 {
        return Err(Event::error(&name, format!("`{name}` takes no fields")));
    }
    Ok(cmd)
}

/// Every `cmd` value, as [`Command::name`] gives them.
const COMMANDS: [&str; 13] = [
    "hello", "list", "tables", "table", "start", "status", "stop", "fetch", "files", "delete",
    "reserve", "resume", "release",
];

/// Parses an event line.
///
/// # Errors
/// A line that is not an event.
pub fn parse_event(line: &str) -> Result<Event, String> {
    serde_json::from_str(line).map_err(|e| format!("bad event line: {e}"))
}

/// Writes a command as one line.
///
/// # Errors
/// Writing `w`.
pub fn write_command<W: Write>(w: &mut W, cmd: &Command) -> io::Result<()> {
    write_line(w, cmd)
}

/// Writes an event as one line.
///
/// # Errors
/// Writing `w`.
pub fn write_event<W: Write>(w: &mut W, ev: &Event) -> io::Result<()> {
    write_line(w, ev)
}

/// Writes `value` as compact JSON (never holds a raw newline) and a newline, in one write.
fn write_line<W: Write, T: Serialize>(w: &mut W, value: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(value).map_err(io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)
}

/// Reads the next event line; `None` at end of stream. (The client reads with its own thread;
/// the tests use this.)
#[cfg(test)]
pub fn read_event<R: BufRead>(r: &mut R) -> io::Result<Option<Event>> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let Some(line) = line.strip_suffix('\n') else {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "event line cut by the end of the stream",
        ));
    };
    parse_event(line)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes the answer to `fetch` or `table`: the `data` line, `size` bytes from `src`, the `done`
/// line with their sha256 (hashed while they are sent, so the answer starts at once). A source
/// shorter than `size` is an error after its bytes (the stream is then broken).
///
/// # Errors
/// Reading `src`, a source shorter than `size`, or writing `w`.
pub fn write_data<W: Write, R: Read>(w: &mut W, size: u64, src: &mut R) -> io::Result<()> {
    write_event(w, &Event::Data { size })?;
    let mut hashed = HashingWriter {
        inner: w,
        hasher: Sha256::new(),
    };
    let copied = io::copy(&mut src.take(size), &mut hashed)?;
    if copied != size {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("source ended after {copied} of {size} bytes"),
        ));
    }
    let sha256 = hex(&hashed.hasher.finalize());
    write_event(w, &Event::Done { sha256 })
}

/// Lowercase hex of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Passes bytes on to `inner` and feeds them to the hasher.
struct HashingWriter<'a, W: Write> {
    inner: &'a mut W,
    hasher: Sha256,
}

impl<W: Write> Write for HashingWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Copies exactly `size` payload bytes (after a `data` event) from `r` to `sink`; fewer is
/// `UnexpectedEof`. The next line of `r` is then the `done` event. (Used by the tests.)
#[cfg(test)]
pub fn read_payload<R: Read, W: Write>(r: &mut R, size: u64, sink: &mut W) -> io::Result<()> {
    let copied = io::copy(&mut r.take(size), sink)?;
    if copied != size {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("payload cut after {copied} of {size} bytes"),
        ));
    }
    Ok(())
}

/// `name` matches `[A-Za-z0-9_-][A-Za-z0-9_.-]{0,39}`.
#[must_use]
pub fn valid_end_system(name: &str) -> bool {
    let b = name.as_bytes();
    let tail_ok = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-');
    match b.split_first() {
        Some((first, rest)) => {
            b.len() <= MAX_END_SYSTEM_LEN
                && (first.is_ascii_alphanumeric() || matches!(first, b'_' | b'-'))
                && rest.iter().all(tail_ok)
        }
        None => false,
    }
}

/// `<stem>.scope.pcapng` for `n` 1, else `<stem>-<n>.scope.pcapng`: the names tried, in order,
/// for a capture file that must not replace another.
#[must_use]
pub fn numbered_name(stem: &str, n: u32) -> String {
    if n <= 1 {
        format!("{stem}{CAPTURE_SUFFIX}")
    } else {
        format!("{stem}-{n}{CAPTURE_SUFFIX}")
    }
}

/// `name` is a bare capture file name: `[A-Za-z0-9_.-]`, not starting with `.`, ending in
/// `.scope.pcapng` with a non-empty stem, at most 255 bytes.
#[must_use]
pub fn valid_file_name(name: &str) -> bool {
    bare_with_stem(name, &[CAPTURE_SUFFIX])
}

/// The kinds of files beside a capture file, one per port, named by its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beside {
    /// The frames of the port as a classic pcap: `-A.pcap`.
    Pcap,
    /// The capture recorder's own file of the port: `-A.pcapng`; with [`FAILED_SUFFIX`] after it
    /// when the recorder did not end well.
    Recording,
}

impl Beside {
    /// The end of the name of the file of the port on network `net`, after the stem of its capture.
    #[must_use]
    pub fn suffix(self, net: Network) -> String {
        match self {
            Self::Pcap => format!("-{net}.pcap"),
            Self::Recording => format!("-{net}.pcapng"),
        }
    }

    /// Every end the name of such a file may have, that of [`Beside::suffix`] first.
    #[must_use]
    pub fn suffixes(self, net: Network) -> Vec<String> {
        let whole = self.suffix(net);
        match self {
            Self::Pcap => vec![whole],
            Self::Recording => {
                let failed = format!("{whole}{FAILED_SUFFIX}");
                vec![whole, failed]
            }
        }
    }

    /// The name of the file of the port on network `net` beside the capture file `file`:
    /// `STAMP-ES-A.pcap` beside `STAMP-ES.scope.pcapng`.
    #[must_use]
    pub fn name(self, file: &str, net: Network) -> String {
        let stem = file.strip_suffix(CAPTURE_SUFFIX).unwrap_or(file);
        format!("{stem}{}", self.suffix(net))
    }

    /// `name` is a bare name of such a file: as [`valid_file_name`], but with an end of
    /// [`Beside::suffixes`].
    #[must_use]
    pub fn is_name(self, name: &str) -> bool {
        let suffixes = Network::ALL.map(|net| self.suffixes(net));
        bare_with_stem(name, &suffixes.concat())
    }
}

/// `name` is a file that `files`, `fetch` and `delete` take: a capture file or a file beside one.
#[must_use]
pub fn valid_stored_name(name: &str) -> bool {
    valid_file_name(name) || Beside::Pcap.is_name(name) || Beside::Recording.is_name(name)
}

/// `name` has at most 255 bytes of `[A-Za-z0-9_.-]`, does not start with `.` and ends in one of
/// `suffixes` after a non-empty stem.
fn bare_with_stem<S: AsRef<str>>(name: &str, suffixes: &[S]) -> bool {
    name.len() <= MAX_FILE_NAME_LEN
        && !name.starts_with('.')
        && suffixes.iter().any(|s| {
            let stem = name.strip_suffix(s.as_ref());
            stem.is_some_and(|stem| !stem.is_empty())
        })
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
}

/// `<UTC start as 20261211T101500Z>` of `unix_secs`.
#[must_use]
pub fn utc_stamp(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs = unix_secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The time `ns` since the Unix epoch as `2026-12-25T10:15:00.123Z`, cut to whole ms.
#[must_use]
pub fn utc_time(ns: i64) -> String {
    let ms = ns.div_euclid(1_000_000);
    let secs = ms.div_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let of_day = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60,
        ms.rem_euclid(1000)
    )
}

/// Year, month, day of the day `z` since 1970-01-01 (proleptic Gregorian, H. Hinnant).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
#[path = "proto/card_tests.rs"]
mod card_tests;
#[cfg(test)]
#[path = "proto/name_tests.rs"]
mod name_tests;
#[cfg(test)]
#[path = "proto/recording_tests.rs"]
mod recording_tests;
#[cfg(test)]
#[path = "proto/reserve_tests.rs"]
mod reserve_tests;
#[cfg(test)]
#[path = "proto/tests.rs"]
mod tests;
