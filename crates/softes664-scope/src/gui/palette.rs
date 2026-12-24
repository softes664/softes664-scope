// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Colours of the viewer, all in one place: a dark ground, blue frames, orange for what needs a
//! look, pink for copies too far apart, red for an SN out of sequence or a wrong frame field,
//! green for the allowed jitter. A warning chip and a fault in the details look like their frame:
//! its main colour for the ground, its text colour for the text.

use egui::Color32;
use scope_core::layout::Tint;

// ground and chrome
/// Window and timeline ground.
pub const BG: Color32 = Color32::from_rgb(0x14, 0x16, 0x1a);
/// Top bar.
pub const BAR: Color32 = Color32::from_rgb(0x18, 0x1b, 0x20);
/// Lines between bars.
pub const BORDER: Color32 = Color32::from_rgb(0x26, 0x2b, 0x33);
/// Stronger lines: axis base line, button borders.
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x34, 0x3b, 0x46);
/// Buttons.
pub const BUTTON: Color32 = Color32::from_rgb(0x23, 0x28, 0x30);
/// Buttons under the pointer.
pub const BUTTON_HOVER: Color32 = Color32::from_rgb(0x2c, 0x32, 0x3c);
pub const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xeb);
/// Secondary text: file name, row subtitles, the base time.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9a, 0xa3, 0xad);
/// Error text.
pub const TEXT_ERROR: Color32 = Color32::from_rgb(0xff, 0xb0, 0x70);

// axis and rows
pub const TICK: Color32 = Color32::from_rgb(0x5b, 0x64, 0x70);
pub const TICK_LABEL: Color32 = Color32::from_rgb(0xb7, 0xbe, 0xc7);
/// Vertical grid lines at the ticks.
pub const GRID: Color32 = Color32::from_rgb(0x1f, 0x24, 0x2b);
/// Line under each row.
pub const ROW_LINE: Color32 = Color32::from_rgb(0x22, 0x27, 0x2e);
/// Ground of a channel row (network A or B); VL rows use [`BG`].
pub const CHANNEL_ROW: Color32 = Color32::from_rgb(0x17, 0x1a, 0x1f);
/// Label of a channel row under the pointer.
pub const LABEL_HOVER: Color32 = Color32::from_rgb(0x1c, 0x20, 0x26);

// frames: (light part = preamble, FCS, IFG; dark part = captured bytes; text on the dark part)
/// Light parts of a frame (computed: preamble + SFD, FCS, IFG).
pub const FRAME_LIGHT: Color32 = Color32::from_rgb(0x9d, 0xbc, 0xf2);
/// Captured bytes of a frame.
pub const FRAME_DARK: Color32 = Color32::from_rgb(0x2f, 0x6f, 0xdb);
pub const FRAME_TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
/// Light parts of a frame at an end of the capture, whose copy or rest of the message is not there.
pub const AT_END_LIGHT: Color32 = Color32::from_rgb(0x3a, 0x4c, 0x6e);
/// Captured bytes of such a frame.
pub const AT_END_DARK: Color32 = Color32::from_rgb(0x1a, 0x2b, 0x46);
pub const AT_END_TEXT: Color32 = FRAME_LIGHT;
/// Dashed border of such a frame.
pub const AT_END_BORDER: Color32 = Color32::from_rgb(0x6f, 0x9b, 0xe6);
/// A bar for such frames, too narrow for dashes: the mean of the dashes and the ground between.
pub const AT_END_BAR: Color32 = Color32::from_rgb(0x4d, 0x6e, 0xa6);
/// Light parts of a late frame or one whose copy is missing on the other network.
pub const ALERT_LIGHT: Color32 = Color32::from_rgb(0xf6, 0xc7, 0x9a);
/// Captured bytes of such a frame; also a slot without a frame.
pub const ALERT_DARK: Color32 = Color32::from_rgb(0xf0, 0x8c, 0x2e);
pub const ALERT_TEXT: Color32 = Color32::from_rgb(0x14, 0x16, 0x1a);
/// Light parts of both copies of a frame when they are too far apart.
pub const APART_LIGHT: Color32 = Color32::from_rgb(0xf5, 0xa9, 0xcc);
/// Captured bytes of such a copy.
pub const APART_DARK: Color32 = Color32::from_rgb(0xe0, 0x55, 0x9a);
/// Text on them: dark, at a contrast of 5.1 against 3.5 of white.
pub const APART_TEXT: Color32 = Color32::from_rgb(0x14, 0x16, 0x1a);
/// Light parts of a frame with an SN out of sequence or a wrong field, or of the other network
/// on its port.
pub const RED_LIGHT: Color32 = Color32::from_rgb(0xf0, 0xa0, 0x88);
/// Captured bytes of such a frame: the red that passes the palette checks against the other
/// frame, marker and allowed-jitter colours on [`BG`].
pub const RED_DARK: Color32 = Color32::from_rgb(0xe0, 0x42, 0x10);
/// Text on them: white, at an APCA contrast of 73 against 35 of the dark text.
pub const RED_TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
/// Light parts of a frame that could not be parsed.
pub const UNPARSED_LIGHT: Color32 = Color32::from_rgb(0xa3, 0xab, 0xb5);
/// Captured bytes of a frame that could not be parsed.
pub const UNPARSED_DARK: Color32 = Color32::from_rgb(0x5b, 0x64, 0x70);
pub const UNPARSED_TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xeb);
/// 1 px outline of a frame sent by the capturing host (its stamps may use another clock).
pub const HOST_MARK: Color32 = Color32::from_rgb(0x7f, 0xc8, 0xd6);

// schedule
/// Slot marker (triangle and dashed line) of a slot with its frame.
pub const SLOT: Color32 = Color32::from_rgb(0x8b, 0x95, 0xa1);
/// Slot marker of a slot without a frame (missing, or copy missing).
pub const SLOT_MISSING: Color32 = ALERT_DARK;
/// Window of the allowed jitter after a slot: rgba(110, 200, 140, 0.16), premultiplied.
pub const JITTER_BAND: Color32 = Color32::from_rgba_premultiplied(18, 32, 22, 41);
/// Its mark in the legend, stronger to be seen at that size: rgba(110, 200, 140, 0.35) on [`BG`],
/// opaque so that it is the same on the ground of the list.
pub const JITTER_SWATCH: Color32 = Color32::from_rgb(0x34, 0x54, 0x42);

// legend
/// The word in its line, and the texts of its list.
pub const LEGEND_WORD: Color32 = Color32::from_rgb(0xbe, 0xc4, 0xce);
pub const LEGEND_TEXT: Color32 = Color32::from_rgb(0xe1, 0xe5, 0xec);
/// Ground and border of the list.
pub const LEGEND_LIST: Color32 = Color32::from_rgb(0x1b, 0x1e, 0x27);
pub const LEGEND_LIST_BORDER: Color32 = Color32::from_rgb(0x3e, 0x44, 0x52);

// the part of a network's rows without frames, before its first or after its last one
/// Its ground and the stripes on it.
pub const NO_FRAMES: Color32 = Color32::from_rgb(0x23, 0x27, 0x2e);
pub const NO_FRAMES_STRIPE: Color32 = BORDER_STRONG;
/// The line at its border, and the words in it.
pub const NO_FRAMES_BORDER: Color32 = SLOT;
pub const NO_FRAMES_TEXT: Color32 = TICK_LABEL;

// markers
/// Marker M1: a solid line and its tag in the marker bar.
pub const MARKER_M1: Color32 = Color32::from_rgb(0xff, 0xd1, 0x66);
/// Marker M2: a dashed line and its tag in the marker bar.
pub const MARKER_M2: Color32 = Color32::from_rgb(0x7f, 0xd1, 0xff);
/// The M2 − M1 value in the marker bar.
pub const MARKER_DIFF: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

// summary, warnings, details, minimap
/// Ring around the selected frame.
pub const SELECTED: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
/// Thin outline of a search match on the timeline: a muted amber of the alert family.
pub const SEARCH_OUTLINE: Color32 = Color32::from_rgb(0xc8, 0x9a, 0x52);
/// Ground and text of a fault shown as a filled label (the wrong field's value and tree row,
/// its bytes, the hint of a search term that does not parse): those of a red frame.
pub const FAULT_LABEL: (Color32, Color32) = (RED_DARK, RED_TEXT);
/// Details panel ground (as the top bar) and its hex dump.
pub const PANEL: Color32 = BAR;
pub const HEX_TEXT: Color32 = Color32::from_rgb(0xc9, 0xd0, 0xd8);
/// Close (×) button glyph of the details panel.
pub const CLOSE: Color32 = TICK_LABEL;
/// A value that is fine (lateness within the allowed jitter).
pub const VALUE_OK: Color32 = Color32::from_rgb(0x8f, 0xe0, 0xa8);
/// A value that needs a look (lateness above the allowed jitter, no copy on the other network).
pub const VALUE_ALERT: Color32 = Color32::from_rgb(0xff, 0xb0, 0x70);
/// The A/B skew of copies too far apart, and the other copy's SN of copies with different SNs.
pub const VALUE_APART: Color32 = APART_LIGHT;
/// Minimap of the whole run: ground and border.
pub const MINIMAP_BG: Color32 = Color32::from_rgb(0x1b, 0x1f, 0x25);
pub const MINIMAP_BORDER: Color32 = Color32::from_rgb(0x2b, 0x31, 0x3a);
/// The visible window on the minimap: rgba(158, 203, 255, 0.25), premultiplied, and its border.
pub const MINIMAP_WINDOW: Color32 = Color32::from_rgba_premultiplied(40, 51, 64, 64);
pub const MINIMAP_WINDOW_BORDER: Color32 = Color32::from_rgb(0x9e, 0xcb, 0xff);
/// Overlay while a file is dragged over the window.
pub const DROP_OVERLAY: Color32 = Color32::from_rgba_premultiplied(10, 13, 16, 200);

// capture dialog
/// Ground and border of the window, and the line under its title.
pub const DIALOG: Color32 = Color32::from_rgb(0x1a, 0x1d, 0x24);
pub const DIALOG_BORDER: Color32 = Color32::from_rgb(0x33, 0x38, 0x45);
pub const DIALOG_LINE: Color32 = Color32::from_rgb(0x2a, 0x2f, 0x3a);
/// Shadow of the window: rgba(0, 0, 0, 0.53).
pub const DIALOG_SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 136);
pub const DIALOG_TEXT: Color32 = Color32::from_rgb(0xdf, 0xe3, 0xea);
/// Explanations, units and the close button.
pub const DIALOG_WEAK: Color32 = Color32::from_rgb(0x8b, 0x93, 0xa1);
/// A channel's port, between the two.
pub const DIALOG_PORT: Color32 = Color32::from_rgb(0xb3, 0xba, 0xc6);
/// "More options" and the right column of a list.
pub const DIALOG_MORE: Color32 = Color32::from_rgb(0x9a, 0xa6, 0xba);
/// Fields and lists: ground, border, border with the keyboard, text of an empty field.
pub const FIELD: Color32 = Color32::from_rgb(0x10, 0x12, 0x18);
pub const FIELD_BORDER: Color32 = Color32::from_rgb(0x3a, 0x41, 0x50);
pub const FIELD_FOCUS: Color32 = CHECK;
pub const FIELD_HINT: Color32 = Color32::from_rgb(0x69, 0x71, 0x81);
/// Lines between the items of a list, the chosen item and the one under the pointer.
pub const LIST_LINE: Color32 = Color32::from_rgb(0x26, 0x2b, 0x35);
pub const LIST_CHOSEN: Color32 = Color32::from_rgb(0x24, 0x40, 0x7c);
pub const LIST_HOVER: Color32 = Color32::from_rgb(0x1c, 0x21, 0x2b);
/// Buttons: ground, under the pointer, border.
pub const DIALOG_BUTTON: Color32 = Color32::from_rgb(0x2a, 0x30, 0x3c);
pub const DIALOG_BUTTON_HOVER: Color32 = Color32::from_rgb(0x34, 0x3b, 0x49);
pub const DIALOG_BUTTON_BORDER: Color32 = Color32::from_rgb(0x41, 0x49, 0x58);
/// Boxes: a channel's row and the options.
pub const BOX: Color32 = Color32::from_rgb(0x15, 0x18, 0x1f);
pub const BOX_BORDER: Color32 = Color32::from_rgb(0x2f, 0x35, 0x41);
/// A ticked box; the border of an empty one.
pub const CHECK: Color32 = Color32::from_rgb(0x3f, 0x74, 0xe0);
pub const CHECK_BORDER: Color32 = Color32::from_rgb(0x59, 0x61, 0x6f);
/// Connected, cable connected, frames of a running capture.
pub const DIALOG_OK: Color32 = Color32::from_rgb(0x6c, 0xc7, 0x88);
/// Start button (green) and Stop button (orange).
pub const CAPTURE_START: Color32 = Color32::from_rgb(0x2f, 0x9e, 0x5b);
pub const CAPTURE_STOP: Color32 = Color32::from_rgb(0xc2, 0x41, 0x0c);

/// Colour of a field group, for its tree swatch and its bytes in the dump (see
/// [`tint_fill`]). Taken from the timeline palette, so no new hue; the
/// tint is muted by its alpha, not by a darker colour. Five distinct entries.
#[must_use]
pub fn tint_colour(t: Tint) -> Color32 {
    match t {
        Tint::Ethernet => FRAME_DARK,
        Tint::Ipv4 => VALUE_OK,
        Tint::Udp => MARKER_M1,
        Tint::Payload => UNPARSED_DARK,
        Tint::Sequence => HOST_MARK,
    }
}

/// Background of a dump byte of a field: the group's colour at 24 % over the ground
/// (alpha 63 of 255); the selected field is filled with the full colour.
#[must_use]
pub fn tint_fill(t: Tint, selected: bool) -> Color32 {
    let c = tint_colour(t);
    if selected {
        return c;
    }
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 63)
}

/// Text of a dump byte: the plain hex colour, or on the selected field's full fill the ground
/// colour when the fill is light and white when it is dark, so it stays readable.
#[must_use]
pub fn tint_text(t: Tint, selected: bool) -> Color32 {
    if !selected {
        return HEX_TEXT;
    }
    if luminance(tint_colour(t)) > 0.3 {
        BG
    } else {
        Color32::WHITE
    }
}

/// Fill and text of a dump byte of a field of group tint `tint` (`None` outside every field),
/// `selected` when its field is: a `wrong` byte (one a warning marks) looks as a red frame on the
/// timeline, the others take [`tint_fill`] and [`tint_text`].
#[must_use]
pub fn byte_colours(tint: Option<Tint>, selected: bool, wrong: bool) -> (Option<Color32>, Color32) {
    if wrong {
        return (Some(FAULT_LABEL.0), FAULT_LABEL.1);
    }
    (
        tint.map(|t| tint_fill(t, selected)),
        tint.map_or(HEX_TEXT, |t| tint_text(t, selected)),
    )
}

/// Relative luminance of an opaque colour (WCAG 2, sRGB), 0 to 1.
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

#[cfg(test)]
mod tests {
    use scope_core::layout::Tint;

    use super::*;

    const ALL: [Tint; 5] = [
        Tint::Ethernet,
        Tint::Ipv4,
        Tint::Udp,
        Tint::Payload,
        Tint::Sequence,
    ];

    #[test]
    fn tints_come_from_the_timeline_palette() {
        let timeline = [
            FRAME_DARK,
            ALERT_DARK,
            UNPARSED_DARK,
            HOST_MARK,
            MARKER_M1,
            MARKER_M2,
            VALUE_OK,
        ];
        for t in ALL {
            assert!(timeline.contains(&tint_colour(t)), "{t:?}");
        }
    }

    #[test]
    fn five_tints_are_distinct() {
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                assert_ne!(tint_colour(*a), tint_colour(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn tint_fill_is_muted_and_selection_is_full() {
        for t in ALL {
            let plain = tint_fill(t, false);
            let selected = tint_fill(t, true);
            // at most 25 % of 255 over the ground, the selected field the full colour
            assert!(plain.a() > 0 && plain.a() <= 63, "{t:?}: {}", plain.a());
            assert_eq!(selected, tint_colour(t), "{t:?}");
            // same hue; egui stores premultiplied, and at alpha 63 the rounding is up to 4 steps
            let [pr, pg, pb, _] = plain.to_srgba_unmultiplied();
            let [sr, sg, sb, _] = selected.to_srgba_unmultiplied();
            for (p, s) in [(pr, sr), (pg, sg), (pb, sb)] {
                assert!(p.abs_diff(s) <= 4, "{t:?}: {p} vs {s}");
            }
        }
    }

    /// WCAG 2 contrast ratio of two opaque colours, 1 to 21.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn contrast_is_the_wcag_ratio() {
        assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(BG, BG) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_text_on_each_frame_keeps_its_contrast() {
        // a chip and a filled fault label are drawn as their frame, so they have its contrast;
        // the figures are pinned so that a change of a frame colour shows here
        use crate::gui::timeline::Look;
        for (look, least) in [
            (Look::Normal, 4.75),
            (Look::AtEnd, 7.3),
            (Look::Alert, 7.32),
            (Look::Apart, 5.11),
            (Look::Red, 4.23),
            (Look::Grey, 4.88),
        ] {
            let (_, ground, text) = look.colours();
            let ratio = contrast(text, ground);
            assert!(ratio >= least, "{look:?}: {ratio}");
        }
    }

    #[test]
    fn a_wrong_byte_looks_as_a_red_frame_and_the_others_keep_their_tint() {
        for t in ALL.map(Some).into_iter().chain([None]) {
            for selected in [false, true] {
                let red = byte_colours(t, selected, true);
                assert_eq!(red, (Some(RED_DARK), RED_TEXT), "{t:?} {selected}");
                let plain = byte_colours(t, selected, false);
                let want = (
                    t.map(|t| tint_fill(t, selected)),
                    t.map_or(HEX_TEXT, |t| tint_text(t, selected)),
                );
                assert_eq!(plain, want, "{t:?} {selected}");
            }
        }
    }

    #[test]
    fn selected_text_is_dark_on_light_fills_and_white_on_dark_ones() {
        for t in [Tint::Ipv4, Tint::Udp, Tint::Sequence] {
            assert_eq!(tint_text(t, true), BG, "{t:?}");
        }
        for t in [Tint::Ethernet, Tint::Payload] {
            assert_eq!(tint_text(t, true), Color32::WHITE, "{t:?}");
        }
        for t in ALL {
            assert_eq!(tint_text(t, false), HEX_TEXT, "{t:?}");
        }
    }
}
