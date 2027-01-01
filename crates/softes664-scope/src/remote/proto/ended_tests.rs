// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How a capture ended, on the wire, and the form of its times.

use super::*;

/// Two ports with a file each, and nothing went wrong.
fn good() -> Finished {
    let file = |name: &str, size| FileInfo {
        name: name.into(),
        size,
    };
    Finished {
        capture: "w".into(),
        end_system: "es".into(),
        frames: [("pa".into(), Some(7)), ("pb".into(), None)].into(),
        drops: [("pa".into(), Some(0)), ("pb".into(), None)].into(),
        recordings: vec![file("w-A.pcapng", 12), file("w-B.pcapng.failed", 30)],
        ..Finished::default()
    }
}

/// [`good`] on the wire, without its last brace.
const GOOD: &str = concat!(
    r#"{"capture":"w","end_system":"es","frames":{"pa":7,"pb":null},"drops":{"pa":0,"pb":null},"#,
    r#""recordings":[{"name":"w-A.pcapng","size":12},{"name":"w-B.pcapng.failed","size":30}]"#
);

/// What a result has nothing to say of has no key, and each key stands by itself; `stopped` and `status`
/// have the same form.
#[test]
fn a_result_on_the_wire_with_and_without_each_field() {
    let why = |port: &str, why: &str| [(port.to_owned(), why.to_owned())].into();
    for (finished, more) in [
        (good(), ""),
        (
            Finished {
                failed: why("pb", "no end"),
                ..good()
            },
            r#","failed":{"pb":"no end"}"#,
        ),
        (
            Finished {
                failed_at_stop: vec!["pb".into()],
                ..good()
            },
            r#","failed_at_stop":["pb"]"#,
        ),
        (
            Finished {
                missing: why("pb", "taken"),
                ..good()
            },
            r#","missing":{"pb":"taken"}"#,
        ),
        (
            Finished {
                cards: Some("port pa: x".into()),
                ..good()
            },
            r#","cards":"port pa: x""#,
        ),
        (
            Finished {
                waits: Some("pa may still run".into()),
                ..good()
            },
            r#","waits":"pa may still run""#,
        ),
        (
            Finished {
                reached_max_mb: Some(2000),
                ..good()
            },
            r#","reached_max_mb":2000"#,
        ),
    ] {
        let line = format!("{GOOD}{more}}}");
        assert_eq!(serde_json::to_string(&finished).unwrap(), line);
        assert_eq!(serde_json::from_str::<Finished>(&line).unwrap(), finished);

        let stopped = Event::Stopped(Box::new(finished));
        let line = line.replacen('{', r#"{"ev":"stopped","#, 1);
        let mut buf = Vec::new();
        write_event(&mut buf, &stopped).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
        assert_eq!(parse_event(&line).unwrap(), stopped);
    }
}

/// A note that is not there is no port without a recording.
#[test]
fn a_result_tells_its_size_and_the_ports_without_a_recording() {
    let missing = ["pb", NOTE].map(|what| (what.to_owned(), "disk".to_owned()));
    let finished = Finished {
        missing: missing.into(),
        ..good()
    };
    assert_eq!(finished.size(), 42);
    let ports: Vec<&String> = finished.without_recording().map(|(p, _)| p).collect();
    assert_eq!(ports, ["pb"]);
}

/// The error of a start says which cards were not put back, whatever port it names.
#[test]
fn the_cards_of_a_failed_start_on_the_wire() {
    for port in ["", r#","port":"cap0""#] {
        let line =
            format!(r#"{{"ev":"error","cmd":"start","msg":"no"{port},"cards":"port cap0: x"}}"#);
        let ev = parse_event(&line).unwrap();
        let Event::Error { refused, cards, .. } = &ev else {
            panic!("{ev:?}")
        };
        assert_eq!(refused.is_some(), !port.is_empty());
        assert_eq!(cards.as_deref(), Some("port cap0: x"));
        let mut buf = Vec::new();
        write_event(&mut buf, &ev).unwrap();
        assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    }
}

#[test]
fn counts_for_people() {
    let counts = [("a".to_owned(), Some(0)), ("b".to_owned(), None)].into();
    assert_eq!(fmt_counts(&counts), "a 0, b unknown");
}

#[test]
fn a_time_is_given_in_utc_to_the_ms() {
    for (ns, text) in [
        (0, "1970-01-01T00:00:00.000Z"),
        (1_798_193_700_123_999_999, "2026-12-25T10:15:00.123Z"),
        (951_782_399_999_000_000, "2000-02-28T23:59:59.999Z"),
        (-1, "1969-12-31T23:59:59.999Z"),
    ] {
        assert_eq!(utc_time(ns), text);
    }
}
