// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The result file of runs on damaged files, of one capture and of a comparison (TOR-TXCAP-134,
//! 137, 156, 157): the option changes neither the output nor the status, and the file has its form.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;

use scope_analyze::result::file::{Files, NewFile};
use scope_analyze::run::run;

use super::common::{compare_args, run_args};
use super::{Which, in_time, pair};

#[path = "../common/result_form.rs"]
mod form;

/// The input files by their paths, and what the result file holds.
struct Memory {
    inputs: Vec<(&'static str, Vec<u8>)>,
    made: Made,
}

/// A file in memory.
#[derive(Clone, Default)]
struct Made(Rc<RefCell<Vec<u8>>>);

impl Files for Memory {
    type New = Made;

    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        let mut inputs = self.inputs.iter();
        let input = inputs.find(|(name, _)| path == Path::new(name));
        input
            .map(|(_, bytes)| bytes.clone())
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn create(&mut self, _: &Path) -> io::Result<Made> {
        Ok(self.made.clone())
    }

    fn remove(&mut self, _: &Path) -> io::Result<()> {
        panic!("nothing fails here")
    }
}

impl Write for Made {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl NewFile for Made {
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        panic!("nothing fails here")
    }
}

/// The output and the status of the run on `args`, and what its result file holds.
fn ran(args: &[OsString], inputs: &[(&'static str, Vec<u8>)]) -> (Vec<u8>, u8, String) {
    let made = Made::default();
    let files = Memory {
        inputs: inputs.to_vec(),
        made: made.clone(),
    };
    let report = run(args, files);
    let mut out = Vec::new();
    report.write(&mut out).unwrap();
    let file = String::from_utf8(made.0.take()).unwrap();
    (out, report.status(), file)
}

/// The status of the run on `args` with a result file, which must be of its form, and its detail
/// lines; the output and the status are those without it. `what` names the run.
fn ended(
    what: &str,
    args: Vec<OsString>,
    inputs: Vec<(&'static str, Vec<u8>)>,
) -> (u8, Vec<String>) {
    let ended = in_time(move || {
        let (out, status, file) = ran(&args, &inputs);
        assert_eq!(file, "");
        let with_file = [args, vec!["--result".into(), "r".into()]].concat();
        let (same, same_status, file) = ran(&with_file, &inputs);
        assert_eq!((&same, same_status), (&out, status));
        let (detail, _) = form::read(&file, std::str::from_utf8(&out).unwrap());
        // The time limit takes the output of a run: here the detail lines.
        (detail.join("\n").into_bytes(), status)
    });
    let (detail, status) = ended.unwrap_or_else(|why| panic!("{what}: {why}"));
    let detail = String::from_utf8(detail).unwrap();
    (status, detail.lines().map(str::to_owned).collect())
}

/// Where no placement fits or none is taken, one is told in some and none in others.
#[test]
fn tor_txcap_134_137_144_156_damaged_files_have_a_result_file_in_form() {
    let mut ends = [0_u32; 3];
    let (mut told, mut untold) = (0, 0);
    for which in Which::ALL {
        for seed in 1..=20 {
            let files = which.damaged(seed);
            let inputs = vec![("t", files.table), ("c", files.capture)];
            let what = format!("{which:?} seed {seed}");
            let (status, detail) = ended(&what, run_args("t", "c"), inputs);
            ends[usize::from(status)] += 1;
            if let (1, [first, second, ..]) = (status, &detail[..]) {
                let fits = first == "placement fits=yes";
                told += u32::from(!fits && second.starts_with("part "));
                untold += u32::from(!fits && second.starts_with("unplaced "));
            }
        }
    }
    assert!(ends.iter().all(|&n| n > 5), "{ends:?}");
    assert!(told > 5 && untold > 5, "{told} {untold}");
}

#[test]
fn tor_txcap_134_137_156_a_comparison_of_damaged_files_has_a_result_file_in_form() {
    use pair::Which::{A, B, Clock, Table, TableCrc};
    let mut ends = [0_u32; 3];
    for which in [Table, TableCrc, A, B, Clock] {
        for seed in 1..=20 {
            let [table, a, b] = pair::damaged(which, seed);
            let inputs = vec![("t", table), ("a", a), ("b", b)];
            let what = format!("{which:?} seed {seed}");
            let (status, _) = ended(&what, compare_args("t", "a", "b"), inputs);
            ends[usize::from(status)] += 1;
        }
    }
    assert!(ends.iter().all(|&n| n > 0), "{ends:?}");
}
