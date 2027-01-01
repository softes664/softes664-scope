// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The runs on a capture with a stand-in for the analyzer.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;

use scope_core::judgement::Verdict;
use tempfile::TempDir;

use super::*;
use crate::analyzer::tests::{LIMIT, RIGHT, StandIn, runs, until};

/// A capture whose results a stand-in gives.
struct Bench {
    dir: TempDir,
    temp: TempDir,
    stand_in: StandIn,
    inputs: Inputs,
}

const ALL: [Slot; 3] = Slot::ALL;

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (stand_in, recording) = StandIn::with_capture("fail", dir.path());
        let run = scope_file::open(&recording).unwrap();
        Self {
            inputs: Inputs::of(&run).unwrap(),
            dir,
            temp: tempfile::tempdir().unwrap(),
            stand_in,
        }
    }

    fn setup(&self) -> Setup {
        Setup {
            program: self.stand_in.program(),
            inputs: self.inputs.clone(),
            slots: ALL.to_vec(),
            temp: self.temp.path().to_owned(),
            wake: Box::new(|| {}),
            before_rename: Box::new(|| {}),
        }
    }

    /// All reports of the job of `setup`, up to its end.
    fn reports(setup: Setup) -> Vec<Report> {
        let job = Job::start(setup);
        let mut reports = Vec::new();
        while !matches!(reports.last(), Some(Report::End(_))) {
            let next = job.reports.recv_timeout(LIMIT);
            reports.push(next.expect("a report in time"));
        }
        reports
    }

    fn result(&self, slot: Slot) -> PathBuf {
        self.inputs.result_path(slot)
    }

    /// What the stand-in gives for `slot`.
    fn given(&self, slot: Slot) -> Vec<u8> {
        let name = ["A", "B", "AB"][slot as usize];
        fs::read(self.stand_in.path(name)).unwrap()
    }

    /// The names in the folder of the capture that are not its own files, and how many are left
    /// in the folder for the runs.
    fn left(&self) -> (Vec<String>, usize) {
        let names = fs::read_dir(self.dir.path()).unwrap();
        let names = names.map(|f| f.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names
            .filter(|n| !OF_CAPTURE.iter().any(|end| n.ends_with(end)))
            .collect();
        names.sort();
        (names, fs::read_dir(self.temp.path()).unwrap().count())
    }
}

/// How the files of a capture end before it is judged.
const OF_CAPTURE: [&str; 3] = [".pcapng", ".table.bin", ".capture.json"];

/// The reports in short: the slot with `+`, a verdict, or why there is none; at the end what was not saved.
fn short(reports: &[Report]) -> Vec<String> {
    let of = |report: &Report| match report {
        Report::Started(slot) => format!("{slot:?}+"),
        Report::Done(slot, bound) => {
            let verdict = match bound.judgement.verdict {
                Verdict::Pass => "PASS",
                Verdict::Fail => "FAIL",
                Verdict::Error(_) => "ERROR",
            };
            format!("{slot:?} {verdict}")
        }
        Report::NoResult(slot, why) => format!("{slot:?} none: {why}"),
        Report::End(unsaved) => {
            let unsaved = unsaved
                .iter()
                .map(|(slot, why)| format!(", {slot:?} {why}"));
            format!("end{}", unsaved.collect::<String>())
        }
    };
    reports.iter().map(of).collect()
}

const THREE: [&str; 3] = [
    "tx-100-A.result.txt",
    "tx-100-AB.result.txt",
    "tx-100-B.result.txt",
];

#[test]
fn three_results_come_in_their_order_and_lie_beside_the_capture() {
    let b = Bench::new();
    let reports = Bench::reports(b.setup());
    let want = ["A+", "A FAIL", "B+", "B PASS", "Ab+", "Ab FAIL", "end"];
    assert_eq!(short(&reports), want);
    assert_eq!(b.left(), (THREE.map(str::to_owned).to_vec(), 0));
    for slot in ALL {
        assert_eq!(fs::read(b.result(slot)).unwrap(), b.given(slot));
    }
    let file = |end: &str| format!("{}/tx-100{end}", b.dir.path().display());
    let (table, a, b_) = (file(".table.bin"), file("-A.pcapng"), file("-B.pcapng"));
    let wanted = [
        format!("--table {table} --capture {a} --net A --result "),
        format!("--table {table} --capture {b_} --net B --result "),
        format!("--table {table} --capture-a {a} --capture-b {b_} --result "),
    ];
    let runs = b.stand_in.runs();
    assert_eq!(runs.len(), 3);
    for (run, wanted) in runs.iter().zip(&wanted) {
        assert!(run.starts_with(wanted), "{run}");
    }
}

#[test]
fn a_result_that_came_since_the_opening_is_not_made_again() {
    let b = Bench::new();
    fs::write(b.result(Slot::A), b.given(Slot::A)).unwrap();
    // of another analyzer, to tell the two apart
    b.stand_in
        .does(r#"sed 's/^tool .*/tool 9.9.9/' "$here/$run" > "$result""#);
    let setup = Setup {
        slots: vec![Slot::A, Slot::B],
        ..b.setup()
    };
    let want = ["A FAIL", "B+", "B PASS", "end"];
    assert_eq!(short(&Bench::reports(setup)), want);
    assert_eq!(fs::read(b.result(Slot::A)).unwrap(), b.given(Slot::A));
    assert_ne!(fs::read(b.result(Slot::B)).unwrap(), b.given(Slot::B));
}

#[test]
fn a_stale_result_is_replaced_and_the_file_of_somebody_else_is_kept() {
    let b = Bench::new();
    let good = String::from_utf8(b.given(Slot::A)).unwrap();
    let table = good
        .lines()
        .find(|l| l.starts_with("sha256 table"))
        .unwrap();
    let zeros = format!("sha256 table {}", "0".repeat(64));
    let stale = [
        good.replace(table, &zeros),
        good[..good.len() - 2].to_owned(),
        good.replace("\noption net=A\n", "\noption net=?\n"),
        String::from_utf8(b.given(Slot::B)).unwrap(),
    ];
    let kept = [
        "minutes of a meeting\n".to_owned(),
        good.replace("result/1", "result/2")
            .replace("option net=A\n", ""),
    ];
    let of_a = || Setup {
        slots: vec![Slot::A],
        ..b.setup()
    };
    let path = b.result(Slot::A);
    for text in stale {
        fs::write(&path, &text).unwrap();
        let reports = Bench::reports(of_a());
        assert_eq!(short(&reports), ["A+", "A FAIL", "end"], "{text}");
        assert_eq!(fs::read(&path).unwrap(), b.given(Slot::A));
    }
    let not_saved = "end, A not saved: another file has the name tx-100-A.result.txt";
    for text in kept {
        fs::write(&path, &text).unwrap();
        let reports = Bench::reports(of_a());
        assert_eq!(short(&reports), ["A+", "A FAIL", not_saved], "{text}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
    // a link, here to a stale result
    fs::remove_file(&path).unwrap();
    let elsewhere = b.stand_in.path("B");
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
    let reports = Bench::reports(of_a());
    assert_eq!(short(&reports), ["A+", "A FAIL", not_saved]);
    assert_eq!(fs::read_link(&path).unwrap(), elsewhere);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(short(&Bench::reports(of_a())), ["A+", "A FAIL", not_saved]);
    assert_eq!(b.left(), (vec![THREE[0].to_owned()], 0));
}

#[test]
fn a_file_that_comes_during_the_run_is_kept() {
    let b = Bench::new();
    let path = b.result(Slot::A);
    let body = format!("echo mine > '{}'; {RIGHT}", path.display());
    b.stand_in.does(&body);
    let of_a = || Setup {
        slots: vec![Slot::A],
        ..b.setup()
    };
    let not_saved = "end, A not saved: another file has the name tx-100-A.result.txt";
    // under a free name, then in the place of a stale one
    for before in [None, Some(b.given(Slot::B))] {
        let _ = fs::remove_file(&path);
        if let Some(text) = before {
            fs::write(&path, text).unwrap();
        }
        assert_eq!(short(&Bench::reports(of_a())), ["A+", "A FAIL", not_saved]);
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
        assert_eq!(b.left(), (vec![THREE[0].to_owned()], 0));
    }
    // the same result, made by another viewer
    fs::remove_file(&path).unwrap();
    b.stand_in
        .does(&format!("cp \"$here/$run\" '{}'; {RIGHT}", path.display()));
    let reports = Bench::reports(of_a());
    assert_eq!(short(&reports), ["A+", "A FAIL", "end"]);
    assert_eq!(b.left(), (vec![THREE[0].to_owned()], 0));
}

#[test]
fn a_run_without_a_result_says_why() {
    let b = Bench::new();
    let of_a = || Setup {
        slots: vec![Slot::A],
        ..b.setup()
    };
    for (body, why) in [
        (
            "echo ERROR option --result unknown; exit 2",
            "ERROR option --result unknown",
        ),
        ("exit 2", "it wrote no result (exit status: 2)"),
        (
            r#"head -c 200 "$here/A" > "$result"; echo cut off"#,
            "cut off",
        ),
        (r#"cp "$here/B" "$result"; echo of B"#, "of B"),
        (
            r#"sed 's/^sha256 capture .*/sha256 capture none/' "$here/A" > "$result"; echo unread"#,
            "unread",
        ),
        (
            r#"sed 's/result\/1/result\/2/; /^option/d' "$here/A" > "$result""#,
            "form 2 of the result does not tell this viewer which network was judged",
        ),
    ] {
        b.stand_in.does(body);
        let want = ["A+".to_owned(), format!("A none: {why}"), "end".to_owned()];
        assert_eq!(short(&Bench::reports(of_a())), want);
        assert_eq!(b.left(), (vec![], 0));
    }
    let no_program = Setup {
        program: "/nowhere/scope-analyze".into(),
        ..of_a()
    };
    let reports = short(&Bench::reports(no_program));
    assert!(reports[1].starts_with("A none: cannot start scope-analyze"));
}

#[test]
fn a_recording_that_changed_since_it_was_opened_gets_no_result() {
    let b = Bench::new();
    let sums = r#"
sum=$(sha256sum "$file" 2>/dev/null || shasum -a 256 "$file")
sed "s/^sha256 capture .*/sha256 capture ${sum%% *}/" "$here/A" > "$result""#;
    let recording = b.inputs.recording().to_owned();
    b.stand_in
        .does(&format!("file='{}'{sums}", recording.display()));
    let of_a = || Setup {
        slots: vec![Slot::A],
        ..b.setup()
    };
    assert_eq!(short(&Bench::reports(of_a())), ["A+", "A FAIL", "end"]);
    fs::remove_file(b.result(Slot::A)).unwrap();
    let mut bytes = fs::read(&recording).unwrap();
    bytes.push(0);
    fs::write(&recording, bytes).unwrap();
    let why = "A none: the files changed since they were opened";
    assert_eq!(short(&Bench::reports(of_a())), ["A+", why, "end"]);
    assert_eq!(b.left(), (vec![], 0));
}

#[test]
fn a_result_that_cannot_be_stored_is_shown_all_the_same() {
    let b = Bench::new();
    let mode = |mode| {
        let permissions = fs::Permissions::from_mode(mode);
        fs::set_permissions(b.dir.path(), permissions).unwrap();
    };
    mode(0o555);
    if File::create_new(b.dir.path().join("as root")).is_ok() {
        mode(0o755);
        return;
    }
    let reports = Bench::reports(b.setup());
    mode(0o755);
    let said = short(&reports);
    assert_eq!(said.len(), 7);
    assert!(said[6].starts_with("end, A not saved: "), "{said:?}");
    assert_eq!(b.left(), (vec![], 0));
}

#[test]
fn one_run_without_a_result_keeps_none_of_the_others_back() {
    let b = Bench::new();
    b.stand_in.does(&format!(
        "[ $run != B ] || {{ echo none; exit 2; }}; {RIGHT}"
    ));
    let want = [
        "A+",
        "A FAIL",
        "B+",
        "B none: none",
        "Ab+",
        "Ab FAIL",
        "end",
    ];
    assert_eq!(short(&Bench::reports(b.setup())), want);
    let (there, _) = b.left();
    assert_eq!(there, [THREE[0], THREE[1]]);
}

#[test]
fn a_job_dropped_in_any_run_leaves_no_file_and_no_process() {
    for (n, run) in ["A", "B", "AB"].into_iter().enumerate() {
        let b = Bench::new();
        b.stand_in.does(&format!(
            r#"[ $run != {run} ] || {{ echo $$ > "$here/pid"; sleep 60; }}; {RIGHT}"#
        ));
        let job = Job::start(b.setup());
        let pid = b.stand_in.process("pid");
        assert_eq!(b.left().0, [""; 0], "nothing before the end of all runs");
        drop(job);
        until("end of the program", || !runs(pid));
        thread::sleep(3 * POLL);
        assert_eq!(b.left(), (vec![], 0), "{run}");
        assert_eq!(b.stand_in.runs().len(), n + 1, "no other run began");
    }
}

#[test]
fn a_job_is_cancelled_until_its_results_have_their_names() {
    let b = Bench::new();
    let (at_rename, go_on) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let held = (Arc::clone(&at_rename), Arc::clone(&go_on));
    let (left, over) = mpsc::channel::<()>();
    let setup = Setup {
        before_rename: Box::new(move || {
            // told when the thread has gone
            let _ = &left;
            held.0.store(true, Ordering::SeqCst);
            until("word to go on", || held.1.load(Ordering::SeqCst));
        }),
        ..b.setup()
    };
    let job = Job::start(setup);
    until("the rename", || at_rename.load(Ordering::SeqCst));
    assert_eq!(b.left().0.len(), 3, "the hidden files");
    assert!(job.cancel());
    assert_eq!(b.left(), (vec![], 0));
    go_on.store(true, Ordering::SeqCst);
    let gone = over.recv_timeout(LIMIT);
    assert_eq!(gone, Err(mpsc::RecvTimeoutError::Disconnected));
    assert_eq!(b.left(), (vec![], 0));
    assert_eq!(job.report(), None);

    // too late: they stay, and the reports come
    let job = Job::start(b.setup());
    until("the results", || lock(&job.state).stored);
    assert!(!job.cancel());
    let reports: Vec<_> = std::iter::from_fn(|| job.reports.recv_timeout(LIMIT).ok()).collect();
    assert_eq!(reports.last(), Some(&Report::End(vec![])));
    assert_eq!(b.left(), (THREE.map(str::to_owned).to_vec(), 0));
}

#[test]
fn every_report_wakes_the_window() {
    let b = Bench::new();
    let count = Arc::new(AtomicU32::new(0));
    let woken = Arc::clone(&count);
    let setup = Setup {
        wake: Box::new(move || {
            woken.fetch_add(1, Ordering::SeqCst);
        }),
        ..b.setup()
    };
    let n = Bench::reports(setup).len();
    until("last call", || count.load(Ordering::SeqCst) as usize == n);
}
