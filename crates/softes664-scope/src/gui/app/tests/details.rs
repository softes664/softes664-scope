// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details panel of a frame with a fault: its red labels, the outline of its selected
//! bytes in the dump, and the scroll of tree and dump to the red field when a frame is newly shown;
//! the height of the panel and the room it leaves above it.

use scope_core::model::Net;
use tempfile::TempDir;

use super::judged::opened_as;
use super::*;
use crate::gui::details;
use crate::gui::judge::states;

/// Passes enough for the animated scroll to the red field, half a second.
const SETTLE: usize = 30;

/// The code of a fault with the values of its result.
type Fault = (&'static str, &'static str);
/// Another UDP length (bytes 38..40).
const LENGTH: Fault = ("UDP-004", "found=110 expected=108");
/// Another destination address (bytes 30..34).
const DEST: Fault = ("IPV4-012", "found=224.224.0.99");
/// The frame of A with the fault, VL and place, and one without.
const WRONG: (u16, u32) = (17, 5);
const CLEAN: (u16, u32) = (17, 6);

/// The viewer on a capture whose frame [`WRONG`] has the fault, frame `shown` of A selected.
fn with_fault((code, values): Fault, shown: (u16, u32)) -> (Window, TempDir) {
    let (mut w, dir) = opened_as(|dir| states::with_fault(dir, code, values, &[WRONG]));
    select(&mut w, shown);
    (w, dir)
}

/// Selects `frame` of A with its details shown over the whole width, and lets the panel settle.
fn select(w: &mut Window, frame: (u16, u32)) {
    w.app.doc.as_mut().expect("a run").reasons.show(false);
    w.app.selected = Some(w.frame(Net::A, frame));
    w.app.details_open = true;
    settle(w);
}

fn settle(w: &mut Window) {
    for _ in 0..SETTLE {
        w.pass(vec![]);
    }
}

/// Selects the field `name` of the selected frame, as a click on its tree row does.
fn select_field(w: &mut Window, name: &str) {
    let sel = w.app.selected.expect("a selected frame");
    w.app.field_sel = Some(field_named(w.run(), sel, name));
    settle(w);
}

/// Top left of the dump's frame: right of the tree, under the dump's title.
fn dump_corner(w: &Window) -> Pos2 {
    let title = w.text("Bytes (no FCS)");
    Pos2::new(title.left(), title.bottom())
}

/// A rect painted in the dump in the last pass, with its clip.
struct Painted {
    rect: egui::epaint::RectShape,
    clip: Rect,
}

/// The rects painted in the dump in the last pass that `is` takes.
fn dump_rects(w: &Window, is: impl Fn(&egui::epaint::RectShape) -> bool) -> Vec<Painted> {
    let corner = dump_corner(w);
    w.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.rect.left() > corner.x && r.rect.top() > corner.y => is(r)
                .then(|| Painted {
                    rect: r.clone(),
                    clip: c.clip_rect,
                }),
            _ => None,
        })
        .collect()
}

/// The white outlines of a selection painted in the dump in the last pass.
fn outlines(w: &Window) -> Vec<Painted> {
    dump_rects(w, |r| {
        r.stroke.color == pal::SELECTED && r.stroke.width > 0.0
    })
}

/// The cells of wrong bytes painted in the dump in the last pass, filled red: their hex cells
/// and their characters, each left to right.
fn red_cells(w: &Window) -> (Vec<Rect>, Vec<Rect>) {
    let mut cells: Vec<Rect> = dump_rects(w, |r| r.fill == pal::RED_DARK)
        .into_iter()
        .map(|p| p.rect.rect)
        .collect();
    cells.sort_by(|a, b| a.left().total_cmp(&b.left()));
    let widest = cells.iter().map(Rect::width).fold(0.0, f32::max);
    cells.into_iter().partition(|r| r.width() > widest * 0.75)
}

/// Where the dump's offset `text` is painted in the last pass, and the clip it is painted with.
fn offset_at(w: &Window, text: &str) -> Option<(Rect, Rect)> {
    let corner = dump_corner(w);
    w.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text() == text && t.pos.x > corner.x => {
            Some((Rect::from_min_size(t.pos, t.galley.size()), c.clip_rect))
        }
        _ => None,
    })
}

/// Whether `a` and `b` share some area beyond a rounding (touching edges do not).
fn overlap(a: Rect, b: Rect) -> bool {
    let i = a.intersect(b);
    i.width() > 0.01 && i.height() > 0.01
}

/// The UDP length of a frame is wrong (bytes 38..40, on dump line 0x20) and selected: one white outline in the hex column and one in the
/// character column, each around the two cells as a group, its stroke on neither the other
/// cells of the line nor the next lines, the red fill under both wrong bytes kept.
#[test]
fn a_selected_wrong_field_is_outlined_once_around_its_bytes() {
    let (mut w, _dir) = with_fault(LENGTH, WRONG);
    select_field(&mut w, "Length");
    let (hex, chars) = red_cells(&w);
    assert_eq!((hex.len(), chars.len()), (2, 2), "{hex:?} {chars:?}");
    let shown = outlines(&w);
    assert_eq!(shown.len(), 2, "one outline a column, not one a cell");
    let (line, _) = offset_at(&w, "0020").expect("dump line 0x20");
    let (next, _) = offset_at(&w, "0030").expect("dump line 0x30");
    let pitch = next.top() - line.top();
    for (column, cells) in [("hex", &hex), ("characters", &chars)] {
        // the places of bytes 37 and 40, one cell step beside the wrong ones; byte 40 begins the
        // second half of the line, further on
        let step = Vec2::new(cells[1].left() - cells[0].left(), 0.0);
        let (before, after) = (cells[0].translate(-step), cells[1].translate(step));
        let selected = cells[0].union(cells[1]);
        let o = shown
            .iter()
            .find(|o| o.rect.rect.intersects(selected))
            .unwrap_or_else(|| panic!("no outline in the {column} column"));
        assert_eq!(o.rect.stroke_kind, egui::StrokeKind::Outside, "{column}");
        let stroke = o.rect.rect.expand(o.rect.stroke.width);
        assert!(stroke.contains_rect(selected), "{column}: {stroke:?}");
        for other in [before, after] {
            assert!(!overlap(stroke, other), "{column}: {stroke:?} on {other:?}");
        }
        // in the space between two dump lines, and not cut by the line's clip
        let (top, bottom) = (selected.bottom() - pitch, selected.top() + pitch);
        assert!(
            stroke.top() >= top && stroke.bottom() <= bottom,
            "{column}: {stroke:?} between {top} and {bottom}"
        );
        assert!(
            o.clip.contains_rect(stroke),
            "{column}: clipped by {:?}",
            o.clip
        );
    }
    // in the hex column the cells are apart: the stroke is off the selected digits too
    let o = shown
        .iter()
        .find(|o| o.rect.rect.intersects(hex[0]))
        .unwrap();
    assert!(o.rect.rect.contains_rect(hex[0].union(hex[1])));
}

/// A selected field without a wrong byte shows its selection by its colour alone, without an
/// outline; so does a field of a frame without a fault.
#[test]
fn a_selected_field_without_a_wrong_byte_has_no_outline() {
    let (mut w, _dir) = with_fault(LENGTH, WRONG);
    select_field(&mut w, "Destination port");
    assert_eq!(outlines(&w).len(), 0);
    assert_eq!(red_cells(&w).0.len(), 2);
    select(&mut w, CLEAN);
    select_field(&mut w, "Length");
    assert_eq!(outlines(&w).len(), 0);
    assert_eq!(red_cells(&w).0.len(), 0);
}

/// A long frame with a wrong SN, its last byte, shows the dump line of that byte.
#[test]
fn the_dump_of_a_long_frame_scrolls_to_its_wrong_byte() {
    // the first fragment of a datagram of VL 19
    let long = (19, 2);
    let (mut w, _dir) = opened_as(|dir| {
        let values = "found=2 expected=1 before=1";
        states::with_fault(dir, "SEQ-001", values, &[long])
    });
    let (c, f) = w.frame(Net::A, long);
    let n = details::frame_bytes(w.run(), c, f).len();
    assert!(
        n > 400,
        "a frame longer than the dump's first height: {n} B"
    );
    select(&mut w, long);
    let offset = format!(
        "{:04x}",
        (n - 1) / details::HEX_PER_LINE * details::HEX_PER_LINE
    );
    let (at, clip) = offset_at(&w, &offset).expect("the dump line of the SN");
    assert!(
        clip.y_range().contains(at.top()) && clip.y_range().contains(at.bottom()),
        "{offset} at {at:?}, shown in {clip:?}"
    );
    assert!(at.bottom() <= SCREEN.y, "{offset} at {at:?}");
}

/// The field tree scrolls to the wrong field of a selected frame, which lies below its first height.
#[test]
fn the_field_tree_shows_the_wrong_field_of_a_selected_frame() {
    let (w, _dir) = with_fault(DEST, WRONG);
    let row = tree_row(&w, "Destination address");
    let tree = w.text("Fields").bottom();
    assert!(
        row.top() > tree && row.bottom() <= SCREEN.y,
        "the tree's field shows: {row}, tree from {tree}"
    );
}

/// The scroll to the red field happens once: scrolled away by hand, the tree stays; selected again
/// after no frame was, the frame scrolls to its red field again.
#[test]
fn the_scroll_to_the_red_field_comes_once_a_selection() {
    let (mut w, _dir) = with_fault(DEST, WRONG);
    let shows = |w: &Window| tree_row(w, "Destination address").bottom() <= SCREEN.y;
    assert!(shows(&w));
    let over = w.text("Fields").center() + Vec2::new(0.0, 60.0);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, 400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    w.pass(vec![Event::PointerMoved(over), wheel]);
    for _ in 0..SETTLE {
        w.pass(vec![Event::PointerMoved(over)]);
    }
    assert!(!shows(&w), "the tree stays where the user scrolled");
    w.app.selected = None;
    settle(&mut w);
    select(&mut w, WRONG);
    assert!(shows(&w), "selected again, the frame shows its red field");
}

/// The longest text of a fault and a long time between the copies go on to the next line in the column
/// of the values.
#[test]
fn long_values_stay_in_the_details_column() {
    let (mut w, _dir) = opened_as(|dir| {
        let values = "other=1 distance=127999999 least=128000000";
        let recording = states::with_fault(dir, "TIME-021", values, &[WRONG]);
        let path = dir.join("tx-100-AB.result.txt");
        let text = std::fs::read_to_string(&path).unwrap();
        let far = |line: &str| match line.split(' ').collect::<Vec<_>>()[..] {
            ["pair", a, b, ..] => format!("pair {a} {b} -999999999 -99803500\n"),
            _ => format!("{line}\n"),
        };
        std::fs::write(&path, text.lines().map(far).collect::<String>()).unwrap();
        recording
    });
    select(&mut w, WRONG);
    let (c, i) = w.frame(Net::A, WRONG);
    let fields = details::fields(&w.doc().run, &w.doc().results, c, i);
    let column = w.text(fields[0].key).left();
    let long = ["Fault", "A/B skew"].map(|key| fields.iter().find(|d| d.key == key).unwrap());
    assert!(long[0].value.len() > 150, "{:?}", long[0]);
    for d in long {
        let value = w.text(&d.value);
        assert!(value.right() <= column + 400.0, "{d:?} is cut off: {value}");
    }
}

/// A frame selected with its wrong field in a group the user closed opens that group and shows
/// the field's row.
#[test]
fn the_field_tree_opens_the_closed_group_of_the_wrong_field() {
    let (mut w, _dir) = with_fault(DEST, CLEAN);
    // a group's toggle is the first thing on its header row, at the tree's left edge; the
    // Ethernet group is closed first, so that the IPv4 header shows in the short panel
    for group in ["Ethernet", "IPv4"] {
        w.click(Pos2::new(
            w.text("Fields").left() + 6.0,
            w.text(group).center().y,
        ));
        settle(&mut w);
    }
    assert!(
        tree_row_shown(&w, "Destination address").is_none(),
        "the IPv4 group is closed"
    );
    select(&mut w, WRONG);
    let row = tree_row_shown(&w, "Destination address").expect("the IPv4 group opened");
    let tree = w.text("Fields").bottom();
    assert!(
        row.top() > tree && row.bottom() <= SCREEN.y,
        "the tree's field shows: {row}, tree from {tree}"
    );
}

/// The bounds of the field tree's row of field `name`.
fn tree_row(w: &Window, name: &str) -> Rect {
    tree_row_shown(w, name).unwrap_or_else(|| panic!("the tree's row {name:?}"))
}

/// The bounds of the field tree's row of field `name`, if its group is open.
fn tree_row_shown(w: &Window, name: &str) -> Option<Rect> {
    w.bounds(|n| {
        [n.label(), n.value()]
            .into_iter()
            .flatten()
            .any(|t| t.starts_with(&format!("{name}  ")))
    })
}

/// The fault and the rows of its fields in the field tree are filled labels drawn as a red frame
/// (its ground, its text); a frame without a fault shows its fields plain.
#[test]
fn the_wrong_field_is_a_filled_red_label_and_a_clean_frame_has_none() {
    let (ground, text) = (pal::RED_DARK, pal::RED_TEXT);
    let (mut w, _dir) = with_fault(LENGTH, WRONG);
    let of = |frame| {
        let (c, i) = w.frame(Net::A, frame);
        details::fields(&w.doc().run, &w.doc().results, c, i)
    };
    let (fields, plain) = (of(WRONG), of(CLEAN));
    let value = &fields
        .iter()
        .find(|d| d.tone == details::Tone::Red)
        .expect("the fault")
        .value;
    assert_eq!(w.ground_of(w.text(value)), Some(ground), "{value:?}");
    assert_eq!(w.text_colour(value), Some(text), "{value:?}");
    assert_eq!(w.ground_of(tree_row(&w, "Length")), Some(ground));
    assert_eq!(w.text_colour("Length"), Some(text));
    assert_ne!(w.ground_of(tree_row(&w, "Destination port")), Some(ground));

    select(&mut w, CLEAN);
    let top = w.text("Frame details").bottom();
    let red = w
        .painted()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Rect(x) if x.fill == ground && x.rect.top() > top));
    assert!(!red, "no red label on a frame without a fault");
    // the column keeps the earlier frame's scroll: the values in view are checked, those long
    // enough not to start another text on the screen
    let mut shown = 0;
    for d in &plain {
        assert_eq!(d.tone.colours().0, None, "{d:?}");
        if d.value.len() < 8 {
            continue;
        }
        if let Some(c) = w.text_colour(&d.value) {
            assert_eq!(c, d.tone.colours().1, "{d:?}");
            shown += 1;
        }
    }
    assert!(shown >= 3, "{shown} values in view");
    assert_ne!(w.ground_of(tree_row(&w, "Length")), Some(ground));
    assert_ne!(w.text_colour("Length"), Some(text));
}

/// The least window.
const LEAST: Vec2 = Vec2::new(640.0, 360.0);
/// Least height of the panel, px.
const LEAST_PANEL: f32 = 120.0;

/// The bench capture in a window of `size`, a frame's details shown.
fn panel_in(size: Vec2) -> Window {
    let mut w = Window::open(|_| Start::default());
    w.screen = size;
    w.app.selected = Some((0, vl_frames(w.run(), 17)[0]));
    w.app.details_open = true;
    w.app.set_view(ViewWindow {
        v0_ns: 0,
        span_ns: 20_000_000,
    });
    settle(&mut w);
    w
}

/// Drags the upper edge of the panel to the height `y` of the window.
fn drag_edge(w: &mut Window, y: f32) {
    let from = w.widget("Resize panel").center();
    w.drag(from, Pos2::new(from.x, y));
    settle(w);
}

/// Height of the panel in the last pass, px.
fn panel_height(w: &Window) -> f32 {
    w.screen.y - w.widget("Resize panel").center().y
}

/// Where the last pass painted `text`, whole and inside the window.
fn whole(w: &Window, text: &str) -> Option<Rect> {
    let window = Rect::from_min_size(Pos2::ZERO, w.screen);
    w.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text() == text => {
            let r = Rect::from_min_size(t.pos, t.galley.size());
            let seen = window.intersect(c.clip_rect).expand(0.1);
            seen.contains_rect(r).then_some(r)
        }
        _ => None,
    })
}

/// Checks that `texts` are painted whole, one under the other, and the panel under them, the bar of
/// the overview whole too.
fn check_above_panel(w: &Window, texts: &[&str], case: &str) {
    let mut above = 0.0;
    for text in texts {
        let r = whole(w, text).unwrap_or_else(|| panic!("{case}: {text:?} is not in sight"));
        assert!(r.top() >= above, "{case}: {text:?} at {r}, under {above}");
        above = r.bottom();
    }
    let panel = w.screen.y - panel_height(w);
    assert!(above <= panel, "{case}: {above} above the panel, {panel}");
    let bar = w.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Rect(r) if r.fill == pal::MINIMAP_BG => Some((r.rect, c.clip_rect)),
        _ => None,
    });
    let (bar, clip) = bar.expect("the bar of the overview");
    assert!(clip.contains_rect(bar), "{case}: the bar {bar} in {clip}");
    let title = whole(w, "Frame details").expect("the title of the panel");
    assert!(title.top() >= panel, "{case}: {title} in the panel");
}

/// Checks that the time axis, a channel row, the overview and the legend are in sight above the
/// panel.
fn check_room(w: &Window, case: &str) {
    // a label of the axis, the row's two lines
    let texts = [
        "20 ms",
        "Network A",
        "sabre · all VLs",
        "Overview",
        "Legend",
    ];
    check_above_panel(w, &texts, case);
    let rows = w.geom().rows_rect.height();
    assert!(rows >= tl::CHANNEL_ROW_H - 0.1, "{case}: rows of {rows} px");
}

/// Dragged to the top of the window the panel leaves the legend, the overview, the time axis and
/// one channel row in sight, also under the summary and the search bar; dragged down it keeps its
/// least height.
#[test]
fn the_panel_dragged_up_leaves_room_for_the_timeline() {
    for size in [SCREEN, Vec2::new(1280.0, 800.0)] {
        for bars in [false, true] {
            let mut w = panel_in(size);
            w.app.summary_open = bars;
            w.app.search.open = bars;
            settle(&mut w);
            let case = format!("{size}, bars {bars}");
            assert_eq!(panel_height(&w), 240.0, "{case}: at first");
            drag_edge(&mut w, 0.0);
            check_room(&w, &case);
            assert!(panel_height(&w) > 240.0, "{case}: higher than at first");
            drag_edge(&mut w, size.y - 1.0);
            assert_eq!(panel_height(&w), LEAST_PANEL, "{case}: dragged down");
            check_room(&w, &case);
        }
    }
}

/// In the least window the panel has its least height, dragged or not, and the timeline gives
/// way: the overview and the legend stay in sight.
#[test]
fn the_panel_in_the_least_window_leaves_the_overview_and_the_legend() {
    let mut w = panel_in(LEAST);
    for case in ["at first", "dragged up"] {
        assert_eq!(panel_height(&w), LEAST_PANEL, "{case}");
        check_above_panel(&w, &["Overview", "Legend"], case);
        drag_edge(&mut w, 0.0);
    }
}

/// With a long summary open in the least window the panel gets lower than its least height, dragged or
/// not: the overview and the legend above it and its title row with × stay whole.
#[test]
fn the_panel_under_the_summary_in_the_least_window_keeps_its_title_row() {
    let mut w = panel_in(LEAST);
    w.app.summary_open = true;
    let summary = &mut w.app.doc.as_mut().expect("a run").summary;
    summary.push(summary::Item {
        key: "Note".to_owned(),
        value: "a note of many words ".repeat(12),
    });
    settle(&mut w);
    let window = Rect::from_min_size(Pos2::ZERO, LEAST);
    for case in ["at first", "dragged up"] {
        let height = panel_height(&w);
        assert!(height < LEAST_PANEL, "{case}: {height} px");
        check_above_panel(&w, &["Overview", "Legend"], case);
        let close = w.widget("Close frame details");
        assert!(window.contains_rect(close), "{case}: × at {close}");
        assert!(close.top() >= LEAST.y - height, "{case}: × at {close}");
        drag_edge(&mut w, 0.0);
    }
    w.app.summary_open = false;
    settle(&mut w);
    assert_eq!(panel_height(&w), LEAST_PANEL, "the summary closed");
}

/// The room is kept when the window is made smaller after the drag, and in a window made larger
/// again the panel can be dragged up again.
#[test]
fn the_panel_keeps_the_room_when_the_window_changes() {
    let mut w = panel_in(SCREEN);
    drag_edge(&mut w, 0.0);
    let most = panel_height(&w);
    w.screen = Vec2::new(1280.0, 500.0);
    settle(&mut w);
    check_room(&w, "made smaller");
    w.screen = SCREEN;
    settle(&mut w);
    check_room(&w, "made larger");
    drag_edge(&mut w, 0.0);
    check_room(&w, "dragged again");
    assert_eq!(panel_height(&w), most, "as high as before");
}
