// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::super::timeline::Look;
use super::*;
use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::layout::{FieldSpan, Tint, field_at};
use scope_core::model::{RawChannel, Warning};
use scope_core::table::{NETWORK_A, NETWORK_B};

mod checks;
mod dump;
mod ends;

/// Frames `(channel, frame)` whose copy is missing on the other network: those the model's
/// `CopyMissing` warnings point at, as the timeline marks them.
fn copy_missing_frames(run: &Run) -> std::collections::HashSet<(usize, u32)> {
    run.warnings
        .iter()
        .filter(|w| w.kind == WarningKind::CopyMissing)
        .filter_map(|w| w.other)
        .collect()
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
fn lateness_text_against_the_allowed_jitter() {
    let limit = Some(196_960);
    for (late, text, tone) in [
        (1_234, "1.234 us  ≤ allowed jitter (196.960 us)", Tone::Ok),
        (-640, "−640 ns  ≤ allowed jitter (196.960 us)", Tone::Ok),
        (0, "0 ns  ≤ allowed jitter (196.960 us)", Tone::Ok),
        // exactly the limit is within it
        (
            196_960,
            "196.960 us  ≤ allowed jitter (196.960 us)",
            Tone::Ok,
        ),
        (
            196_961,
            "196.961 us  > allowed jitter (196.960 us)",
            Tone::Alert,
        ),
    ] {
        assert_eq!(lateness_text(Some(late), limit), (text.to_owned(), tone));
    }
    assert_eq!(
        lateness_text(Some(500), None),
        ("500 ns  (allowed jitter unknown)".to_owned(), Tone::Normal)
    );
    assert_eq!(lateness_text(None, limit).0, "no slot");
}

#[test]
fn skew_text_is_b_minus_a_and_approximate() {
    assert_eq!(
        skew_text(Net::A, 1_000, Twin::At(4_500)),
        (
            "3.500 us (B − A) approx. (separate port clocks)".to_owned(),
            Tone::Normal
        )
    );
    // seen from B the sign stays B − A
    assert_eq!(
        skew_text(Net::B, 4_500, Twin::At(1_000)).0,
        "3.500 us (B − A) approx. (separate port clocks)"
    );
    assert_eq!(
        skew_text(Net::B, 1_000, Twin::At(1_640)).0,
        "−640 ns (B − A) approx. (separate port clocks)"
    );
    assert_eq!(
        skew_text(Net::A, 0, Twin::Missing),
        ("no copy on B".to_owned(), Tone::Alert)
    );
    assert_eq!(
        skew_text(Net::A, 0, Twin::NotCaptured),
        ("B not captured".to_owned(), Tone::Normal)
    );
    // no alert where the model raises no CopyMissing
    assert_eq!(
        skew_text(Net::B, 0, Twin::NotScheduled),
        ("VL not on A".to_owned(), Tone::Normal)
    );
    assert_eq!(skew_text(Net::A, 0, Twin::Unknown).1, Tone::Normal);
    assert_eq!(skew_text(Net::A, 0, Twin::NoSlot).1, Tone::Normal);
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
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let run = scope_file::open::open(&path).expect("tx_100 opens");
    let ch = &run.channels[0];
    let i = ch.vls[0].frames[0];
    let f = &ch.frames[i as usize];
    let got = fields(&run, 0, i);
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
            "Fragment",
            "Slot",
            "Lateness",
            "A/B skew"
        ]
    );
    assert_eq!(got[1].value, ch.vls[0].vl_id.to_string());
    assert_eq!(got[4].value, wire_text(f.captured, f.wire_ns));
    assert_eq!(got[5].value, format!("{} B", f.captured));
    // only A captured
    let within = "≤ allowed jitter (196.960 us)";
    assert!(got[10].value.ends_with(within), "{}", got[10].value);
    assert_eq!(got[10].tone, Tone::Ok);
    assert_eq!(got[11].value, "B not captured");
    assert_eq!(frame_bytes(&run, 0, i).len(), usize::from(f.captured));
    assert!(title(ch, i).starts_with("Network A · VL "));
    // out of range: nothing, no panic
    let none = fields(&run, 0, u32::MAX);
    assert!(none.is_empty(), "{none:?}");
    let none = fields(&run, 9, 0);
    assert!(none.is_empty(), "{none:?}");
    let bytes = frame_bytes(&run, 0, u32::MAX);
    assert!(bytes.is_empty(), "{bytes:?}");
}

#[test]
fn the_sn_field_of_a_frame_with_an_sn_warning_is_red() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut run = scope_file::open::open(&path).expect("tx_100 opens");
    run.channels[0].frames[4].sn = 0;
    let sn3 = run.channels[0].frames[3].sn;
    run.warnings.extend([
        Warning::at(WarningKind::SnRejected { psn: 20 }, Net::A, 0, 0, Some(3)),
        Warning::at(WarningKind::SnRestart, Net::A, 0, 0, Some(4)),
    ]);
    let sn = |i: u32| {
        fields(&run, 0, i)
            .into_iter()
            .find(|f| f.key == "SN")
            .unwrap()
    };
    let f = sn(3);
    assert_eq!(
        (f.value, f.tone),
        (format!("{sn3}, after 20: a receiver drops it"), Tone::Red)
    );
    let f = sn(4);
    assert_eq!(
        (f.value.as_str(), f.tone),
        ("0: the sender restarted", Tone::Red)
    );
    let f = sn(5);
    assert_eq!(
        (f.value, f.tone),
        (run.channels[0].frames[5].sn.to_string(), Tone::Normal)
    );
}

/// `tx_100` on A and a copy of it on B, 3.5 us later, its table sending every VL on both
/// networks unless `a_only`; B's frame `drop` left out.
fn ab_run(a_only: bool, drop: Option<usize>) -> Run {
    ab_run_with(a_only, |k| Some(k) != drop, |_| {})
}

/// [`ab_run`] keeping B's frames `keep_b`, with `meta` applied to the run values.
fn ab_run_with(
    a_only: bool,
    keep_b: impl Fn(usize) -> bool,
    meta: impl FnOnce(&mut scope_core::model::Meta),
) -> Run {
    let mut src = ab_source(a_only, keep_b);
    meta(&mut src.meta);
    src.into_run()
}

/// `tx_100` on A and a copy of it on B (3.5 us later) keeping the frames `keep_b` takes.
fn ab_source(a_only: bool, keep_b: impl Fn(usize) -> bool) -> scope_file::Source {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = scope_file::trio::read(&path, None, None).expect("tx_100 reads");
    if !a_only {
        for v in &mut src.table.as_mut().unwrap().vls {
            v.networks = NETWORK_A | NETWORK_B;
        }
    }
    let a = src.channels[0].clone();
    let mut b = scope_core::model::RawChannel::new("port2", Some(Net::B));
    for (k, (s, r)) in a.stamps.iter().zip(&a.ranges).enumerate() {
        if !keep_b(k) {
            continue;
        }
        let mut bytes = a.data[r.clone()].to_vec();
        bytes[SRC_NET_AT] = SRC_NET_B;
        b.push(s + 3_500, &bytes);
    }
    src.channels.push(b);
    src
}

fn skew(run: &Run, c: usize, i: u32) -> Field {
    fields(run, c, i)
        .into_iter()
        .find(|f| f.key == "A/B skew")
        .unwrap()
}

#[test]
fn fields_of_a_frame_with_a_twin_and_without() {
    let run = ab_run(false, Some(5));
    assert_eq!(run.channels[1].twins, Some(0));
    // frame 0 has its twin on B, 3.5 us later
    let f = skew(&run, 0, 0);
    assert_eq!(
        (f.value.as_str(), f.tone),
        (
            "3.500 us (B − A) approx. (separate port clocks)",
            Tone::Normal
        )
    );
    assert_eq!(skew(&run, 1, 0).value, f.value);
    // A's frame 5 lost its copy on B: alert, as the CopyMissing warning
    let f = skew(&run, 0, 5);
    assert_eq!((f.value.as_str(), f.tone), ("no copy on B", Tone::Alert));
    // the table sends the VLs on A only: no copy expected, no alert
    let run = ab_run(true, Some(5));
    let f = skew(&run, 0, 5);
    assert_eq!((f.value.as_str(), f.tone), ("VL not on B", Tone::Normal));
}

/// [`ab_source`] on one time base: B's port clock 2 ms ahead, read with an error of 200 ns.
fn measured_source() -> scope_file::Source {
    const AHEAD: i64 = 2_000_000;
    let mut src = ab_source(false, |_| true);
    for s in &mut src.channels[1].stamps {
        *s += AHEAD;
    }
    for (ch, (offset_ns, error_ns)) in src.channels.iter_mut().zip([(0, 0), (AHEAD, 200)]) {
        ch.clock = Some(scope_core::model::ClockOffset {
            offset_ns,
            error_ns,
        });
    }
    src
}

#[test]
fn the_error_of_a_skew_has_three_decimals_in_us() {
    for (error_ns, error) in [
        (0, "0.000"),
        (45, "0.045"),
        (1_005, "1.005"),
        (10_000, "10.000"),
    ] {
        assert_eq!(
            fmt_skew(3_500, error_ns),
            format!("3.500 us (B − A) ± {error} us")
        );
    }
}

#[test]
fn a_red_value_is_a_filled_label_as_a_red_frame_and_the_others_are_plain_text() {
    for (tone, colour) in [
        (Tone::Normal, pal::TEXT),
        (Tone::Ok, pal::VALUE_OK),
        (Tone::Alert, pal::VALUE_ALERT),
        (Tone::Apart, pal::VALUE_APART),
    ] {
        assert_eq!(tone.colours(), (None, colour), "{tone:?}");
    }
    assert!(![pal::TEXT, pal::VALUE_ALERT].contains(&pal::VALUE_APART));
    // a field's colour is its warning's, as on the frames
    assert_eq!(pal::VALUE_APART, Look::Apart.colours().0);
    let (_, main, text) = Look::Red.colours();
    assert_eq!(Tone::Red.colours(), (Some(main), text));
    assert_eq!(pal::FAULT_LABEL, (main, text));
}

#[test]
fn measured_skew_shows_its_error_and_the_limit_when_over() {
    let mut src = measured_source();
    let b = &mut src.channels[1].stamps;
    b[3] += 800_000 - 3_500;
    b[4] += 500_000 - 3_500;
    b[5] -= 640 + 3_500;
    let run = src.into_run();
    for (i, value, tone) in [
        (0, "3.500 us (B − A) ± 0.200 us", Tone::Normal),
        (
            3,
            "800.000 us (B − A) ± 0.200 us, limit 500.000 us",
            Tone::Apart,
        ),
        // exactly the limit is within it
        (4, "500.000 us (B − A) ± 0.200 us", Tone::Normal),
        (5, "−640 ns (B − A) ± 0.200 us", Tone::Normal),
    ] {
        let vl_sn = |c: usize| {
            let f = &run.channels[c].frames[i as usize];
            (f.vl, f.sn)
        };
        assert_eq!(vl_sn(0), vl_sn(1), "frame {i} is the same on both");
        for c in [0, 1] {
            let f = skew(&run, c, i);
            assert_eq!((f.value.as_str(), f.tone), (value, tone), "channel {c}");
        }
    }
}

#[test]
fn lateness_of_a_copy_too_far_away_stays_an_alert() {
    let mut src = measured_source();
    src.channels[1].stamps[3] += 800_000;
    let run = src.into_run();
    let tone = |key| {
        let f = fields(&run, 1, 3).into_iter().find(|f| f.key == key);
        f.expect("the row").tone
    };
    assert_eq!(tone("Lateness"), Tone::Alert);
    assert_eq!(tone("A/B skew"), Tone::Apart);
}

#[test]
fn measured_skew_wins_over_a_frame_without_a_twin() {
    let mut run = measured_source().into_run();
    let f = &mut run.channels[0].frames[0];
    f.slot = None;
    f.twin = None;
    assert_eq!(skew(&run, 0, 0).value, "3.500 us (B − A) ± 0.200 us");
}

/// The value and tone of field `key` of frame `i` of channel `c`, and the key of the field before
/// it; `None` without such a field.
fn field_after(run: &Run, c: usize, i: u32, key: &str) -> Option<(String, Tone, &'static str)> {
    let all = fields(run, c, i);
    let k = all.iter().position(|f| f.key == key)?;
    Some((all[k].value.clone(), all[k].tone, all[k - 1].key))
}

#[test]
fn copies_with_different_sns_pair_by_identification_and_name_each_other_s_sn_in_pink() {
    // B's copy of frame K carries another SN (the last captured byte), its IPv4 identification
    // kept: the copies pair, and each names the other's SN
    const K: usize = 700;
    let k = idx(K);
    let mut src = measured_source();
    let b = &mut src.channels[1];
    b.data[b.ranges[K].end - 1] ^= 0x40;
    let run = src.into_run();
    let (a, b) = (&run.channels[0].frames[K], &run.channels[1].frames[K]);
    assert_ne!(a.sn, b.sn);
    assert_eq!((a.copy_skew_ns, b.copy_skew_ns), (Some(3_500), Some(3_500)));
    assert_eq!(run.count(WarningKind::CopySnDiffers), 1);
    for (c, other_sn, other) in [(0, b.sn, "B"), (1, a.sn, "A")] {
        assert_eq!(
            field_after(&run, c, k, "Copy SN"),
            Some((format!("{other_sn} on {other}"), Tone::Apart, "SN")),
            "channel {c}"
        );
    }
    // the frames of other pairs have none
    assert_eq!(field_after(&run, 0, k + 1, "Copy SN"), None);
}

#[test]
fn a_twin_with_another_sn_and_identification_is_no_copy_in_a_measured_run() {
    // a frame of B in a later period carries another SN and IPv4 identification: it still fills
    // the slot of A's frame
    const K: usize = 700;
    let k = idx(K);
    let mut src = measured_source();
    let b = &mut src.channels[1];
    b.data[b.ranges[K].end - 1] ^= 0x40;
    // the IPv4 header starts at byte 14, its identification 4 bytes in
    b.data[b.ranges[K].start + 14 + 4] ^= 0x40;
    let run = src.into_run();
    let a = &run.channels[0].frames[K];
    assert_eq!((a.twin, a.copy_skew_ns), (Some(k), None));
    assert_ne!(a.sn, run.channels[1].frames[K].sn);
    for c in [0, 1] {
        let f = skew(&run, c, k);
        assert_eq!(
            (f.value.as_str(), f.tone),
            (
                "not paired with a copy (by SN or IPv4 identification)",
                Tone::Normal
            )
        );
        assert_eq!(field_after(&run, c, k, "Copy SN"), None);
    }
    // a lost copy keeps its own text and alert
    let mut src = measured_source();
    let b = &mut src.channels[1];
    b.stamps.remove(K);
    b.ranges.remove(K);
    let f = skew(&src.into_run(), 0, k);
    assert_eq!((f.value.as_str(), f.tone), ("no copy on B", Tone::Alert));
}

/// The first `n` frames of `ch`, `shift` ns later, as another capture port of its network.
fn poor_port(ch: &RawChannel, n: usize, shift: i64) -> RawChannel {
    let mut out = RawChannel::new("poor", ch.net);
    for (s, r) in ch.stamps.iter().zip(&ch.ranges).take(n) {
        out.push(s + shift, &ch.data[r.clone()]);
    }
    out.clock = ch.clock;
    out
}

#[test]
fn skew_is_measured_on_the_ports_with_the_most_frames() {
    const LATE: usize = 700;
    // a second port of the network, listed first, with few frames of it
    for (net, n, shift) in [
        (0, 1, 0),
        (0, 10, 0),
        (0, 60, 0),
        (1, 1, 0),
        (1, 60, 0),
        (1, 60, 10_000_000_000),
    ] {
        let what = format!("{n} frames on a second port of network {net}, {shift} ns later");
        let mut src = measured_source();
        src.channels[1].stamps[LATE] += 800_000;
        let poor = poor_port(&src.channels[net], n, shift);
        src.channels.insert(net, poor);
        let run = src.into_run();
        let CopySkew::Measured {
            channels,
            pairs,
            max_ns,
            ..
        } = run.copy_skew
        else {
            panic!("{what}: {:?}", run.copy_skew)
        };
        assert_eq!((pairs, max_ns), (2240, Some(803_500)), "{what}");
        assert_eq!(run.count(WarningKind::CopySkew), 1, "{what}");
        assert!(!channels.contains(&net), "{what}");
        for (c, ch) in run.channels.iter().enumerate() {
            for i in 0..ch.frames.len() {
                let text = skew(&run, c, idx(i)).value;
                assert!(!text.contains("not paired"), "{what}: {text}");
                if channels.contains(&c) {
                    assert!(text.contains(" ± 0.200 us"), "{what}: {text}");
                }
            }
        }
    }
}

#[test]
fn a_twin_on_a_port_that_is_not_compared_has_no_skew() {
    // 60 frames fit A's first port to the schedule: it has the twins, the other one the skew
    let mut src = measured_source();
    let poor = poor_port(&src.channels[0], 60, 0);
    src.channels.insert(0, poor);
    let run = src.into_run();
    assert_eq!(run.channels[0].twins, Some(2));
    let f = skew(&run, 0, 0);
    assert_eq!(
        (f.value.as_str(), f.tone),
        ("not measured on this A interface", Tone::Normal)
    );
}

#[test]
fn a_frame_sent_by_the_host_is_not_measured() {
    let mut src = measured_source();
    let b = &mut src.channels[1];
    let mac = b.ranges[0].start + 6;
    b.mac = b.data[mac..mac + 6].try_into().ok();
    // the host's frames keep their stamps: back to the clock of A
    for s in &mut b.stamps {
        *s -= 2_000_000;
    }
    let run = src.into_run();
    assert!(run.channels[1].frames[0].from_host);
    let f = skew(&run, 1, 0);
    assert_eq!(
        (f.value.as_str(), f.tone),
        ("not measured: sent by the capture host", Tone::Normal)
    );
}

#[test]
fn skew_with_two_channels_on_b_uses_the_paired_one() {
    // [A, B1, B2]: B1 a full copy 3.5 us later, B2 a copy 7 us later without frame 5; A's
    // frame 5 shows B1's copy, never another B2 frame
    let run_src = |n: usize| {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
        let mut src = scope_file::trio::read(&path, None, None).expect("tx_100 reads");
        for v in &mut src.table.as_mut().unwrap().vls {
            v.networks = NETWORK_A | NETWORK_B;
        }
        let a = src.channels[0].clone();
        for (name, d, drop) in [("port2", 3_500, None), ("port3", 7_000, Some(5))] {
            let mut b = scope_core::model::RawChannel::new(name, Some(Net::B));
            for (k, (s, r)) in a.stamps.iter().zip(&a.ranges).enumerate() {
                if Some(k) == drop {
                    continue;
                }
                let mut bytes = a.data[r.clone()].to_vec();
                bytes[SRC_NET_AT] = SRC_NET_B;
                b.push(s + d, &bytes);
            }
            src.channels.push(b);
        }
        assert_eq!(src.channels.len(), n);
        src.into_run()
    };
    let run = run_src(3);
    assert_eq!(run.channels[0].twins, Some(1));
    for i in [0, 5, 6] {
        assert_eq!(
            skew(&run, 0, i).value,
            "3.500 us (B − A) approx. (separate port clocks)",
            "A frame {i}"
        );
    }
    let f = skew(&run, 2, 0);
    assert_eq!(
        (f.value.as_str(), f.tone),
        ("A paired with another B interface", Tone::Normal)
    );
}

#[test]
fn no_copy_alert_only_where_the_model_reports_copy_missing() {
    // a quarter of B's frames is lost in the middle, then B stops after three quarters of A's
    // frames; the period count is unknown
    let n = ab_run(false, None).channels[0].frames.len();
    let (gap, end) = (n / 4..n / 2, 3 * n / 4);
    let run = ab_run_with(
        false,
        |k| k < end && !gap.contains(&k),
        |m| m.periods = None,
    );
    let missing = copy_missing_frames(&run);
    for k in 0..n {
        let f = skew(&run, 0, idx(k));
        let reported = gap.contains(&k);
        assert_eq!(missing.contains(&(0, idx(k))), reported, "frame {k}");
        if reported {
            assert_eq!((f.value.as_str(), f.tone), ("no copy on B", Tone::Alert));
        } else {
            assert_eq!(f.tone, Tone::Normal, "frame {k}");
            let b = run.channels[1].ends.span.expect("B has frames");
            let last = axis::fixed_ms(b.last_ns, 3);
            let want = format!("no copy: last frame of network B at {last} ms");
            assert_eq!(f.value == want, k >= end, "frame {k}: {}", f.value);
        }
    }

    // A (the reference) stops after half: B's frames past A's last period have no A slot
    let mut src = ab_source(false, |_| true);
    src.meta.periods = None;
    let a = &mut src.channels[0];
    let cut = a.ranges[n / 2].start;
    a.stamps.truncate(n / 2);
    a.ranges.truncate(n / 2);
    a.data.truncate(cut);
    let run = src.into_run();
    let missing = copy_missing_frames(&run);
    let ch = &run.channels[1];
    let last = axis::fixed_ms(run.channels[0].ends.span.expect("A has frames").last_ns, 3);
    let want = format!("no copy: last frame of network A at {last} ms");
    let mut outside = 0;
    for i in 0..ch.frames.len() {
        let i = idx(i);
        let f = skew(&run, 1, i);
        if missing.contains(&(1, i)) {
            assert_eq!((f.value.as_str(), f.tone), ("no copy on A", Tone::Alert));
        } else if ch.frames[i as usize].twin.is_none() && ch.frames[i as usize].slot.is_some() {
            assert_eq!(
                (f.value.as_str(), f.tone),
                (want.as_str(), Tone::Normal),
                "frame {i}"
            );
            outside += 1;
        } else {
            assert_ne!(f.tone, Tone::Alert, "frame {i}");
        }
    }
    assert!(outside > 0, "B frames past A's slots");
}

fn idx(i: usize) -> u32 {
    u32::try_from(i).unwrap()
}

#[test]
fn fields_of_an_other_traffic_frame() {
    let mut run = ab_run(false, None);
    let ch = &mut run.channels[0];
    ch.frames[3].kind = FrameKind::Other(scope_core::model::Proto::Arp);
    ch.frames[3].slot = None;
    ch.frames[3].twin = None;
    let got = fields(&run, 0, 3);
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
    let mut run = ab_run(false, None);
    run.channels[0].frames[1].from_host = true;
    let got = fields(&run, 0, 1);
    let sent = got
        .iter()
        .find(|d| d.key == "Sent by")
        .expect("row for a host frame");
    assert_eq!(sent.value, "capture host");
    let keys: Vec<&str> = got.iter().map(|d| d.key).collect();
    let captured = keys.iter().position(|k| *k == "Captured").unwrap();
    assert_eq!(keys[captured + 1], "Sent by", "right after Captured");
    let start = |run: &Run| {
        let f = fields(run, 0, 1).into_iter().find(|d| d.key == "Start");
        f.expect("row for the start").value
    };
    let marked = start(&run);
    // the same frame without the host flag: no such row, and its time is exact
    run.channels[0].frames[1].from_host = false;
    assert!(fields(&run, 0, 1).iter().all(|d| d.key != "Sent by"));
    let exact = start(&run);
    assert!(!exact.contains("approx."));
    assert_eq!(marked, format!("{exact} approx. (another clock)"));
}

#[test]
fn fields_of_an_unparsed_and_an_unmatched_frame() {
    let mut run = ab_run(false, None);
    let ch = &mut run.channels[0];
    ch.frames[3].kind = FrameKind::Unparsed(Unparsed::NotUdp);
    ch.frames[3].slot = None;
    ch.frames[3].twin = None;
    ch.frames[4].slot = None;
    ch.frames[4].twin = None;
    let got = fields(&run, 0, 3);
    let parsed = got.iter().find(|f| f.key == "Parsed").unwrap();
    assert_eq!(
        (parsed.value.as_str(), parsed.tone),
        ("no: not UDP", Tone::Alert)
    );
    assert!(got.iter().all(|f| f.key != "VL" && f.key != "UDP ports"));
    let slot = got.iter().find(|f| f.key == "Slot").unwrap();
    assert_eq!((slot.value.as_str(), slot.tone), ("none", Tone::Normal));
    assert!(title(&run.channels[0], 3).ends_with("(not parsed)"));
    // a data frame without a slot: Slot none in alert, no twin without a slot
    let got = fields(&run, 0, 4);
    let slot = got.iter().find(|f| f.key == "Slot").unwrap();
    assert_eq!((slot.value.as_str(), slot.tone), ("none", Tone::Alert));
    let f = skew(&run, 0, 4);
    assert_eq!(
        (f.value.as_str(), f.tone),
        ("no slot: no twin", Tone::Normal)
    );
}

#[test]
fn unparsed_reasons() {
    assert_eq!(unparsed_text(Unparsed::Short), "too short");
    assert_eq!(
        unparsed_text(Unparsed::MacConstant),
        "destination MAC is not a VL address"
    );
    assert_eq!(unparsed_text(Unparsed::NotIpv4), "not IPv4");
    assert_eq!(
        unparsed_text(Unparsed::NoNetwork),
        "no network from the source MAC"
    );
}
