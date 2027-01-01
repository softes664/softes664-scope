// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The `scope-analyze` binary as a user runs it (TOR-TXCAP-001, 008, 009): runs on the `tx_100`
//! files, whole and with a frame changed, and on a table of one VL, comparisons, input errors
//! after the identification, and the same output for the same arguments whatever the environment
//! and the current folder (exit 2 when its output cannot be written is `failed_write.rs`).
//!
//! A run without a network is not made here (it needs `unshare` on Linux); the crate's
//! `clippy.toml` is the guard: it forbids the network types (and the clock, environment, working
//! folder and child process) in the crate's code.

#[expect(
    dead_code,
    reason = "these tests take a valid capture as the builder gives it"
)]
#[path = "common/pcapng.rs"]
mod agent_capture;
mod common;
#[path = "common/one_vl.rs"]
mod one_vl;

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use agent_capture::{AgentCapture, Order};
use common::{Run, Scratch, binary, compare_args, form_error, output, run_args};

/// The environment and folder a run of the binary starts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Env<'a> {
    /// The test's own.
    Inherited,
    /// An empty environment.
    Empty,
    /// A few variables a program might read (locale, time zone, one of its own name) and another
    /// current folder.
    Other,
    /// The test's own environment with `TZ=Pacific/Kiritimati` and `LANG=C`, in the folder
    /// given.
    Decoys(&'a Path),
}

/// Runs the binary with `args` in `env` under the deadline of [`common::output`].
fn run(args: &[&OsStr], env: Env<'_>) -> Run {
    let mut cmd = binary();
    cmd.args(args);
    match env {
        Env::Inherited => {}
        Env::Empty => {
            cmd.env_clear();
        }
        Env::Other => {
            cmd.env_clear()
                .envs([
                    ("LANG", "de_DE.UTF-8"),
                    ("TZ", "Asia/Tokyo"),
                    ("SCOPE_ANALYZE", "1"),
                ])
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
        }
        Env::Decoys(dir) => {
            cmd.envs([("TZ", "Pacific/Kiritimati"), ("LANG", "C")])
                .current_dir(dir);
        }
    }
    output(&mut cmd, &args)
}

fn os(args: &[&'static str]) -> Vec<&'static OsStr> {
    args.iter().map(|a| OsStr::new(*a)).collect()
}

/// Asserts that `r` is an input error: exit 2, the output form of [`form_error`] with one `ERROR`
/// line last that names `word` when given, nothing on standard error.
fn assert_refused(r: &Run, word: Option<&str>) {
    assert_eq!(r.status.code(), Some(2), "{r:?}");
    assert_eq!(r.stderr, b"", "{r:?}");
    assert_eq!(form_error(&r.stdout, 2), None, "{r:?}");
    let text = String::from_utf8(r.stdout.clone()).unwrap();
    let last = text.lines().last().unwrap();
    if let Some(word) = word {
        assert!(
            last.split(' ')
                .any(|w| w.trim_end_matches([':', ';']) == word),
            "{word}: {r:?}"
        );
    }
}

/// The path of a file of the repository's test data.
fn data(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

/// The index of the `tx_100` record whose frame is changed.
const CHANGED: usize = 100;

/// The arguments of a run on the files at `table` and `capture`.
fn args_of(table: &str, capture: &str) -> Vec<String> {
    let args = run_args(table, capture).into_iter();
    args.map(|a| a.into_string().unwrap()).collect()
}

/// A new scratch folder `name` holding a capture of the capture agent of the `tx_100` records, and
/// one with the sequence number of a frame changed.
struct Tx100(Scratch);

impl Tx100 {
    fn new(name: &str) -> Tx100 {
        let dir = Scratch::new(name);
        let classic = fs::read(data("tx_100.pcap")).unwrap();
        let mut capture = AgentCapture::of_classic(Order::Little, &classic);
        fs::write(dir.path().join("tx_100.pcapng"), capture.bytes()).unwrap();
        *capture.packets[CHANGED].data.last_mut().unwrap() ^= 0x80;
        fs::write(dir.path().join("changed.pcapng"), capture.bytes()).unwrap();
        Tx100(dir)
    }

    /// The path of the whole capture.
    fn capture(&self) -> String {
        let path = self.0.path().join("tx_100.pcapng");
        path.to_str().unwrap().to_owned()
    }

    /// The arguments of a run on the whole capture and the table at `table`.
    fn args(&self, table: &str) -> Vec<String> {
        args_of(table, &self.capture())
    }

    /// The arguments of a run on the changed capture and the `tx_100` table.
    fn args_changed(&self) -> Vec<String> {
        let path = self.0.path().join("changed.pcapng");
        args_of(&data("tx_100.table.bin"), path.to_str().unwrap())
    }
}

/// A new scratch folder holding only decoy `table.bin` and `capture.pcapng`: a run that read one of
/// them instead of the files its arguments name would end with an input error.
fn decoy_folder(name: &str) -> Scratch {
    let dir = Scratch::new(name);
    let table = fs::read(data("tx_100.table.bin")).unwrap();
    fs::write(dir.path().join("table.bin"), &table[..table.len() - 8]).unwrap();
    let capture = AgentCapture::new(Order::Little, Vec::new()).bytes();
    fs::write(dir.path().join("capture.pcapng"), &capture[..10]).unwrap();
    dir
}

fn os_owned(args: &[String]) -> Vec<&OsStr> {
    args.iter().map(OsStr::new).collect()
}

#[test]
fn tor_txcap_011_no_option_is_refused_naming_every_one() {
    let r = run(&[], Env::Inherited);
    for opt in ["--table", "--capture", "--net"] {
        assert_refused(&r, Some(opt));
    }
}

#[test]
fn tor_txcap_011_a_word_the_command_line_does_not_take_is_refused() {
    assert_refused(&run(&os(&["--net"]), Env::Inherited), Some("--net"));
    // A word that is no option is named by its place, never repeated.
    for word in ["--version", "-V", "--console"] {
        let r = run(&os(&[word]), Env::Inherited);
        assert_refused(&r, Some("1"));
        assert_refused(&r, Some("--table"));
    }
}

/// The lines of a run of the binary with `args`, which must end with `status` in the output form of
/// [`form_error`] and write nothing on standard error.
fn lines_of(args: &[String], status: u8) -> Vec<String> {
    let r = run(&os_owned(args), Env::Inherited);
    assert_eq!(r.stderr, b"", "{r:?}");
    let text = String::from_utf8(r.stdout).unwrap();
    assert_eq!(r.status.code(), Some(i32::from(status)), "{text}");
    assert_eq!(form_error(text.as_bytes(), status), None, "{text}");
    text.lines().map(str::to_owned).collect()
}

/// Verifies TOR-TXCAP-006 to 008: the frames of the bench pass every check.
#[test]
fn tor_txcap_008_the_tx_100_files_end_with_pass_and_status_0() {
    let files = Tx100::new("binary-pass");
    let lines = lines_of(&files.args(&data("tx_100.table.bin")), 0);
    assert_eq!(
        lines[..4],
        [
            format!("tool {}", env!("CARGO_PKG_VERSION")),
            "option net=A".to_owned(),
            format!("input table {}", data("tx_100.table.bin")),
            format!("input capture {}", files.capture()),
        ]
    );
    let (last, values) = lines[4..].split_last().unwrap();
    assert_eq!(last, "PASS");
    assert!(values.iter().all(|l| l.starts_with("value ")), "{lines:?}");
}

/// Verifies TOR-TXCAP-007, 008: a frame with another sequence number fails, and so does the next
/// one of its VL.
#[test]
fn tor_txcap_008_a_changed_frame_of_tx_100_ends_with_fail_and_status_1() {
    let files = Tx100::new("binary-fail");
    let lines = lines_of(&files.args_changed(), 1);
    let fails: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL ")).collect();
    assert_eq!(fails.len(), 2, "{fails:?}");
    let head = format!("FAIL TOR-TXCAP-040 frame {} ", CHANGED + 1);
    assert!(fails[0].starts_with(&head), "{fails:?}");
    assert!(
        fails[1].starts_with("FAIL TOR-TXCAP-040 frame "),
        "{fails:?}"
    );
}

/// The frames of the table of one VL in a capture.
const FRAMES: u16 = 300;

/// The arguments of a run on the table of one VL and [`FRAMES`] of its frames, written to `dir`:
/// those of the second half so many ns late.
fn one_vl_args(dir: &Scratch, late_ns: u64) -> Vec<String> {
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let (table, capture) = (path("table.bin"), path(&format!("late-{late_ns}.pcapng")));
    fs::write(&table, one_vl::table()).unwrap();
    let packets = one_vl::packets(FRAMES, FRAMES / 2, late_ns);
    let bytes = AgentCapture::new(Order::Little, packets).bytes();
    fs::write(&capture, bytes).unwrap();
    args_of(&table, &capture)
}

/// Verifies TOR-TXCAP-008, 109: a correct capture passes, and the same with the frames from the
/// middle on late by just so much that a frame could be missing there ends in an input error.
#[test]
fn tor_txcap_008_109_a_step_that_could_hide_a_frame_ends_a_run_without_a_failure() {
    let dir = Scratch::new("binary-one-vl");
    // Two BAGs by the slowest clock of the stamps and the fastest one of an End System, less J and
    // two errors of a stamp: 2 000 000 x 999 995 000 / 1 000 100 000 - 504 000 = 1 495 790.02 ns.
    let bound_ns = 495_791;
    for late_ns in [0, bound_ns - 1] {
        let lines = lines_of(&one_vl_args(&dir, late_ns), 0);
        assert_eq!(lines.last().unwrap(), "PASS", "{lines:?}");
    }
    let lines = lines_of(&one_vl_args(&dir, bound_ns), 2);
    let error = lines.last().unwrap();
    let names = |word: u16| error.split(' ').any(|w| w == word.to_string());
    assert!(names(FRAMES / 2) && names(FRAMES / 2 + 1), "{error}");
}

/// Verifies TOR-TXCAP-008, 009, 115: a comparison ends with status 0 for a right pair, 1 with a
/// byte of a frame changed on B and 2 without a clock block on B, and gives the same output twice.
#[test]
fn tor_txcap_008_009_115_a_comparison_ends_with_each_status_and_the_same_output_twice() {
    let dir = Scratch::new("binary-comparison");
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let table = write("table.bin", &one_vl::table_of_both());
    let [a, b] = one_vl::pair(FRAMES);
    let a = write("a.pcapng", &a.bytes());
    let mut changed = b.clone();
    changed.packets[CHANGED].data[50] ^= 1;
    let mut no_clock = b.clone();
    no_clock.clocks.clear();
    let ends = [(b, 0, "PASS"), (changed, 1, "FAIL"), (no_clock, 2, "ERROR")];
    for (b, status, end) in ends {
        let b = write("b.pcapng", &b.bytes());
        let args = compare_args(&table, &a, &b).into_iter();
        let args: Vec<String> = args.map(|a| a.into_string().unwrap()).collect();
        let lines = lines_of(&args, status);
        assert_eq!(
            lines[1..4],
            [
                format!("input table {table}"),
                format!("input capture-a {a}"),
                format!("input capture-b {b}"),
            ]
        );
        assert_eq!(lines.last().unwrap().split(' ').next(), Some(end));
        let fails = lines
            .iter()
            .filter(|l| l.starts_with("FAIL TOR-TXCAP-123 "));
        assert_eq!(fails.count(), if status == 1 { 2 } else { 0 }, "{lines:?}");
        assert_eq!(lines_of(&args, status), lines);
    }
}

#[test]
fn tor_txcap_006_011_a_file_that_cannot_be_read_is_shown_and_refused() {
    let files = Tx100::new("binary-unreadable");
    let missing = data("no_such_table.bin");
    let r = run(&os_owned(&files.args(&missing)), Env::Inherited);
    assert_refused(&r, Some("table"));
    let text = String::from_utf8(r.stdout).unwrap();
    assert!(
        text.lines()
            .any(|l| l == format!("input table unreadable {missing}")),
        "{text}"
    );
}

/// A path that is no regular file (a folder, a device) is not read: it is unreadable.
#[cfg(unix)]
#[test]
fn tor_txcap_011_a_path_that_is_no_regular_file_is_unreadable() {
    let files = Tx100::new("binary-no-regular-file");
    let folder = data("");
    let folder = folder.trim_end_matches('/');
    for (role, at, path) in [("table", 1, folder), ("capture", 3, "/dev/null")] {
        let mut args = files.args(&data("tx_100.table.bin"));
        args[at] = path.to_owned();
        let r = run(&os_owned(&args), Env::Inherited);
        assert_refused(&r, Some(role));
        let text = String::from_utf8(r.stdout).unwrap();
        assert!(
            text.lines()
                .any(|l| l == format!("input {role} unreadable {path}")),
            "{text}"
        );
    }
}

/// A path that is not UTF-8 is an input error, its byte escaped on the line; such a word where an
/// option is expected is an unknown one.
#[cfg(unix)]
#[test]
fn tor_txcap_113_a_path_that_is_not_utf8_is_refused_and_escaped() {
    use std::os::unix::ffi::OsStrExt;
    let files = Tx100::new("binary-not-utf8");
    let args = files.args(&data("tx_100.table.bin"));
    let mut args = os_owned(&args);
    args[1] = OsStr::from_bytes(b"no_\xFF.bin");
    let r = run(&args, Env::Inherited);
    assert_refused(&r, Some("--table"));
    let text = String::from_utf8(r.stdout).unwrap();
    assert!(
        text.lines()
            .any(|l| l == r"input table unreadable no_\xff.bin"),
        "{text}"
    );
    args[0] = OsStr::from_bytes(b"\xFF--table");
    assert_refused(&run(&args, Env::Inherited), Some("1"));
}

/// Paths as a user types them, relative to the working folder, where a table of each name lies: a
/// name the output cannot show is refused though its file can be read, its neighbour is taken.
#[cfg(unix)]
#[test]
fn tor_txcap_113_a_readable_table_whose_name_a_line_cannot_show_is_refused() {
    let files = Tx100::new("binary-names");
    let dir = Scratch::new("binary-names-tables");
    for (name, path, shown, status) in [
        ("t\n.bin", "t\n.bin", r"t\x0a.bin", 2),
        ("t\u{85}.bin", "t\u{85}.bin", r"t\xc2\x85.bin", 2),
        (r"t\x20.bin", r"t\x20.bin", r"t\x5cx20.bin", 2),
        ("unreadable t", "unreadable t", r"unreadable\x20t", 2),
        ("unreadable t", "./unreadable t", "./unreadable t", 0),
        ("t ~\u{a0}.bin", "t ~\u{a0}.bin", "t ~\u{a0}.bin", 0),
    ] {
        fs::copy(data("tx_100.table.bin"), dir.path().join(name)).unwrap();
        let r = run(&os_owned(&files.args(path)), Env::Decoys(dir.path()));
        assert_eq!(r.status.code(), Some(status), "{r:?}");
        assert_eq!(r.stderr, b"", "{r:?}");
        assert_eq!(form_error(&r.stdout, status.try_into().unwrap()), None);
        let text = String::from_utf8(r.stdout).unwrap();
        assert_eq!(text.lines().nth(2), Some(&*format!("input table {shown}")));
    }
}

/// The program's own name is no word of the command line: a backslash and a line feed in it change
/// nothing.
#[cfg(unix)]
#[test]
fn tor_txcap_113_the_name_of_the_program_is_not_judged() {
    use std::os::unix::process::CommandExt;
    let files = Tx100::new("binary-program-name");
    let args = files.args(&data("tx_100.table.bin"));
    let want = run(&os_owned(&args), Env::Inherited);
    assert_eq!(want.status.code(), Some(0), "{want:?}");
    for name in [r"s\", "s\n", "unreadable s"] {
        let mut cmd = binary();
        cmd.arg0(name).args(&args);
        assert_eq!(output(&mut cmd, &name), want, "{name:?}");
    }
}

/// The `tx_100` files given by absolute path: a run that ends `PASS`, one that ends `FAIL` and
/// three input errors (no argument, a refused option, a table that cannot be read) each give the
/// same bytes and status twice in a row, in a folder of decoy inputs with another time zone and
/// locale, in another folder with other variables, and with a cleared environment; nothing on the
/// standard error.
#[test]
fn tor_txcap_001_009_the_same_arguments_give_the_same_bytes_in_any_folder_and_environment() {
    let files = Tx100::new("binary-same-bytes-files");
    let dir = decoy_folder("binary-same-bytes");
    let pass = files.args(&data("tx_100.table.bin"));
    let mut twice = pass.clone();
    twice.extend(["--net", "A"].map(str::to_owned));
    let unreadable = files.args(&data("no_such_table.bin"));
    for (args, status) in [
        (&pass, 0),
        (&files.args_changed(), 1),
        (&Vec::new(), 2),
        (&twice, 2),
        (&unreadable, 2),
    ] {
        let args = os_owned(args);
        let first = run(&args, Env::Inherited);
        assert_eq!(first.status.code(), Some(status), "{first:?}");
        assert_eq!(first.stderr, b"", "{first:?}");
        for env in [
            Env::Inherited,
            Env::Decoys(dir.path()),
            Env::Other,
            Env::Empty,
        ] {
            assert_eq!(run(&args, env), first, "{env:?} {args:?}");
        }
    }
}

/// The decoy table and capture of the test above, each named alone, are refused.
#[test]
fn each_decoy_input_is_refused_when_named() {
    let files = Tx100::new("binary-decoys-named-files");
    let dir = decoy_folder("binary-decoys-named");
    for (at, file, role) in [(1, "table.bin", "table"), (3, "capture.pcapng", "capture")] {
        let mut args = files.args(&data("tx_100.table.bin"));
        args[at] = file.to_owned();
        let r = run(&os_owned(&args), Env::Decoys(dir.path()));
        assert_refused(&r, Some(role));
    }
}
