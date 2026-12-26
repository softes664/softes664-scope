// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The pcapng decoder on a capture of the capture agent of the `tx_100` sample: its 2240 records
//! against the reference.

#[expect(
    dead_code,
    reason = "these tests take a valid capture as the builder gives it"
)]
#[path = "common/pcapng.rs"]
mod agent_capture;

use std::path::PathBuf;

use agent_capture::{AgentCapture, Order};
use scope_analyze::pcapng;

fn data(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    std::fs::read(path.join(name)).unwrap()
}

#[test]
fn tor_txcap_004_106_tx100_records_equal_the_reference_in_either_byte_order() {
    let j: serde_json::Value = serde_json::from_slice(&data("tx_100.reference.json")).unwrap();
    let frames = j["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2240);
    for order in Order::BOTH {
        let d = AgentCapture::of_classic(order, &data("tx_100.pcap")).bytes();
        let c = pcapng::decode(&d).unwrap();
        assert_eq!(c.records.len(), 2240);
        for (i, (r, f)) in c.records.iter().zip(frames).enumerate() {
            assert_eq!(r.number, i as u64 + 1);
            assert_eq!(r.stamp_ns, f["stamp"].as_i64().unwrap(), "record {i}");
        }
    }
}
