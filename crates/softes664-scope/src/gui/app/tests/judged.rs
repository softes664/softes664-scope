// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The viewer on captures with results of the analyzer beside them.

use scope_core::model::Net;
use tempfile::TempDir;

use super::*;
use crate::gui::judge::states::{self, LATE, WRONG_TTL};
use crate::gui::timeline::Look;

/// The viewer on the capture `state`.
pub(super) fn opened(state: &str) -> (Window, TempDir) {
    opened_as(|dir| states::write(state, dir))
}

/// The viewer on the recording that `write` leaves in a folder.
pub(super) fn opened_as(write: impl FnOnce(&Path) -> PathBuf) -> (Window, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let run = scope_file::open(&path).unwrap();
    let mut w = Window::started(Some((path, run)), &Start::default());
    w.pass(vec![]);
    (w, dir)
}

impl Window {
    pub(super) fn doc(&self) -> &Doc {
        self.app.doc.as_ref().expect("a run")
    }

    /// Clicks the widget `label`.
    pub(super) fn press(&mut self, label: &str) {
        let at = self.widget(label).center();
        self.click(at);
        self.pass(vec![]);
    }

    pub(super) fn shows(&self, label: &str) -> bool {
        self.bounds(|n| n.label() == Some(label)).is_some()
    }

    /// Channel and index of frame `nth` of `vl` on `net`, in the order of the frames.
    pub(super) fn frame(&self, net: Net, (vl, sn): (u16, u32)) -> (usize, u32) {
        let c = self.run().channels.iter().position(|c| c.net == Some(net));
        let c = c.expect("the network");
        let mut frames = self.run().channels[c].frames.iter();
        let i = frames.position(|f| f.vl == vl && u32::from(f.sn) == sn);
        let i = i.expect("the frame");
        (c, u32::try_from(i).unwrap())
    }

    pub(super) fn look(&self, (c, i): (usize, u32)) -> Look {
        self.doc().index.channels[c].looks[i as usize]
    }
}

/// A frame that is late within its limit is no fault: the result says none.
#[test]
fn what_the_result_says_is_drawn() {
    let (mut w, _dir) = opened("fail");
    let wrong = w.frame(Net::A, WRONG_TTL);
    let late = w.frame(Net::A, LATE);
    w.app.open = vec![true, true];
    w.press("Fit all");
    assert_eq!((w.look(wrong), w.look(late)), (Look::Red, Look::Normal));
    let is_slot = |s: &&egui::Shape| matches!(s, egui::Shape::Path(p) if p.fill == pal::SLOT);
    assert!(w.painted().iter().any(is_slot));
    for text in [
        "Network A: FAIL, 17 faults",
        "Network B: PASS",
        "A and B compared: FAIL, 2 faults",
    ] {
        assert!(w.shows(text), "{text}");
    }
    assert_eq!(super::legend::line(&w).marks.len(), 6);
}

#[test]
fn the_legend_explains_the_colours_of_the_analyzer() {
    let (mut w, _dir) = opened("fail");
    let word = super::legend::line(&w).word;
    w.hover(word.center());
    for text in ["fault", "check not made, other traffic, or not parsed"] {
        assert!(w.painted_text(text).is_some(), "{text}");
    }
    assert!(w.painted_text("other traffic, or not parsed").is_none());
}

/// The places of the result lie on other frames than they can: nothing of it is drawn, which is said.
#[test]
fn a_schedule_that_cannot_be_right_is_not_shown_and_said() {
    let said = "Network A: schedule cannot be shown";
    let (w, _dir) = opened("pass");
    assert!(!w.shows(said) && w.doc().results.layer(0).is_some());
    let (w, _dir) = opened_as(|dir| {
        let recording = states::write("pass", dir);
        let file = dir.join("tx-100-A.result.txt");
        let text = std::fs::read_to_string(&file).unwrap();
        let twice = text.replacen("\nframe 2 ", "\nframe 1 ", 1);
        assert_ne!(twice, text);
        std::fs::write(&file, twice).unwrap();
        recording
    });
    assert!(w.shows("Network A: PASS"));
    assert!(w.shows(said) && w.doc().results.layer(0).is_none());
}

#[test]
fn a_frame_with_nothing_but_a_check_not_made_is_grey() {
    let (w, _dir) = opened("fail");
    // `UDP-006` beside the fault `UDP-004`, `ETH-011` alone
    let looks = [(18, 3), (19, 6)].map(|f| w.look(w.frame(Net::A, f)));
    assert_eq!(looks, [Look::Red, Look::Grey]);
}

/// The viewer on the capture `state`, once with the file under the name of the result of A and once
/// without it.
fn with_and_without(state: &str) -> [(Window, TempDir); 2] {
    let with = opened(state);
    let without = opened_as(|dir| {
        let recording = states::write(state, dir);
        let file = dir.join("tx-100-A.result.txt");
        if file.is_dir() {
            std::fs::remove_dir(&file).unwrap();
        } else {
            std::fs::remove_file(&file).unwrap();
        }
        recording
    });
    [with, without]
}

/// Checks that both windows have the same on the screen, and the same tree for a reader of it.
#[track_caller]
fn assert_same(with: &Window, without: &Window, what: &str) {
    assert!(with.shapes == without.shapes, "{what}: another picture");
    assert_eq!(with.tree, without.tree, "{what}");
}

#[test]
fn a_file_that_cannot_be_used_is_not_told_of_without_a_result() {
    for state in states::NOT_SHOWN {
        let [(with, _a), (without, _b)] = with_and_without(state);
        assert_same(&with, &without, state);
    }
}

#[test]
fn a_result_of_other_files_changes_nothing_on_the_screen_nor_under_the_pointer() {
    for state in ["other-files", "sum-none"] {
        for state in [state.to_owned(), format!("{state}{}", states::BESIDE)] {
            let [(mut with, _a), (mut without, _b)] = with_and_without(&state);
            assert_same(&with, &without, &state);
            // over the row, from one side to the other
            for x in (0..1440u16).step_by(60) {
                let p = Pos2::new(f32::from(x), 65.0);
                for w in [&mut with, &mut without] {
                    w.hover(p);
                    for _ in 0..60 {
                        w.pass(vec![]);
                    }
                }
                assert_same(&with, &without, &format!("{state} at {p}"));
            }
        }
    }
}

#[test]
fn a_result_beside_a_file_that_cannot_be_used_is_shown() {
    for state in &states::NOT_SHOWN[2..] {
        let (w, _dir) = opened(&format!("{state}{}", states::BESIDE));
        for text in ["Network A: no result", "Network B: PASS"] {
            assert!(w.shows(text), "{state}: {text}");
        }
    }
}

/// The line of `IPV4-005` in the list of the state `fail`.
const TTL: &str = "12 ×  time to live is not that of the table  IPV4-005";
/// Its first place.
const TTL_PLACE: &str = "Network A, VL 17, SN 5, at 42.000 ms: found 64, expected 1";

#[test]
fn a_capture_opens_on_its_first_fault() {
    let (w, _dir) = opened("fail");
    let (c, i) = w.frame(Net::A, WRONG_TTL);
    let (f, view) = (&w.run().channels[c].frames[i as usize], w.app.view);
    let middle = view.v0_ns + view.span_ns / 2;
    assert!((f.t_ns..=f.t_ns + f.wire_ns.unwrap()).contains(&middle));
    // shown, not chosen
    assert_eq!(w.app.selected, None);
    // without a fault it opens at its start, as ever
    for state in ["pass", "no-verdict", "damaged"] {
        let (w, _dir) = opened(state);
        let index = &w.doc().index;
        let start = crate::gui::timeline::initial_window(index.traffic.0, index.bounds);
        assert_eq!(w.app.view, start, "{state}");
    }
}

#[test]
fn a_click_on_a_place_shows_the_frame_with_its_field_in_red() {
    let (mut w, _dir) = opened("fail");
    let (c, i) = w.frame(Net::A, WRONG_TTL);
    assert!(!w.shows(TTL_PLACE), "closed at first");
    w.press(TTL);
    w.press(TTL_PLACE);
    for _ in 0..40 {
        w.pass(vec![]);
    }
    assert_eq!(w.app.selected, Some((c, i)));
    assert!(w.app.details_open);
    let doc = w.doc();
    let wrong = crate::gui::details::wrong_bytes(&doc.run, &doc.results, c, i);
    // the time to live, and the byte at which the copies differ
    assert_eq!(wrong, [22..23, 22..23]);
    let said = "time to live is not that of the table: found 64, expected 1 (IPV4-005)";
    assert_eq!(w.ground_of(w.text(said)), Some(pal::RED_DARK));
    // the place is marked in the list, and a second click on the line closes it
    assert_eq!(w.ground_of(w.widget(TTL_PLACE)), Some(pal::LIST_CHOSEN));
    w.press(TTL);
    assert!(!w.shows(TTL_PLACE));
}

/// The second fault of that frame, found by the comparison.
const COPIES: &str =
    "Network A, VL 17, SN 5, at 42.000 ms: copy VL 17 SN 5 at 42.000 ms, offset 22, bytes 3";

impl Window {
    /// Whether the panel tells `text`: the counter.
    fn tells(&self, text: &str) -> bool {
        self.bounds(|n| n.value() == Some(text)).is_some()
    }

    /// Whether the button `label` can be pressed.
    fn enabled(&self, label: &str) -> bool {
        self.bounds(|n| n.label() == Some(label) && !n.is_disabled())
            .is_some()
    }

    /// Whether the line `label` is on the screen and marked.
    fn marked(&self, label: &str) -> bool {
        self.shows(label) && self.ground_of(self.widget(label)) == Some(pal::LIST_CHOSEN)
    }

    /// Presses `key`, which is taken after the widgets were drawn.
    fn step_key(&mut self, key: Key, modifiers: Modifiers) {
        self.key(key, modifiers);
        self.settle();
    }

    /// Passes until nothing moves any more.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.pass(vec![]);
        }
    }

    /// VL and SN of the selected frame.
    fn chosen(&self) -> (u16, u32) {
        let (c, i) = self.app.selected.expect("a frame");
        let f = &self.run().channels[c].frames[i as usize];
        (f.vl, u32::from(f.sn))
    }
}

#[test]
fn the_faults_are_gone_through_as_they_stand_in_the_list() {
    let (mut w, _dir) = opened("fail");
    assert!(w.tells("19 faults"));
    assert!(
        w.enabled("▼") && !w.enabled("▲"),
        "nothing is above the list"
    );
    w.press("▼");
    w.settle();
    assert!(w.tells("1 of 19") && w.marked(TTL_PLACE) && w.app.details_open);
    assert!(!w.enabled("▲"));
    // all places of the kind that is open, by each of the keys
    for n in 1..12 {
        let (key, text) = ([Key::ArrowDown, Key::N][n % 2], format!("{} of 19", n + 1));
        w.step_key(key, Modifiers::NONE);
        assert_eq!(w.chosen(), (17, 5 + u32::try_from(n).unwrap()));
        assert!(w.tells(&text), "{text}");
    }
    // then those of the kinds below, which open; the last line is the end
    for n in 13..=19 {
        assert!(w.enabled("▼"));
        w.press("▼");
        w.settle();
        assert!(w.tells(&format!("{n} of 19")), "{n}");
    }
    assert!(!w.enabled("▼"));
    w.step_key(Key::N, Modifiers::NONE);
    assert!(w.tells("19 of 19"), "not round to the first");
    w.step_key(Key::ArrowUp, Modifiers::NONE);
    w.step_key(Key::N, Modifiers::SHIFT);
    assert!(w.tells("17 of 19"));
}

#[test]
fn a_frame_in_two_kinds_holds_no_step_up() {
    let (mut w, _dir) = opened("fail");
    w.press("1 ×  content of the two copies differs  DUAL-006");
    w.press(COPIES);
    w.settle();
    assert!(w.marked(COPIES));
    // the frame is that of the first line too, but the step goes on from the marked one
    w.press("▲");
    w.settle();
    assert_ne!(w.chosen(), WRONG_TTL);
    w.press("▼");
    w.settle();
    assert!(w.marked(COPIES) && w.chosen() == WRONG_TTL);
    // choosing the frame again changes nothing
    let (c, i) = w.app.selected.unwrap();
    w.app.select_frame(c, i);
    w.settle();
    assert!(w.marked(COPIES));
}

#[test]
fn a_frame_chosen_in_the_timeline_is_marked_in_the_list() {
    let (mut w, _dir) = opened("fail");
    let (c, i) = w.frame(Net::A, (17, 7));
    w.app.select_frame(c, i);
    w.settle();
    let line = "Network A, VL 17, SN 7, at 58.000 ms: found 64, expected 1";
    assert!(w.marked(line) && w.tells("3 of 19"));
    // a frame without a fault leaves the mark where it is
    let (c, i) = w.frame(Net::B, (17, 9));
    w.app.select_frame(c, i);
    w.settle();
    assert!(w.marked(line) && w.tells("3 of 19"));
    w.press("▼");
    assert_eq!(w.chosen(), (17, 8));
}

#[test]
fn another_order_keeps_the_marked_fault() {
    let (mut w, _dir) = opened("fail");
    w.press(TTL);
    w.press("Network A, VL 17, SN 6, at 50.000 ms: found 64, expected 1");
    w.settle();
    assert!(w.tells("2 of 19"));
    w.press("By time");
    w.settle();
    let by_time = "50.000 ms  Network A, VL 17, SN 6: time to live is not that of the table, \
                   found 64, expected 1  IPV4-005";
    assert!(w.marked(by_time));
    assert!(w.tells("3 of 19"));
    // the next one in time is of another kind
    w.press("▼");
    w.settle();
    assert_eq!(w.chosen(), (18, 3));
    w.press("▲");
    w.press("By class");
    w.settle();
    assert!(w.marked("Network A, VL 17, SN 6, at 50.000 ms: found 64, expected 1"));
    // one run alone, with the fault and without it
    w.press("Network A: FAIL, 17 faults");
    w.settle();
    assert!(w.marked("Network A, VL 17, SN 6, at 50.000 ms: found 64, expected 1"));
    w.press("A and B compared: FAIL, 2 faults");
    assert!(
        w.tells("2 faults") && !w.enabled("▲"),
        "it is not in this list"
    );
    w.press("▼");
    assert!(w.tells("1 of 2"));
}

#[test]
fn each_order_keeps_what_was_opened_in_it() {
    let (mut w, _dir) = opened("fail");
    let rows = |w: &Window| w.doc().reasons.list.row_count();
    w.press(TTL);
    w.press("2 checks not made");
    let by_kind = rows(&w);
    w.press("By class");
    assert!(w.shows(TTL) && !w.shows(TTL_PLACE));
    let by_class = rows(&w);
    w.press("By time");
    w.press("By count");
    assert!(w.shows(TTL_PLACE) && rows(&w) == by_kind);
    // one run alone does not have all of it, and closes nothing
    w.press("A and B compared: FAIL, 2 faults");
    w.press("A and B compared: FAIL, 2 faults");
    assert_eq!(rows(&w), by_kind);
    w.press(TTL);
    w.press("By class");
    assert_eq!(rows(&w), by_class);
    w.press("By count");
    assert!(!w.shows(TTL_PLACE), "what was closed stays closed");
}

/// 10^5 faults in the order of time: sorted when it is chosen, then a pass draws the lines in view.
/// Run it in a release build: `cargo test --release -p softes664-scope --bins long_list -- --ignored`.
#[test]
#[ignore = "10^5 frames, for a release build"]
fn long_list_in_the_order_of_time() {
    let (mut w, _dir) = opened("long");
    assert_eq!(w.doc().reasons.list.faults(), states::LONG);
    let timed = |w: &mut Window, what: &str, most_ms: u128, act: &dyn Fn(&mut Window)| {
        let start = std::time::Instant::now();
        act(w);
        let ms = start.elapsed().as_millis();
        eprintln!("{what}: {ms} ms");
        assert!(ms <= most_ms, "{what}: {ms} ms");
    };
    let passes = |w: &mut Window| (0..100).for_each(|_| w.pass(vec![]));
    timed(&mut w, "100 passes by count", 2000, &passes);
    timed(&mut w, "to the order of time", 1000, &|w| {
        w.press("By time");
    });
    timed(&mut w, "100 passes by time", 2000, &passes);
    timed(&mut w, "a step", 1000, &|w| {
        w.press("▼");
    });
    timed(&mut w, "100 passes after it", 2000, &passes);
}

#[test]
fn a_fault_without_a_frame_is_a_line_too() {
    let (mut w, _dir) = opened("no-placement");
    assert!(w.tells("1 fault"));
    w.press("▼");
    assert!(w.tells("1 of 1") && !w.enabled("▲") && !w.enabled("▼"));
    assert_eq!(w.app.selected, None);
}

#[test]
fn the_orders_fit_in_a_narrow_window() {
    for width in [1440.0, 1000.0, 640.0] {
        let (mut w, _dir) = opened("fail");
        w.screen = Vec2::new(width, 700.0);
        w.pass(vec![]);
        w.pass(vec![]);
        for label in ["▲", "▼", "By count", "By class", "By time"] {
            let r = w.widget(label);
            assert!(
                r.left() > width / 2.0 && r.right() < width,
                "{width} {label}"
            );
        }
        assert!(!w.widget("By count").intersects(w.widget("▼")));
    }
}

#[test]
fn a_line_shown_whole_has_no_hint() {
    let (mut w, _dir) = opened("fail");
    w.press(TTL);
    w.hover(w.widget(TTL_PLACE).center());
    let count = |w: &Window| {
        let texts = w.painted().into_iter().filter(|s| match s {
            egui::Shape::Text(t) => t.galley.text().contains("SN 5, at 42.000 ms"),
            _ => false,
        });
        texts.count()
    };
    let shown = count(&w);
    // longer than a hint waits
    for _ in 0..120 {
        w.pass(vec![]);
    }
    assert_eq!(count(&w), shown);
}

#[test]
fn a_check_not_made_marks_no_field() {
    let (w, _dir) = opened("fail");
    let doc = w.doc();
    let wrong = |frame| {
        let (c, i) = w.frame(Net::A, frame);
        crate::gui::details::wrong_bytes(&doc.run, &doc.results, c, i)
    };
    // `UDP-004` names the length, `UDP-006` beside it the checksum
    assert_eq!(wrong((18, 3)), vec![38..40]);
    assert_eq!(wrong((18, 9)), vec![6..12]);
    assert_eq!(wrong((19, 6)), [] as [std::ops::Range<usize>; 0]);
    let sn = wrong((18, 8));
    let (c, i) = w.frame(Net::A, (18, 8));
    let len = usize::from(doc.run.channels[c].frames[i as usize].captured);
    assert_eq!(sn, vec![len - 1..len]);
}

/// A later fragment has data where the first one has its UDP header.
#[test]
fn a_fault_of_the_udp_header_marks_the_first_fragment_alone() {
    let (w, _dir) = opened_as(|dir| {
        let values = "found=110 expected=108";
        states::with_fault(dir, "UDP-004", values, &[(19, 2), (19, 3)])
    });
    let doc = w.doc();
    let marked = [2, 3].map(|sn| {
        let (c, i) = w.frame(Net::A, (19, sn));
        let first = doc.run.channels[c].frames[i as usize].frag_off == 0;
        let wrong = crate::gui::details::wrong_bytes(&doc.run, &doc.results, c, i);
        (first, wrong)
    });
    let [first, later] = marked;
    assert!(first.0 && first.1.iter().eq([&(38..40)]), "{first:?}");
    assert_eq!(later, (false, Vec::new()));
}

#[test]
fn the_faults_are_narrowed_to_one_run_grouped_and_closed() {
    let (mut w, _dir) = opened("fail");
    let rows = |w: &Window| w.doc().reasons.list.row_count();
    let all = rows(&w);
    let of_both = "A and B compared: FAIL, 2 faults";
    w.press(of_both);
    assert_eq!(rows(&w), 2);
    // a run without a reason has nothing to narrow to
    w.press("Network B: PASS");
    assert_eq!(rows(&w), 2);
    w.press(of_both);
    assert_eq!(rows(&w), all);
    w.press("By class");
    assert_eq!(rows(&w), all + 6);
    w.press("Faults");
    assert!(!w.shows(TTL));
    w.press("Faults");
    assert!(w.shows(TTL));
}

#[test]
fn passed_runs_have_no_list() {
    let (mut w, _dir) = opened("pass");
    assert!(!w.shows("By class"));
    w.press("Faults");
    assert!(!w.shows("By class"), "its button is off");
}

#[test]
fn without_a_fault_the_panel_says_why_there_is_no_verdict() {
    let (w, _dir) = opened("no-verdict");
    assert!(w.shows("Why no verdict") && !w.shows("Faults"));
    assert!(
        w.bounds(|n| n.value() == Some("Why there is no verdict"))
            .is_some()
    );
}

/// A result without a verdict.
const NO_VERDICT: (&str, [&str; 3]) = (
    "ERROR no stretch of frames without a pause covers two periods",
    ["TIME-008", "run", "frames=90 least=112"],
);

#[test]
fn narrowed_to_a_run_without_a_verdict_button_and_title_agree() {
    let (mut w, _dir) = opened_as(|dir| {
        let fault = ["IPV4-005", "frame 1", "found=64 expected=1"];
        states::with_reasons(dir, [("FAIL", fault), NO_VERDICT])
    });
    assert!(w.shows("Faults"));
    w.press("Network B: no verdict");
    assert!(w.shows("Why no verdict") && !w.shows("Faults"));
    assert!(w.tells("Why there is no verdict: Network B"));
}

#[test]
fn what_was_closed_in_a_list_without_a_fault_stays_closed() {
    let (mut w, _dir) = opened_as(|dir| {
        let defect = ["CAP-016", "file capture", ""];
        let unusable = "ERROR capture without its closing statistics block";
        states::with_reasons(dir, [NO_VERDICT, (unusable, defect)])
    });
    let rows = |w: &Window| w.doc().reasons.list.row_count();
    let all = rows(&w);
    w.press("1 check not made");
    let closed = rows(&w);
    assert!(closed < all);
    w.press("By class");
    w.press("By count");
    assert_eq!(rows(&w), closed);
}

/// In the order of time no line of its kind stands above a fault.
#[test]
fn a_code_that_is_not_known_is_explained_in_the_order_of_time_too() {
    let (mut w, _dir) = opened("unknown-code");
    w.press("By time");
    let line = w.bounds(|n| n.label().is_some_and(|l| l.contains("IPV4-099")));
    w.hover(line.expect("its line").center());
    for _ in 0..120 {
        w.pass(vec![]);
    }
    let why = "not in the viewer's table of reasons";
    let explained = w.painted().into_iter().any(|s| match s {
        egui::Shape::Text(t) => t.galley.text().contains(why),
        _ => false,
    });
    assert!(explained);
}

/// The place of the widget `label` in the window; it is within it.
fn place(w: &Window, label: &str) -> Rect {
    let at = w.widget(label);
    let screen = Rect::from_min_size(Pos2::ZERO, w.screen);
    assert!(screen.contains_rect(at), "{label}: {at} in {screen}");
    at
}

/// The button of the list is there in the least window too, and no chip lies on it or goes out of the window.
#[test]
fn the_chips_leave_the_button_of_the_list_its_place() {
    for state in ["fail", "pass", "no-verdict", "many"] {
        let (mut w, _dir) = opened(state);
        for screen in [
            Vec2::new(1440.0, 900.0),
            Vec2::new(900.0, 600.0),
            Vec2::new(640.0, 360.0),
        ] {
            w.screen = screen;
            w.pass(vec![]);
            w.pass(vec![]);
            let list = place(&w, w.doc().reasons.button());
            for chip in &w.doc().chips {
                let chip = place(&w, &chip.text);
                assert!(!chip.intersects(list), "{state} {screen}: {chip} on {list}");
            }
        }
    }
}
