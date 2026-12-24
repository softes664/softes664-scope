// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A channel that was late for a while and came back: the slots of a VL pass each other.

use super::*;

/// `tx_100` with all frames 6 ms later for 384 ms, then on time again.
pub(in crate::gui) fn came_back() -> Run {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = scope_file::read(&path).expect("tx_100 reads");
    let stamps = &mut src.channels[0].stamps;
    let from = stamps[0] + 1_000_000_000;
    for s in stamps {
        if (from..from + 384_000_000).contains(s) {
            *s += 6_000_000;
        }
    }
    src.into_run()
}

/// The slots of `row` shown around the time [`came_back`]'s channel is on time again.
pub(in crate::gui) fn slots_on_the_way_back(row: &VlRow) -> Vec<Slot> {
    let about = 1_340_000_000..1_440_000_000;
    let slots = row
        .slots
        .iter()
        .filter(|s| about.contains(&s.t_ns) && !s.outside);
    slots.copied().collect()
}

#[test]
fn every_slot_is_drawn_when_the_channel_came_back_to_its_time() {
    let r = came_back();
    let ix = TimelineIndex::new(&r);
    let mut overtaken = 0;
    for (k, row) in r.channels[0].vls.iter().enumerate() {
        let slots = slots_on_the_way_back(row);
        assert!(slots.len() >= 6, "VL {}: {}", row.vl_id, slots.len());
        let in_table = |w: &[Slot]| (w[0].period, w[0].entry) < (w[1].period, w[1].entry);
        overtaken += slots.windows(2).filter(|w| !in_table(w)).count();
        for s in slots {
            let drawn = windows_drawn_from(&r, &ix, k, s.t_ns - 500_000);
            let here = drawn.iter().any(|w| (w.left() - 500.0).abs() < 0.01);
            assert!(here, "VL {} slot at {} ns: {drawn:?}", row.vl_id, s.t_ns);
        }
    }
    assert!(overtaken > 0, "no slot passed another one");
}
