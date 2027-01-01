// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The result file of the `scope-analyze` binary in a real folder: what is at its path stays as it
//! is, the output is the one without the option, and a closed standard output does not harm it.

#[expect(
    dead_code,
    reason = "these tests take a valid capture as the builder gives it"
)]
#[path = "common/pcapng.rs"]
mod agent_capture;
#[expect(dead_code, reason = "these tests make no comparison")]
mod common;
#[expect(dead_code, reason = "only the head of the files is asked here")]
#[path = "common/result_form.rs"]
mod form;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use agent_capture::{AgentCapture, Order};
use common::{Run, Scratch, binary, form_error, output, run_args};

/// A scratch folder with the capture of the `tx_100` records.
struct Tx100(Scratch);

impl Tx100 {
    fn new(name: &str) -> Tx100 {
        let dir = Scratch::new(name);
        let classic = fs::read(data("tx_100.pcap")).unwrap();
        let capture = AgentCapture::of_classic(Order::Little, &classic);
        fs::write(dir.path().join("c.pcapng"), capture.bytes()).unwrap();
        Tx100(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// The arguments of a run on its files, with `--result` and `path` when given.
    fn args(&self, path: Option<&Path>) -> Vec<OsString> {
        let table = data("tx_100.table.bin");
        let mut args = run_args(&table, self.path("c.pcapng").to_str().unwrap());
        if let Some(path) = path {
            args.extend(["--result".into(), path.into()]);
        }
        args
    }

    fn run(&self, path: Option<&Path>) -> Run {
        output(binary().args(self.args(path)), &path)
    }

    /// Runs with `--result` and `path`, which has to be refused.
    fn refused(&self, path: &Path) {
        let run = self.run(Some(path));
        assert_eq!(run.status.code(), Some(2), "{path:?}: {run:?}");
        assert_eq!(form_error(&run.stdout, 2), None);
        let text = String::from_utf8(run.stdout).unwrap();
        let last = text.lines().last().unwrap();
        assert!(last.contains(" --result "), "{path:?}: {last}");
    }
}

/// The path of a file of the repository's test data.
fn data(name: &str) -> String {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    data.join(name).to_str().unwrap().to_owned()
}

#[test]
fn tor_txcap_134_137_the_file_is_made_and_the_output_stays() {
    let dir = Tx100::new("result-made");
    let path = dir.path("r.txt");
    let run = dir.run(Some(&path));
    assert_eq!(run, dir.run(None));
    assert_eq!(run.status.code(), Some(0));
    let file = fs::read_to_string(&path).unwrap();
    let output = String::from_utf8(run.stdout).unwrap();
    assert!(form::detail_lines(&file, &output).is_ok(), "{file}");
    // The second run finds the file of the first.
    dir.refused(&path);
    assert_eq!(fs::read_to_string(&path).unwrap(), file);
}

#[test]
fn tor_txcap_135_a_file_or_a_folder_at_the_path_stays_as_it_is() {
    let dir = Tx100::new("result-there");
    let file = dir.path("file");
    fs::write(&file, "kept").unwrap();
    dir.refused(&file);
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
    let folder = dir.path("folder");
    fs::create_dir(&folder).unwrap();
    dir.refused(&folder);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    // Neither is a folder made for it.
    dir.refused(&dir.path("no/folder/r.txt"));
    assert!(!dir.path("no").exists());
    // The capture itself.
    let capture = fs::read(dir.path("c.pcapng")).unwrap();
    dir.refused(&dir.path("c.pcapng"));
    assert_eq!(fs::read(dir.path("c.pcapng")).unwrap(), capture);
}

#[cfg(unix)]
#[test]
fn tor_txcap_135_a_link_at_the_path_is_not_followed() {
    let dir = Tx100::new("result-links");
    let (kept, link, dangling) = (dir.path("kept"), dir.path("link"), dir.path("dangling"));
    fs::write(&kept, "kept").unwrap();
    std::os::unix::fs::symlink(&kept, &link).unwrap();
    std::os::unix::fs::symlink(dir.path("nothing"), &dangling).unwrap();
    for path in [&link, &dangling] {
        let target = fs::read_link(path).unwrap();
        dir.refused(path);
        assert_eq!(fs::read_link(path).unwrap(), target);
    }
    assert_eq!(fs::read_to_string(&kept).unwrap(), "kept");
    assert!(!dir.path("nothing").exists());
}

/// A path given for the capture and for the result, with nothing there: an unreadable capture, and
/// a file that says so.
#[test]
fn tor_txcap_135_137_a_file_made_at_the_path_of_a_missing_input_is_no_input() {
    let dir = Tx100::new("result-input");
    fs::remove_file(dir.path("c.pcapng")).unwrap();
    let run = dir.run(Some(&dir.path("c.pcapng")));
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    let file = fs::read_to_string(dir.path("c.pcapng")).unwrap();
    assert!(file.contains("\nsha256 capture none\n"), "{file}");
    let last = file.lines().last().unwrap();
    assert!(last.starts_with("ERROR ") && !last.contains("--result"));
    assert!(run.stdout.ends_with(format!("{last}\n").as_bytes()));
}

/// Standard output is a pipe whose reading end is closed before the binary starts.
#[cfg(unix)]
#[test]
fn tor_txcap_136_a_closed_standard_output_leaves_a_whole_file() {
    use std::process::Stdio;

    let dir = Tx100::new("result-closed");
    let (whole, path) = (dir.path("whole"), dir.path("r.txt"));
    dir.run(Some(&whole));
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut command = binary();
    command.args(dir.args(Some(&path))).stdin(Stdio::null());
    let mut child = command
        .stdout(writer)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    assert_eq!(common::wait(&mut child, &"closed").code(), Some(2));
    assert_eq!(fs::read(&path).unwrap(), fs::read(&whole).unwrap());
}

/// Verifies TOR-TXCAP-137: with the same words on the command line the same files give the same
/// result file, byte for byte, in another folder and at another time.
#[test]
fn tor_txcap_137_the_same_files_give_the_same_file_in_another_folder() {
    let made = ["result-here", "result-elsewhere"].map(|name| {
        let dir = Tx100::new(name);
        fs::copy(data("tx_100.table.bin"), dir.path("t.bin")).unwrap();
        let mut args = run_args("t.bin", "c.pcapng");
        args.extend(["--result".into(), "r.txt".into()]);
        let run = output(binary().args(&args).current_dir(dir.0.path()), &name);
        assert_eq!(run.status.code(), Some(0), "{run:?}");
        fs::read(dir.path("r.txt")).unwrap()
    });
    assert_eq!(made[0], made[1]);
    assert!(made[0].len() > 2000 * 20, "{}", made[0].len());
}
