// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request as it comes in: the line of `prepare`, then the bytes of the files.
//!
//! [`Input`] reads the connection in a thread of its own, so that every wait for the caller has an
//! end. It holds a few blocks at most until they are asked for, and memory for a file is taken
//! only once the sizes announced are within [`MOST_BYTES`].

use std::fmt;
use std::io::{self, Read};
#[cfg(test)]
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::proto::{self, Command};

/// The largest size of the files together.
pub const MOST_BYTES: u64 = 2 << 30;
/// How long a caller may take for the whole request.
pub const WITHIN: Duration = Duration::from_mins(1);
/// The longest line of a command.
const LONGEST_LINE: usize = 4096;
/// The bytes of a block read from the connection.
const BLOCK_BYTES: usize = 1 << 16;
/// The longest wait for the caller before it is asked again whether the program is to end.
const LONGEST_WAIT: Duration = Duration::from_millis(100);
/// The blocks that wait before the thread reads on.
const WAITING_BLOCKS: usize = 4;

/// A request with its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The speed of the links in Mb/s.
    pub speed_mbps: u32,
    /// The files, in the order of the request.
    pub files: Vec<PortFile>,
}

/// The traffic file of a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortFile {
    /// The name of its interface.
    pub port: String,
    /// The bytes of the file.
    pub bytes: Vec<u8>,
}

/// Why no request could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadRequest {
    /// The input ended before the request was whole.
    Cut,
    /// The request was not whole within this time.
    TooSlow(Duration),
    /// The input could not be read.
    Unread(String),
    /// A line is no command.
    NoCommand(String),
    /// The first command is not `prepare`.
    NotPrepare,
    /// The files announced are larger together than [`MOST_BYTES`].
    TooLarge,
    /// There is no memory for a file of this size.
    NoMemory(u64),
    /// More bytes came than were announced.
    TooMany,
    /// A command came at a time when it says nothing.
    OutOfTurn,
    /// The program was told to end meanwhile.
    ToldToEnd,
}

impl fmt::Display for BadRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BadRequest::Cut => f.write_str("the request ended before it was whole"),
            BadRequest::TooSlow(within) => {
                write!(f, "the request was not whole after {} s", within.as_secs())
            }
            BadRequest::Unread(why) => write!(f, "the request could not be read: {why}"),
            BadRequest::NoCommand(why) => write!(f, "a line is no command: {why}"),
            BadRequest::NotPrepare => f.write_str("the first command is not prepare"),
            BadRequest::TooLarge => {
                write!(f, "the files are above {} GiB together", MOST_BYTES >> 30)
            }
            BadRequest::NoMemory(bytes) => write!(f, "no memory for a file of {bytes} bytes"),
            BadRequest::TooMany => f.write_str("more bytes came than the request announced"),
            BadRequest::OutOfTurn => f.write_str("a command came out of turn"),
            BadRequest::ToldToEnd => f.write_str("the program was told to end"),
        }
    }
}

impl std::error::Error for BadRequest {}

/// The connection to read from.
#[derive(Debug)]
pub struct Input {
    blocks: Receiver<io::Result<Vec<u8>>>,
    /// What has come and was not asked for yet.
    held: Vec<u8>,
}

impl Input {
    /// Reads `reader` from now on, until it ends or this is dropped.
    pub fn new(mut reader: impl Read + Send + 'static) -> Input {
        let (sender, blocks) = sync_channel(WAITING_BLOCKS);
        thread::spawn(move || {
            loop {
                let mut block = vec![0; BLOCK_BYTES];
                let block = match reader.read(&mut block) {
                    Ok(0) => return,
                    Ok(count) => {
                        block.truncate(count);
                        Ok(block)
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => Err(error),
                };
                let is_last = block.is_err();
                if sender.send(block).is_err() || is_last {
                    return;
                }
            }
        });
        Input {
            blocks,
            held: Vec::new(),
        }
    }

    /// An input for a test, without a thread: what is sent to the first one has come.
    #[cfg(test)]
    pub(crate) fn by_hand() -> (SyncSender<io::Result<Vec<u8>>>, Input) {
        let (sender, blocks) = sync_channel(100);
        let held = Vec::new();
        (sender, Input { blocks, held })
    }

    /// Reads the request, which has to be whole after `within`, unless `is_told_to_end` says that the
    /// program is to end.
    ///
    /// # Errors
    /// What is wrong with it.
    pub fn request(
        &mut self,
        within: Duration,
        is_told_to_end: &mut dyn FnMut() -> bool,
    ) -> Result<Request, BadRequest> {
        let mut end = End {
            at: Instant::now() + within,
            within,
            told: is_told_to_end,
        };
        let line = self.line(&mut end)?;
        let command = proto::read_command(&line).map_err(BadRequest::NoCommand)?;
        let Command::Prepare(asked) = command else {
            return Err(BadRequest::NotPrepare);
        };
        let sizes = asked.ports.iter().map(|port| port.bytes);
        sizes
            .into_iter()
            .try_fold(0, u64::checked_add)
            .filter(|&all| all <= MOST_BYTES)
            .ok_or(BadRequest::TooLarge)?;
        let mut files = Vec::new();
        for port in asked.ports {
            files.push(PortFile {
                port: port.port,
                bytes: self.bytes(port.bytes, &mut end)?,
            });
        }
        Ok(Request {
            speed_mbps: asked.speed_mbps,
            files,
        })
    }

    /// Asserts that nothing has come behind the request: a caller says nothing more before it has an
    /// answer. What comes later is read as a command.
    ///
    /// # Errors
    /// Bytes have come.
    pub fn nothing_more(&mut self) -> Result<(), BadRequest> {
        if self.held.is_empty() {
            match self.blocks.try_recv() {
                Ok(block) => self.hold(block)?,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return Ok(()),
            }
        }
        Err(BadRequest::TooMany)
    }

    /// The next command, once its line has come whole. It never waits.
    ///
    /// # Errors
    /// The input has ended ([`BadRequest::Cut`]) or cannot be read, or the line is no command.
    pub fn command(&mut self) -> Result<Option<Command>, BadRequest> {
        loop {
            if let Some(line) = self.held_line()? {
                let command = proto::read_command(&line);
                return command.map(Some).map_err(BadRequest::NoCommand);
            }
            match self.blocks.try_recv() {
                Ok(block) => self.hold(block)?,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(BadRequest::Cut),
            }
        }
    }

    /// The next line, without its line feed.
    fn line(&mut self, end: &mut End) -> Result<Vec<u8>, BadRequest> {
        loop {
            if let Some(line) = self.held_line()? {
                return Ok(line);
            }
            self.wait(end)?;
        }
    }

    /// The next line of what has come, without its line feed; `None` while it is not whole.
    fn held_line(&mut self) -> Result<Option<Vec<u8>>, BadRequest> {
        let length = self.held.iter().position(|&byte| byte == b'\n');
        if length.unwrap_or(self.held.len()) > LONGEST_LINE {
            let why = format!("it is longer than {LONGEST_LINE} bytes");
            return Err(BadRequest::NoCommand(why));
        }
        let line = length.map(|length| {
            let mut line: Vec<u8> = self.held.drain(..=length).collect();
            line.pop();
            line
        });
        Ok(line)
    }

    /// The next `count` bytes.
    fn bytes(&mut self, count: u64, end: &mut End) -> Result<Vec<u8>, BadRequest> {
        let no_memory = || BadRequest::NoMemory(count);
        let length = usize::try_from(count).map_err(|_| no_memory())?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(length).map_err(|_| no_memory())?;
        loop {
            let take = self.held.len().min(length - bytes.len());
            bytes.extend(self.held.drain(..take));
            if bytes.len() == length {
                return Ok(bytes);
            }
            self.wait(end)?;
        }
    }

    /// Waits until more has come.
    fn wait(&mut self, end: &mut End) -> Result<(), BadRequest> {
        loop {
            if (end.told)() {
                return Err(BadRequest::ToldToEnd);
            }
            let left = end.at.saturating_duration_since(Instant::now());
            match self.blocks.recv_timeout(left.min(LONGEST_WAIT)) {
                Ok(block) => return self.hold(block),
                Err(RecvTimeoutError::Timeout) if left > LONGEST_WAIT => {}
                Err(RecvTimeoutError::Timeout) => return Err(BadRequest::TooSlow(end.within)),
                Err(RecvTimeoutError::Disconnected) => return Err(BadRequest::Cut),
            }
        }
    }

    /// Takes a block that has come.
    fn hold(&mut self, block: io::Result<Vec<u8>>) -> Result<(), BadRequest> {
        let block = block.map_err(|error| BadRequest::Unread(error.to_string()))?;
        self.held.extend(block);
        Ok(())
    }
}

/// When the wait for a request is over.
struct End<'a> {
    at: Instant,
    /// The time it had.
    within: Duration,
    told: &'a mut dyn FnMut() -> bool,
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::net::UnixStream;

    use super::*;

    /// More than any of these tests needs.
    const LONG: Duration = Duration::from_secs(20);

    fn prepare(sizes: &[u64]) -> String {
        let ports: Vec<String> = (1..)
            .zip(sizes)
            .map(|(n, size)| format!(r#"{{"port":"tx{n}","bytes":{size}}}"#))
            .collect();
        let ports = ports.join(",");
        format!("{{\"cmd\":\"prepare\",\"speed_mbps\":100,\"ports\":[{ports}]}}\n")
    }

    /// Reads a request from `bytes`, behind which the input ends.
    fn read(bytes: &[u8]) -> (Result<Request, BadRequest>, Input) {
        let mut input = Input::new(io::Cursor::new(bytes.to_vec()));
        (whole(&mut input), input)
    }

    /// The request of `input`, for which there is time.
    fn whole(input: &mut Input) -> Result<Request, BadRequest> {
        input.request(LONG, &mut || false)
    }

    /// Bytes that differ from place to place, line feeds among them.
    fn content(length: usize) -> Vec<u8> {
        (0..length).map(|n| (n % 251) as u8).collect()
    }

    #[test]
    fn a_request_is_read_with_its_files() {
        let (a, b) = (content(300_000), content(70_001));
        let bytes = [prepare(&[300_000, 70_001]).as_bytes(), &a, &b].concat();
        let (request, mut input) = read(&bytes);
        let file = |port: &str, bytes| PortFile {
            port: port.to_owned(),
            bytes,
        };
        let expected = Request {
            speed_mbps: 100,
            files: vec![file("tx1", a), file("tx2", b)],
        };
        // Not `assert_eq`, which would print all these bytes.
        let is_whole = request == Ok(expected);
        assert!(is_whole);
        assert_eq!(input.nothing_more(), Ok(()));
    }

    /// Wherever the input ends, also in the middle of the line and between the two files.
    #[test]
    fn a_request_that_is_cut_is_refused() {
        let whole = [prepare(&[4, 3]).as_bytes(), b"\n234567"].concat();
        for length in 0..whole.len() {
            let (request, _) = read(&whole[..length]);
            assert_eq!(request, Err(BadRequest::Cut), "{length}");
        }
        assert!(read(&whole).0.is_ok());
    }

    #[test]
    fn more_bytes_than_announced_are_refused() {
        let whole = [prepare(&[4, 3]).as_bytes(), b"12345678"].concat();
        let (request, mut input) = read(&whole);
        assert_eq!(request.unwrap().files[1].bytes, b"567");
        assert_eq!(input.nothing_more(), Err(BadRequest::TooMany));
        // In a block of their own too.
        let (mut caller, connection) = UnixStream::pair().unwrap();
        let mut input = Input::new(connection);
        caller.write_all(prepare(&[]).as_bytes()).unwrap();
        input.request(LONG, &mut || false).unwrap();
        caller.write_all(b"8").unwrap();
        let begin = Instant::now();
        while input.nothing_more().is_ok() {
            assert!(begin.elapsed() < LONG);
            thread::yield_now();
        }
    }

    /// The input goes on for ever, so what is refused is the size and not a missing byte.
    #[test]
    fn a_request_that_announces_too_much_is_refused_by_its_line() {
        for sizes in [
            &[MOST_BYTES + 1][..],
            &[MOST_BYTES, 1],
            &[u64::MAX, 1],
            &[u64::MAX, u64::MAX],
        ] {
            let line = io::Cursor::new(prepare(sizes).into_bytes());
            let mut input = Input::new(line.chain(io::repeat(0)));
            assert_eq!(whole(&mut input), Err(BadRequest::TooLarge), "{sizes:?}");
        }
    }

    /// The caller stays connected and stops at some place of its request.
    #[test]
    fn a_caller_that_falls_silent_is_refused_in_time() {
        let whole = [prepare(&[4]).as_bytes(), b"123"].concat();
        let within = Duration::from_millis(50);
        for said in [&b""[..], &whole[..20], &whole] {
            let (mut caller, connection) = UnixStream::pair().unwrap();
            caller.write_all(said).unwrap();
            let request = Input::new(connection).request(within, &mut || false);
            assert_eq!(request, Err(BadRequest::TooSlow(within)));
        }
    }

    #[test]
    fn a_first_line_that_is_no_prepare_is_refused() {
        assert_eq!(
            read(b"{\"cmd\":\"begin\"}\n").0,
            Err(BadRequest::NotPrepare)
        );
        let refused = |request: Result<Request, BadRequest>, word: &str| match request {
            Err(BadRequest::NoCommand(why)) => assert!(why.contains(word), "{word:?}: {why}"),
            other => panic!("{other:?}"),
        };
        for line in [&b"GET / HTTP/1.1\r\n"[..], b"\n"] {
            refused(read(line).0, "");
        }
        let too_long = [vec![b' '; LONGEST_LINE + 1], b"\n".to_vec()].concat();
        refused(read(&too_long).0, "longer");
        refused(read(&too_long[1..]).0, "EOF");
        // Without a line feed it is refused as soon as it is too long.
        refused(whole(&mut Input::new(io::repeat(b' '))), "longer");
    }

    #[test]
    fn an_input_that_cannot_be_read_is_named() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("broken"))
            }
        }
        let mut input = Input::new(Broken);
        let unread = BadRequest::Unread("broken".to_owned());
        assert_eq!(whole(&mut input), Err(unread));
    }

    #[test]
    fn a_program_that_is_to_end_waits_for_nobody() {
        let (_caller, connection) = UnixStream::pair().unwrap();
        let mut asked = 0;
        let request = Input::new(connection).request(LONG, &mut || {
            asked += 1;
            asked == 3
        });
        assert_eq!(request, Err(BadRequest::ToldToEnd));
    }

    /// Behind the request, a line at a time however they come; a line that is cut is the end.
    #[test]
    fn the_commands_are_read_one_by_one() {
        let (blocks, input) = Input::by_hand();
        let mut input = input;
        assert_eq!(input.command(), Ok(None));
        let say = |bytes: &[u8]| blocks.send(Ok(bytes.to_vec())).unwrap();
        say(b"{\"cmd\":\"be");
        assert_eq!(input.command(), Ok(None));
        say(b"gin\"}\n{\"cmd\":\"end\"}\n{\"cmd\"");
        assert_eq!(input.command(), Ok(Some(Command::Begin {})));
        assert_eq!(input.command(), Ok(Some(Command::End {})));
        assert_eq!(input.command(), Ok(None));
        say(b"\nx");
        assert!(matches!(input.command(), Err(BadRequest::NoCommand(_))));
        drop(blocks);
        assert_eq!(input.command(), Err(BadRequest::Cut));
    }
}
