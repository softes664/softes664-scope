// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The commands and events of reservations on the wire.

use super::*;

#[test]
fn reservations_on_the_wire() {
    let held = |id: &str| Some(id.to_string());
    for (cmd, line) in [
        (
            Command::Reserve(Reserve {
                end_systems: vec!["sabre".into()],
                who: "softes664".into(),
                why: "board test es-tx".into(),
                resumable: false,
            }),
            r#"{"cmd":"reserve","end_systems":["sabre"],"who":"softes664","why":"board test es-tx"}"#,
        ),
        (
            Command::Reserve(Reserve {
                end_systems: vec!["es-1".into()],
                who: "alice@laptop".into(),
                why: "board test".into(),
                resumable: true,
            }),
            r#"{"cmd":"reserve","end_systems":["es-1"],"who":"alice@laptop","why":"board test","resumable":true}"#,
        ),
        (
            Command::Resume {
                id: "5f3a91c2-1".into(),
            },
            r#"{"cmd":"resume","id":"5f3a91c2-1"}"#,
        ),
        (
            Command::Release {
                id: "5f3a91c2-1".into(),
            },
            r#"{"cmd":"release","id":"5f3a91c2-1"}"#,
        ),
        (
            Command::Stop {
                file: "x.scope.pcapng".into(),
                reservation: held("5f3a91c2-1"),
            },
            r#"{"cmd":"stop","file":"x.scope.pcapng","reservation":"5f3a91c2-1"}"#,
        ),
    ] {
        let mut buf = Vec::new();
        write_command(&mut buf, &cmd).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
        assert_eq!(parse_command(line), Ok(cmd), "{line}");
    }
    let line = r#"{"cmd":"start","ports":["p"],"table_b64":"","speed_mbps":10,"reservation":"5f3a91c2-1"}"#;
    let Ok(Command::Start(s)) = parse_command(line) else {
        panic!("not a start")
    };
    assert_eq!(s.reservation, held("5f3a91c2-1"));
    for (ev, line) in [
        (
            Event::Reserved {
                id: "5f3a91c2-1".into(),
            },
            r#"{"ev":"reserved","id":"5f3a91c2-1"}"#,
        ),
        (
            Event::Released {
                id: "5f3a91c2-1".into(),
            },
            r#"{"ev":"released","id":"5f3a91c2-1"}"#,
        ),
    ] {
        let mut buf = Vec::new();
        write_event(&mut buf, &ev).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
        assert_eq!(parse_event(line).unwrap(), ev);
    }
}

#[test]
fn a_reserve_needs_all_its_fields_and_no_other() {
    for line in [
        r#"{"cmd":"reserve","who":"a","why":"b"}"#,
        r#"{"cmd":"reserve","end_systems":["s"],"why":"b"}"#,
        r#"{"cmd":"reserve","end_systems":["s"],"who":"a"}"#,
        r#"{"cmd":"reserve","end_systems":["s"],"who":"a","why":"b","id":"x"}"#,
        r#"{"cmd":"reserve","end_systems":["s"],"who":"a","why":"b","resumable":1}"#,
        r#"{"cmd":"release"}"#,
        r#"{"cmd":"resume"}"#,
        r#"{"cmd":"resume","id":"x","who":"a"}"#,
    ] {
        let Err(Event::Error { cmd, .. }) = parse_command(line) else {
            panic!("{line} not refused")
        };
        let name = line.split('"').nth(3).unwrap();
        assert_eq!(cmd, name, "{line}");
    }
}

/// `lost` is there only when it says something; the line of an agent that does not know it is read.
#[test]
fn a_lost_reservation_on_the_wire() {
    let line = |lost: &str| {
        format!(
            r#"{{"id":"5f3a91c2-1","end_systems":["es-1"],"who":"alice@laptop","why":"board test","held_ms":61000{lost}}}"#
        )
    };
    for (lost, text) in [(true, r#","lost":true"#), (false, "")] {
        let held: Reservation = serde_json::from_str(&line(text)).unwrap();
        assert_eq!(held.lost, lost);
        assert_eq!(serde_json::to_string(&held).unwrap(), line(text));
    }
}
