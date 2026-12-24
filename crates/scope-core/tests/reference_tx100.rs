// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Slot match, clock fit and model on `tx_100` against `tests/data/tx_100.reference.json`
//! (results of the project's Python reference).

mod common;

use common::{data_dir, records};
use scope_core::model::{Meta, Net, RawChannel, Run, WarningKind};
use scope_core::{console, table};

fn tx100() -> Run {
    let read = |name: &str| std::fs::read(data_dir().join(name)).unwrap();
    let table = table::parse(&read("tx_100.table.bin")).unwrap();
    let console = console::parse(&String::from_utf8(read("tx_100.console.log")).unwrap());
    let pcap = read("tx_100.pcap");
    let mut raw = RawChannel::new("eth0", None);
    for (stamp, b) in records(&pcap) {
        raw.push(stamp, b);
    }
    Run::build(Meta::from_console(&console), Some(table), vec![raw])
}

#[test]
fn reference_tx100_counts_fit_and_slots() {
    let json = common::reference();
    let run = tx100();
    assert_eq!(run.channels.len(), 1);
    let ch = &run.channels[0];
    assert_eq!(ch.net, Net::A);
    assert_eq!(ch.frames.len(), 2240);

    // frames per VL as the JSON
    for v in json["vls"].as_array().unwrap() {
        let id = u16::try_from(v["vl_id"].as_u64().unwrap()).unwrap();
        let row = ch.vls.iter().find(|r| r.vl_id == id).unwrap();
        assert_eq!(
            row.frames.len() as u64,
            v["frames"].as_u64().unwrap(),
            "VL {id:#06x}"
        );
    }

    // fit: anchor entry 0, drift, spread
    let fit = ch.fit.expect("fit");
    assert_eq!(fit.entry, 0);
    let ref_ppm = json["run"]["drift_ppm"].as_f64().unwrap();
    assert!(
        (fit.drift_ppm - ref_ppm).abs() < 0.01,
        "drift {} vs {ref_ppm}",
        fit.drift_ppm
    );
    assert!(
        (fit.spread_ns - 1570).abs() <= 1,
        "spread {} ns",
        fit.spread_ns
    );

    // no warnings on the clean sample: all frames matched, no slot missing, nobody late
    assert_eq!(run.warnings, vec![], "warnings");
    let slots: usize = ch.vls.iter().map(|r| r.slots.len()).sum();
    assert_eq!(slots, 2240, "40 periods x 56 TX entries");

    // per frame: slot time and lateness as in the reference, frame - slot == late exactly
    let refs = json["frames"].as_array().unwrap();
    for (i, (f, r)) in ch.frames.iter().zip(refs).enumerate() {
        let (row, s) = f.slot.unwrap_or_else(|| panic!("frame {i} unmatched"));
        let slot = ch.vls[usize::from(row)].slots[s as usize];
        assert_eq!(slot.frame, Some(u32::try_from(i).unwrap()), "frame {i}");
        let late = f.late_ns.unwrap();
        assert_eq!(f.t_ns - slot.t_ns, late, "frame {i}");
        let slot_t = r["slot_t"].as_i64().unwrap();
        let late_ref = r["late_ns"].as_i64().unwrap();
        assert!(
            (slot.t_ns - slot_t).abs() <= 1,
            "frame {i} slot {} vs {slot_t}",
            slot.t_ns
        );
        assert!(
            (late - late_ref).abs() <= 1,
            "frame {i} late {late} vs {late_ref}"
        );
        assert_eq!(
            i64::from(ch.vls[usize::from(row)].vl_id),
            r["vl_id"].as_i64().unwrap()
        );
    }

    // the first slot is the time origin
    let (row, s) = ch.frames[0].slot.unwrap();
    assert_eq!(ch.vls[usize::from(row)].slots[s as usize].t_ns, 0);
    assert_eq!(ch.vls[usize::from(row)].slots[s as usize].entry, 0);
    assert_eq!(ch.vls[usize::from(row)].slots[s as usize].period, 0);
}

#[test]
fn reference_tx100_every_fragment_has_its_own_slot() {
    let run = tx100();
    let ch = &run.channels[0];
    let row = ch.vls.iter().find(|r| r.vl_id == 0x0013).unwrap();
    assert_eq!(row.slots.len(), 1280);
    assert!(row.slots.iter().all(|s| s.frame.is_some()));
    let mut pairs = 0;
    for w in row.frames.windows(2) {
        let (a, b) = (&ch.frames[w[0] as usize], &ch.frames[w[1] as usize]);
        if a.frag_k == 1 && a.frag_n == 2 {
            assert_eq!((b.frag_k, b.frag_n), (2, 2));
            assert_ne!(a.slot, b.slot);
            let ta = row.slots[a.slot.unwrap().1 as usize].t_ns;
            let tb = row.slots[b.slot.unwrap().1 as usize].t_ns;
            assert!(
                (tb - ta - 4_000_000).abs() <= 1,
                "fragments {} ns apart",
                tb - ta
            );
            pairs += 1;
        }
    }
    assert_eq!(pairs, 640);
}

#[test]
fn reference_tx100_late_against_the_allowed_jitter() {
    let run = tx100();
    // the board's own Lb keeps a small reserve
    assert_eq!(run.meta.lb_ns(Net::A), Some(195_000));
    assert_eq!(run.allowed_jitter_ns(Net::A), Some(196_960));
    assert_eq!(run.count(WarningKind::Late), 0);
    assert!(
        run.channels[0]
            .frames
            .iter()
            .all(|f| f.late_ns.unwrap() <= 195_000)
    );
}
