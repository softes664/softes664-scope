// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The outline of a selected field's bytes in the dump: one rect around their run on each line,
//! outside the cells, in the hex and the character columns.

use super::super::*;

/// The cells of a dump line at a 7 x 15 px character.
const CELLS: LineCells = LineCells {
    origin: Pos2::new(10.0, 40.0),
    cw: 7.0,
    row_h: 15.0,
};

/// Bytes of dump line `n` of a long frame.
fn line(n: usize) -> Range<usize> {
    n * HEX_PER_LINE..(n + 1) * HEX_PER_LINE
}

/// Whether `a` and `b` share some area (touching edges do not).
fn overlap(a: Rect, b: Rect) -> bool {
    let i = a.intersect(b);
    i.width() > 0.0 && i.height() > 0.0
}

/// Checks the outline of `sel` on every line it may touch, in one column: its stroke holds the
/// selected cells and stays off the others; with `apart` (cells with space between them) it is
/// also off the selected cells.
fn check_column(column: &str, cell: impl Fn(usize) -> Rect, gap: Vec2, sel: &Range<usize>) {
    let apart = gap.x > 0.0;
    for n in 0..4 {
        let line = line(n);
        let outline = selection_outline(&line, sel, &cell, gap);
        let on_line = sel.start < line.end && line.start < sel.end;
        assert_eq!(outline.is_some(), on_line, "{column} {sel:?} line {n}");
        let Some(outline) = outline else { continue };
        let stroke = outline.expand(OUTLINE_STROKE);
        for k in 0..HEX_PER_LINE {
            let c = cell(k);
            if sel.contains(&(line.start + k)) {
                assert!(
                    stroke.contains_rect(c),
                    "{column} {sel:?} line {n}: byte {k} {c:?} not inside {stroke:?}"
                );
                // the selected cell with the gap all round: the stroke is off its glyph
                assert!(
                    !apart || outline.contains_rect(c.expand2(gap)),
                    "{column} {sel:?} line {n}: byte {k} {c:?} under the stroke of {outline:?}"
                );
            } else {
                assert!(
                    !overlap(stroke, c),
                    "{column} {sel:?} line {n}: unselected byte {k} {c:?} under {stroke:?}"
                );
            }
        }
    }
}

#[test]
fn one_outline_per_line_around_the_selected_cells_and_off_the_others() {
    let selections = [
        // one byte; the UDP ports of FS-29 (34..38, line 2); a field across the hex group gap
        5..6,
        34..38,
        6..12,
        // a field wrapping onto the next line, and one over three lines
        14..19,
        12..40,
    ];
    for sel in &selections {
        check_column("hex", |k| CELLS.hex(k), HEX_OUTLINE_GAP, sel);
        check_column("ascii", |k| CELLS.ascii(k), ASCII_OUTLINE_GAP, sel);
    }
    // one rect for a whole run, not one a cell: two selected bytes give a rect over both
    let two = selection_outline(&line(2), &(36..38), |k| CELLS.hex(k), HEX_OUTLINE_GAP)
        .expect("bytes 36 and 37 are on line 2");
    assert!(two.contains_rect(CELLS.hex(4)) && two.contains_rect(CELLS.hex(5)));
    // the hex cells are apart: the outline keeps a gap off the next cells too; the characters
    // touch: the stroke lies inside their run
    const { assert!(HEX_OUTLINE_GAP.x > 0.0 && HEX_OUTLINE_GAP.x + OUTLINE_STROKE < CELLS.cw) };
    const { assert!(ASCII_OUTLINE_GAP.x + OUTLINE_STROKE <= 0.0) };
}
