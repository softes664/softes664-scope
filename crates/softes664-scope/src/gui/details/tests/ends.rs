// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the details say of a frame whose copy or rest of the message lies beyond an end of the
//! capture.

use super::*;
use crate::gui::timeline::tests::ends::cut_scenario;
use scope_core::model::{End, Span};

const MS: i64 = 1_000_000;

fn value(run: &Run, (c, i): (usize, u32), key: &str) -> (String, Tone) {
    let f = fields(run, c, i).into_iter().find(|f| f.key == key);
    let f = f.unwrap_or_else(|| panic!("no field {key}"));
    (f.value, f.tone)
}

fn ms(t_ns: i64) -> String {
    format!("{} ms", axis::fixed_ms(t_ns, 3))
}

fn span(run: &Run, c: usize) -> Span {
    run.channels[c].ends.span.expect("VL frames")
}

/// The good scenario, each channel with its frames in its range, ns from the first slot.
fn cut(ranges: [(i64, i64); 2]) -> Run {
    cut_scenario("FS-01", ranges, |_, _, _| false)
}

#[test]
fn a_frame_without_a_copy_names_the_end_of_the_other_network() {
    let late = (30 * MS, i64::MAX);
    let early = (0, 290 * MS);
    let whole = (0, i64::MAX);
    for (ranges, c, want) in [
        ([early, whole], 1, "last frame of network A"),
        ([whole, early], 0, "last frame of network B"),
        ([late, whole], 1, "first frame of network A"),
        ([whole, late], 0, "first frame of network B"),
    ] {
        let run = cut(ranges);
        let other = span(&run, 1 - c);
        let no_copy = &run.channels[c].ends.no_copy;
        assert!(no_copy.len() > 1, "{want}");
        for &(i, end) in no_copy {
            let t = match end {
                End::First => other.first_ns,
                End::Last => other.last_ns,
            };
            let want = format!("no copy: {want} at {}", ms(t));
            assert_eq!(value(&run, (c, i), "A/B skew"), (want, Tone::Normal));
        }
    }
}

#[test]
fn the_time_is_the_start_of_that_frame_on_the_same_axis() {
    let run = cut([(0, 290 * MS), (0, i64::MAX)]);
    let last = run.channels[0].frames.len() - 1;
    let start = value(&run, (0, idx(last)), "Start").0;
    let (i, _) = run.channels[1].ends.no_copy[0];
    let said = value(&run, (1, i), "A/B skew").0;
    let t = said
        .split(" at ")
        .nth(1)
        .and_then(|t| t.strip_suffix(" ms"));
    assert!(start.starts_with(t.expect("a time")), "{said:?}, {start:?}");
}

#[test]
fn a_frame_of_a_cut_message_names_the_end_of_its_own_network() {
    // VL 19 sends its messages in two fragments, 4 ms apart
    let (from, to) = (37 * MS, 257 * MS);
    let run = cut([(from, to); 2]);
    for c in [0, 1] {
        let net = run.channels[c].net;
        let s = span(&run, c);
        let cut = run.channels[c].ends.cut.clone();
        assert_ne!(cut, [] as [(u32, End); 0]);
        for (i, end) in cut {
            let f = &run.channels[c].frames[i as usize];
            // how many fragments the message has is not known, and without its beginning the
            // number of this one neither
            let (fragment, which, t) = match end {
                End::First => (format!("? · offset {}", f.frag_off), "first", s.first_ns),
                End::Last => ("1 / ? · offset 0".to_owned(), "last", s.last_ns),
            };
            let want = format!(
                "{fragment} · message cut: {which} frame of network {net:?} at {}",
                ms(t)
            );
            assert_eq!(value(&run, (c, i), "Fragment"), (want, Tone::Normal));
        }
        // the others say no more than before
        let whole = run.channels[c].frames.iter().position(|f| f.frag_n == 2);
        let whole = (c, idx(whole.expect("a whole message")));
        assert!(!value(&run, whole, "Fragment").0.contains("cut"));
    }
}

#[test]
fn a_message_cut_at_both_ends_says_it_once() {
    let mut run = cut([(37 * MS, 257 * MS); 2]);
    let s = span(&run, 0);
    run.channels[0].ends.cut = vec![(7, End::First), (7, End::Last)];
    let (said, _) = value(&run, (0, 7), "Fragment");
    let want = format!(
        " · message cut: first frame of network A at {}, last at {}",
        ms(s.first_ns),
        ms(s.last_ns)
    );
    let off = run.channels[0].frames[7].frag_off;
    assert_eq!(said, format!("? · offset {off}{want}"));
}

#[test]
fn a_frame_with_both_reasons_says_both() {
    // the first fragment of B's last message, sent after A's last frame
    let run = cut([(0, 250 * MS), (0, 257 * MS)]);
    let b = &run.channels[1].ends;
    let both = b.cut.iter().find(|f| b.no_copy.contains(f));
    let i = both.expect("a frame in both lists").0;
    assert!(value(&run, (1, i), "A/B skew").0.contains("of network A"));
    assert!(value(&run, (1, i), "Fragment").0.contains("of network B"));
}
