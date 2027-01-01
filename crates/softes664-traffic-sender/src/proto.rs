// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the program and its caller say to each other over their connection: a JSON object per line,
//! commands with `cmd`, answers with `ev`. The bytes of the files follow the line of `prepare`, one
//! file after the other, as many as it announces.
//!
//! Lines are read strictly: a field that is missing, unknown or written in another way than
//! [`write_line`] writes it makes the line an error.

use std::collections::BTreeSet;
use std::fmt;
use std::io::{self, Write};
use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The number of this protocol, sent in `hello`; a caller refuses another before it asks for anything.
pub const PROTO: u32 = 2;

/// A command of the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    /// Asks for everything to be made ready; the bytes of the files follow the line.
    Prepare(Prepare),
    /// Begins to send, after `ready`.
    Begin {},
    /// Ends the sending and puts everything back.
    End {},
}

/// The request to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    /// The speed of the links in Mb/s.
    pub speed_mbps: u32,
    /// The ports to send on, in the order of their files.
    pub ports: Vec<PortAsked>,
}

/// A port of a [`Prepare`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortAsked {
    /// The name of its interface.
    pub port: String,
    /// The size of its traffic file.
    pub bytes: u64,
}

/// An answer of the program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "lowercase", deny_unknown_fields)]
pub enum Answer {
    /// The first line of a connection. Its form is the same in every protocol: a caller of another one has to
    /// read the number to say so.
    Hello {
        /// [`PROTO`].
        proto: u32,
        /// The version of the program.
        version: String,
    },
    /// The ports are set, their links there and their clocks known: `begin` may come.
    Ready {},
    /// The first frame is on its way.
    Begun {},
    /// The sending is over; the ports are still as they were set.
    Sent {
        /// The time 0 of the files, by `CLOCK_MONOTONIC_RAW` of the machine, in ns.
        begin_raw_ns: i64,
        /// What was sent, a port each in the order of the request.
        ports: Vec<SentPort>,
    },
    /// The last line after `ready`: everything was put back but what `left` names.
    Ended {
        /// What was not put back, for people.
        left: Vec<String>,
    },
    /// The last line of a request that is refused: no frame was sent.
    Refused {
        /// Why, for people.
        cause: String,
    },
}

/// What was sent on one port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SentPort {
    /// The name of its interface.
    pub port: String,
    /// The network of its file.
    pub network: Network,
    /// The SHA-256 of its file, 64 lower case hex digits.
    pub file_sha256: String,
    /// The frames of the file.
    pub frames: u64,
    /// The frames that the card has counted, on a network that has lost its link without those between the last
    /// look before it and the loss; absent when that cannot be told, for which `faults` then
    /// has [`Fault::Count`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<u64>,
    /// By how much the frame that was nearest to its launch time was with the card before it, in us, rounded
    /// down; below 0 when it was handed over after its time. Frames that were not handed over do not count;
    /// absent when none was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub least_ahead_us: Option<i64>,
    /// What was not right.
    pub faults: BTreeSet<Fault>,
    /// The number in the file, from 1, of the earliest frame known to have been refused, left out or handed
    /// over too late; absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<NonZeroU64>,
    /// The number in the file, from 1, of the first frame that was handed over after a lost link was back; `first`
    /// is that of the first one left out then. It is there only when the frames that were not handed over
    /// are those from `first` up to it, for one lost link, and every other one was handed over in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<NonZeroU64>,
}

/// One of the two networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Network {
    /// Network A.
    A,
    /// Network B.
    B,
}

/// Why a sending was not right on a network, in the order in which the causes are told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fault {
    /// The link was lost.
    Link,
    /// A frame was not with the card in time: it was not sent, or handed over too late, or the system
    /// refused it until its time.
    Late,
    /// The card has counted another number of frames than it was given, or its count cannot be told.
    Count,
    /// The clock of the port was not right.
    Clock,
    /// It was ended before its last frame; on both networks.
    Stopped,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Fault::Link => "link",
            Fault::Late => "late",
            Fault::Count => "count",
            Fault::Clock => "clock",
            Fault::Stopped => "stopped",
        })
    }
}

/// Reads `line`, a command without its line feed.
///
/// # Errors
/// What is wrong with it.
pub fn read_command(line: &[u8]) -> Result<Command, String> {
    read(line)
}

/// Reads `line`, an answer without its line feed.
///
/// # Errors
/// What is wrong with it.
pub fn read_answer(line: &[u8]) -> Result<Answer, String> {
    let answer = read(line)?;
    if let Answer::Sent { ports, .. } = &answer {
        for port in ports {
            let SentPort { file_sha256, .. } = port;
            let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
            if file_sha256.len() != 64 || !file_sha256.bytes().all(is_digit) {
                return Err(format!("{file_sha256:?} is no SHA-256"));
            }
            if port.sent.is_none() && !port.faults.contains(&Fault::Count) {
                return Err(format!("no count of {}, and no word of it", port.port));
            }
        }
    }
    Ok(answer)
}

/// Writes `value`, a command or an answer, as a line and flushes it.
///
/// # Errors
/// The write error.
pub fn write_line(output: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

/// Reads `line`, which has to say just what the value read from it would be written as: serde also takes
/// a list for an object, and the causes in any order.
pub(crate) fn read<T: Serialize + DeserializeOwned>(line: &[u8]) -> Result<T, String> {
    let wrong = |error: serde_json::Error| error.to_string();
    let value: T = serde_json::from_slice(line).map_err(wrong)?;
    let given: Value = serde_json::from_slice(line).map_err(wrong)?;
    if serde_json::to_value(&value).map_err(wrong)? != given {
        return Err("it is not in the form of this protocol".to_owned());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// The line that `value` is written as, without its line feed.
    fn line(value: &impl Serialize) -> String {
        let mut line = Vec::new();
        write_line(&mut line, value).unwrap();
        let line = String::from_utf8(line).unwrap();
        let line = line.strip_suffix('\n').unwrap();
        assert!(!line.contains('\n'), "{line}");
        line.to_owned()
    }

    fn sent(faults: &[Fault], first: Option<u64>) -> Answer {
        let port = |port: &str, network| SentPort {
            port: port.to_owned(),
            network,
            file_sha256: SHA.to_owned(),
            frames: 2240,
            sent: Some(1893),
            least_ahead_us: Some(398_912),
            faults: faults.iter().copied().collect(),
            first: first.and_then(NonZeroU64::new),
            again: None,
        };
        Answer::Sent {
            begin_raw_ns: 86_400_400_000_123,
            ports: vec![port("tx1", Network::A), port("tx2", Network::B)],
        }
    }

    #[test]
    fn the_commands_are_written_and_read() {
        let port = |port: &str, bytes| PortAsked {
            port: port.to_owned(),
            bytes,
        };
        let prepare = Command::Prepare(Prepare {
            speed_mbps: 100,
            ports: vec![port("tx1", 5), port("tx2", 7)],
        });
        let lines = [
            (
                prepare,
                r#"{"cmd":"prepare","speed_mbps":100,"ports":[{"port":"tx1","bytes":5},{"port":"tx2","bytes":7}]}"#,
            ),
            (Command::Begin {}, r#"{"cmd":"begin"}"#),
            (Command::End {}, r#"{"cmd":"end"}"#),
        ];
        for (command, text) in lines {
            assert_eq!(line(&command), text);
            assert_eq!(read_command(text.as_bytes()), Ok(command));
        }
    }

    #[test]
    fn the_answers_are_written_and_read() {
        let hello = Answer::Hello {
            proto: PROTO,
            version: "0.1.0".to_owned(),
        };
        let refused = Answer::Refused {
            cause: "port \"x\"\nis not there".to_owned(),
        };
        let ended = |left: &[&str]| Answer::Ended {
            left: left.iter().map(|&what| what.to_owned()).collect(),
        };
        let lines = [
            (hello, r#"{"ev":"hello","proto":2,"version":"0.1.0"}"#),
            (Answer::Ready {}, r#"{"ev":"ready"}"#),
            (Answer::Begun {}, r#"{"ev":"begun"}"#),
            (ended(&[]), r#"{"ev":"ended","left":[]}"#),
            (
                ended(&["speed of tx1"]),
                r#"{"ev":"ended","left":["speed of tx1"]}"#,
            ),
            (
                refused,
                r#"{"ev":"refused","cause":"port \"x\"\nis not there"}"#,
            ),
        ];
        for (answer, text) in lines {
            assert_eq!(line(&answer), text);
            assert_eq!(read_answer(text.as_bytes()), Ok(answer));
        }
        let all = [
            Fault::Stopped,
            Fault::Clock,
            Fault::Count,
            Fault::Late,
            Fault::Link,
        ];
        for (answer, end) in [
            (
                sent(&[], None),
                r#""sent":1893,"least_ahead_us":398912,"faults":[]}]}"#,
            ),
            (
                sent(&[Fault::Link], Some(1120)),
                r#""faults":["link"],"first":1120}]}"#,
            ),
            (
                sent(&all, Some(1)),
                r#""faults":["link","late","count","clock","stopped"],"first":1}]}"#,
            ),
        ] {
            let text = line(&answer);
            assert!(text.ends_with(end), "{text}");
            assert_eq!(read_answer(text.as_bytes()), Ok(answer));
        }
    }

    /// Programs of protocol 1 write and read it in this form.
    #[test]
    fn the_first_line_is_read_whatever_the_protocol() {
        for (proto, version) in [(1, "0.1.0"), (3, "9.0.0")] {
            let text = format!(r#"{{"ev":"hello","proto":{proto},"version":"{version}"}}"#);
            let version = version.to_owned();
            let hello = Answer::Hello { proto, version };
            assert_eq!(line(&hello), text);
            assert_eq!(read_answer(text.as_bytes()), Ok(hello));
        }
    }

    #[test]
    fn the_first_frame_after_a_cut_is_told_behind_the_first_left_out() {
        let mut answer = sent(&[Fault::Link], Some(1120));
        let Answer::Sent { ports, .. } = &mut answer else {
            unreachable!()
        };
        ports[1].again = NonZeroU64::new(1400);
        let text = line(&answer);
        assert!(
            text.ends_with(r#""faults":["link"],"first":1120,"again":1400}]}"#),
            "{text}"
        );
        assert_eq!(read_answer(text.as_bytes()), Ok(answer));
        for other in ["0", "null", "\"1400\""] {
            let changed = text.replace("1400", other);
            assert!(read_answer(changed.as_bytes()).is_err(), "{changed}");
        }
    }

    #[test]
    fn a_count_that_is_not_known_is_absent() {
        let mut answer = sent(&[Fault::Link, Fault::Count], None);
        let Answer::Sent { ports, .. } = &mut answer else {
            unreachable!()
        };
        ports[1].sent = None;
        let text = line(&answer);
        assert!(
            text.ends_with(r#""frames":2240,"least_ahead_us":398912,"faults":["link","count"]}]}"#),
            "{text}"
        );
        assert_eq!(read_answer(text.as_bytes()), Ok(answer));
        for (old, new) in [
            (r#"["link","count"]}]}"#, r#"["link"]}]}"#),
            (r#"["link","count"]}]}"#, "[]}]}"),
            (r#""faults""#, r#""sent":null,"faults""#),
            (r#""faults""#, r#""sent":"unknown","faults""#),
        ] {
            let (before, after) = text.rsplit_once(old).unwrap();
            let changed = format!("{before}{new}{after}");
            assert!(read_answer(changed.as_bytes()).is_err(), "{changed}");
        }
    }

    /// One that was handed over after its time, and none at all.
    #[test]
    fn a_least_time_ahead_can_be_below_0_or_absent() {
        for (least_ahead_us, part) in [
            (Some(-1), r#""sent":1893,"least_ahead_us":-1,"faults""#),
            (None, r#""sent":1893,"faults""#),
        ] {
            let mut answer = sent(&[], None);
            let Answer::Sent { ports, .. } = &mut answer else {
                unreachable!()
            };
            ports[1].least_ahead_us = least_ahead_us;
            let text = line(&answer);
            assert!(text.contains(part), "{text}");
            assert_eq!(read_answer(text.as_bytes()), Ok(answer));
        }
        let good = line(&sent(&[], None));
        for other in ["398912.5", "\"none\"", "null"] {
            let changed = good.replacen("398912", other, 1);
            assert!(read_answer(changed.as_bytes()).is_err(), "{changed}");
        }
    }

    /// The words of a fault are the same in the answer and in what people read.
    #[test]
    fn a_fault_has_one_word() {
        for fault in [
            Fault::Link,
            Fault::Late,
            Fault::Count,
            Fault::Clock,
            Fault::Stopped,
        ] {
            assert_eq!(line(&fault), format!("\"{fault}\""));
        }
    }

    #[test]
    fn a_command_of_another_form_is_an_error() {
        for text in [
            "",
            "begin",
            "{}",
            r#"["begin"]"#,
            r#"{"cmd":"Begin"}"#,
            r#"{"cmd":"begin","at":1}"#,
            r#"{"cmd":"begin","cmd":"begin"}"#,
            r#"{"cmd":"begin"} {"cmd":"end"}"#,
            r#"{"cmd":"prepare"}"#,
            r#"{"cmd":"prepare","speed_mbps":100}"#,
            r#"{"cmd":"prepare","speed_mbps":"100","ports":[]}"#,
            r#"{"cmd":"prepare","speed_mbps":-1,"ports":[]}"#,
            r#"{"cmd":"prepare","speed_mbps":100,"ports":[],"more":1}"#,
            r#"{"cmd":"prepare","speed_mbps":100,"ports":[{"port":"tx1"}]}"#,
            r#"{"cmd":"prepare","speed_mbps":100,"ports":[{"port":"tx1","bytes":1.5}]}"#,
            r#"{"cmd":"prepare","speed_mbps":100,"ports":[{"port":"tx1","bytes":1,"more":1}]}"#,
            r#"{"cmd":"prepare","speed_mbps":100,"ports":[["tx1",1]]}"#,
        ] {
            assert!(read_command(text.as_bytes()).is_err(), "{text}");
        }
        assert!(read_command(b"{\"cmd\":\"begin\xff\"}").is_err());
    }

    #[test]
    fn an_answer_of_another_form_is_an_error() {
        let good = line(&sent(&[Fault::Link, Fault::Late], Some(3)));
        let changed = |old: &str, new: &str| {
            assert!(good.contains(old), "{old}");
            good.replacen(old, new, 1)
        };
        for text in [
            r#"{"ev":"ready","more":1}"#.to_owned(),
            r#"{"ev":"ended"}"#.to_owned(),
            r#"{"ev":"refused"}"#.to_owned(),
            changed(r#"["link","late"]"#, r#"["late","link"]"#),
            changed(r#"["link","late"]"#, r#"["link","link"]"#),
            changed(r#"["link","late"]"#, r#"["slow"]"#),
            changed(r#""first":3"#, r#""first":0"#),
            changed(r#""first":3"#, r#""first":null"#),
            changed(r#""network":"A""#, r#""network":"C""#),
            changed(SHA, &SHA.to_uppercase()),
            changed(SHA, &SHA[1..]),
            changed(r#""sent":1893,"#, ""),
        ] {
            assert!(read_answer(text.as_bytes()).is_err(), "{text}");
        }
    }
}
