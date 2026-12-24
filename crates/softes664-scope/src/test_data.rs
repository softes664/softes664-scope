// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the tests of the binary give the agent: the stand-in card of a port and a configuration
//! table. The integration tests compile this file too.

use scope_core::table::H_SPEED;
use scope_file::blocks::{self, Tlv, meta_tag};

/// A stand-in card that negotiates its speed, up to 1000 Mb/s (`card` in a fake sysfs, see
/// `src/agent/speed.rs`), with every mode up to it supported and advertised.
pub const AUTO: &str = "autoneg=1 speed=1000 duplex=1 port=0 mdix=3 advertised=6f supported=6f";

/// The card of [`AUTO`] with the fixed speed `mbps`.
pub fn fixed(mbps: u32) -> String {
    AUTO.replace("autoneg=1 speed=1000", &format!("autoneg=0 speed={mbps}"))
}

/// The table `tx_100` with the link speed `mbps`.
pub fn table_of(mbps: u32) -> Vec<u8> {
    let mut bytes = include_bytes!("../../../tests/data/tx_100.table.bin").to_vec();
    bytes[H_SPEED..H_SPEED + 4].copy_from_slice(&mbps.to_be_bytes());
    bytes
}

/// The sample capture `sabre_tx100` with a tag 15 in its `meta` block that says that the computer
/// stamped the frames.
#[cfg_attr(
    not(feature = "gui"),
    allow(
        dead_code,
        reason = "without the viewer only the integration tests use it"
    )
)]
pub fn stamped_by_the_computer() -> Vec<u8> {
    let sample = include_bytes!("../../../tests/data/sabre_tx100.scope.pcapng");
    let len_at = |p: usize| {
        let len = sample[p + 4..p + 8].try_into().expect("four bytes");
        u32::from_le_bytes(len) as usize
    };
    let meta = len_at(0);
    let end = meta + len_at(meta);
    let (kind, mut tlvs) = blocks::parse(&sample[meta + 8..end - 4])
        .expect("a block")
        .expect("ours");
    assert_eq!(kind, blocks::KIND_META);
    tlvs.push(Tlv::new(meta_tag::STAMPS, [1]));
    let block = blocks::block(kind, &tlvs);
    [&sample[..meta], &block, &sample[end..]].concat()
}
