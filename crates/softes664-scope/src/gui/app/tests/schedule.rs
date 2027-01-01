// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the window shows of the schedule that a result lays over the frames: the times of the table,
//! the frames that are not there, the words of the details, and the faults at an entry.

use scope_core::model::{Net, Unparsed};
use scope_core::query::Target;
use tempfile::TempDir;

use super::judged::{opened, opened_as};
use super::*;
use crate::gui::details;
use crate::gui::judge::states::{self, LATE, MISSED, MOVED, TOLD_LATE_NS, TWICE};
use crate::gui::timeline::Look;

/// The keys of the details that only a result fills.
const TOLD: [&str; 3] = ["Slot", "Lateness", "A/B skew"];

/// Those of [`TOLD`] that the details of `frame` on `net` have, with their values.
fn told(w: &Window, net: Net, frame: (u16, u32)) -> Vec<String> {
    let (doc, (c, i)) = (w.doc(), w.frame(net, frame));
    let fields = details::fields(&doc.run, &doc.results, c, i);
    let told = fields.iter().filter(|f| TOLD.contains(&f.key));
    told.map(|f| format!("{}: {}", f.key, f.value)).collect()
}

/// The entry of frame `nth` of `vl` in the VL's row of `net`, as a target.
fn slot(w: &Window, net: Net, (vl, nth): (u16, u32)) -> Target {
    let c = w
        .run()
        .channels
        .iter()
        .position(|c| c.net == Some(net))
        .unwrap();
    let vls = &w.run().channels[c].vls;
    let row = vls.iter().position(|v| v.vl_id == vl).unwrap();
    Target::Slot {
        channel: c,
        vl_row: u16::try_from(row).unwrap(),
        slot: nth,
        t_ns: w.doc().index.channels[c].slots(row)[nth as usize].t_ns,
    }
}

/// The outlines in `colour` in the rows, by their left edges.
fn outlines(w: &Window, colour: Color32) -> Vec<Rect> {
    let rows = w.geom().rows_rect;
    let of = |s: &&egui::Shape| match s {
        egui::Shape::Mesh(m) if m.vertices.first().is_some_and(|v| v.color == colour) => {
            Some(m.calc_bounds())
        }
        _ => None,
    };
    let found = w.painted().iter().filter_map(of).collect::<Vec<_>>();
    found.into_iter().filter(|r| rows.intersects(*r)).collect()
}

/// `state` with the rows of both channels open, whole on the screen.
fn whole(state: &str) -> (Window, TempDir) {
    let (mut w, dir) = opened(state);
    w.app.open = vec![true, true];
    w.press("Fit all");
    (w, dir)
}

#[test]
fn a_missed_frame_is_outlined_in_red_and_one_not_recorded_in_grey() {
    let (w, _dir) = whole("missed");
    // each in the row of its channel and in that of its VL
    let red = outlines(&w, pal::MISSED);
    assert_eq!(red.len(), 2, "{red:?}");
    assert!((red[0].left() - red[1].left()).abs() < 0.1);
    let grey = outlines(&w, pal::NOT_RECORDED);
    assert!(grey.len() >= 4 && grey.len().is_multiple_of(2), "{grey:?}");
    for r in red.iter().chain(&grey) {
        assert!(
            (r.height() - tl::BOX_H).abs() < 0.1 && r.width() >= 1.9,
            "{r}"
        );
    }
    let bottom = red.iter().map(Rect::bottom).fold(0.0, f32::max);
    assert!(grey.iter().all(|r| r.top() > bottom), "only on B");
    // where every entry has its frame there is none, and none without the places
    for state in ["pass", "not-determined", "no-placement"] {
        let (w, _dir) = whole(state);
        for colour in [pal::MISSED, pal::NOT_RECORDED] {
            assert_eq!(outlines(&w, colour), [], "{state}");
        }
    }
}

#[test]
fn a_missed_frame_is_seen_with_the_channel_closed() {
    let (mut w, _dir) = opened("missed");
    w.app.open = vec![false, false];
    w.press("Fit all");
    assert_eq!(outlines(&w, pal::MISSED).len(), 1);
}

#[test]
fn without_a_result_there_is_no_schedule() {
    let (w, _dir) = opened_as(|dir| {
        let recording = states::write("missed", dir);
        for run in ["A", "B", "AB"] {
            std::fs::remove_file(dir.join(format!("tx-100-{run}.result.txt"))).unwrap();
        }
        recording
    });
    for ch in &w.doc().index.channels {
        assert!(ch.layer.is_none() && ch.empty.is_empty());
        assert_eq!(ch.slots(0), []);
    }
    assert_eq!(told(&w, Net::A, (17, 3)), [""; 0]);
}

#[test]
fn a_first_frame_that_came_late_has_its_time_before_0() {
    let (w, _dir) = opened_as(|dir| states::first_late(dir, 1_500));
    let index = &w.doc().index;
    let (c, i) = w.frame(Net::A, (19, 0));
    assert_eq!((w.run().channels[c].frames[i as usize].t_ns, i), (0, 0));
    let first = slot(&w, Net::A, (19, 0)).t_ns();
    assert_eq!((first, index.bounds.0), (-1_500, -1_500));
    assert_eq!(w.app.view.v0_ns, 0, "the window opens on the first frame");
    // the marker of the entry is seen at the edge all the same
    let edge = w.geom().tl_rect.left();
    let triangle = |s: &&egui::Shape| match s {
        egui::Shape::Path(p) if p.fill == pal::SLOT => Some(Rect::from_points(&p.points)),
        _ => None,
    };
    let marks = w.painted().iter().filter_map(triangle).collect::<Vec<_>>();
    assert!(marks.iter().any(|r| (r.center().x - edge).abs() < 1.0));
}

#[test]
fn the_details_tell_the_entry_the_delay_and_the_time_between_the_copies() {
    // each copy of B comes 3.5 us after that of A, but the late frame of A 96.5 us after its copy
    let (w, _dir) = opened("pair");
    let entry = "Slot: period 0, entry 3";
    let frame = told(&w, Net::A, (17, 0));
    let skew = "A/B skew: 3.500 us (B − A) ± 9.114 us";
    assert_eq!(frame, [entry, "Lateness: 0 ns", skew]);
    assert_eq!(told(&w, Net::B, (17, 0)), [entry, "Lateness: 0 ns", skew]);
    let late = told(&w, Net::A, LATE);
    assert_eq!(late[1], "Lateness: 100.000 us");
    assert_eq!(late[2], "A/B skew: −96.500 us (B − A) ± 9.114 us");
    // period 1 begins with the 17th frame of the VL
    let later = told(&w, Net::A, (17, 16));
    assert_eq!(later[0], "Slot: period 1, entry 3");
    // a frame without a copy has no time to it
    let (w, _dir) = opened("missed");
    assert_eq!(told(&w, Net::B, MISSED).len(), 2);
    // without a place there is no lateness, and the list says why
    let (mut w, _dir) = opened("not-determined");
    let told = told(&w, Net::A, MOVED);
    assert_eq!(told[0], "Slot: not determined");
    assert!(told.len() == 2 && told[1].starts_with("A/B skew: "));
    w.press("2 checks not made");
    let why =
        "2 ×  first frame with which no placement of the schedule fits the recording up to it";
    let line = |n: &egui::accesskit::Node| {
        n.label()
            .is_some_and(|l| l.starts_with(why) && l.ends_with("TIME-018"))
    };
    assert!(w.bounds(line).is_some());
}

/// Writes the capture `pass` with another result of A: more than one placement fits, and they differ
/// from the frame `from` on.
fn in_doubt(dir: &Path, from: usize) -> PathBuf {
    let recording = states::write("pass", dir);
    let path = dir.join("tx-100-A.result.txt");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut out = String::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let line = match words[..] {
            ["placement", _] => "placement fits=several".to_owned(),
            ["part", ..] => format!("part frames={} openings=1", from - 1),
            ["section", ..] => {
                let n = from - 1;
                format!("section frames={n} rate_ppb=none spread_ns=none")
            }
            ["frame", n, period, entry, _] if n.parse::<usize>().unwrap() < from => {
                format!("frame {n} {period} {entry} none")
            }
            ["frame", n, ..] => format!("unplaced {n}"),
            ["PASS"] => format!(
                "reason not-judged TIME-010 TOR-TXCAP-099 frame {from} before={}\nERROR in doubt",
                from - 1
            ),
            _ => line.to_owned(),
        };
        out.push_str(&line);
        out.push('\n');
    }
    std::fs::write(&path, out).unwrap();
    recording
}

#[test]
fn a_place_told_without_a_time_is_a_slot_without_a_lateness() {
    let (w, _dir) = opened_as(|dir| in_doubt(dir, 100));
    assert!(w.shows("Network A: no verdict"));
    let (c, i) = w.frame(Net::A, (17, 0));
    assert!(w.doc().index.channels[c].layer.is_none() && i < 99);
    let before = told(&w, Net::A, (17, 0));
    assert_eq!(before[0], "Slot: period 0, entry 3");
    assert!(before.len() == 2 && before[1].starts_with("A/B skew: "));
    let behind = (17, 60);
    assert!(w.frame(Net::A, behind).1 >= 99);
    assert_eq!(told(&w, Net::A, behind)[0], "Slot: not determined");
}

#[test]
fn the_entry_and_the_delay_stand_right_after_the_faults() {
    let keys = |state, frame, parsed: bool| {
        let (w, _dir) = opened(state);
        let (c, i) = w.frame(Net::A, frame);
        let mut run = w.doc().run.clone();
        if !parsed {
            run.channels[c].frames[i as usize].kind = FrameKind::Unparsed(Unparsed::NotUdp);
        }
        let fields = details::fields(&run, &w.doc().results, c, i);
        let keys = fields.iter().map(|f| f.key);
        keys.take_while(|key| *key != "Start").collect::<Vec<_>>()
    };
    let faults = ["Fault", "Fault"];
    let placed = ["Slot", "Lateness", "Network", "VL", "SN"];
    assert_eq!(keys("pair", LATE, true), placed);
    assert_eq!(keys("told", LATE, true), [&faults[..], &placed].concat());
    let unparsed = ["Slot", "Lateness", "Network", "Parsed"];
    assert_eq!(keys("pair", LATE, false), unparsed);

    let unplaced = ["Slot", "Network", "VL", "SN"];
    assert_eq!(keys("not-determined", (17, 2), true), unplaced);
    let unparsed = ["Slot", "Network", "Parsed"];
    assert_eq!(keys("not-determined", (17, 2), false), unparsed);
}

#[test]
fn a_frame_out_of_range_lies_far_from_its_time() {
    let (w, _dir) = opened("told");
    let late = w.frame(Net::A, LATE);
    assert_eq!(w.look(late), Look::Red);
    let t_ns = w.run().channels[late.0].frames[late.1 as usize].t_ns;
    assert_eq!(t_ns - slot(&w, Net::A, LATE).t_ns(), TOLD_LATE_NS);
    assert_eq!(told(&w, Net::A, LATE)[1], "Lateness: 2.000 000 ms");
    // its entry has its frame: nothing is missed
    assert_eq!(outlines(&w, pal::MISSED), []);
}

/// Presses the line `line` of the list below that of its kind, `kind`, and checks that it shows the
/// entry `at` and marks it.
fn press_entry(w: &mut Window, (kind, line): (&str, &str), at: Target) {
    w.app.open = vec![false, false];
    w.press("Fit all");
    let marks = |w: &Window| {
        let border = |s: &&&egui::Shape| matches!(s, egui::Shape::Rect(r) if r.stroke.color == pal::SEARCH_OUTLINE);
        w.painted().iter().filter(border).count()
    };
    assert_eq!(marks(w), 0);
    w.press(kind);
    w.press(line);
    for _ in 0..40 {
        w.pass(vec![]);
    }
    assert_eq!(w.app.open, [true, false]);
    assert_eq!(w.app.selected, None);
    let view = w.app.view;
    assert!((view.v0_ns..view.v0_ns + view.span_ns).contains(&at.t_ns()));
    let doc = w.doc();
    assert_eq!(doc.reasons.marked_slot(&doc.run, &doc.results), Some(at));
    assert_eq!(marks(w), 1);
    // with the list its mark goes
    w.press("Faults");
    assert_eq!(marks(w), 0);
}

#[test]
fn a_click_on_a_missed_frame_shows_its_entry() {
    let (mut w, _dir) = opened("missed");
    let at = slot(&w, Net::A, MISSED);
    // the capture opened on it: there is no frame that could be the first fault
    let view = w.app.view;
    let middle = view.v0_ns + view.span_ns / 2;
    assert!(middle.abs_diff(at.t_ns()) < 1_000, "{middle}");
    let kind = "1 ×  TX entry without a frame, no link loss marked there  TIME-016";
    let line = "Network A, VL 17, at 42.000 ms: count 1";
    press_entry(&mut w, (kind, line), at);
}

#[test]
fn two_frames_on_an_entry_are_both_red_and_the_click_shows_the_entry() {
    let (mut w, _dir) = opened_as(states::twice);
    let (c, i) = w.frame(Net::A, TWICE);
    assert_eq!([w.look((c, i)), w.look((c, i + 1))], [Look::Red; 2]);
    assert_eq!(w.look((c, i + 2)), Look::Normal);
    let at = slot(&w, Net::A, TWICE);
    let kind = "1 ×  TX entry with more than one frame in its range  TIME-017";
    let line = "Network A, VL 17, at 42.000 ms: count 2";
    press_entry(&mut w, (kind, line), at);
}
