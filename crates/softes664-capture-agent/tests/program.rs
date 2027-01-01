// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The `softes664-capture-agent` binary as an operator runs it: the refusals that need no Linux.
//! The configuration files are those of the unit tests, `src/config/cases.rs`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::process::Stdio;

#[path = "../src/config/cases.rs"]
mod cases;
mod common;

use cases::{CFG_1, REPEATED, SENDING, SENDING_REPEATED, malformed, malformed_sending};
use common::{Run, Started, run};

/// The arguments of a whole request that writes to `output`; its configuration file is not there.
fn request(output: &OsStr) -> Vec<OsString> {
    request_with(OsStr::new("no-such-capture.conf"), output)
}

/// The arguments of a whole request with the configuration file `config` that writes to `output`.
fn request_with(config: &OsStr, output: &OsStr) -> Vec<OsString> {
    [
        OsStr::new("--interface"),
        OsStr::new("nosuch0"),
        OsStr::new("--config"),
        config,
        OsStr::new("--output"),
        output,
    ]
    .map(OsStr::to_owned)
    .to_vec()
}

/// Runs the binary with a configuration file that holds `config`; asserts that it was refused
/// with `word` in its line and that nothing but that file is in the folder after it.
fn assert_config_refused(config: &str, word: &str) -> Run {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("capture.conf");
    fs::write(&file, config).unwrap();
    let output = folder.path().join("x1.pcapng");
    let run = run(&request_with(file.as_os_str(), output.as_os_str()));
    assert_refused(&run, word);
    let left: Vec<OsString> = fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["capture.conf"], "{config:?}");
    run
}

/// Asserts that `run` was a refusal: status 2, nothing on standard output and one line on
/// standard error that begins with the program and its version and holds `word`.
fn assert_refused(run: &Run, word: &str) {
    assert_eq!(run.status, Some(2), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
    let start = format!(
        "softes664-capture-agent {}: refused: ",
        env!("CARGO_PKG_VERSION")
    );
    assert!(run.stderr.starts_with(&start), "{run:?}");
    assert!(run.stderr.ends_with('\n'), "{run:?}");
    assert_eq!(run.stderr.matches('\n').count(), 1, "{run:?}");
    assert!(run.stderr.contains(word), "{word:?}: {run:?}");
}

/// Verifies: TOR-CAPAG-002 (fails), TOR-CAPAG-003 (holds)
#[test]
fn wrong_arguments_are_refused_and_make_no_file() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("x1.pcapng");
    let whole = request(output.as_os_str());
    let with = |more: &[&str]| -> Vec<OsString> {
        whole
            .iter()
            .cloned()
            .chain(more.iter().map(OsString::from))
            .collect()
    };
    let cases = [
        (Vec::new(), "--interface"),
        (whole[2..].to_vec(), "--interface"),
        (with(&["--mode"]), "--mode"),
        (with(&["--mode", "hardware"]), "hardware"),
        (with(&["--interface", "nosuch1"]), "--interface"),
        (with(&["--filter", "arp"]), "--filter"),
        (with(&["--version"]), "--version"),
    ];
    for (args, word) in cases {
        assert_refused(&run(&args), word);
        assert!(!output.exists(), "{args:?}");
    }
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
fn a_line_feed_in_a_path_is_escaped() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("a\nb");
    let run = run(&[output.clone().into_os_string()]);
    assert_refused(&run, r"a\nb");
    assert!(!output.exists());
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
fn a_file_at_the_output_path_stays_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("x1.pcapng");
    fs::write(&output, b"an earlier capture").unwrap();
    let mut args = request(output.as_os_str());
    args.push("--mode".into());
    assert_refused(&run(&args), "--mode");
    assert_eq!(fs::read(&output).unwrap(), b"an earlier capture");
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
fn a_standard_error_that_cannot_be_written_changes_nothing() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let run = Started::new(&[], Stdio::from(writer)).end();
    assert_eq!(run.status, Some(2), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
}

/// TVP-CAPAG-002, every variant.
///
/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_malformed_configuration_file_is_refused() {
    for variant in malformed() {
        let line = format!("configuration file, line {}: ", variant.line);
        let run = assert_config_refused(&variant.text, &line);
        assert!(
            run.stderr.contains(variant.word),
            "({}): {run:?}",
            variant.letter
        );
    }
}

/// TVP-CAPAG-004.
///
/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_repeated_card_and_mode_are_named() {
    let run = assert_config_refused(&[CFG_1, REPEATED].concat(), "line 4");
    assert!(run.stderr.contains("8086:1521"), "{run:?}");
    assert!(run.stderr.contains("adapter"), "{run:?}");
}

/// Verifies: TOR-CAPAG-037 (fails), TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_malformed_or_repeated_line_for_sending_is_refused() {
    for (text, word) in malformed_sending() {
        let run = assert_config_refused(&text, "configuration file, line 4: ");
        assert!(run.stderr.contains(word), "{word:?}: {run:?}");
    }
    let run = assert_config_refused(&[SENDING, SENDING_REPEATED].concat(), "line 3");
    assert!(run.stderr.contains("8086:1521"), "{run:?}");
}

/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_configuration_file_that_is_not_there_is_named() {
    let folder = tempfile::tempdir().unwrap();
    let output = folder.path().join("x1.pcapng");
    let run = run(&request(output.as_os_str()));
    assert_refused(&run, "no-such-capture.conf");
    assert!(!output.exists());
}

/// Verifies: TOR-CAPAG-001 (fails)
#[cfg(not(target_os = "linux"))]
#[test]
fn a_system_other_than_linux_is_refused_after_the_configuration_file() {
    assert_config_refused(CFG_1, "Linux");
}

/// The signals that `/proc` says the process `process` blocks: bit 0 is signal 1 (proc(5)).
#[cfg(target_os = "linux")]
fn blocked_signals(process: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{process}/status")).expect("read its status");
    let mask = status
        .lines()
        .find_map(|line| line.strip_prefix("SigBlk:"))
        .expect("a line of the blocked signals");
    u64::from_str_radix(mask.trim(), 16).expect("a mask of signals")
}

/// Standard error is a pipe already full, so the program is held at its line, the arguments read
/// and refused. A stop signal then does not end it: it was watched for before the arguments.
///
/// Verifies: TOR-CAPAG-003 (holds)
#[cfg(target_os = "linux")]
#[test]
#[expect(
    clippy::disallowed_types,
    reason = "the shell gives the signal to the one process"
)]
fn a_stop_signal_is_watched_for_before_the_arguments_are_read() {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    /// SIGINT is 2 and SIGTERM 15.
    const STOP_SIGNALS: u64 = 1 << 1 | 1 << 14;
    const FILLER: u8 = 0xFF;
    static FILLED: AtomicUsize = AtomicUsize::new(0);

    let (mut reader, writer) = std::io::pipe().unwrap();
    let mut filler = writer.try_clone().unwrap();
    // It writes page by page, stands still at the full pipe and ends when the pipe is read.
    let filling = thread::spawn(move || {
        while FILLED.load(Ordering::Relaxed) < 1 << 20 {
            if filler.write_all(&[FILLER; 4096]).is_err() {
                return;
            }
            FILLED.fetch_add(4096, Ordering::Relaxed);
        }
    });
    let mut before = usize::MAX;
    while before != FILLED.load(Ordering::Relaxed) {
        before = FILLED.load(Ordering::Relaxed);
        thread::sleep(Duration::from_millis(200));
    }
    assert!(before < 1 << 20, "the pipe takes a MiB and is not full");

    let started = Started::new(&[], Stdio::from(writer));
    let process = started.process();
    let begin = Instant::now();
    while blocked_signals(process) & STOP_SIGNALS != STOP_SIGNALS {
        assert!(begin.elapsed() < common::DEADLINE, "it blocks no signal");
        thread::sleep(Duration::from_millis(5));
    }
    let kill = std::process::Command::new("sh")
        .args(["-c", &format!("kill -TERM {process}")])
        .status()
        .expect("a shell");
    assert!(kill.success(), "{kill}");
    // One already read as an end would show here.
    thread::sleep(Duration::from_millis(100));

    FILLED.store(1 << 20, Ordering::Relaxed);
    let reading = thread::spawn(move || {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).map(|_| bytes)
    });
    let mut run = started.end();
    filling.join().expect("the filler ends");
    let mut bytes = reading.join().unwrap().expect("read of standard error");
    bytes.retain(|byte| *byte != FILLER);
    run.stderr = String::from_utf8(bytes).unwrap();
    assert_refused(&run, "--interface");
}
