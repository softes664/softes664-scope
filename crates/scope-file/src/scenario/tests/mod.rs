// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::PathBuf;

use scope_core::frame::{ETH_HDR, IP_HDR, SRC_NET_A, SRC_NET_AT, SRC_NET_B, UDP_HDR};
use scope_core::table::{self, NETWORK_A, NETWORK_B};
use scope_decode::frame::ipv4_checksum;

use super::*;
use crate::synth;

mod base;
mod card_check;
mod changes;
mod edit;
mod errors;
mod insert;

/// The test data folder, `tests/data`.
pub(super) fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data")
}

/// The scenarios of the catalogue, `tests/data/scenarios.toml`.
pub(super) fn catalogue() -> Vec<Entry> {
    load(&data_dir().join("scenarios.toml")).unwrap_or_else(|e| panic!("{e}"))
}

const VL17: u16 = 17;
const VL18: u16 = 18;
const VL19: u16 = 19;

fn scenario(periods: u32, faults: Vec<Fault>) -> Scenario {
    Scenario {
        table: synth::table_bytes(),
        periods,
        data: Data::Offsets,
        faults,
    }
}

/// Frames of 4 periods of the synth table with `faults`.
fn run(faults: Vec<Fault>) -> Frames {
    scenario(4, faults).frames().unwrap()
}

fn get(fs: &[Planned], net: Net, vl: u16, nth: u32) -> &Planned {
    fs.iter()
        .find(|p| p.net == net && p.vl == vl && p.nth == Some(nth))
        .unwrap_or_else(|| panic!("{net:?} VL {vl} nth {nth}"))
}

fn count(fs: &[Planned], net: Net, vl: u16) -> usize {
    fs.iter().filter(|p| p.net == net && p.vl == vl).count()
}

fn ip_valid(p: &Planned) -> bool {
    ipv4_checksum(&p.bytes[ETH_HDR..ETH_HDR + IP_HDR]) == 0
}

/// Byte positions where `a` and `b` (same length) differ.
fn diff(a: &[u8], b: &[u8]) -> Vec<usize> {
    assert_eq!(a.len(), b.len());
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

/// Every base frame not in `except` is in `got` unchanged.
fn assert_rest_same(base: &[Planned], got: &[Planned], except: &[(Net, u16, u32)]) {
    for p in base {
        let nth = p.nth.unwrap();
        if except.contains(&(p.net, p.vl, nth)) {
            continue;
        }
        assert_eq!(
            get(got, p.net, p.vl, nth),
            p,
            "{:?} VL {} nth {nth}",
            p.net,
            p.vl
        );
    }
}

/// The base frames of 4 periods.
fn base4() -> Vec<Planned> {
    run(vec![]).planned
}

/// One frame on network A, changed by `fault`: base and faulted.
fn edited_a(fault: Fault, vl: u16, nth: u32) -> (Planned, Planned) {
    let base = base4();
    let got = run(vec![fault]);
    assert_rest_same(&base, &got.planned, &[(Net::A, vl, nth)]);
    assert_eq!(got.planned.len(), base.len());
    assert_eq!(got.touched.len(), 1);
    assert_eq!(got.touched[0].change, Change::Changed);
    (
        get(&base, Net::A, vl, nth).clone(),
        get(&got.planned, Net::A, vl, nth).clone(),
    )
}
