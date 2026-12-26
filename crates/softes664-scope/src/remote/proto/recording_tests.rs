// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a capture with `recording` adds to its result, on the wire, and the form of its times.

use super::*;

fn recorded(missing: bool, back: bool) -> Recorded {
    let time = |s: &str| format!("2026-12-25T10:15:{s}Z");
    let at = |s: &str| [("pa".to_owned(), time(s))].into();
    Recorded {
        recording: vec![FileInfo {
            name: "w-A.pcapng.failed".into(),
            size: 12,
        }],
        recording_missing: missing
            .then(|| ("pb".to_owned(), "taken".to_owned()))
            .into_iter()
            .collect(),
        agent_toml_sha256: "ab".into(),
        steps: Steps {
            cards_set: time("00.100"),
            started: at("01.000"),
            ended: at("09.000"),
            cards_back: back.then(|| time("09.500")),
        },
    }
}

/// [`recorded`] as it stands in the object of a result.
const WIRE: &str = concat!(
    r#""recording":[{"name":"w-A.pcapng.failed","size":12}],"recording_missing":{"pb":"taken"},"#,
    r#""agent_toml_sha256":"ab","steps":{"cards_set":"2026-12-25T10:15:00.100Z","#,
    r#""started":{"pa":"2026-12-25T10:15:01.000Z"},"ended":{"pa":"2026-12-25T10:15:09.000Z"},"#,
    r#""cards_back":"2026-12-25T10:15:09.500Z"}"#
);

/// Every form of a result has it in the same shape: beside the totals, in `kept`, beside an error
/// alone; and is read back from there.
#[test]
fn every_result_of_a_capture_has_the_recordings_in_one_form() {
    let totals = Totals {
        recorded: Some(Box::new(recorded(true, true))),
        ..Totals::default()
    };
    let done = r#""frames":{},"drops":{},"size":0"#;
    for (outcome, line) in [
        (Outcome::Done(totals.clone()), format!("{{{done},{WIRE}}}")),
        (
            Outcome::Failed {
                error: "a card".into(),
                kept: Some(totals.clone()),
                recorded: None,
            },
            format!(r#"{{"error":"a card","kept":{{{done},{WIRE}}}}}"#),
        ),
        (
            Outcome::Failed {
                error: "disk".into(),
                kept: None,
                recorded: Some(Box::new(recorded(true, true))),
            },
            format!(r#"{{"error":"disk",{WIRE}}}"#),
        ),
    ] {
        assert_eq!(serde_json::to_string(&outcome).unwrap(), line);
        let read: Outcome = serde_json::from_str(&line).unwrap();
        assert_eq!(read, outcome, "{line}");
        assert_eq!(read.recorded(), Some(&recorded(true, true)), "{line}");
    }
    let stopped = Event::Stopped(Stopped {
        file: "w.scope.pcapng".into(),
        totals,
    });
    let line = format!(r#"{{"ev":"stopped","file":"w.scope.pcapng",{done},{WIRE}}}"#);
    let mut buf = Vec::new();
    write_event(&mut buf, &stopped).unwrap();
    assert_eq!(String::from_utf8(buf).unwrap().trim_end(), line);
    assert_eq!(parse_event(&line).unwrap(), stopped);
}

/// What did not happen has no key.
#[test]
fn a_missing_file_and_the_cards_are_named_only_when_there_is_something_to_say() {
    let line = serde_json::to_string(&recorded(false, false)).unwrap();
    assert!(!line.contains("missing") && !line.contains("cards_back"));
    let read: Recorded = serde_json::from_str(&line).unwrap();
    assert_eq!(read, recorded(false, false));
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
