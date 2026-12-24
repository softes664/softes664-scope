// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the `tx_100` integration tests.

#![allow(dead_code)]

use std::path::PathBuf;

/// `tests/data` of the repo.
pub fn data_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// `tests/data/tx_100.reference.json`.
pub fn reference() -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(data_dir().join("tx_100.reference.json")).unwrap())
        .unwrap()
}

/// Records of a little-endian ns pcap (the test file); the reader proper is `scope-file`'s.
pub fn records(d: &[u8]) -> Vec<(i64, &[u8])> {
    let u32_at = |p: usize| u32::from_le_bytes(d[p..p + 4].try_into().unwrap());
    assert_eq!(
        u32_at(0),
        0xA1B2_3C4D,
        "tx_100.pcap: ns magic, little-endian"
    );
    let mut out = Vec::new();
    let mut pos = 24;
    while pos + 16 <= d.len() {
        let stamp = i64::from(u32_at(pos)) * 1_000_000_000 + i64::from(u32_at(pos + 4));
        let caplen = u32_at(pos + 8) as usize;
        pos += 16;
        out.push((stamp, &d[pos..pos + caplen]));
        pos += caplen;
    }
    out
}
