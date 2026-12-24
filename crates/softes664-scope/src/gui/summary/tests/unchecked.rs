// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The chips that say a check was not done: their words, their grey, and no search.

use super::*;

/// The chips of `run` with `warnings`, as drawn.
fn chips(warnings: Vec<Warning>) -> Vec<String> {
    let mut run = tx100();
    run.warnings = warnings;
    groups(&run).iter().map(|g| chip_text(&run, g)).collect()
}

#[test]
fn the_chips_say_what_was_not_checked() {
    let partly = WarningKind::DropsUnknown { partly: true };
    assert_eq!(
        chips(vec![
            Warning::run(WarningKind::DropsUnknown { partly: false }),
            Warning::run(WarningKind::CopySkewUnchecked),
        ]),
        [
            "lost frames unknown: the file has no counts",
            "A/B skew not checked: no offset between the port clocks"
        ]
    );
    // the network without a count, when it is known
    assert_eq!(
        chips(vec![Warning::net(partly, Some(Net::B))]),
        ["B · lost frames unknown: no count for this port"]
    );
    assert_eq!(
        chips(vec![Warning::net(partly, None)]),
        ["lost frames unknown: no count for this port"]
    );
}

#[test]
fn the_chips_are_grey_and_do_not_search() {
    for kind in [
        WarningKind::DropsUnknown { partly: false },
        WarningKind::DropsUnknown { partly: true },
        WarningKind::CopySkewUnchecked,
    ] {
        assert_eq!(chip_tone(kind), chip_tone(WarningKind::Other), "{kind:?}");
        assert!(!is_red(kind), "{kind:?}");
        for net in [None, Some(Net::B)] {
            assert_eq!(chip_query(kind, net), None, "{kind:?}");
        }
    }
}

#[test]
fn the_drops_field_says_the_same_as_before() {
    // a plain pcap has no field, its chip tells
    let run = tx100();
    assert!(summary(&run).iter().all(|i| i.key != "Drops"));
    let kinds: Vec<WarningKind> = run.warnings.iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WarningKind::DropsUnknown { partly: false }]);
}
