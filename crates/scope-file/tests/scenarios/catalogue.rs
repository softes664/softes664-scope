// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What holds of every scenario without the analyzer: it says what the analyzer finds, each of its
//! faults does something, and its recordings open with the planned frames.

use super::*;

/// Checks that each fault of `e` changes the frames or the table the faults before it left.
fn every_fault_acts(e: &Entry) -> Result<(), String> {
    let mut s = e.scenario.clone();
    let faults = std::mem::take(&mut s.faults);
    let mut before = s.frames().map_err(|err| err.to_string())?;
    for (i, f) in faults.iter().enumerate() {
        s.faults.push(f.clone());
        let after = s.frames().map_err(|err| err.to_string())?;
        let touches = after.touched.iter().any(|t| t.fault == i);
        let vl_networks = matches!(f, Fault::VlNetworks { .. });
        if (&after.planned, &after.table) == (&before.planned, &before.table)
            || !(touches || vl_networks)
        {
            return Err(format!("faults[{i}] does nothing: {f:?}"));
        }
        before = after;
    }
    Ok(())
}

#[test]
fn every_scenario_acts_and_opens_as_planned() {
    for e in catalogue() {
        let id = &e.id;
        assert!(
            e.result.is_some() || e.pending_bench.is_some() || e.bench.is_some(),
            "{id}: no result"
        );
        every_fault_acts(&e).unwrap_or_else(|err| panic!("{id}: {err}"));
        let dir = tempfile::tempdir().unwrap();
        let f = e.scenario.frames().unwrap();
        let lined = recorded(dir.path(), &e, &f).unwrap_or_else(|err| panic!("{id}: {err}"));
        for (file, other) in [(Net::A, Net::B), (Net::B, Net::A)] {
            let carried = if e.swap_ports { other } else { file };
            assert_eq!(lined.carried(file), carried, "{id}");
        }
    }
}

/// Scenarios whose fault leaves everything in order, so that the analyzer rightly finds nothing, by the
/// requirements that say so.
const IN_ORDER: [(&str, &str); 2] = [
    // the copies are 0.1 ms apart, within the 0.5 ms allowed, and so is the jitter within its limit
    ("FS-05", "095, 124"),
    // the table sends the VL on A alone: no entry of B and no copy lack it
    ("FS-35", "050, 130"),
];

/// Nothing found is either right or a gap, and never a slip of the catalogue.
#[test]
fn a_fault_that_nothing_finds_is_in_order_or_has_its_gap() {
    for e in catalogue() {
        let id = &e.id;
        let nothing = e.result.as_ref().is_some_and(|r| *r == Expected::default());
        let silent = nothing && !e.scenario.faults.is_empty();
        let in_order = IN_ORDER.iter().any(|(of, _)| of == id);
        assert!(!silent || in_order || e.gap.is_some(), "{id}: no gap");
        assert!(!in_order || (silent && e.gap.is_none()), "{id}");
    }
}

/// Only swapped ports put every frame at fault while no fault touches one.
#[test]
fn only_swapped_ports_let_a_reason_stand_elsewhere() {
    for e in catalogue() {
        assert_eq!(e.elsewhere.is_some(), e.swap_ports, "{}", e.id);
    }
}

#[test]
fn a_fault_that_does_nothing_is_found() {
    // FS-30's destination set to the one the frame already has
    let e = with_faults(
        "FS-30",
        vec![Fault::IpDst {
            net: Nets::A,
            vl: 17,
            nth: 20,
            value: [224, 224, 0, 17],
        }],
    );
    let err = every_fault_acts(&e).unwrap_err();
    assert!(err.contains("faults[0] does nothing"), "{err}");
}
