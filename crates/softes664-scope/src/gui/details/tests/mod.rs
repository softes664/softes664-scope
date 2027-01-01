// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::super::timeline::Look;
use super::*;
use scope_core::layout::{FieldSpan, Tint, field_at};

mod dump;

fn tx100() -> Run {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open(&path).expect("tx_100 opens")
}

/// The fields of frame `i` of channel `c` of `run`, which has no result.
fn plain(run: &Run, c: usize, i: u32) -> Vec<Field> {
    fields(run, &Results::default(), c, i)
}

#[test]
fn wire_breakdown_text() {
    // 124 B at 100 Mb/s: (8 + 124 + 4 + 12) * 80 ns
    assert_eq!(
        wire_text(124, Some(148 * 80)),
        "8 + 124 + 4 + 12 B = 11.840 us"
    );
    assert_eq!(wire_text(60, Some(840)), "8 + 60 + 4 + 12 B = 840 ns");
    assert_eq!(
        wire_text(60, None),
        "8 + 60 + 4 + 12 B = 84 B (link speed unknown)"
    );
}

#[test]
fn dump_lines_of_16_bytes_and_the_rest() {
    let bytes: Vec<u8> = (0..=36).collect();
    let lines = dump_lines(&bytes);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].offset, 0);
    assert_eq!(lines[0].bytes, 0..16);
    assert_eq!(
        lines[0].hex,
        "00 01 02 03 04 05 06 07  08 09 0a 0b 0c 0d 0e 0f"
    );
    assert_eq!(lines[1].offset, 16);
    assert_eq!(
        lines[1].hex,
        "10 11 12 13 14 15 16 17  18 19 1a 1b 1c 1d 1e 1f"
    );
    // the last line holds the rest, its hex padded to the full width
    assert_eq!(lines[2].offset, 32);
    assert_eq!(lines[2].bytes, 32..37);
    assert_eq!(lines[2].hex, format!("{:<48}", "20 21 22 23 24"));
    assert!(lines.iter().all(|l| l.hex.chars().count() == HEX_WIDTH));
    // exactly one full line, and nothing
    assert_eq!(dump_lines(&bytes[..16]).len(), 1);
    let lines = dump_lines(&[]);
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn dump_ascii_column_shows_printable_bytes_and_dots() {
    let bytes: Vec<u8> = (0..=36).collect();
    let lines = dump_lines(&bytes);
    assert_eq!(lines[0].ascii, "................");
    assert_eq!(lines[1].ascii, "................");
    // 0x20 is the space, the first printable byte; 0x7f (DEL) is not printable
    assert_eq!(lines[2].ascii, " !\"#$");
    let odd = dump_lines(&[b'A', 0x7f, b'~', 0x00, 0x80]);
    assert_eq!(odd[0].ascii, "A.~..");
    assert_eq!(odd[0].hex, format!("{:<48}", "41 7f 7e 00 80"));
}

#[test]
fn hit_test_maps_columns_to_hex_and_ascii_bytes() {
    assert_eq!(hit(0), Some(Cell::Hex(0)));
    assert_eq!(hit(1), Some(Cell::Hex(0)));
    // the space between two bytes is no byte
    assert_eq!(hit(2), None);
    assert_eq!(hit(3), Some(Cell::Hex(1)));
    assert_eq!(hit(22), Some(Cell::Hex(7)));
    // the wider gap after the eighth byte
    assert_eq!(hit(23), None);
    assert_eq!(hit(24), None);
    assert_eq!(hit(hex_col(8)), Some(Cell::Hex(8)));
    assert_eq!(hit(hex_col(15) + 1), Some(Cell::Hex(15)));
    assert_eq!(hit(HEX_WIDTH), None);
    // the ASCII column
    assert_eq!(hit(ASCII_COL), Some(Cell::Ascii(0)));
    assert_eq!(hit(ASCII_COL + 15), Some(Cell::Ascii(15)));
    assert_eq!(hit(ASCII_COL + 16), None);
    assert_eq!(hit(ASCII_COL - 1), None);
}

#[test]
fn selected_field_maps_to_its_bytes() {
    let field = |name, bytes: Range<usize>| FieldSpan {
        name,
        bytes,
        value: String::new(),
    };
    let groups = vec![
        Group {
            name: "Ethernet",
            tint: Tint::Ethernet,
            fields: vec![field("Destination", 0..6), field("Source", 6..12)],
        },
        Group {
            name: "IPv4",
            tint: Tint::Ipv4,
            fields: vec![field("Version", 14..15)],
        },
    ];
    // a byte selects the field holding it, a field selects its bytes
    assert_eq!(field_at(&groups, 7), Some((0, 1)));
    assert_eq!(field_at(&groups, 14), Some((1, 0)));
    assert_eq!(field_at(&groups, 13), None);
    assert_eq!(selected_range(&groups, Some((0, 1))), Some(6..12));
    assert_eq!(selected_range(&groups, Some((1, 0))), Some(14..15));
    assert_eq!(selected_range(&groups, Some((1, 3))), None);
    assert_eq!(selected_range(&groups, None), None);
    // the row of a line: its byte range, clipped to the frame
    assert_eq!(dump_lines(&[0; 20])[1].bytes, 16..20);
}

#[test]
fn fragment_and_duration_texts() {
    assert_eq!(fragment_text(1, 2, 0), "1 / 2 · offset 0");
    assert_eq!(fragment_text(2, 2, 1480), "2 / 2 · offset 1480");
    assert_eq!(fragment_text(0, 0, 8), "? · offset 8");
    assert_eq!(fmt_diff(12_800), "12.800 us");
    assert_eq!(fmt_diff(-1_200), "−1.200 us");
    assert_eq!(fmt_diff(0), "0 ns");
}

#[test]
fn tx100_fields_of_a_frame() {
    let run = tx100();
    let ch = &run.channels[0];
    let i = ch.vls[0].frames[0];
    let f = &ch.frames[i as usize];
    let got = plain(&run, 0, i);
    let keys: Vec<&str> = got.iter().map(|d| d.key).collect();
    assert_eq!(
        keys,
        [
            "Network",
            "VL",
            "SN",
            "Start",
            "On wire",
            "Captured",
            "UDP ports",
            "IPv4 id",
            "Fragment"
        ]
    );
    assert_eq!(got[1].value, ch.vls[0].vl_id.to_string());
    assert_eq!(got[4].value, wire_text(f.captured, f.wire_ns));
    assert_eq!(got[5].value, format!("{} B", f.captured));
    assert!(got.iter().all(|f| f.tone == Tone::Normal));
    assert_eq!(frame_bytes(&run, 0, i).len(), usize::from(f.captured));
    assert!(title(ch, i).starts_with("Network A · VL "));
    // out of range: nothing, no panic
    let none = plain(&run, 0, u32::MAX);
    assert!(none.is_empty(), "{none:?}");
    let none = plain(&run, 9, 0);
    assert!(none.is_empty(), "{none:?}");
    let bytes = frame_bytes(&run, 0, u32::MAX);
    assert!(bytes.is_empty(), "{bytes:?}");
}

#[test]
fn fields_of_an_other_traffic_frame() {
    let mut run = tx100();
    let ch = &mut run.channels[0];
    ch.frames[3].kind = FrameKind::Other(scope_core::model::Proto::Arp);
    let got = plain(&run, 0, 3);
    let keys: Vec<&str> = got.iter().map(|d| d.key).collect();
    assert_eq!(
        keys,
        ["Network", "Start", "On wire", "Captured", "Protocol"]
    );
    assert_eq!(got[4].value, "ARP");
    assert_eq!(title(&run.channels[0], 3), "Network A · ARP");
}

#[test]
fn fields_of_a_frame_sent_by_the_capture_host() {
    let mut run = tx100();
    run.channels[0].frames[1].from_host = true;
    let got = plain(&run, 0, 1);
    let sent = got
        .iter()
        .find(|d| d.key == "Sent by")
        .expect("row for a host frame");
    assert_eq!(sent.value, "capture host");
    let keys: Vec<&str> = got.iter().map(|d| d.key).collect();
    let captured = keys.iter().position(|k| *k == "Captured").unwrap();
    assert_eq!(keys[captured + 1], "Sent by", "right after Captured");
    let start = |run: &Run| {
        let f = plain(run, 0, 1).into_iter().find(|d| d.key == "Start");
        f.expect("row for the start").value
    };
    let of_host = start(&run);
    // the same frame without the host flag: no such row, and the same time
    run.channels[0].frames[1].from_host = false;
    assert!(plain(&run, 0, 1).iter().all(|d| d.key != "Sent by"));
    assert_eq!(of_host, start(&run));
}

#[test]
fn fields_of_an_unparsed_frame() {
    let mut run = tx100();
    run.channels[0].frames[3].kind = FrameKind::Unparsed(Unparsed::NotUdp);
    let got = plain(&run, 0, 3);
    let parsed = got.iter().find(|f| f.key == "Parsed").unwrap();
    assert_eq!(
        (parsed.value.as_str(), parsed.tone),
        ("no: not UDP", Tone::Normal)
    );
    assert!(got.iter().all(|f| f.key != "VL" && f.key != "UDP ports"));
    assert!(title(&run.channels[0], 3).ends_with("(not parsed)"));
}

#[test]
fn a_reason_is_a_filled_label_as_its_frame_and_the_others_are_plain_text() {
    assert_eq!(Tone::Normal.colours(), (None, pal::TEXT));
    for (tone, look) in [(Tone::Red, Look::Red), (Tone::NotJudged, Look::Grey)] {
        let (_, main, text) = look.colours();
        assert_eq!(tone.colours(), (Some(main), text), "{tone:?}");
    }
}

#[test]
fn unparsed_reasons() {
    assert_eq!(unparsed_text(Unparsed::Short), "too short");
    assert_eq!(unparsed_text(Unparsed::NotIpv4), "not IPv4");
    assert_eq!(
        unparsed_text(Unparsed::NoNetwork),
        "no network from the source MAC"
    );
}
