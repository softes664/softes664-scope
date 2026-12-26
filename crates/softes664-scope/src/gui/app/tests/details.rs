// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details panel of a frame with a wrong field: its red labels, the outline of its selected
//! bytes in the dump, and the scroll of each column to the red field when a frame is newly shown;
//! the height of the panel and the room it leaves above it.

use scope_core::model::{Net, Warning, WarningKind, idx32};

use super::*;
use crate::gui::details;

/// Passes enough for the animated scroll to the red field, half a second.
const SETTLE: usize = 30;

/// The bench capture with `kind`, if any, on frame `f` of channel 0 (A).
fn with_warning(kind: Option<WarningKind>, f: u32) -> (PathBuf, Run) {
    let (path, mut run) = sabre();
    if let Some(kind) = kind {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(f)));
    }
    (path, run)
}

/// Opens `run` in `w` with frame `f` of channel 0 selected and its details shown, and lets the
/// panel settle.
fn show_frame(w: &mut Window, (path, run): (PathBuf, Run), f: u32) {
    w.app.show(Doc::new(&path, run));
    w.app.selected = Some((0, f));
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

/// The UDP ports of a frame of VL 17 are wrong (bytes 34..38, on dump line 0x20) and its
/// destination port (36..38) is selected: one white outline in the hex column and one in the
/// character column, each around the two cells as a group, its stroke on neither the other
/// cells of the line nor the next lines, the red fill under all four wrong bytes kept.
#[test]
fn a_selected_wrong_field_is_outlined_once_around_its_bytes() {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(Some(WarningKind::UdpPorts), f), f);
    select_field(&mut w, "Destination port");
    let (hex, chars) = red_cells(&w);
    assert_eq!((hex.len(), chars.len()), (4, 4), "{hex:?} {chars:?}");
    let shown = outlines(&w);
    assert_eq!(shown.len(), 2, "one outline a column, not one a cell");
    let (line, _) = offset_at(&w, "0020").expect("dump line 0x20");
    let (next, _) = offset_at(&w, "0030").expect("dump line 0x30");
    let pitch = next.top() - line.top();
    for (column, cells) in [("hex", &hex), ("characters", &chars)] {
        // the cells of bytes 35, 36, 37 and the place of byte 38, one cell step after 37
        let step = cells[1].left() - cells[0].left();
        let (before, after) = (cells[1], cells[3].translate(Vec2::new(step, 0.0)));
        let selected = cells[2].union(cells[3]);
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
        .find(|o| o.rect.rect.intersects(hex[2]))
        .unwrap();
    assert!(o.rect.rect.contains_rect(hex[2].union(hex[3])));
}

/// A selected field without a wrong byte shows its selection by its colour alone, without an
/// outline; so does a field of a frame without a warning.
#[test]
fn a_selected_field_without_a_wrong_byte_has_no_outline() {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(Some(WarningKind::UdpPorts), f), f);
    select_field(&mut w, "Length");
    assert_eq!(outlines(&w).len(), 0);
    assert_eq!(red_cells(&w).0.len(), 4);
    show_frame(&mut w, with_warning(None, f), f);
    select_field(&mut w, "Destination port");
    assert_eq!(outlines(&w).len(), 0);
    assert_eq!(red_cells(&w).0.len(), 0);
}

/// Whether the details column shows the value `text` whole, under the panel's title.
fn value_shows(w: &Window, text: &str) -> bool {
    let top = w.text("Frame details").bottom();
    let value = w.text(text);
    value.top() > top && value.bottom() <= SCREEN.y
}

/// The red field of the destination, row 13 of the details column, below its first height.
const DEST: WarningKind = WarningKind::IpDestination {
    addr: [224, 224, 0, 99],
};
const DEST_TEXT: &str = "224.224.0.99: not in the table";

/// A run opened after another shows the red field of its frame though the same frame (channel
/// and index) was shown last in the run before.
#[test]
fn a_frame_of_a_newly_opened_run_scrolls_to_its_red_field() {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(None, f), f);
    show_frame(&mut w, with_warning(Some(DEST), f), f);
    assert!(value_shows(&w, DEST_TEXT));
}

/// The scroll to the red field happens once: scrolled away by hand, the column stays; selected
/// again after no frame was, the frame scrolls to its red field again.
#[test]
fn the_scroll_to_the_red_field_comes_once_a_selection() {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(Some(DEST), f), f);
    assert!(value_shows(&w, DEST_TEXT));
    let over = w.text("Frame details").center() + Vec2::new(0.0, 60.0);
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
    assert!(
        !value_shows(&w, DEST_TEXT),
        "the column stays where the user scrolled"
    );
    w.app.selected = None;
    settle(&mut w);
    w.app.selected = Some((0, f));
    settle(&mut w);
    assert!(
        value_shows(&w, DEST_TEXT),
        "selected again, the frame shows its red field"
    );
}

/// A long frame with a wrong SN, its last byte, shows the dump line of that byte.
#[test]
fn the_dump_of_a_long_frame_scrolls_to_its_wrong_byte() {
    let mut w = Window::open(|_| Start::default());
    let ch = &w.run().channels[0];
    let (f, n) = (0..ch.frames.len())
        .map(|i| (idx32(i), details::frame_bytes(w.run(), 0, idx32(i)).len()))
        .max_by_key(|&(_, n)| n)
        .expect("frames");
    assert!(
        n > 400,
        "a frame longer than the dump's first height: {n} B"
    );
    show_frame(&mut w, with_warning(Some(WarningKind::SnRestart), f), f);
    let offset = format!(
        "{:04x}",
        (n - 1) / details::HEX_PER_LINE * details::HEX_PER_LINE
    );
    let (at, clip) = offset_at(&w, &offset).expect("the dump line of the SN");
    assert!(
        clip.contains_rect(at),
        "{offset} at {at:?}, shown in {clip:?}"
    );
    assert!(at.bottom() <= SCREEN.y, "{offset} at {at:?}");
}

/// The longest texts of the frame checks stay on one line in the column of the details panel.
#[test]
fn the_longest_frame_check_texts_fit_the_details_column() {
    let mut w = Window::open(|_| Start::default());
    let (path, mut run) = sabre();
    let f = vl_frames(&run, 17)[0];
    let frame = &mut run.channels[0].frames[f as usize];
    frame.captured = 1514;
    frame.udp = Some((65_535, 65_535));
    for kind in [
        WarningKind::FrameLong { lmax: 1518 },
        WarningKind::SourceMac {
            mac: [0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        },
        WarningKind::IpChecksum {
            found: 0xffff,
            expected: 0xfffe,
        },
        WarningKind::IpLength {
            total: 65_535,
            room: 1499,
        },
        WarningKind::IpDestination {
            addr: [255, 255, 255, 255],
        },
        WarningKind::UdpPorts,
    ] {
        run.warnings.push(Warning::at(kind, Net::A, 0, 0, Some(f)));
    }
    let fields = details::fields(&run, 0, f);
    w.app.show(Doc::new(&path, run));
    w.app.selected = Some((0, f));
    w.app.details_open = true;
    w.pass(vec![]);
    w.pass(vec![]);
    let column = w.text(fields[0].key).left();
    let red = fields.iter().filter(|d| d.tone == details::Tone::Red);
    assert_eq!(red.clone().count(), 6, "{fields:?}");
    for d in red {
        let value = w.text(&d.value);
        assert!(
            value.right() <= column + 400.0,
            "{:?} is cut off: {value}",
            d.value
        );
        assert!(value.height() < 20.0, "{:?} on one line: {value}", d.value);
    }
}

/// A frame selected with a field a frame check found wrong scrolls the details column so that
/// field shows, at the panel's first height.
#[test]
fn the_details_column_shows_the_wrong_field_of_a_selected_frame() {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(Some(DEST), f), f);
    assert!(value_shows(&w, DEST_TEXT), "the field shows");
    // the field tree scrolls to its wrong field too, which lies below its first height
    let row = tree_row(&w, "Destination address");
    let tree = w.text("Fields").bottom();
    assert!(
        row.top() > tree && row.bottom() <= SCREEN.y,
        "the tree's field shows: {row}, tree from {tree}"
    );
}

/// A frame selected with its wrong field in a group the user closed opens that group and shows
/// the field's row.
#[test]
fn the_field_tree_opens_the_closed_group_of_the_wrong_field() {
    let mut w = Window::open(|_| Start::default());
    let (f, clean) = (vl_frames(w.run(), 17)[0], vl_frames(w.run(), 17)[1]);
    show_frame(&mut w, with_warning(Some(DEST), f), clean);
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
    w.app.selected = Some((0, f));
    settle(&mut w);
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

/// The wrong field's value and its rows in the field tree are filled labels drawn as a red frame
/// (its ground, its text); a frame without a warning shows its fields as before, plain.
#[test]
fn the_wrong_field_is_a_filled_red_label_and_a_clean_frame_has_none() {
    let (ground, text) = (pal::RED_DARK, pal::RED_TEXT);
    let mut w = Window::open(|_| Start::default());
    let (f, clean) = (vl_frames(w.run(), 17)[0], vl_frames(w.run(), 17)[1]);
    let opened = with_warning(Some(WarningKind::UdpPorts), f);
    let fields = details::fields(&opened.1, 0, f);
    let plain = details::fields(&opened.1, 0, clean);
    show_frame(&mut w, opened, f);
    let value = &fields
        .iter()
        .find(|d| d.tone == details::Tone::Red)
        .expect("the wrong field")
        .value;
    assert_eq!(w.ground_of(w.text(value)), Some(ground), "{value:?}");
    assert_eq!(w.text_colour(value), Some(text), "{value:?}");
    for name in ["Source port", "Destination port"] {
        assert_eq!(w.ground_of(tree_row(&w, name)), Some(ground), "{name}");
        assert_eq!(w.text_colour(name), Some(text), "{name}");
    }
    assert_ne!(w.ground_of(tree_row(&w, "Length")), Some(ground));

    w.app.selected = Some((0, clean));
    settle(&mut w);
    let top = w.text("Frame details").bottom();
    let red = w
        .painted()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Rect(x) if x.fill == ground && x.rect.top() > top));
    assert!(!red, "no red label on a frame without a warning");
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
    for name in ["Source port", "Destination port"] {
        assert_ne!(w.ground_of(tree_row(&w, name)), Some(ground), "{name}");
        assert_ne!(w.text_colour(name), Some(text), "{name}");
    }
}

/// The least window.
const LEAST: Vec2 = Vec2::new(640.0, 360.0);
/// Least height of the panel, px.
const LEAST_PANEL: f32 = 120.0;

/// The bench capture in a window of `size`, a frame's details shown.
fn panel_in(size: Vec2) -> Window {
    let mut w = Window::open(|_| Start::default());
    w.screen = size;
    let f = vl_frames(w.run(), 17)[0];
    show_frame(&mut w, with_warning(None, f), f);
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

/// With the summary open in the least window the panel gets lower than its least height, dragged or
/// not: the overview and the legend above it and its title row with × stay whole.
#[test]
fn the_panel_under_the_summary_in_the_least_window_keeps_its_title_row() {
    let mut w = panel_in(LEAST);
    w.app.summary_open = true;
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
