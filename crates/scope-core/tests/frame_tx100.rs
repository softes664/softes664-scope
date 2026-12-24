// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Frame classification and fragment numbering on `tx_100` against
//! `tests/data/tx_100.reference.json`; the decoded fields are checked in
//! `crates/scope-decode/tests/tx100.rs`.

mod common;

use common::{data_dir, records};
use scope_core::frame::{self, FrameKind, Net};

#[test]
fn frame_tx100_fragment_numbers_equal_json() {
    let pcap = std::fs::read(data_dir().join("tx_100.pcap")).unwrap();
    let json = common::reference();
    let refs = json["frames"].as_array().unwrap();

    let mut frames: Vec<_> = records(&pcap)
        .into_iter()
        .map(|(stamp, b)| frame::parse(b, stamp, None, Some([0x03, 0, 0, 0])))
        .collect();
    assert_eq!(frames.len(), refs.len());
    let left = frame::number_fragments(&mut frames);
    assert!(left.is_empty(), "{left:?}");

    for (i, (f, r)) in frames.iter().zip(refs).enumerate() {
        let n = |k: &str| r[k].as_i64().unwrap();
        assert_eq!(f.kind, FrameKind::Data, "frame {i}");
        assert_eq!(f.net, Some(Net::A), "frame {i}");
        assert_eq!(i64::from(f.frag_k), n("frag_k"), "frame {i}");
        assert_eq!(i64::from(f.frag_n), n("frag_n"), "frame {i}");
    }
}
