// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::io::Cursor;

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
        filter: "ether src 02:00:00:00:00:01".into(),
        table_b64: Some("AAEC".into()),
        speed_mbps: 100,
        note: Some("first \"run\"\nline two".into()),
        periods: Some(40),
        reservation: None,
        pcap: false,
    }
}

fn all_commands() -> Vec<Command> {
    vec![
        Command::Hello,
        Command::List,
        Command::Tables,
        Command::Table {
            path: "/srv/scope/t/x.bin".into(),
        },
        Command::Start(start()),
        Command::Start(Start {
            ports: vec!["cap0".into()],
            filter: String::new(),
            table_b64: None,
            speed_mbps: 10,
            note: None,
            periods: None,
            reservation: Some("5f3a91c2-1".into()),
            pcap: true,
        }),
        Command::Stop {
            file: "20261211T101500Z-es-1.scope.pcapng".into(),
            reservation: None,
        },
        Command::Stop {
            file: "20261211T101500Z-es-1.scope.pcapng".into(),
            reservation: Some("5f3a91c2-1".into()),
        },
        Command::Status,
        Command::Fetch {
            file: "20261211T101500Z-es-1.scope.pcapng".into(),
        },
        Command::Files,
        Command::Delete {
            file: "20261211T101500Z-es-1-2.scope.pcapng".into(),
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
        file: "x.scope.pcapng".into(),
        end_system: "es-2".into(),
        ports: vec!["pa".into(), "pb".into()],
        elapsed_ms: 1200,
        frames: [("pa".to_string(), 10), ("pb".to_string(), 9)].into(),
        bytes: 5000,
        errors: vec!["port pb: tcpdump ended".into()],
    }
}

fn done() -> Outcome {
    Outcome::Done(Totals {
        frames: [("pa".to_string(), 10), ("pb".to_string(), 9)].into(),
        drops: [("pa".to_string(), Some(0)), ("pb".to_string(), None)].into(),
        size: 5000,
        ..Totals::default()
    })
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
    let frames: BTreeMap<String, u64> = [("cap0".to_string(), 7), ("cap1".to_string(), 0)].into();
    vec![
        Event::Hello {
            version: "0.1.0".into(),
            proto: PROTO,
        },
        Event::Ports {
            ports: vec![port(true)],
        },
        Event::Tables {
            tables: vec![TableInfo {
                path: "/t/a.bin".into(),
                size: 147_000,
                mtime: 1_765_448_100,
            }],
        },
        Event::Started {
            file: "20261211T101500Z-es-1.scope.pcapng".into(),
        },
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals: Totals {
                frames,
                drops: [("cap0".to_string(), Some(3)), ("cap1".to_string(), None)].into(),
                size: 99,
                ..Totals::default()
            },
        }),
        Event::Stopped(Stopped {
            file: "x.scope.pcapng".into(),
            totals: Totals {
                frames: [("cap0".to_string(), 7)].into(),
                drops: [("cap0".to_string(), None)].into(),
                size: 99,
                pcap: vec![FileInfo {
                    name: "x-A.pcap".into(),
                    size: 136,
                }],
                failed: [(
                    "cap0".to_string(),
                    "tcpdump ended with exit status: 1".into(),
                )]
                .into(),
            },
        }),
        Event::Status {
            captures: Vec::new(),
            last: Vec::new(),
            reservations: Vec::new(),
        },
        Event::Status {
            captures: vec![running()],
            last: vec![Finished {
                file: "w.scope.pcapng".into(),
                end_system: "es-2".into(),
                outcome: done(),
            }],
            reservations: vec![reservation()],
        },
        Event::Status {
            captures: Vec::new(),
            last: vec![Finished {
                file: "w.scope.pcapng".into(),
                end_system: "es-2".into(),
                outcome: Outcome::Failed {
                    error: "finishing w.scope.pcapng: disk".into(),
                    kept: true,
                },
            }],
            reservations: Vec::new(),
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
                name: "x.scope.pcapng".into(),
                size: 1,
            }],
        },
        Event::Deleted {
            file: "x.scope.pcapng".into(),
        },
        Event::error("start", "port p9 unknown"),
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
    let cmd =
        parse_command(r#"{"cmd":"start","ports":["cap0"],"table_b64":"AA==","speed_mbps":10}"#)
            .unwrap();
    let Command::Start(s) = cmd else {
        panic!("{cmd:?}")
    };
    assert_eq!(s.filter, "");
    assert_eq!((s.table_b64.as_deref(), s.speed_mbps), (Some("AA=="), 10));
    let mut buf = Vec::new();
    write_command(&mut buf, &Command::Start(s)).unwrap();
    assert!(
        String::from_utf8(buf)
            .unwrap()
            .contains(r#""table_b64":"AA==","speed_mbps":10"#)
    );
    let table = Command::Table {
        path: "/t/x.bin".into(),
    };
    assert_eq!(
        parse_command(r#"{"cmd":"table","path":"/t/x.bin"}"#).unwrap(),
        table
    );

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
    let mut buf = Vec::new();
    write_event(
        &mut buf,
        &Event::Stopped(Stopped {
            file: "f".into(),
            totals: Totals {
                frames: [("a".to_string(), 1)].into(),
                drops: [("a".to_string(), None)].into(),
                size: 2,
                ..Totals::default()
            },
        }),
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(buf).unwrap(),
        "{\"ev\":\"stopped\",\"file\":\"f\",\"frames\":{\"a\":1},\"drops\":{\"a\":null},\"size\":2}\n"
    );
    assert_eq!(
        parse_event(r#"{"ev":"error","cmd":"stop","msg":"no capture"}"#).unwrap(),
        Event::error("stop", "no capture")
    );
}

#[test]
fn the_protocol_is_version_3() {
    assert_eq!(PROTO, 3);
}

#[test]
fn status_on_the_wire() {
    assert_eq!(
        parse_command(r#"{"cmd":"status"}"#).unwrap(),
        Command::Status
    );
    let finished = |end_system: &str, outcome| Finished {
        file: "w.scope.pcapng".into(),
        end_system: end_system.into(),
        outcome,
    };
    let failed = Outcome::Failed {
        error: "disk".into(),
        kept: false,
    };
    let one = Running {
        file: "v.scope.pcapng".into(),
        end_system: "es-1".into(),
        ports: vec!["cap0".into()],
        elapsed_ms: 5,
        frames: [("cap0".to_string(), 1)].into(),
        bytes: 99,
        errors: Vec::new(),
    };
    for (ev, line) in [
        (
            Event::Status {
                captures: Vec::new(),
                last: Vec::new(),
                reservations: Vec::new(),
            },
            r#"{"ev":"status","captures":[],"last":[],"reservations":[]}"#,
        ),
        (
            Event::Status {
                captures: vec![running()],
                last: vec![finished("es-2", done())],
                reservations: Vec::new(),
            },
            concat!(
                r#"{"ev":"status","captures":[{"file":"x.scope.pcapng","end_system":"es-2","#,
                r#""ports":["pa","pb"],"elapsed_ms":1200,"frames":{"pa":10,"pb":9},"#,
                r#""bytes":5000,"errors":["port pb: tcpdump ended"]}],"#,
                r#""last":[{"file":"w.scope.pcapng","end_system":"es-2","#,
                r#""frames":{"pa":10,"pb":9},"drops":{"pa":0,"pb":null},"size":5000}],"#,
                r#""reservations":[]}"#
            ),
        ),
        (
            Event::Status {
                captures: vec![one, running()],
                last: vec![finished("es-1", failed), finished("es-2", done())],
                reservations: vec![reservation()],
            },
            concat!(
                r#"{"ev":"status","captures":[{"file":"v.scope.pcapng","end_system":"es-1","#,
                r#""ports":["cap0"],"elapsed_ms":5,"frames":{"cap0":1},"bytes":99,"errors":[]},"#,
                r#"{"file":"x.scope.pcapng","end_system":"es-2","#,
                r#""ports":["pa","pb"],"elapsed_ms":1200,"frames":{"pa":10,"pb":9},"#,
                r#""bytes":5000,"errors":["port pb: tcpdump ended"]}],"#,
                r#""last":[{"file":"w.scope.pcapng","end_system":"es-1","error":"disk"},"#,
                r#"{"file":"w.scope.pcapng","end_system":"es-2","#,
                r#""frames":{"pa":10,"pb":9},"drops":{"pa":0,"pb":null},"size":5000}],"#,
                r#""reservations":[{"id":"5f3a91c2-1","end_systems":["sabre"],"#,
                r#""who":"softes664","why":"board test es-tx","held_ms":61000}]}"#
            ),
        ),
    ] {
        let mut buf = Vec::new();
        write_event(&mut buf, &ev).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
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
fn start_takes_no_board_and_no_lb() {
    for (key, value) in [("board", r#""x""#), ("lb_ns", r#"{"A":5}"#)] {
        let line = format!(
            r#"{{"cmd":"start","ports":["p"],"table_b64":"","speed_mbps":10,"{key}":{value}}}"#
        );
        let Err(Event::Error { cmd, msg }) = parse_command(&line) else {
            panic!("{key} not refused")
        };
        assert!(
            cmd == "start" && msg.contains(&format!("`{key}`")),
            "{cmd}: {msg}"
        );
    }
}

#[test]
fn stop_names_its_capture() {
    let stop = Command::Stop {
        file: "x.scope.pcapng".into(),
        reservation: None,
    };
    let line = r#"{"cmd":"stop","file":"x.scope.pcapng"}"#;
    assert_eq!(parse_command(line), Ok(stop.clone()));
    let mut buf = Vec::new();
    write_command(&mut buf, &stop).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    match parse_command(r#"{"cmd":"stop"}"#) {
        Err(Event::Error { cmd, msg }) => {
            assert!(cmd == "stop" && msg.contains("`file`"), "{cmd}: {msg}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn start_needs_one_speed_and_takes_the_bytes_of_a_table() {
    #[expect(
        clippy::result_large_err,
        reason = "the error is the `error` event the test looks at"
    )]
    let start = |rest: &str| parse_command(&format!(r#"{{"cmd":"start","ports":["p"],{rest}}}"#));
    assert!(start(r#""table_b64":"AA==","speed_mbps":100"#).is_ok());
    let line = r#"{"cmd":"start","ports":["p"],"speed_mbps":100}"#;
    let Ok(Command::Start(s)) = parse_command(line) else {
        panic!("{line}")
    };
    assert_eq!((s.table_b64.as_deref(), s.speed_mbps), (None, 100));
    let mut buf = Vec::new();
    write_command(&mut buf, &Command::Start(s)).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    for (bad, key) in [
        (r#""table":{"path":"/t"},"speed_mbps":100"#, "`table`"),
        (r#""table_b64":5,"speed_mbps":100"#, "bad `start`"),
        (r#""table_b64":"AA==""#, "`speed_mbps`"),
        (r#""table_b64":"AA==","speed_mbps":[100]"#, "bad `start`"),
        (r#""table_b64":"AA==","speed_mbps":-1"#, "bad `start`"),
    ] {
        match start(bad) {
            Err(Event::Error { cmd, msg }) => {
                assert_eq!(cmd, "start");
                assert!(
                    msg.contains("bad `start`") && msg.contains(key),
                    "{bad}: {msg}"
                );
            }
            other => panic!("{bad}: {other:?}"),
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
            msg: "unknown command `reboot`".into()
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
        r#"{"cmd":"table"}"#,
        r#"{"cmd":"start","ports":"cap0","table":{}}"#,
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

#[test]
fn end_system_names() {
    for ok in ["board", "es-1", "_x", "-x", "a.b", "A9_.-", &"b".repeat(40)] {
        assert!(valid_end_system(ok), "{ok}");
    }
    for bad in ["", ".x", "../x", "a/b", "a b", "é", "a\0", &"b".repeat(41)] {
        assert!(!valid_end_system(bad), "{bad:?}");
    }
}

#[test]
fn file_names() {
    for ok in [
        "20261211T101500Z-es-1.scope.pcapng",
        "20261211T101500Z-es-1-2.scope.pcapng",
        "x.scope.pcapng",
    ] {
        assert!(valid_file_name(ok), "{ok}");
    }
    let long = format!("{}{CAPTURE_SUFFIX}", "a".repeat(256 - CAPTURE_SUFFIX.len()));
    for bad in [
        "",
        "..",
        ".",
        ".scope.pcapng",
        "../x.scope.pcapng",
        "/etc/passwd",
        "a/b.scope.pcapng",
        "x.pcapng",
        "x.scope.pcapng.tmp",
        "x.pcap",
        "a b.scope.pcapng",
        "a\\b.scope.pcapng",
        "a\0.scope.pcapng",
        long.as_str(),
    ] {
        assert!(!valid_file_name(bad), "{bad:?}");
    }
}

#[test]
fn pcap_names() {
    assert_eq!(pcap_suffix(Network::B), "-B.pcap");
    for (file, net, name) in [
        (
            "20261211T101500Z-es-1.scope.pcapng",
            Network::A,
            "20261211T101500Z-es-1-A.pcap",
        ),
        (
            "20261211T101500Z-es-1-2.scope.pcapng",
            Network::B,
            "20261211T101500Z-es-1-2-B.pcap",
        ),
    ] {
        assert_eq!(pcap_name(file, net), name);
        assert!(valid_pcap_name(name) && valid_stored_name(name), "{name}");
        assert!(!valid_file_name(name), "{name}");
    }
    assert!(valid_stored_name("x.scope.pcapng"));
    let long = format!("{}-A.pcap", "a".repeat(256 - "-A.pcap".len()));
    for bad in [
        "",
        "-A.pcap",
        ".x-A.pcap",
        "../x-A.pcap",
        "a/x-A.pcap",
        "x.pcap",
        "x-C.pcap",
        "x-a.pcap",
        "x-A.pcap.failed",
        "x-A.pcapng",
        "a b-A.pcap",
        long.as_str(),
    ] {
        assert!(!valid_stored_name(bad), "{bad:?}");
    }
}

/// `pcap` of a `start`, and `pcap` and `failed` of its result, are there only when they say
/// something.
#[test]
fn pcap_and_failed_ports_on_the_wire() {
    let line = r#"{"cmd":"start","ports":["p"],"speed_mbps":10,"pcap":true}"#;
    let Command::Start(s) = parse_command(line).unwrap() else {
        panic!("not a start")
    };
    assert!(s.pcap);
    let mut buf = Vec::new();
    write_command(&mut buf, &Command::Start(Start { pcap: false, ..s })).unwrap();
    assert!(!String::from_utf8(buf).unwrap().contains("pcap"));
    let line = "{\"ev\":\"stopped\",\"file\":\"f.scope.pcapng\",\"frames\":{\"a\":1},\
        \"drops\":{\"a\":0},\"size\":2,\"pcap\":[{\"name\":\"f-A.pcap\",\"size\":40}],\
        \"failed\":{\"a\":\"why\"}}";
    let Event::Stopped(st) = parse_event(line).unwrap() else {
        panic!("not stopped")
    };
    assert_eq!(st.totals.pcap[0].name, "f-A.pcap");
    assert_eq!(st.totals.failed["a"], "why");
    let mut buf = Vec::new();
    write_event(&mut buf, &Event::Stopped(st)).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap(), format!("{line}\n"));
}

/// Who stamps the frames is not asked for: a `start` with a `stamps` of any value is refused.
#[test]
fn a_start_with_stamps_is_refused() {
    for value in [r#""adapter""#, r#""host""#, "null", "1"] {
        let line = format!(r#"{{"cmd":"start","ports":["p"],"speed_mbps":10,"stamps":{value}}}"#);
        let Err(Event::Error { cmd, msg }) = parse_command(&line) else {
            panic!("{value} is taken")
        };
        assert_eq!(cmd, "start");
        assert!(
            msg.starts_with("bad `start`: unknown field `stamps`"),
            "{msg}"
        );
    }
}

#[test]
fn periods_is_optional_on_the_wire() {
    let line = r#"{"cmd":"start","ports":["p"],"table_b64":"","speed_mbps":10}"#;
    let Command::Start(s) = parse_command(line).unwrap() else {
        panic!("not a start")
    };
    assert_eq!(s.periods, None);
    let mut buf = Vec::new();
    write_command(&mut buf, &Command::Start(s.clone())).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);

    let mut buf = Vec::new();
    let with = Start {
        periods: Some(40),
        ..s
    };
    write_command(&mut buf, &Command::Start(with)).unwrap();
    let line = String::from_utf8(buf).unwrap();
    assert!(line.contains(r#""periods":40"#), "{line}");
    let Command::Start(s) = parse_command(line.trim_end()).unwrap() else {
        panic!("not a start")
    };
    assert_eq!(s.periods, Some(40));
}
