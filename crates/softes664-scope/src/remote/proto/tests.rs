// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::io::Cursor;
use std::num::NonZeroU32;

use super::*;

#[test]
fn utc_stamps() {
    assert_eq!(utc_stamp(0), "19700101T000000Z");
    // 2026-12-11 10:15:00 UTC
    assert_eq!(utc_stamp(1_796_984_100), "20261211T101500Z");
    // 2024-02-29 23:59:59 UTC (leap day)
    assert_eq!(utc_stamp(1_709_251_199), "20240229T235959Z");
    assert_eq!(utc_stamp(-1), "19691231T235959Z");
}

fn start() -> Start {
    Start {
        ports: vec!["cap0".into(), "cap1".into()],
        speed_mbps: 100,
        reservation: None,
        max_mb: None,
    }
}

fn all_commands() -> Vec<Command> {
    vec![
        Command::Hello,
        Command::List,
        Command::Start(start()),
        Command::Start(Start {
            ports: vec!["cap0".into()],
            speed_mbps: 10,
            reservation: Some("5f3a91c2-1".into()),
            max_mb: NonZeroU32::new(500),
        }),
        Command::Stop {
            capture: "20261211T101500Z-es-1".into(),
            reservation: None,
        },
        Command::Stop {
            capture: "20261211T101500Z-es-1".into(),
            reservation: Some("5f3a91c2-1".into()),
        },
        Command::Status,
        Command::Fetch {
            file: "20261211T101500Z-es-1-A.pcapng".into(),
        },
        Command::Files,
        Command::Delete {
            file: "20261211T101500Z-es-1-2-A.pcapng".into(),
        },
        Command::Reserve(reserve()),
        Command::Resume {
            id: "5f3a91c2-1".into(),
        },
        Command::Release {
            id: "5f3a91c2-1".into(),
        },
    ]
}

fn reserve() -> Reserve {
    Reserve {
        end_systems: vec!["sabre".into(), "p2020".into()],
        who: "softes664".into(),
        why: "board test \"es-tx\"".into(),
        resumable: true,
    }
}

fn reservation() -> Reservation {
    Reservation {
        id: "5f3a91c2-1".into(),
        end_systems: vec!["sabre".into()],
        who: "softes664".into(),
        why: "board test es-tx".into(),
        held_ms: 61_000,
        lost: false,
    }
}

fn running() -> Running {
    Running {
        capture: "x".into(),
        end_system: "es-2".into(),
        ports: vec!["pa".into(), "pb".into()],
        elapsed_ms: 1200,
        frames: [("pa".to_string(), Some(10)), ("pb".to_string(), None)].into(),
        size: 5000,
        max_mb: 2000,
        errors: vec!["port pb: the recorder stopped".into()],
    }
}

fn finished(end_system: &str) -> Finished {
    Finished {
        capture: "w".into(),
        end_system: end_system.into(),
        ..Finished::default()
    }
}

fn port(link: bool) -> PortInfo {
    PortInfo {
        name: "cap0".into(),
        end_system: "es-1".into(),
        network: Network::A,
        link,
    }
}

fn all_events() -> Vec<Event> {
    vec![
        Event::Hello {
            version: "0.1.0".into(),
            proto: PROTO,
        },
        Event::Ports {
            ports: vec![port(true)],
        },
        Event::Started {
            capture: "20261211T101500Z-es-1".into(),
        },
        Event::Stopped(Box::new(finished("es-1"))),
        Event::Status {
            captures: Vec::new(),
            last: Vec::new(),
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        Event::Status {
            captures: vec![running()],
            last: vec![finished("es-2")],
            reservations: vec![reservation()],
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        Event::Reserved {
            id: "5f3a91c2-1".into(),
        },
        Event::Released {
            id: "5f3a91c2-1".into(),
        },
        Event::Data { size: 5 },
        Event::Done {
            sha256: "ab".repeat(32),
        },
        Event::Files {
            files: vec![FileInfo {
                name: "x-A.pcapng".into(),
                size: 1,
            }],
        },
        Event::Deleted {
            file: "x-A.pcapng".into(),
        },
        Event::error("start", "port p9 unknown"),
        refused_start(false),
        refused_start(true),
    ]
}

#[test]
fn commands_round_trip_as_one_line() {
    for cmd in all_commands() {
        let mut buf = Vec::new();
        write_command(&mut buf, &cmd).unwrap();
        let line = String::from_utf8(buf).unwrap();
        assert!(line.ends_with('\n'), "{line}");
        assert_eq!(line.matches('\n').count(), 1, "{line}");
        assert_eq!(parse_command(line.trim_end()).unwrap(), cmd, "{line}");
    }
}

#[test]
fn events_round_trip_as_one_line() {
    let mut buf = Vec::new();
    for ev in all_events() {
        write_event(&mut buf, &ev).unwrap();
    }
    let mut r = Cursor::new(buf);
    for ev in all_events() {
        assert_eq!(read_event(&mut r).unwrap(), Some(ev));
    }
    assert_eq!(read_event(&mut r).unwrap(), None);
}

#[test]
fn wire_form_matches_the_document() {
    assert_eq!(parse_command(r#"{"cmd":"hello"}"#).unwrap(), Command::Hello);
    let start = Command::Start(Start {
        ports: vec!["cap0".into()],
        speed_mbps: 10,
        reservation: None,
        max_mb: None,
    });
    let line = r#"{"cmd":"start","ports":["cap0"],"speed_mbps":10}"#;
    assert_eq!(parse_command(line).unwrap(), start);
    let mut buf = Vec::new();
    write_command(&mut buf, &start).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);

    let mut buf = Vec::new();
    write_event(&mut buf, &Event::Data { size: 3 }).unwrap();
    write_event(
        &mut buf,
        &Event::Done {
            sha256: "ab".into(),
        },
    )
    .unwrap();
    assert_eq!(
        buf,
        b"{\"ev\":\"data\",\"size\":3}\n{\"ev\":\"done\",\"sha256\":\"ab\"}\n"
    );
    assert_eq!(
        parse_event(r#"{"ev":"error","cmd":"stop","msg":"no capture"}"#).unwrap(),
        Event::error("stop", "no capture")
    );
}

#[test]
fn the_protocol_is_version_6() {
    assert_eq!(PROTO, 6);
}

/// An older client that asks for more than the agent does is told so by the name of the key.
#[test]
fn what_an_older_client_asks_for_in_a_start_is_refused() {
    for (key, value) in [
        ("filter", r#""arp""#),
        ("board", r#""x""#),
        ("lb_ns", r#"{"A":5}"#),
        ("stamps", r#""adapter""#),
        ("stamps", "null"),
        ("table", r#"{"path":"/t"}"#),
        ("table_b64", r#""AA==""#),
        ("table_b64", "null"),
        ("note", r#""x""#),
        ("periods", "40"),
        ("pcap", "true"),
        ("recording", "true"),
    ] {
        let line = format!(r#"{{"cmd":"start","ports":["p"],"speed_mbps":10,"{key}":{value}}}"#);
        let Err(Event::Error { cmd, msg, .. }) = parse_command(&line) else {
            panic!("{key} is taken")
        };
        assert_eq!(cmd, "start");
        let refused = format!("bad `start`: unknown field `{key}`");
        assert!(msg.starts_with(&refused), "{msg}");
    }
}

/// The maximum size of a capture is a whole number of MB, at least 1.
#[test]
fn the_maximum_size_of_a_start_on_the_wire() {
    let line =
        |mb: &str| format!(r#"{{"cmd":"start","ports":["cap0"],"speed_mbps":100,"max_mb":{mb}}}"#);
    let start = Command::Start(Start {
        ports: vec!["cap0".into()],
        max_mb: NonZeroU32::new(500),
        ..start()
    });
    let mut buf = Vec::new();
    write_command(&mut buf, &start).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line("500"));
    assert_eq!(parse_command(&line("500")).unwrap(), start);
    for bad in ["0", "-1", "1.5", r#""500""#] {
        let refused = parse_command(&line(bad)).unwrap_err();
        assert!(
            matches!(&refused, Event::Error { cmd, .. } if cmd == "start"),
            "{bad}: {refused:?}"
        );
    }
}

#[test]
fn status_on_the_wire() {
    assert_eq!(
        parse_command(r#"{"cmd":"status"}"#).unwrap(),
        Command::Status
    );
    let one = Running {
        capture: "v".into(),
        end_system: "es-1".into(),
        ports: vec!["cap0".into()],
        elapsed_ms: 5,
        frames: [("cap0".to_string(), Some(1))].into(),
        size: 99,
        max_mb: 500,
        errors: Vec::new(),
    };
    for (ev, line) in [
        (
            Event::Status {
                captures: Vec::new(),
                last: Vec::new(),
                reservations: Vec::new(),
                max_capture_mb: 2000,
                owed: Vec::new(),
            },
            r#"{"ev":"status","captures":[],"last":[],"reservations":[],"max_capture_mb":2000}"#,
        ),
        (
            Event::Status {
                captures: vec![running()],
                last: vec![finished("es-2")],
                reservations: Vec::new(),
                max_capture_mb: 2000,
                owed: Vec::new(),
            },
            concat!(
                r#"{"ev":"status","captures":[{"capture":"x","end_system":"es-2","#,
                r#""ports":["pa","pb"],"elapsed_ms":1200,"frames":{"pa":10,"pb":null},"#,
                r#""size":5000,"max_mb":2000,"errors":["port pb: the recorder stopped"]}],"#,
                r#""last":[{"capture":"w","end_system":"es-2","#,
                r#""frames":{},"drops":{},"recordings":[]}],"#,
                r#""reservations":[],"max_capture_mb":2000}"#
            ),
        ),
        (
            Event::Status {
                captures: vec![one, running()],
                last: vec![finished("es-1"), finished("es-2")],
                reservations: vec![reservation()],
                max_capture_mb: 500,
                owed: vec![Owed {
                    end_system: "es-2".into(),
                    why: "its cards".into(),
                }],
            },
            concat!(
                r#"{"ev":"status","captures":[{"capture":"v","end_system":"es-1","#,
                r#""ports":["cap0"],"elapsed_ms":5,"frames":{"cap0":1},"size":99,"max_mb":500,"errors":[]},"#,
                r#"{"capture":"x","end_system":"es-2","#,
                r#""ports":["pa","pb"],"elapsed_ms":1200,"frames":{"pa":10,"pb":null},"#,
                r#""size":5000,"max_mb":2000,"errors":["port pb: the recorder stopped"]}],"#,
                r#""last":[{"capture":"w","end_system":"es-1","frames":{},"drops":{},"recordings":[]},"#,
                r#"{"capture":"w","end_system":"es-2","#,
                r#""frames":{},"drops":{},"recordings":[]}],"#,
                r#""reservations":[{"id":"5f3a91c2-1","end_systems":["sabre"],"#,
                r#""who":"softes664","why":"board test es-tx","held_ms":61000}],"max_capture_mb":500,"#,
                r#""owed":[{"end_system":"es-2","why":"its cards"}]}"#
            ),
        ),
    ] {
        let mut buf = Vec::new();
        write_event(&mut buf, &ev).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
        assert_eq!(parse_event(line).unwrap(), ev, "{line}");
    }
}

/// The refusal of a `start` because of the port `cap0`.
fn refused_start(gone: bool) -> Event {
    let port = "cap0".into();
    Event::Error {
        cmd: "start".into(),
        msg: "no".into(),
        refused: Some(RefusedPort { port, gone }),
        cards: None,
    }
}

/// `port` and `gone` stand in the error itself, and an error without them names no port.
#[test]
fn a_refused_port_on_the_wire() {
    for (ev, line) in [
        (
            Event::error("start", "no"),
            r#"{"ev":"error","cmd":"start","msg":"no"}"#,
        ),
        (
            refused_start(false),
            r#"{"ev":"error","cmd":"start","msg":"no","port":"cap0"}"#,
        ),
        (
            refused_start(true),
            r#"{"ev":"error","cmd":"start","msg":"no","port":"cap0","gone":true}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&ev).unwrap(), line);
        assert_eq!(parse_event(line).unwrap(), ev, "{line}");
    }
}

#[test]
fn ports_on_the_wire() {
    let ev = Event::Ports {
        ports: vec![port(true), port(false)],
    };
    let line = concat!(
        r#"{"ev":"ports","ports":[{"name":"cap0","end_system":"es-1","network":"A","link":true},"#,
        r#"{"name":"cap0","end_system":"es-1","network":"A","link":false}]}"#
    );
    let mut buf = Vec::new();
    write_event(&mut buf, &ev).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    assert_eq!(parse_event(line).unwrap(), ev);
}

#[test]
fn stop_names_its_capture() {
    let stop = Command::Stop {
        capture: "x".into(),
        reservation: None,
    };
    let line = r#"{"cmd":"stop","capture":"x"}"#;
    assert_eq!(parse_command(line), Ok(stop.clone()));
    let mut buf = Vec::new();
    write_command(&mut buf, &stop).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    match parse_command(r#"{"cmd":"stop"}"#) {
        Err(Event::Error { cmd, msg, .. }) => {
            assert!(cmd == "stop" && msg.contains("`capture`"), "{cmd}: {msg}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn start_needs_one_speed() {
    for (rest, key) in [
        ("", "`speed_mbps`"),
        (r#","speed_mbps":[100]"#, "bad `start`"),
        (r#","speed_mbps":-1"#, "bad `start`"),
    ] {
        match parse_command(&format!(r#"{{"cmd":"start","ports":["p"]{rest}}}"#)) {
            Err(Event::Error { cmd, msg, .. }) => {
                assert_eq!(cmd, "start");
                assert!(
                    msg.contains("bad `start`") && msg.contains(key),
                    "{rest}: {msg}"
                );
            }
            other => panic!("{rest}: {other:?}"),
        }
    }
}

#[test]
fn data_framing_takes_exactly_size_bytes() {
    let payload = b"\x00\n{\"ev\":\"done\"}\n\xff";
    let mut buf = Vec::new();
    write_data(&mut buf, payload.len() as u64, &mut &payload[..]).unwrap();
    write_event(&mut buf, &Event::error("files", "next")).unwrap();

    let mut r = Cursor::new(buf);
    let ev = read_event(&mut r).unwrap().unwrap();
    assert_eq!(
        ev,
        Event::Data {
            size: payload.len() as u64,
        }
    );
    let mut got = Vec::new();
    read_payload(&mut r, payload.len() as u64, &mut got).unwrap();
    assert_eq!(got, payload);
    assert_eq!(
        read_event(&mut r).unwrap(),
        Some(Event::Done {
            sha256: hex(&Sha256::digest(payload))
        })
    );
    assert_eq!(
        read_event(&mut r).unwrap(),
        Some(Event::error("files", "next"))
    );
}

#[test]
fn data_framing_of_an_empty_file() {
    let mut buf = Vec::new();
    write_data(&mut buf, 0, &mut io::empty()).unwrap();
    let mut r = Cursor::new(buf);
    assert_eq!(read_event(&mut r).unwrap(), Some(Event::Data { size: 0 }));
    let mut got = Vec::new();
    read_payload(&mut r, 0, &mut got).unwrap();
    assert!(got.is_empty(), "{got:?}");
    assert_eq!(
        read_event(&mut r).unwrap(),
        Some(Event::Done {
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into()
        })
    );
}

#[test]
fn hex_pads_each_byte_to_two_lower_case_digits() {
    assert_eq!(hex(&[]), "");
    assert_eq!(hex(&[0x00, 0x0f, 0xab, 0xff]), "000fabff");
}

#[test]
fn command_names_are_the_wire_names() {
    let names: Vec<&str> = all_commands().iter().map(Command::name).collect();
    for name in COMMANDS {
        assert!(names.contains(&name), "{name}");
    }
    for cmd in all_commands() {
        assert!(COMMANDS.contains(&cmd.name()), "{cmd:?}");
        let mut buf = Vec::new();
        write_command(&mut buf, &cmd).unwrap();
        let line = String::from_utf8(buf).unwrap();
        assert!(
            line.starts_with(&format!(r#"{{"cmd":"{}""#, cmd.name())),
            "{line}"
        );
    }
}

// Error cases.

#[test]
fn unknown_command_gives_an_error_event() {
    assert_eq!(
        parse_command(r#"{"cmd":"reboot"}"#),
        Err(Event::Error {
            cmd: "reboot".into(),
            msg: "unknown command `reboot`".into(),
            refused: None,
            cards: None,
        })
    );
}

#[test]
fn malformed_command_lines_give_error_events() {
    for line in [
        "",
        "not json",
        "[1,2]",
        r#"{"ports":[]}"#,
        r#"{"cmd":5}"#,
        r#"{"cmd":"fetch"}"#,
        r#"{"cmd":"start","ports":"cap0"}"#,
        r#"{"cmd":"hello","extra":1}"#,
        r#"{"cmd":"status","extra":1}"#,
        r#"{"cmd":"stop","extra":1}"#,
        r#"{"cmd":"start","ports":[],"table":{"file":"x"}}"#,
    ] {
        match parse_command(line) {
            Err(Event::Error { msg, .. }) => assert!(!msg.is_empty(), "{line}"),
            other => panic!("{line}: {other:?}"),
        }
    }
    // The error names the command when the line has one.
    match parse_command(r#"{"cmd":"fetch"}"#) {
        Err(Event::Error { cmd, .. }) => assert_eq!(cmd, "fetch"),
        other => panic!("{other:?}"),
    }
    match parse_command("not json") {
        Err(Event::Error { cmd, .. }) => assert_eq!(cmd, ""),
        other => panic!("{other:?}"),
    }
}

#[test]
fn malformed_event_lines_are_errors() {
    for line in [
        "",
        "login banner",
        r#"{"ev":"nope"}"#,
        r#"{"ev":"data","size":-1}"#,
        r#"{"ev":"done"}"#,
    ] {
        assert!(parse_event(line).is_err(), "{line}");
    }
    let mut r = Cursor::new(b"Welcome to Linux Mint\n".to_vec());
    assert_eq!(
        read_event(&mut r).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn truncated_payload_is_an_error() {
    let mut r = Cursor::new(b"abc".to_vec());
    let mut got = Vec::new();
    let err = read_payload(&mut r, 5, &mut got).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn short_source_is_a_write_error() {
    let mut buf = Vec::new();
    let err = write_data(&mut buf, 5, &mut &b"abc"[..]).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    assert!(!String::from_utf8_lossy(&buf).contains("\"done\""));
}

#[test]
fn event_line_cut_by_eof_is_an_error() {
    let mut r = Cursor::new(b"{\"ev\":\"do".to_vec());
    assert_eq!(
        read_event(&mut r).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
}
