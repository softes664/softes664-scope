// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The states of a run in which a code is judged (TOR-TXCAP-161), those of its placement: the same
//! faults in runs with a fitting placement, with none that fits and with none taken, each with and
//! without a pause.

use super::super::no_placement;
use super::*;

/// The codes that a run judges without a placement alone.
const LEFT_OUT: [&str; 10] = [
    "MSG-011", "MSG-012", "MSG-013", "MSG-014", "SEQ-006", "SEQ-007", "TIME-004", "TIME-005",
    "TIME-006", "UDP-007",
];

/// The kit's table with the messages of VL 19 on the sub-VLs 0 and 1 in turn.
fn table() -> Table {
    testkit::with_sub_vls(testkit::sample(), 2, &[0, 1])
}

/// The frames 0 to 16 of a run of [`table`], with `has_pause` and seven periods lost before the
/// frame 9, and at the frames of these indices a fault each:
/// - 4, VL 17: the UDP ports of no transmit port, so its message has no port either;
/// - 5, VL 18: another UDP checksum;
/// - 9, VL 18, and 12, VL 17: another sequence number and the number 0, each after the pause.
fn faulty(has_pause: bool) -> (Vec<Rec>, Vec<(usize, u32)>) {
    let mut recs = testkit::recs(&testkit::run(&table(), 12));
    let mut marks = Vec::new();
    if has_pause {
        recs.drain(9..37);
        marks.push((9, 1));
    }
    recs.truncate(17);
    recs[4].data[35] ^= 1;
    recs[5].data[41] ^= 1;
    *recs[9].data.last_mut().unwrap() ^= 0x40;
    *recs[12].data.last_mut().unwrap() = 0;
    (recs, marks)
}

/// The codes of the file of the run on `recs` and `marks`, which fails; the option changes nothing
/// of its output, which names the requirements `judged` whatever the file says.
fn codes(recs: &[Rec], marks: &[(usize, u32)], judged: &[u16]) -> BTreeSet<String> {
    let setup = setup_of(&table(), recs, marks);
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let ran = super::super::result::ran(&setup, Faults::default());
    assert_eq!(ran.output, lines.join("\n") + "\n");
    for uid in judged {
        let start = format!("FAIL TOR-TXCAP-{uid:03} frame ");
        assert!(lines.iter().any(|l| l.starts_with(&start)), "{lines:#?}");
    }
    let detail = detail(&setup);
    let of_reason = |l: &String| {
        let words = l.strip_prefix("reason ")?;
        Some(words.split(' ').nth(1).unwrap().to_owned())
    };
    detail.iter().filter_map(of_reason).collect()
}

/// Asserts that of the codes `of` those of `want` are in `found` and no other.
#[track_caller]
fn assert_of(found: &BTreeSet<String>, of: &[&str], want: &[&str]) {
    let found: Vec<&str> = found
        .iter()
        .map(String::as_str)
        .filter(|code| of.contains(code))
        .collect();
    assert_eq!(found, want);
}

/// The codes looked at: those of the word `placed`, of `sure` and of `fitting` that [`faulty`] has
/// a fault of.
const LOOKED_AT: [&str; 8] = [
    "MSG-007", "SEQ-003", "SEQ-004", "SEQ-005", "TIME-013", "UDP-002", "UDP-005", "UDP-006",
];

/// Those of them that come in a run without a pause whose frames fit no placement.
const SURE: [&str; 5] = ["MSG-007", "SEQ-005", "TIME-013", "UDP-002", "UDP-005"];

#[test]
fn tor_txcap_161_a_fitting_placement_has_the_codes_of_placed_sure_and_fitting() {
    let (recs, marks) = faulty(true);
    let found = codes(&recs, &marks, &[35, 43, 77, 101]);
    let want = [
        "MSG-007", "SEQ-003", "SEQ-004", "SEQ-005", "UDP-002", "UDP-005",
    ];
    assert_of(&found, &LOOKED_AT, &want);
    assert_of(&found, &LEFT_OUT, &[]);
}

/// The first frame is of no VL, so no placement fits. The text answer names the frames that fail
/// under the nearest one as before.
#[test]
fn tor_txcap_161_with_a_pause_and_no_fit_the_codes_of_sure_and_fitting_are_left_out() {
    let (mut recs, marks) = faulty(true);
    recs[0].data[5] = 0x99;
    let found = codes(&recs, &marks, &[35, 43, 50, 77, 101]);
    assert_of(&found, &LOOKED_AT, &["SEQ-004", "TIME-013", "UDP-002"]);
    assert_of(&found, &LEFT_OUT, &[]);
}

/// Without a pause no entry of one counts: the codes of the datagrams and of the sub-VLs come
/// though no placement fits.
#[test]
fn tor_txcap_161_without_a_pause_the_codes_of_sure_need_no_fit() {
    let (mut recs, marks) = faulty(false);
    recs[0].data[5] = 0x99;
    let found = codes(&recs, &marks, &[35, 43, 50, 101]);
    assert_of(&found, &LOOKED_AT, &SURE);
    assert_of(&found, &LEFT_OUT, &[]);
}

/// Frames closer than the BAG allows, in a capture with a pause and in one of fewer frames than
/// two periods and one: the run has the codes of what it leaves out and none of a placement.
#[test]
fn tor_txcap_161_without_a_placement_the_codes_of_unplaced_come_alone() {
    let (mut recs, marks) = faulty(true);
    recs[4].stamp_ns -= 1_000_000;
    let found = codes(&recs, &marks, &[91]);
    assert_of(&found, &LOOKED_AT, &[]);
    assert_of(&found, &LEFT_OUT, &LEFT_OUT);
    let found = codes(&recs[..8], &[], &[91]);
    assert_of(&found, &LOOKED_AT, &[]);
    assert_of(&found, &LEFT_OUT, &LEFT_OUT);
    // Long enough without a pause it is placed.
    let found = codes(&recs[..9], &[], &[91, 95]);
    assert_of(&found, &LOOKED_AT, &SURE);
    assert_of(&found, &LEFT_OUT, &[]);
}

/// The word about the datagram and the one about the run are both needed: without a whole UDP
/// header no other code of it comes, whatever the placement is.
#[test]
fn tor_txcap_161_a_udp_header_cut_short_has_its_code_alone() {
    let t = testkit::sample();
    let of_udp = [
        "UDP-001", "UDP-002", "UDP-003", "UDP-004", "UDP-005", "UDP-006",
    ];
    for (has_pause, fits) in [(false, true), (true, true), (true, false)] {
        let (mut recs, marks) = if has_pause {
            kit_recs(&[0..9, 36..45], 0)
        } else {
            kit_recs(&[0..18; 1], 0)
        };
        let id = u16::from_be_bytes([recs[4].data[18], recs[4].data[19]]);
        let sn = *recs[4].data.last().unwrap();
        let short = &testkit::datagram(&t, 0, 1)[..7];
        recs[4].data = testkit::frame(&t, 0, short, id, testkit::flags(0, false), sn);
        if !fits {
            recs[0].data[5] = 0x99;
        }
        let setup = setup_of(&t, &recs, &marks);
        let (_, status) = setup.run();
        assert_eq!(status, 1);
        let detail = detail(&setup);
        let head = if fits {
            "placement fits=yes"
        } else {
            "placement fits=no"
        };
        assert_eq!(detail[0], head);
        let code = |l: &String| {
            let code = l.split(' ').nth(2).unwrap_or_default();
            of_udp.iter().find(|of| **of == code).copied()
        };
        let found: Vec<&str> = detail.iter().filter_map(code).collect();
        assert_eq!(found, ["UDP-001"], "{has_pause} {fits}: {detail:#?}");
    }
}

/// The reasons of a run that ends before there is a placement, and those of a step that could hide
/// a frame, which has a fitting one.
#[test]
fn tor_txcap_161_a_refused_placement_and_a_hiding_step_keep_their_reasons() {
    let refused = Setup::n().kit(&[0..9, 40..43], 0);
    assert_eq!(refused.run().1, 2);
    let reasons = |setup: &Setup| -> Vec<String> {
        let mut lines = detail(setup);
        lines.retain(|l| l.starts_with("reason "));
        lines
    };
    let want = "reason not-judged TIME-007 TOR-TXCAP-110 frame 10 frames=3 least=4";
    assert_eq!(reasons(&refused), [want]);
    timing::tor_txcap_109_158_a_step_that_could_hide_a_frame_has_a_reason_for_each_vl();
    timing::tor_txcap_143_a_run_that_fails_has_the_reasons_of_its_steps_too();
    // No ES frame: neither a placement nor a run that leaves one out.
    let empty = setup_of(&testkit::sample(), &[], &[]);
    assert_eq!(
        reasons(&empty),
        ["reason failure TIME-001 TOR-TXCAP-050 run"]
    );
    // The same capture without a pause and without a frame too soon has no reason at all.
    assert_eq!(reasons(&no_placement::capture(&[0..9; 1], 0)), [""; 0]);
}
