// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A warning's chip and the frames it names have one colour (`chip_tone` and the frame look).

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use super::*;
use crate::gui::search::Search;
use crate::gui::summary::{ChipTone, chip_query, chip_tone, groups};
use scope_core::query::Target;
use scope_file::scenario;

/// Looks of the frames of `r`, per channel.
fn looks(r: &Run) -> Vec<Vec<Look>> {
    TimelineIndex::new(r)
        .channels
        .into_iter()
        .map(|c| c.looks)
        .collect()
}

/// Three frames of VL 17 on A and their copies on B, 1 us later, all on time.
fn ab_run(warnings: Vec<Warning>) -> Run {
    let frames = |net, at: i64| {
        (0..3)
            .map(|k| {
                let mut f = frame(at + k * 1_000_000, 0x11, u8::try_from(k + 1).unwrap_or(0));
                f.net = Some(net);
                f
            })
            .collect()
    };
    run(
        vec![
            channel(Net::A, frames(Net::A, 0), Vec::new()),
            channel(Net::B, frames(Net::B, 1_000), Vec::new()),
        ],
        warnings,
    )
}

/// A warning of `kind` on frame `i` of channel `c`.
fn on(kind: WarningKind, c: usize, i: u32) -> Warning {
    let net = if c == 0 { Net::A } else { Net::B };
    Warning::at(kind, net, c, 0, Some(i))
}

/// The chip of `kind` has the colour `want` of the frames its warnings name.
fn chip_is(kind: WarningKind, want: Look) {
    assert_eq!(tone_look(chip_tone(kind)), want, "chip of {kind:?}");
}

#[test]
fn late_and_copy_missing_are_orange() {
    let mut r = ab_run(vec![on(WarningKind::Late, 0, 1)]);
    r.channels[0].frames[1].late_ns = Some(50_001);
    r.warnings.push(Warning {
        other: Some((0, 2)),
        ..Warning::at(WarningKind::CopyMissing, Net::B, 1, 0, None)
    });
    let l = looks(&r);
    assert_eq!(l[0], [Look::Normal, Look::Alert, Look::Alert]);
    assert_eq!(l[1], [Look::Normal; 3]);
    chip_is(WarningKind::Late, Look::Alert);
    chip_is(WarningKind::CopyMissing, Look::Alert);
}

#[test]
fn copy_skew_and_copy_sn_differs_are_pink_on_both_copies() {
    let skew = Warning {
        other: Some((0, 1)),
        ..on(WarningKind::CopySkew, 1, 1)
    };
    let differs = Warning {
        other: Some((0, 2)),
        ..on(WarningKind::CopySnDiffers, 1, 2)
    };
    let mut r = ab_run(vec![skew, differs]);
    r.channels[1].frames[2].sn = 77;
    for c in [0, 1] {
        r.channels[c].frames[1].copy_skew_ns = Some(600_000);
    }
    let l = looks(&r);
    for c in [0, 1] {
        assert_eq!(
            l[c],
            [Look::Normal, Look::Apart, Look::Apart],
            "channel {c}"
        );
    }
    chip_is(WarningKind::CopySkew, Look::Apart);
    chip_is(WarningKind::CopySnDiffers, Look::Apart);
}

#[test]
fn sn_rejected_and_sn_restart_are_red() {
    let r = ab_run(vec![
        on(WarningKind::SnRejected { psn: 1 }, 0, 1),
        on(WarningKind::SnRestart, 1, 2),
    ]);
    let l = looks(&r);
    assert_eq!(l[0], [Look::Normal, Look::Red, Look::Normal]);
    assert_eq!(l[1], [Look::Normal, Look::Normal, Look::Red]);
    chip_is(WarningKind::SnRejected { psn: 1 }, Look::Red);
    chip_is(WarningKind::SnRestart, Look::Red);
    assert_eq!(chip_tone(WarningKind::SnRestart), ChipTone::Red);
}

/// One warning of each frame check kind.
fn frame_checks() -> impl Iterator<Item = WarningKind> {
    WarningKind::ALL.into_iter().filter(|k| k.is_frame_check())
}

#[test]
fn the_frame_checks_are_red() {
    for kind in frame_checks() {
        let l = looks(&ab_run(vec![on(kind, 0, 1)]));
        assert_eq!(l[0], [Look::Normal, Look::Red, Look::Normal], "{kind:?}");
        assert_eq!(l[1], [Look::Normal; 3], "{kind:?}: its copy");
        chip_is(kind, Look::Red);
    }
}

/// The chip of `kind` is drawn as a frame of look `look`: its ground the frame's main colour,
/// its text the colour of the text on the frame.
fn chip_drawn_as(kind: WarningKind, look: Look) {
    let (_, main, text) = look.colours();
    assert_eq!(
        chip_tone(kind).colours(),
        (main, text),
        "chip of {kind:?} as its {look:?} frame"
    );
}

#[test]
fn every_chip_is_drawn_as_the_frame_it_names() {
    let red = [WarningKind::SnRejected { psn: 1 }, WarningKind::SnRestart]
        .into_iter()
        .chain(frame_checks())
        .chain([WarningKind::NetworksMixed { frames: 1 }]);
    let orange = [
        WarningKind::Late,
        WarningKind::CopyMissing,
        WarningKind::Unmatched,
        WarningKind::IncompleteMessage,
        WarningKind::NetworkFromInterface,
    ];
    let pink = [WarningKind::CopySkew, WarningKind::CopySnDiffers];
    let grey = [
        WarningKind::Unparsed,
        WarningKind::Other,
        WarningKind::HostFrame,
    ];
    let families = [
        (red.collect::<Vec<_>>(), pal::RED_DARK, pal::RED_TEXT),
        (orange.to_vec(), pal::ALERT_DARK, pal::ALERT_TEXT),
        (pink.to_vec(), pal::APART_DARK, pal::APART_TEXT),
        (grey.to_vec(), pal::UNPARSED_DARK, pal::UNPARSED_TEXT),
    ];
    for (kinds, main, text) in families {
        for kind in kinds {
            let w = Warning {
                other: Some((1, 1)),
                ..on(kind, 0, 1)
            };
            let look = looks(&ab_run(vec![w]))[0][1];
            assert_eq!(look.colours().1, main, "{kind:?}: its frame");
            assert_eq!(look.colours().2, text, "{kind:?}: the text on its frame");
            chip_drawn_as(kind, look);
        }
    }
    // a missing frame's chip is drawn as the orange of its slot mark
    chip_drawn_as(WarningKind::Missing, Look::Alert);
    assert_eq!(
        chip_tone(WarningKind::Missing).colours().0,
        pal::SLOT_MISSING
    );
}

#[test]
fn a_chip_that_names_no_frame_is_drawn_as_a_frame_of_its_family() {
    let kinds: Vec<WarningKind> = WarningKind::ALL
        .into_iter()
        .filter(|k| !k.names_target())
        .collect();
    assert!(kinds.len() >= 15, "{kinds:?}");
    for kind in kinds {
        chip_drawn_as(kind, tone_look(chip_tone(kind)));
    }
    chip_drawn_as(WarningKind::Drops { n: 1 }, Look::Red);
    chip_drawn_as(WarningKind::NoTable, Look::Alert);
}

#[test]
fn unmatched_and_incomplete_message_are_orange() {
    let r = ab_run(vec![
        on(WarningKind::Unmatched, 0, 0),
        on(WarningKind::IncompleteMessage, 1, 2),
    ]);
    let l = looks(&r);
    assert_eq!(l[0], [Look::Alert, Look::Normal, Look::Normal]);
    assert_eq!(l[1], [Look::Normal, Look::Normal, Look::Alert]);
    chip_is(WarningKind::Unmatched, Look::Alert);
    chip_is(WarningKind::IncompleteMessage, Look::Alert);
}

#[test]
fn unparsed_and_other_are_grey_and_unparsed_keeps_its_outline() {
    let mut r = ab_run(vec![
        on(WarningKind::Unparsed, 0, 0),
        on(WarningKind::Other, 0, 1),
    ]);
    r.channels[0].frames[0].kind = FrameKind::Unparsed(scope_core::model::Unparsed::Short);
    r.channels[0].frames[1].kind = FrameKind::Other(scope_core::model::Proto::Arp);
    assert_eq!(looks(&r)[0], [Look::Grey, Look::Grey, Look::Normal]);
    assert_eq!(outline_of(&r.channels[0].frames[0]), Some(pal::TEXT_ERROR));
    chip_is(WarningKind::Unparsed, Look::Grey);
    chip_is(WarningKind::Other, Look::Grey);
    assert_eq!(chip_tone(WarningKind::Unparsed), ChipTone::Grey);
}

#[test]
fn host_frames_are_all_grey_and_keep_the_host_outline() {
    // one warning per channel, on the first frame the host sent
    let mut r = ab_run(vec![on(WarningKind::HostFrame, 0, 1)]);
    for i in [1, 2] {
        r.channels[0].frames[i].from_host = true;
    }
    assert_eq!(looks(&r)[0], [Look::Normal, Look::Grey, Look::Grey]);
    assert_eq!(outline_of(&r.channels[0].frames[2]), Some(pal::HOST_MARK));
    chip_is(WarningKind::HostFrame, Look::Grey);
}

#[test]
fn networks_mixed_makes_the_frames_of_the_other_network_red() {
    // one warning per channel, on the first frame of the other network
    let mut r = ab_run(vec![on(WarningKind::NetworksMixed { frames: 2 }, 0, 0)]);
    for i in [0, 2] {
        r.channels[0].frames[i].net = Some(Net::B);
    }
    let l = looks(&r);
    assert_eq!(l[0], [Look::Red, Look::Normal, Look::Red]);
    assert_eq!(l[1], [Look::Normal; 3], "B's frames are on their network");
    chip_is(WarningKind::NetworksMixed { frames: 2 }, Look::Red);
}

#[test]
fn network_from_interface_makes_those_frames_orange_on_every_port() {
    // one warning per run, on the first such frame
    let mut r = ab_run(vec![on(WarningKind::NetworkFromInterface, 0, 1)]);
    for (c, i) in [(0, 1), (0, 2), (1, 0)] {
        r.channels[c].frames[i].net_from_iface = true;
    }
    let l = looks(&r);
    assert_eq!(l[0], [Look::Normal, Look::Alert, Look::Alert]);
    assert_eq!(l[1], [Look::Alert, Look::Normal, Look::Normal]);
    chip_is(WarningKind::NetworkFromInterface, Look::Alert);
}

#[test]
fn missing_names_a_slot_and_its_mark_is_the_chip_s_orange() {
    let r = ab_run(vec![Warning {
        slot: Some((0, 0)),
        ..Warning::at(WarningKind::Missing, Net::A, 0, 0, None)
    }]);
    assert!(looks(&r).iter().flatten().all(|&l| l == Look::Normal));
    chip_is(WarningKind::Missing, Look::Alert);
    assert_eq!(pal::SLOT_MISSING, Look::Alert.colours().1);
}

#[test]
fn every_kind_that_names_a_frame_gives_it_the_colour_of_its_chip() {
    // the frame and, for the kinds that name it, the other copy
    let kinds: Vec<WarningKind> = WarningKind::ALL
        .into_iter()
        .filter(|k| k.names_target() && *k != WarningKind::Missing)
        .collect();
    assert!(kinds.len() >= 13, "{kinds:?}");
    for kind in kinds {
        let w = Warning {
            other: Some((1, 1)),
            ..on(kind, 0, 1)
        };
        let l = looks(&ab_run(vec![w]));
        let want = tone_look(chip_tone(kind));
        assert_eq!(l[0][1], want, "{kind:?}: its frame");
        assert_eq!(l[1][1], want, "{kind:?}: the other copy");
        assert_eq!(l[0][0], Look::Normal, "{kind:?}: a frame it does not name");
    }
}

#[test]
fn grey_wins_then_red_then_pink_then_orange() {
    let mut f = frame(0, 0x11, 1);
    f.late_ns = Some(50_001);
    assert_eq!(frame_look(&f, Some(1_000), Look::Normal), Look::Alert);
    f.copy_skew_ns = Some(600_000);
    assert_eq!(frame_look(&f, Some(1_000), Look::Alert), Look::Apart);
    assert_eq!(frame_look(&f, Some(1_000), Look::Red), Look::Red);
    f.from_host = true;
    assert_eq!(frame_look(&f, Some(1_000), Look::Red), Look::Grey);
    f.from_host = false;
    f.kind = FrameKind::Other(scope_core::model::Proto::Arp);
    assert_eq!(frame_look(&f, Some(1_000), Look::Red), Look::Grey);
}

#[test]
fn a_bar_with_a_red_frame_is_red() {
    let mut r = ab_run(vec![on(WarningKind::SnRestart, 0, 2)]);
    r.channels[0].frames[0].copy_skew_ns = Some(600_000);
    r.channels[0].frames[1].late_ns = Some(50_001);
    let row = &TimelineIndex::new(&r).channels[0].all;
    assert_eq!(row.look_of(0..3), Look::Red);
    assert_eq!(row.look_of(0..2), Look::Apart);
    assert_eq!(row.look_of(1..2), Look::Alert);
}

#[test]
fn red_look_has_its_own_colours() {
    let (light, dark, text) = Look::Red.colours();
    assert_eq!(
        (light, dark, text),
        (pal::RED_LIGHT, pal::RED_DARK, pal::RED_TEXT)
    );
    for other in [Look::Normal, Look::Alert, Look::Apart, Look::Grey] {
        let (l, d, _) = other.colours();
        assert!(l != light && d != dark, "{other:?}");
    }
}

/// Scenario `id` of the catalogue (`tests/data/scenarios.toml`), its capture written and read as
/// a user opens it.
pub(super) fn scenario_source(id: &str) -> scope_file::Source {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/scenarios.toml");
    let all = scenario::load(&file).expect("the scenario catalogue loads");
    let e = all.into_iter().find(|e| e.id == id).expect("the scenario");
    let f = e.scenario.frames().expect("the scenario's frames");
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join(format!("{id}.scope.pcapng"));
    let out = BufWriter::new(File::create(&path).expect("the capture file"));
    let out = scenario::write_capture(out, &e, &f).expect("the capture is written");
    out.into_inner().expect("the capture is flushed");
    scope_file::read(&path).expect("the capture opens")
}

fn scenario_run(id: &str) -> Run {
    scenario_source(id).into_run()
}

#[test]
fn each_chip_s_search_finds_frames_of_its_colour_in_the_sn_and_field_scenarios() {
    // a click on a chip searches with its query: every frame it finds has the chip's colour
    for (id, n_chips) in [
        ("FS-18", 2),
        ("FS-19", 2),
        ("FS-20", 2),
        ("FS-21", 2),
        ("FS-23", 2),
        ("FS-13", 1),
        ("FS-25", 1),
        ("FS-27", 1),
        ("FS-28", 1),
        ("FS-24", 2),
        ("FS-29", 1),
        ("FS-30", 1),
    ] {
        let r = scenario_run(id);
        let l = looks(&r);
        let queries: Vec<(WarningKind, String)> = groups(&r)
            .into_iter()
            .filter_map(|g| Some((g.kind, chip_query(g.kind, g.net)?)))
            .collect();
        assert_eq!(queries.len(), n_chips, "{id}: {queries:?}");
        for (kind, q) in queries {
            let mut search = Search::default();
            search.set_text(&r, &q);
            assert!(search.can_step(), "{id}: {q} finds nothing");
            for t in &search.targets {
                let Target::Frame { channel, frame, .. } = *t else {
                    panic!("{id}: {q} finds {t:?}");
                };
                let look = l[channel][frame as usize];
                assert_eq!(look, tone_look(chip_tone(kind)), "{id}: {q}");
            }
        }
    }
}
