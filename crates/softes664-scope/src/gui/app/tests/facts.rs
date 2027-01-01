// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A recording without a result in the window: its frames and its facts, and no word of a judgement.

use scope_core::model::{Fact, FactKind, FrameKind, Net, Proto, Unparsed};

use super::*;
use crate::analyzer::tests::use_program;
use crate::gui::judge::states::Capture;
use crate::gui::{details, summary};

/// Words that only a judgement has.
const JUDGING: [&str; 6] = ["slot", "late", "jitter", "warning", "fault", "missing"];

/// The viewer on a capture of A and B with a table and without a result, one frame of it late and one
/// not there; no analyzer is installed. `change` is made to the run first.
fn opened(change: impl FnOnce(&mut Run)) -> Window {
    use_program(None);
    let dir = tempfile::tempdir().unwrap();
    let mut capture = Capture::new(4, Vec::new());
    let late = capture.index(Net::A, 18, 5);
    capture.frames[0][late].t_ns += 300_000;
    let gone = capture.index(Net::B, 17, 9);
    capture.frames[1].remove(gone);
    let path = capture.write(dir.path()).path("-A.pcapng");
    let mut run = scope_file::open(&path).unwrap();
    assert!(run.table.is_some());
    change(&mut run);
    let mut w = Window::started(Some((path, run)), &Start::default());
    w.app.open = vec![true; 2];
    w.pass(vec![]);
    w
}

/// Every text painted in the last pass.
fn texts(w: &Window) -> Vec<String> {
    let shapes = w.painted().into_iter();
    let texts = shapes.filter_map(|s| match s {
        egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
        _ => None,
    });
    texts.collect()
}

#[track_caller]
fn assert_no_judging<'a>(texts: impl IntoIterator<Item = &'a str>, place: &str) {
    for text in texts {
        let small = text.to_lowercase();
        let word = JUDGING.iter().find(|w| small.contains(**w));
        assert_eq!(word, None, "{place}: {text:?}");
    }
}

#[test]
fn a_recording_without_a_result_has_no_word_of_a_judgement() {
    let mut w = opened(|_| {});
    let doc = w.doc();
    assert!(!doc.has_analyzer());
    for c in &doc.index.channels {
        assert!(c.looks.iter().all(|l| *l == tl::Look::Normal));
    }
    let run = &doc.run;
    for (c, ch) in run.channels.iter().enumerate() {
        for i in (0..ch.frames.len()).map(|i| u32::try_from(i).unwrap()) {
            let fields = details::fields(run, &doc.results, c, i);
            assert!(fields.iter().all(|f| f.tone == details::Tone::Normal));
            assert_no_judging(fields.iter().map(|f| f.key), "a key of the details");
            assert_no_judging(fields.iter().map(|f| f.value.as_str()), "the details");
        }
    }
    let items = summary::summary(run);
    assert_no_judging(items.iter().map(|i| i.key.as_str()), "the summary");

    let (c, i) = w.frame(Net::A, (18, 5));
    w.app.summary_open = true;
    w.app.select_frame(c, i);
    for _ in 0..3 {
        w.pass(vec![]);
    }
    let on_legend = legend::line(&w).word.center();
    for _ in 0..3 {
        w.hover(on_legend);
    }
    let shown = texts(&w);
    assert!(
        shown.iter().any(|t| t == "other traffic, or not parsed"),
        "the legend is open"
    );
    assert!(shown.iter().any(|t| t == "from first frame"), "{shown:?}");
    assert_no_judging(shown.iter().map(String::as_str), "the window");
}

#[test]
fn a_channel_of_an_unknown_network_says_so() {
    let w = opened(|run| run.channels[1].net = None);
    let shown = texts(&w);
    for title in ["Network A", "Network unknown"] {
        assert!(shown.iter().any(|t| t == title), "{shown:?}");
    }
    let doc = w.app.doc.as_ref().unwrap();
    assert!(details::title(&doc.run.channels[1], 0).starts_with("Network unknown · "));
    let summary = summary::summary(&doc.run);
    let value = |key| &summary.iter().find(|i| i.key == key).unwrap().value;
    assert_eq!(value("Channels"), "A: cap0 · unknown: cap1");
    assert!(value("Frames").contains(" · cap1 "), "{}", value("Frames"));
}

#[test]
fn the_legend_has_the_frames_of_the_capture_host_where_there_are_some() {
    for from_host in [false, true] {
        let mut w = opened(|run| run.channels[0].frames[0].from_host = from_host);
        let on_legend = legend::line(&w).word.center();
        w.hover(on_legend);
        w.hover(on_legend);
        let shown = texts(&w);
        let is_it = |t: &String| t == "sent by the capture host";
        assert_eq!(shown.iter().any(is_it), from_host, "{shown:?}");
    }
}

#[test]
fn a_table_with_an_entry_outside_the_period_is_shown_as_any_other() {
    let w = opened(|run| {
        let table = run.table.as_mut().unwrap();
        table.entries.last_mut().unwrap().time_us = u32::MAX;
    });
    let shown = texts(&w);
    assert!(shown.iter().any(|t| t.starts_with("BAG ")), "{shown:?}");
    assert!(!shown.iter().any(|t| t.contains("table")), "{shown:?}");
}

#[test]
fn a_frame_not_parsed_is_grey_as_other_traffic() {
    let other = FrameKind::Other(Proto::Arp);
    let look = |kind| {
        let w = opened(|run| run.channels[0].frames[0].kind = kind);
        let index = &w.doc().index.channels[0];
        let outline = tl::outline_of(&w.run().channels[0].frames[0]);
        (index.looks[0], outline)
    };
    let not_parsed = look(FrameKind::Unparsed(Unparsed::NotUdp));
    assert_eq!(not_parsed, (tl::Look::Grey, None));
    assert_eq!(not_parsed, look(other));
}

#[test]
fn the_facts_stand_in_the_row_in_grey_and_do_nothing() {
    let mut w = opened(|run| {
        let drops = Fact::of_net(FactKind::Drops { n: 3 }, Some(Net::A));
        let lost = Fact::of_net(FactKind::LinkLost { n: 2 }, Some(Net::B));
        run.facts.extend([lost, drops]);
    });
    let chips = ["A: 3 frames not recorded", "B: link lost 2 times"].map(|t| w.widget(t));
    assert!(chips[0].right() < chips[1].left());
    for chip in chips {
        assert_eq!(w.ground_of(chip), Some(pal::UNPARSED_DARK));
        let view = w.app.view;
        w.click(chip.center());
        w.pass(vec![]);
        assert!(!w.app.search.open && w.app.selected.is_none());
        assert_eq!(w.app.view, view);
    }
    assert!(chips[1].right() < w.widget("Analyzer not installed").left());
}

#[test]
fn the_facts_stand_behind_the_results() {
    let (w, _dir) = super::judged::opened("missed");
    let last = w.widget("A and B compared: FAIL, 1 fault");
    let fact = w.widget("B: link lost once");
    assert!(last.right() < fact.left(), "{last} {fact}");
    assert!((last.center().y - fact.center().y).abs() < 1.0);
}

/// The row has no height of its own where it has nothing to say.
#[test]
fn without_a_fact_and_without_an_analyzer_to_ask_there_is_no_row() {
    let top = |w: &Window| w.geom().rows_rect.top();
    // an old file, which the analyzer does not take
    let mut w = Window::open(|_| Start::default());
    let without = top(&w);
    assert_eq!(w.doc().facts, [] as [&str; 0]);
    w.app.doc.as_mut().unwrap().facts = vec!["A: 3 frames not recorded".to_owned()];
    w.pass(vec![]);
    w.pass(vec![]);
    assert!(top(&w) > without + 15.0);
}
