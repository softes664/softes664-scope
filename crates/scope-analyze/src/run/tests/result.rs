// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The result file of whole runs in process, on files held in memory: when it is made, what it
//! holds of the output, and how a run ends that cannot write it.

use std::rc::Rc;

use super::comparison::right_pair;
use super::*;
use crate::form::detail_lines;
use crate::result::file::tests::{Faults, Memory};
use crate::sha256;

/// What a run with a result file did.
pub(super) struct Ran {
    pub output: String,
    pub status: u8,
    calls: Vec<&'static str>,
    pub file: Option<String>,
}

/// Runs `setup` with `--result r` and the faults `faults`.
pub(super) fn ran(setup: &Setup, faults: Faults) -> Ran {
    let setup = setup.clone().push(&["--result", "r"]);
    let args: Vec<OsString> = setup.args.iter().map(OsString::from).collect();
    let files = Memory {
        inputs: setup.files,
        faults,
        ..Memory::default()
    };
    let seen = Rc::clone(&files.seen);
    let report = run(&args, files);
    let mut seen = seen.borrow_mut();
    let file = seen.file.take().map(|f| String::from_utf8(f).unwrap());
    Ran {
        output: testkit::text(&report),
        status: report.status(),
        calls: std::mem::take(&mut seen.calls),
        file,
    }
}

/// Runs of both kinds with each end, by their names.
fn runs() -> Vec<(&'static str, Setup, u8)> {
    let mut changed = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    *changed.packets[100].data.last_mut().unwrap() ^= 0x80;
    let pair = right_pair();
    let a = pair.files["a.pcapng"].clone();
    vec![
        ("pass", Setup::n(), 0),
        ("fail", Setup::n().capture(&changed.bytes()), 1),
        ("wrong table", Setup::n().file("t.bin", b"x"), 2),
        ("no table", Setup::n().gone("t.bin"), 2),
        ("no capture", Setup::n().gone("x.pcapng"), 2),
        ("pair", pair.clone(), 0),
        ("a twice", pair.clone().file("b.pcapng", &a), 1),
        ("no b", pair.gone("b.pcapng"), 2),
    ]
}

/// The output of the run without the option, on the same files.
fn without(setup: &Setup) -> (String, u8) {
    let (lines, status) = setup.run();
    (lines.join("\n") + "\n", status)
}

#[test]
fn tor_txcap_134_136_137_the_file_holds_the_output_which_the_option_does_not_change() {
    for (name, setup, status) in runs() {
        let ran = ran(&setup, Faults::default());
        assert_eq!((ran.output.clone(), ran.status), without(&setup), "{name}");
        assert_eq!(ran.status, status, "{name}: {}", ran.output);
        let file = ran.file.unwrap();
        detail_lines(&file, &ran.output).unwrap_or_else(|why| panic!("{name}: {why}\n{file}"));
        // The files are read once each, the result file is made after them, and its last line
        // follows the sync of the rest.
        let reads = file.matches("\nsha256 ").count();
        let mut calls = vec!["read"; reads];
        calls.extend(["create", "write", "sync", "write", "sync"]);
        assert_eq!(ran.calls, calls, "{name}");
    }
}

#[test]
fn tor_txcap_137_each_input_has_the_sum_of_its_bytes_and_none_when_it_cannot_be_read() {
    let sum = |bytes: &[u8]| sha256::digest(bytes).to_string();
    let sums = |setup: &Setup| -> Vec<String> {
        let file = ran(setup, Faults::default()).file.unwrap();
        let sums = file.lines().filter_map(|l| l.strip_prefix("sha256 "));
        sums.map(str::to_owned).collect()
    };
    let (table, capture) = (sum(TX100_TABLE), sum(&tx100_capture()));
    let whole = [format!("table {table}"), format!("capture {capture}")];
    assert_eq!(sums(&Setup::n()), whole);
    let gone = Setup::n().gone("t.bin");
    assert_eq!(sums(&gone), ["table none", &whole[1]]);
    // An empty file was read.
    let empty = Setup::n().file("x.pcapng", b"");
    assert_eq!(sums(&empty)[1], format!("capture {}", sum(b"")));
    let pair = right_pair();
    let of = |path: &str| sum(&pair.files[path]);
    let want = [
        format!("table {}", of("t.bin")),
        format!("capture-a {}", of("a.pcapng")),
        format!("capture-b {}", of("b.pcapng")),
    ];
    assert_eq!(sums(&pair), want);
}

#[test]
fn tor_txcap_135_a_wrong_command_line_makes_no_file() {
    for setup in [
        Setup::n().push(&["--bogus"]),
        Setup::n().without("--net"),
        Setup::n().with("--net", "C"),
        Setup::n().push(&["--table", "t.bin"]),
        Setup::n().push(&["--result", "s"]),
        Setup::n().with("--table", "a\\b"),
        right_pair().push(&["--net", "A"]),
    ] {
        let ran = ran(&setup, Faults::default());
        assert_eq!(ran.status, 2, "{}", ran.output);
        assert!(!ran.calls.contains(&"create"), "{}", ran.output);
        assert_eq!(ran.file, None);
    }
}

/// The error line of the run `setup` with `faults`, after the identification of the run without
/// the option.
fn error_of_the_file(name: &str, setup: &Setup, faults: Faults) -> (String, Option<String>) {
    let ran = ran(setup, faults);
    assert_eq!(ran.status, 2, "{name} {faults:?}");
    let (before, last) = ran.output.trim_end().rsplit_once('\n').unwrap();
    let (output, _) = without(setup);
    let is_identification = |l: &&str| {
        ["tool ", "option ", "input "]
            .iter()
            .any(|w| l.starts_with(w))
    };
    let identification: Vec<&str> = output.lines().take_while(is_identification).collect();
    assert_eq!(before.lines().collect::<Vec<_>>(), identification, "{name}");
    assert!(
        last.starts_with("ERROR ") && names(last, "--result"),
        "{last}"
    );
    (last.to_owned(), ran.file)
}

/// The path of the result file is refused before any defect of an input file.
#[test]
fn tor_txcap_135_a_file_that_cannot_be_made_is_the_first_input_error() {
    let faults = Faults {
        create: true,
        ..Faults::default()
    };
    for (name, setup, _) in runs() {
        let (last, file) = error_of_the_file(name, &setup, faults);
        assert_eq!(
            last,
            "ERROR option --result no new file can be made at its path"
        );
        assert_eq!(file, None);
    }
}

/// Whatever the end of the run without the fault.
#[test]
fn tor_txcap_136_a_file_that_cannot_be_written_is_the_only_error_of_the_run() {
    for (name, setup, _) in runs() {
        let whole = ran(&setup, Faults::default()).file.unwrap().len();
        let rooms = [Some(0), Some(100), Some(whole - 1)].map(|room| (room, None));
        for (room, sync) in rooms.into_iter().chain([(None, Some(1)), (None, Some(2))]) {
            for remove in [false, true] {
                let faults = Faults {
                    room,
                    sync,
                    remove,
                    ..Faults::default()
                };
                let (last, file) = error_of_the_file(name, &setup, faults);
                assert_eq!(last, "ERROR option --result the file cannot be written");
                // One that cannot be removed is empty.
                assert_eq!(file, remove.then(String::new), "{name} {faults:?}");
            }
        }
    }
}
