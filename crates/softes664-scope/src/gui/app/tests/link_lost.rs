// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A capture as it lies, in the window: a lost link with its words and its text, and the name of the
//! capture.

use scope_core::model::{Fact, FactKind, LinkLoss, Net};

use super::*;
use crate::gui::judge::states::Capture;
use crate::test_data::recording;

const MS: i64 = 1_000_000;
/// The chip of the losses.
const CHIP: &str = "A: link lost 2 times";

/// Four periods of the schedule without a fault, recorded and read as a user opens them, A without its
/// frames that start from 105 to 112 ms and from `end` on.
fn good_capture(end: i64) -> Run {
    let mut capture = Capture::new(4, Vec::new());
    let a = &mut capture.frames[0];
    let start = a[0].t_ns;
    let kept = |t: i64| t < end && !(105 * MS..112 * MS).contains(&t);
    a.retain(|p| kept(p.t_ns - start));
    let dir = tempfile::tempdir().expect("a temporary folder");
    let files = capture.write(dir.path());
    scope_file::open(&files.path("-A.pcapng")).expect("the capture opens")
}

/// The window on the good capture, whose A lacks the frames from 105 to 112 ms, and those from 290 ms
/// on when it `stops`; its link was lost there. All rows open.
pub(super) fn window(stops: bool) -> Window {
    let end = if stops { 290 * MS } else { i64::MAX };
    let mut run = good_capture(end);
    let a = &mut run.channels[0];
    let after = a.frames.partition_point(|f| f.t_ns < 105 * MS);
    let loss = |from: usize, to: Option<usize>| LinkLoss {
        from_ns: Some(a.frames[from].t_ns),
        to_ns: to.map(|i| a.frames[i].t_ns),
        n: 1,
    };
    let middle = loss(after - 1, Some(after));
    let last = loss(a.frames.len() - 1, None);
    a.link_losses = vec![middle, last];
    let lost = FactKind::LinkLost { n: 2 };
    run.facts.push(Fact::of_net(lost, Some(Net::A)));
    let opened = Some((PathBuf::from("lost.scope.pcapng"), run));
    let mut w = Window::started(opened, &Start::default());
    w.app.open = vec![true; 2];
    w.pass(vec![]);
    w
}

/// Shows the part of the run from `from` to `to` ms.
fn show(w: &mut Window, from: i64, to: i64) {
    w.app.set_view(ViewWindow {
        v0_ns: from * MS,
        span_ns: (to - from) * MS,
    });
    w.pass(vec![]);
}

/// Every text painted last that has `part` in it.
fn texts(w: &Window, part: &str) -> Vec<String> {
    let shapes = w.painted().into_iter().filter_map(|s| match s {
        egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
        _ => None,
    });
    shapes.filter(|t| t.contains(part)).collect()
}

/// The text that the pointer resting at `p` brings up.
fn text_at(w: &mut Window, p: Pos2) -> Vec<String> {
    w.hover(p);
    // longer than egui waits before it shows one
    for _ in 0..60 {
        w.pass(vec![]);
    }
    texts(w, "Link of network")
}

#[test]
fn the_pointer_on_a_lost_link_tells_when() {
    let mut w = window(false);
    show(&mut w, 98, 118);
    assert_eq!(texts(&w, "link lost"), [CHIP, "link lost"]);
    let on = w.x_of(109 * MS);
    let want = "Link of network A lost once between 104.000 ms and 112.000 ms";
    for row in [RowKind::Channel(0), RowKind::Vl(0, 1)] {
        let y = w.row_y(row);
        assert_eq!(text_at(&mut w, Pos2::new(on, y)), [want], "{row:?}");
    }
    let nothing = [
        // the other network, and beside the area
        Pos2::new(on, w.row_y(RowKind::Channel(1))),
        Pos2::new(w.x_of(102 * MS), w.row_y(RowKind::Channel(0))),
        // the label column
        Pos2::new(60.0, w.row_y(RowKind::Channel(0))),
    ];
    for p in nothing {
        assert_eq!(text_at(&mut w, p), [] as [&str; 0], "{p}");
    }
}

#[test]
fn a_link_lost_after_the_last_frame_has_the_same_words() {
    let mut w = window(true);
    show(&mut w, 284, 304);
    assert_eq!(texts(&w, "link lost"), [CHIP, "link lost"]);
}

/// Without a lost link a network that has no more frames is no matter: nothing marks the place.
#[test]
fn a_network_that_ends_first_has_no_area() {
    let run = good_capture(290 * MS);
    let opened = Some((PathBuf::from("cut.scope.pcapng"), run));
    let mut w = Window::started(opened, &Start::default());
    show(&mut w, 284, 304);
    let hatched = |s: &&egui::Shape| matches!(s, egui::Shape::Rect(r) if r.fill == pal::NO_FRAMES);
    assert!(!w.painted().iter().any(hatched));
    assert_eq!(texts(&w, "no frames"), [] as [&str; 0]);
}

#[test]
fn an_open_recording_has_the_name_of_its_capture() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("the file");
        path
    };
    let a = file("run-A.pcapng", &recording("cap0", 3));
    let b = file("run-B.pcapng.failed", &recording("cap1", 3));
    let mut w = Window::started(None, &Start::default());
    for path in [&a, &b] {
        w.app.open_path(path);
        let doc = w.app.doc.as_ref().expect("a run");
        assert_eq!(
            doc.run.channels.iter().map(|c| c.net).collect::<Vec<_>>(),
            [Some(Net::A), Some(Net::B)]
        );
        assert_eq!(doc.name, "run");
        let title = format!("softes664-scope: {}", dir.path().join("run").display());
        assert_eq!(doc.title, title);
        assert_eq!(window_title(Some(path)), title);
    }
    // a file of another kind keeps its own, whatever it is called
    let other = file(
        "other-A.pcapng",
        &std::fs::read(sabre().0).expect("the sample"),
    );
    w.app.open_path(&other);
    assert_eq!(w.app.doc.as_ref().expect("a run").name, "other-A.pcapng");
}
