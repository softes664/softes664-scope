// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorder's command line, and the words for its ends.

use std::os::unix::process::ExitStatusExt as _;

use softes664_capture_agent::ends::{Abort, End, Refusal};
use softes664_capture_agent::request;

use super::*;

/// The guard exited with `code`.
fn exited(code: i32) -> ExitStatus {
    ExitStatus::from_raw(code << 8)
}

/// The words for a recorder that ended with `code` and `lines`, asked to (`stopped`) or not.
fn words(code: i32, stopped: bool, lines: &[&str]) -> Option<String> {
    fault(Some(exited(code)), stopped, lines).map(|f| f.why)
}

/// The command is one that the recorder's own code takes, with every option.
#[test]
fn the_recorder_understands_its_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let run = Run {
        guard: Path::new("/opt/scope"),
        program: Path::new("/opt/recorder"),
        config: Path::new("/etc/recorder.conf"),
        port: "cap0",
        output: &dir.path().join(".x-A.rec"),
    };
    let cmd = run.command(File::create(dir.path().join("lock")).unwrap());
    assert_eq!(cmd.get_program(), "/opt/scope");
    let args: Vec<_> = cmd.get_args().map(OsStr::to_owned).collect();
    assert_eq!(args[..3], [SUBCOMMAND, "--", "/opt/recorder"]);
    let asked = request::parse(args.into_iter().skip(3)).unwrap();
    let request = request::Request {
        interface: "cap0".into(),
        config: "/etc/recorder.conf".into(),
        output: run.output.into(),
        mode: Some(Mode::Adapter),
    };
    assert_eq!(asked, request);
}

/// The recorder's own statuses and lines: the cause is what follows its name and its end.
#[test]
fn the_cause_of_the_recorder_is_given_word_for_word() {
    let refused = End::Refused(Refusal::InterfaceDown {
        interface: "cap0".into(),
    });
    let aborted = End::Aborted(Abort::NoCarrierAtEnd);
    for (end, said) in [
        (
            refused,
            "the recorder refused: interface cap0 is not up".to_owned(),
        ),
        (
            aborted,
            format!("the recorder stopped: {}", Abort::NoCarrierAtEnd),
        ),
    ] {
        let line = end.line().unwrap();
        let code = i32::from(end.status());
        for stopped in [false, true] {
            assert_eq!(words(code, stopped, &[&line]).as_ref(), Some(&said));
        }
    }
    assert_eq!(words(End::Recorded.status().into(), true, &[]), None);
}

/// The status alone decides: a line of another form is shown whole behind its words.
#[test]
fn the_text_of_the_line_decides_nothing() {
    for (code, line, said) in [
        (
            2,
            "x 9: aborted: no: refused: y",
            "the recorder refused: no: refused: y",
        ),
        (1, "x 9: refused: no", "the recorder stopped: no"),
        (2, "no luck", "the recorder refused: no luck"),
        (1, "no luck", "the recorder stopped: no luck"),
    ] {
        assert_eq!(words(code, false, &[line]).as_deref(), Some(said));
    }
    // the last line that gives a cause
    let lines = ["a", "x: refused: one", "x: refused: two", "b"];
    let said = words(2, false, &lines);
    assert_eq!(said.as_deref(), Some("the recorder refused: two"));
}

#[test]
fn every_other_end_is_shown_with_its_status_and_lines() {
    for (code, stopped, said) in [
        (101, false, "the recorder ended with exit status 101: a | b"),
        (101, true, "the recorder ended with exit status 101: a | b"),
        (128 + 9, true, "the recorder ended with signal 9: a | b"),
        // well, but nobody asked it to end
        (0, false, "the recorder ended with exit status 0: a | b"),
    ] {
        assert_eq!(words(code, stopped, &["a", "b"]).as_deref(), Some(said));
    }
    let silent = words(0, false, &[]).unwrap();
    assert!(silent.ends_with("it said nothing"), "{silent}");
    // the guard itself was killed, or could not be waited for
    for status in [Some(ExitStatus::from_raw(9)), None] {
        let fault = fault::<&str>(status, true, &[]).unwrap();
        assert!(!fault.refused, "{fault:?}");
    }
}

#[test]
fn only_status_2_is_a_refusal() {
    for code in [0, 1, 2, 3, 101, 137] {
        let fault = fault(Some(exited(code)), false, &["x: refused: y"]).unwrap();
        assert_eq!(fault.refused, code == 2, "{code}");
    }
}
