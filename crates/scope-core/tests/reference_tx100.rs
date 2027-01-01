// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The run model on `tx_100` against `tests/data/tx_100.reference.json`
//! (results of the project's Python reference).

mod common;

use common::{data_dir, records};
use scope_core::model::{BoardTime, Meta, Net, RawChannel, Run};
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
fn reference_tx100_counts_and_times() {
    let json = common::reference();
    let run = tx100();
    assert_eq!(run.channels.len(), 1);
    let ch = &run.channels[0];
    assert_eq!(ch.net, Some(Net::A));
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

    assert_eq!(run.facts, []);

    // the reference counts from the first slot, the run from the first frame
    let refs = json["frames"].as_array().unwrap();
    let int = |r: &serde_json::Value, key: &str| r[key].as_i64().unwrap();
    let time = |r| int(r, "slot_t") + int(r, "late_ns");
    for (i, (f, r)) in ch.frames.iter().zip(refs).enumerate() {
        assert_eq!(i64::from(f.vl), int(r, "vl_id"), "frame {i}");
        let off = f.t_ns - (time(r) - time(&refs[0]));
        assert!(off.abs() <= 2, "frame {i}: {off} ns");
    }
}

#[test]
fn reference_tx100_every_message_of_vl_19_has_two_fragments() {
    let run = tx100();
    let ch = &run.channels[0];
    let row = ch.vls.iter().find(|r| r.vl_id == 0x0013).unwrap();
    assert_eq!(row.frames.len(), 1280);
    let mut pairs = 0;
    for w in row.frames.windows(2) {
        let (a, b) = (&ch.frames[w[0] as usize], &ch.frames[w[1] as usize]);
        if a.frag_k == 1 && a.frag_n == 2 {
            assert_eq!((b.frag_k, b.frag_n), (2, 2));
            pairs += 1;
        }
    }
    assert_eq!(pairs, 640);
}

#[test]
fn reference_tx100_has_the_values_of_the_board() {
    assert_eq!(tx100().meta.lb(Net::A), Some(BoardTime::Ns(195_000)));
}
