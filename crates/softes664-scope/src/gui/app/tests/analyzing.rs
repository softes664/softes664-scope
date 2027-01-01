// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer started by the window, a script in its place.

use std::fs;
use std::time::{Duration, SystemTime};

use scope_core::model::Net;
use tempfile::TempDir;

use super::*;
use crate::analyzer::tests::{RIGHT, StandIn, runs, until, use_program};
use crate::gui::chooser::tests::StandIn as Screen;
use crate::gui::judge::{real, states};
use crate::gui::timeline::Look;

/// Goes on when the file `go` is there.
const HELD: &str = r#"while [ ! -e "$here/go" ]; do sleep 0.01; done"#;

/// The viewer on a capture of `state` without its results, and the stand-in that gives them.
struct Bench {
    w: Window,
    stand_in: StandIn,
    recording: PathBuf,
    dir: TempDir,
}

impl Bench {
    /// The stand-in does `body`; `None`: there is no program.
    fn new(state: &str, body: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (stand_in, recording) = StandIn::with_capture(state, dir.path());
        body.inspect(|b| stand_in.does(b));
        use_program(body.map(|_| stand_in.program()).as_deref());
        Self {
            w: window(&recording),
            stand_in,
            recording,
            dir,
        }
    }

    /// Lets a held stand-in go on.
    fn go(&self) {
        fs::write(self.stand_in.path("go"), "").unwrap();
    }

    fn result(&self, run: &str) -> PathBuf {
        self.dir.path().join(format!("tx-100-{run}.result.txt"))
    }

    fn results(&self) -> Vec<bool> {
        ["A", "B", "AB"].map(|r| self.result(r).exists()).to_vec()
    }
}

fn window(recording: &Path) -> Window {
    let run = scope_file::open(recording).unwrap();
    Window::started(Some((recording.to_owned(), run)), &Start::default())
}

impl Window {
    /// Draws until `is` holds.
    fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) {
        until(what, || {
            self.pass(vec![]);
            is(self)
        });
    }

    /// Draws until no run goes on any more.
    fn until_over(&mut self) {
        self.until("end of the runs", |w| !w.shows("Cancel"));
    }

    fn texts(&self, texts: &[&str]) {
        for text in texts {
            assert!(self.shows(text), "{text:?} is not shown");
        }
    }

    /// Whether the run of network A goes on.
    fn running(&self) -> bool {
        let chips = self.doc().chips.iter();
        chips.take(1).any(|c| c.since.is_some())
    }
}

/// The states of the runs that `tools/render-result.sh` draws.
pub(super) const STATES: [&str; 5] = [
    "running",
    "one-ready",
    "no-result",
    "not-installed",
    "no-table",
];

/// A capture in one of [`STATES`] in `folder`, with the stand-in that brings the viewer to it: its file
/// `there` appears once it has. `None` for another state.
pub(super) fn in_state(state: &str, folder: &Path) -> Option<(StandIn, PathBuf)> {
    if !STATES.contains(&state) {
        return None;
    }
    let (stand_in, recording) = StandIn::with_capture("fail", folder);
    let there = r#"touch "$here/there""#;
    stand_in.does(&match state {
        "one-ready" => format!("[ $run = A ] || {{ {there}; {HELD}; }}; {RIGHT}"),
        "no-result" => format!("{there}; echo 'ERROR option --result unknown'; exit 2"),
        _ => format!("{there}; {HELD}"),
    });
    use_program(Some(&stand_in.program()));
    if matches!(state, "not-installed" | "no-table") {
        use_program(None);
        fs::write(stand_in.path("there"), "").unwrap();
    }
    if state == "no-table" {
        fs::remove_file(folder.join("tx-100.table.bin")).unwrap();
    }
    Some((stand_in, recording))
}

const FOUND: [&str; 3] = [
    "Network A: FAIL, 17 faults",
    "Network B: PASS",
    "A and B compared: FAIL, 2 faults",
];

#[test]
fn a_capture_without_results_is_judged_by_itself() {
    let mut b = Bench::new("fail", Some(&format!("{HELD}; {RIGHT}")));
    let w = &mut b.w;
    let wrong = w.frame(Net::A, states::WRONG_TTL);
    let late = w.frame(Net::A, states::LATE);
    assert_eq!((w.look(wrong), w.look(late)), (Look::Normal, Look::Normal));
    w.until("the first run", Window::running);
    w.texts(&["Network B: waits", "A and B compared: waits", "Cancel"]);
    fs::write(b.stand_in.path("go"), "").unwrap();
    w.until_over();
    w.texts(&FOUND);
    w.texts(&["Faults"]);
    assert_eq!((w.look(wrong), w.look(late)), (Look::Red, Look::Normal));
    assert!(w.shows("Faults found by the analyzer") || w.doc().reasons.open);
    assert_eq!(b.results(), [true; 3]);

    // they are there now: nothing is run
    let n = b.stand_in.runs().len();
    let mut w = window(&b.recording);
    w.pass(vec![]);
    w.texts(&FOUND);
    assert_eq!(b.stand_in.runs().len(), n);
}

#[test]
fn a_running_run_is_drawn_once_a_second() {
    let mut b = Bench::new("fail", Some(&format!("{HELD}; {RIGHT}")));
    b.w.until("the first run", Window::running);
    for _ in 0..5 {
        b.w.pass(vec![]);
    }
    b.w.pass(vec![]);
    let wait = b.w.wait;
    assert!(
        wait <= Duration::from_millis(1030) && !wait.is_zero(),
        "{wait:?}"
    );
    // one of them: this thread may sleep over the first
    b.w.until("a second", |w| {
        w.running() && !w.shows("Network A: running 0:00")
    });
    b.go();
    b.w.until_over();
    for _ in 0..30 {
        b.w.pass(vec![]);
    }
    assert_eq!(b.w.wait, Duration::MAX);
}

#[test]
fn what_the_user_does_meanwhile_stays_when_a_result_comes() {
    let body = format!("[ $run = A ] || {{ {HELD}; }}; {RIGHT}");
    let mut b = Bench::new("fail", Some(&body));
    let w = &mut b.w;
    w.until("the first result", |w| w.shows(FOUND[0]));
    assert!(w.doc().reasons.open, "the list opens by itself");
    let line = "12 ×  time to live is not that of the table  IPV4-005";
    w.press(line);
    w.press("Network A, VL 17, SN 5, at 42.000 ms: found 64, expected 1");
    for _ in 0..60 {
        w.pass(vec![]);
    }
    let at = |w: &Window| (w.app.view, w.app.selected, w.doc().reasons.list.row_count());
    let before = at(w);
    assert!(before.1.is_some());
    fs::write(b.stand_in.path("go"), "").unwrap();
    w.until_over();
    let after = at(w);
    assert_eq!((before.0, before.1), (after.0, after.1));
    // the places of the opened code are still there, those of the comparison have come below
    assert!(after.2 > before.2);
    assert!(w.shows("Network A, VL 17, SN 5, at 42.000 ms: found 64, expected 1"));
}

#[test]
fn a_list_that_the_user_closed_stays_closed() {
    let body = format!("[ $run = A ] || {{ {HELD}; }}; {RIGHT}");
    let mut b = Bench::new("fail", Some(&body));
    b.w.until("the first result", |w| w.shows(FOUND[0]));
    b.w.press("Faults");
    assert!(!b.w.doc().reasons.open);
    b.go();
    b.w.until_over();
    b.w.texts(&FOUND);
    assert!(!b.w.doc().reasons.open);
}

/// All that is on the screen: the labels with their places, and what is painted.
fn screen(w: &mut Window) -> (Vec<(String, Rect)>, Vec<String>) {
    w.pass(vec![Event::PointerGone]);
    for _ in 0..30 {
        w.pass(vec![]);
    }
    let tree = w.tree.as_ref().unwrap();
    let labels = tree.nodes.iter().filter_map(|(_, n)| {
        let at = n.bounds()?;
        let at = [at.x0, at.y0, at.x1, at.y1].map(|x| x as f32);
        let at = Rect::from_min_max(Pos2::new(at[0], at[1]), Pos2::new(at[2], at[3]));
        Some((n.label()?.to_owned(), at))
    });
    let painted = w.painted().into_iter().map(|s| match s {
        // not where its letters lie in the font's picture, which is another one in every window
        egui::Shape::Text(t) => {
            let colours = t.galley.job.sections.iter().map(|s| s.format.color);
            let colours: Vec<_> = colours.collect();
            format!(
                "{} {:?} {:?} {colours:?}",
                t.galley.text(),
                t.pos,
                t.fallback_color
            )
        }
        s => format!("{s:?}"),
    });
    (labels.collect(), painted.collect())
}

/// The viewer on `recording`, whose analysis never ran.
fn never_analyzed(recording: &Path) -> Window {
    let mut w = Window::started(None, &Start::default());
    w.app.open_path(recording);
    w.app.doc.as_mut().unwrap().analysis.due = false;
    w.pass(vec![]);
    w
}

/// A first frame that came late has its time in the table before 0. Without the result the axis begins
/// at 0 again, and the window with it, also when it stood or moved before 0.
#[test]
fn a_cancel_brings_the_window_back_to_the_frames() {
    const LATE_NS: i64 = 100_000;
    let dir = tempfile::tempdir().unwrap();
    let recording = states::first_late(dir.path(), LATE_NS);
    let stand_in = StandIn::with_results_of(&recording);
    stand_in.does(&format!("[ $run = A ] || {{ {HELD}; }}; {RIGHT}"));
    use_program(Some(&stand_in.program()));
    let mut w = window(&recording);
    w.until("the first result", |w| w.shows("Network A: PASS"));
    assert_eq!(w.doc().index.bounds.0, -LATE_NS);
    let view = ViewWindow {
        v0_ns: -LATE_NS,
        span_ns: LATE_NS / 2,
    };
    w.app.set_view(view);
    w.app.tween = Some(reveal::Tween {
        from_v0: view.v0_ns,
        to_v0: view.v0_ns + 1_000,
        start: w.time,
    });
    w.press("Cancel");
    fs::write(stand_in.path("go"), "").unwrap();
    assert_eq!(w.doc().index.bounds.0, 0);
    assert_eq!(w.app.tween, None);
    assert_eq!(w.app.view, ViewWindow { v0_ns: 0, ..view });
}

/// Every file in the folder of the capture, with its bytes.
fn files(b: &Bench) -> Vec<(PathBuf, Vec<u8>)> {
    let paths = fs::read_dir(b.dir.path()).unwrap();
    let mut files: Vec<_> = paths
        .map(|f| f.unwrap().path())
        .map(|p| (p.clone(), fs::read(p).unwrap()))
        .collect();
    files.sort();
    files
}

/// Cancels the job in the run `run`; `there` are the results that lie there before, each with that of the run
/// whose bytes it has.
fn cancelled_in(run: &str, there: &[(&str, &str)]) {
    let mut b = Bench::new("fail", None);
    for (of, bytes_of) in there {
        fs::copy(b.stand_in.path(bytes_of), b.result(of)).unwrap();
    }
    let before = files(&b);
    let at_opening = screen(&mut never_analyzed(&b.recording));

    let held = format!(r#"[ $run != {run} ] || {{ echo $$ > "$here/pid"; {HELD}; }}; {RIGHT}"#);
    b.stand_in.does(&held);
    use_program(Some(&b.stand_in.program()));
    let ran = b.stand_in.runs().len();
    b.w = window(&b.recording);
    let pid = b.stand_in.process("pid");
    let ready = b.stand_in.runs().len() - ran - 1;
    b.w.until("the results before", |w| {
        w.doc().results.shown().count() == ready + there.iter().filter(|(a, b)| a == b).count()
    });
    assert_eq!(files(&b), before, "nothing is stored while a run goes on");
    b.w.press("Cancel");
    until("end of the program", || !runs(pid));
    b.go();
    std::thread::sleep(Duration::from_millis(50));
    let now = screen(&mut b.w);
    assert_eq!(now.0, at_opening.0, "{run}");
    for (now, at_opening) in now.1.iter().zip(&at_opening.1) {
        assert_eq!(now, at_opening, "{run}");
    }
    assert_eq!(now.1.len(), at_opening.1.len(), "{run}");
    assert_eq!(files(&b), before, "{run}");
}

#[test]
fn a_cancelled_analysis_is_as_if_it_never_ran() {
    for run in ["A", "B", "AB"] {
        cancelled_in(run, &[]);
    }
}

#[test]
fn a_result_from_before_survives_a_cancel() {
    // under the name of that of B one of another run
    for run in ["B", "AB"] {
        cancelled_in(run, &[("A", "A"), ("B", "A")]);
    }
    // it has no fault, so the list that those of A opened is closed again
    for run in ["A", "AB"] {
        cancelled_in(run, &[("B", "B")]);
    }
}

#[test]
fn after_a_cancel_the_capture_is_analyzed_when_it_is_opened_again() {
    let mut b = Bench::new("fail", Some(&format!("{HELD}; {RIGHT}")));
    b.w.until("the first run", Window::running);
    b.w.press("Cancel");
    assert!(!b.w.doc().has_analyzer());
    b.go();
    b.w.app.open_path(&b.recording);
    b.w.pass(vec![]);
    b.w.until_over();
    b.w.texts(&FOUND);
    assert_eq!(b.results(), [true; 3]);
}

#[test]
fn a_failed_run_says_so_and_its_cause_is_under_the_pointer() {
    let body = r#"echo "no room on the disk"; exit 2"#;
    let mut b = Bench::new("fail", Some(body));
    b.w.until_over();
    assert!(!b.w.doc().has_analyzer());
    b.w.texts(&["Analyzer gave no result"]);
    let (_, hint) = b.w.doc().analysis.why_none().unwrap();
    assert_eq!(hint.lines().next(), Some("Network A: no room on the disk"));
    // one of them
    b.stand_in
        .does(&format!("[ $run = B ] || {{ {body}; }}; {RIGHT}"));
    b.w = window(&b.recording);
    b.w.until_over();
    b.w.texts(&[
        "Network A: analyzer gave no result",
        "Network B: PASS",
        "A and B compared: analyzer gave no result",
    ]);
    assert_eq!(b.w.doc().chips[0].hint, "no room on the disk");
    assert_eq!(b.results(), [false, true, false]);
}

#[test]
fn a_result_that_is_not_saved_says_so_under_the_pointer() {
    let mut b = Bench::new("fail", Some(&format!("{HELD}; {RIGHT}")));
    b.w.until("the first run", Window::running);
    fs::write(b.result("A"), "minutes of a meeting").unwrap();
    b.go();
    b.w.until_over();
    b.w.texts(&FOUND);
    let not_saved = "not saved: another file has the name tx-100-A.result.txt";
    let last = |i: usize| b.w.doc().chips[i].hint.lines().last().unwrap().to_owned();
    assert_eq!(last(0), not_saved);
    assert_ne!(last(1), not_saved);
}

#[test]
fn without_the_program_the_viewer_says_so() {
    let mut b = Bench::new("fail", None);
    assert!(!b.w.doc().has_analyzer());
    b.w.texts(&["Analyzer not installed"]);
    let (_, hint) = b.w.doc().analysis.why_none().unwrap();
    assert_eq!(hint, "put scope-analyze into /opt/scope");
    // a result that is there is shown
    fs::copy(b.stand_in.path("A"), b.result("A")).unwrap();
    b.w = window(&b.recording);
    b.w.texts(&[FOUND[0], "Analyzer not installed"]);
    assert_eq!(b.w.doc().chips.len(), 1);
    // installed meanwhile
    use_program(Some(&b.stand_in.program()));
    b.w = window(&b.recording);
    b.w.until_over();
    b.w.texts(&FOUND);
    assert!(!b.w.shows("Analyzer not installed"));
}

#[test]
fn another_file_ends_the_runs_of_the_first() {
    let body = format!(r#"echo $$ > "$here/pid"; {HELD}; {RIGHT}"#);
    let mut b = Bench::new("fail", Some(&body));
    let pid = b.stand_in.process("pid");
    let (path, _) = sabre();
    b.w.app.open_path(&path);
    until("end of the program", || !runs(pid));
    b.go();
    for _ in 0..20 {
        b.w.pass(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!b.w.shows(FOUND[0]) && !b.w.doc().has_analyzer());
    assert_eq!(b.results(), [false; 3]);
}

#[test]
fn the_end_of_the_window_ends_the_runs() {
    for by_drop in [true, false] {
        // the result of A is ready
        let body = format!(r#"[ $run = A ] || {{ echo $$ > "$here/pid"; {HELD}; }}; {RIGHT}"#);
        let mut b = Bench::new("fail", Some(&body));
        let pid = b.stand_in.process("pid");
        if by_drop {
            drop(b.w);
        } else {
            // Cmd-Q on macOS ends the program without dropping the app
            eframe::App::on_exit(&mut b.w.app);
        }
        until("end of the program", || !runs(pid));
        let left = ["A", "B", "AB"].map(|r| b.dir.path().join(format!("tx-100-{r}.result.txt")));
        assert_eq!(left.map(|r| r.exists()), [false; 3]);
    }
}

/// The viewer on a capture without a table, whose choosers are on `Screen`.
fn without_table() -> (Bench, Screen, Vec<u8>) {
    let mut b = Bench::new("fail", Some(RIGHT));
    b.w.until_over();
    for run in ["A", "B", "AB"] {
        fs::remove_file(b.result(run)).unwrap();
    }
    let table = b.dir.path().join("tx-100.table.bin");
    let bytes = fs::read(&table).unwrap();
    fs::remove_file(table).unwrap();
    b.w = window(&b.recording);
    let screen = Screen::default();
    b.w.app.chooser = screen.chooser();
    (b, screen, bytes)
}

const CHOOSE: &str = "Choose table…";

#[test]
fn a_capture_without_a_table_gets_the_chosen_one() {
    let (mut b, screen, bytes) = without_table();
    assert!(!b.w.doc().has_analyzer());
    // no word on its VLs, whose rows are there
    assert!(b.w.painted_text("VL 17").is_some() && b.w.painted_text("not in the table").is_none());
    let other = tempfile::tempdir().unwrap();
    let chosen = other.path().join("a table");
    // none chosen
    b.w.press(CHOOSE);
    assert_eq!(screen.shown(), [What::TableOfCapture]);
    screen.choose(None);
    b.w.pass(vec![]);
    b.w.texts(&[CHOOSE]);
    // no table
    fs::write(&chosen, "minutes of a meeting").unwrap();
    b.w.press(CHOOSE);
    screen.choose(Some(&chosen));
    b.w.pass(vec![]);
    b.w.pass(vec![]);
    b.w.texts(&["No table in this file", CHOOSE]);
    assert!(b.w.run().table.is_none());
    // a table
    fs::write(&chosen, &bytes).unwrap();
    b.w.press(CHOOSE);
    screen.choose(Some(&chosen));
    b.w.until_over();
    b.w.until("the results", |w| w.shows(FOUND[2]));
    assert!(b.w.run().table.is_some());
    let table = b.dir.path().join("tx-100.table.bin");
    assert_eq!(fs::read(table).unwrap(), bytes);
}

#[test]
fn a_chosen_table_replaces_none_and_is_for_the_capture_it_was_chosen_for() {
    let (mut b, screen, bytes) = without_table();
    let other = tempfile::tempdir().unwrap();
    let chosen = other.path().join("a table");
    fs::write(&chosen, &bytes).unwrap();
    let table = b.dir.path().join("tx-100.table.bin");
    // one came meanwhile
    b.w.press(CHOOSE);
    fs::write(&table, "another one").unwrap();
    screen.choose(Some(&chosen));
    b.w.pass(vec![]);
    b.w.pass(vec![]);
    b.w.texts(&["Table not saved"]);
    assert_eq!(fs::read(&table).unwrap(), b"another one");
    fs::remove_file(&table).unwrap();
    // another capture was opened meanwhile, or this one again
    for path in [&sabre().0, &b.recording] {
        b.w = window(&b.recording);
        b.w.app.chooser = screen.chooser();
        b.w.press(CHOOSE);
        b.w.app.open_path(path);
        screen.choose(Some(&chosen));
        b.w.pass(vec![]);
        b.w.pass(vec![]);
        assert!(!table.exists());
    }
}

#[test]
fn a_table_that_the_viewer_cannot_read_is_the_analyzers_to_judge() {
    let (mut b, _, _) = without_table();
    fs::write(b.dir.path().join("tx-100.table.bin"), "no table").unwrap();
    b.stand_in.does("echo ERROR table; exit 2");
    let before = b.stand_in.runs().len();
    b.w = window(&b.recording);
    b.w.until_over();
    assert_eq!(b.stand_in.runs().len(), before + 3);
    b.w.texts(&["Analyzer gave no result"]);
    assert!(!b.w.shows(CHOOSE));
}

/// The analyzer itself, whose program the variable names.
const REAL: &str = "SCOPE_REAL_ANALYZER";

/// When each result of the capture in `dir` was written.
fn written(dir: &Path) -> [SystemTime; 3] {
    ["A", "B", "AB"].map(|run| {
        let result = dir.join(format!("tx-100-{run}.result.txt"));
        fs::metadata(result).unwrap().modified().unwrap()
    })
}

#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_files_of_the_analyzer_come_by_themselves() {
    let program = std::env::var_os(REAL).unwrap_or_else(|| panic!("{REAL} names no analyzer"));
    let program = fs::canonicalize(program).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut capture = states::Capture::new(4, Vec::new());
    capture.set_ttl(Net::B, (17, 5), 64);
    let recording = capture.write(dir.path()).path("-A.pcapng");
    use_program(Some(&program));
    let mut w = window(&recording);
    w.until_over();
    w.texts(&["Network A: PASS"]);
    let verdicts = |w: &Window| {
        w.doc()
            .chips
            .iter()
            .map(|c| c.text.clone())
            .collect::<Vec<_>>()
    };
    let found = verdicts(&w);
    assert!(found[1].starts_with("Network B: FAIL, "), "{found:?}");
    assert!(
        found[2].starts_with("A and B compared: FAIL, "),
        "{found:?}"
    );
    assert_eq!(w.look(w.frame(Net::B, (17, 5))), Look::Red);
    real::every_entry_has_its_frame(w.run(), &w.doc().results);
    let before = written(dir.path());
    // a second opening finds them
    let w = window(&recording);
    assert!(!w.shows("Cancel"));
    assert_eq!((verdicts(&w), written(dir.path())), (found, before));

    // the low byte of the format version, which the sum of the table does not cover
    capture.table[5] = 5;
    a_table_of_version_5_cannot_be_used(&capture);
}

/// The window on `capture`, whose table has format version 5, while the analyzer itself is in use.
fn a_table_of_version_5_cannot_be_used(capture: &states::Capture) {
    let dir = tempfile::tempdir().unwrap();
    let recording = capture.write(dir.path()).path("-A.pcapng");
    let is_told = |w: &Window| {
        w.texts(&[
            "Network A: file cannot be used",
            "Network B: file cannot be used",
            "A and B compared: file cannot be used",
        ]);
        for chip in &w.doc().chips {
            let hint: Vec<_> = chip.hint.lines().take(2).collect();
            let expected = [
                "format version of the table is not 6",
                "ERROR table format_version 5, expected 6",
            ];
            assert_eq!(hint, expected, "{}", chip.text);
        }
        assert_eq!(w.run().channels.len(), 2);
        for (c, channel) in w.run().channels.iter().enumerate() {
            assert!(!channel.frames.is_empty() && !channel.vls.is_empty());
            assert!(w.doc().results.layer(c).is_none(), "a schedule");
        }
    };
    let mut w = window(&recording);
    w.until_over();
    is_told(&w);
    let before = written(dir.path());
    let w = window(&recording);
    assert!(!w.shows("Cancel"));
    is_told(&w);
    assert_eq!(written(dir.path()), before);
}
