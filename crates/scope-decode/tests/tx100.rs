// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frame decoder on the 2240 frames of the `tx_100` sample against the reference.

mod common;

use std::path::PathBuf;

use common::classic_records;
use scope_decode::frame;

fn data(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    std::fs::read(path.join(name)).unwrap()
}

#[test]
fn tx100_frames_equal_the_reference() {
    let pcap = data("tx_100.pcap");
    let records = classic_records(&pcap);
    let j: serde_json::Value = serde_json::from_slice(&data("tx_100.reference.json")).unwrap();
    let frames = j["frames"].as_array().unwrap();
    assert_eq!((records.len(), frames.len()), (2240, 2240));
    let (mut first, mut later) = (0, 0);
    for (i, (r, f)) in records.iter().zip(frames).enumerate() {
        let n = |k: &str| f[k].as_i64().unwrap();
        assert_eq!(i64::try_from(r.stamp_ns), Ok(n("stamp")), "frame {i}");
        let d = frame::decode(r.data);
        let eth = d.eth.unwrap();
        let ip = d.ipv4.unwrap();
        let vl = u16::from_be_bytes([eth.dst[4], eth.dst[5]]);
        assert_eq!(i64::from(vl), n("vl_id"), "frame {i}");
        assert_eq!(d.sn.map(i64::from), Some(n("sn")), "frame {i}");
        assert_eq!(i64::from(ip.id), n("ip_id"), "frame {i}");
        assert_eq!(i64::from(ip.frag_units) * 8, n("frag_off"), "frame {i}");
        assert_eq!(ip.mf, f["more"].as_bool().unwrap(), "frame {i}");
        // the UDP header is in the first fragment only, after a header without options
        assert_eq!(ip.header_len, 20, "frame {i}");
        assert_eq!(d.udp.is_some(), ip.frag_units == 0, "frame {i}");
        if ip.frag_units == 0 {
            first += 1;
        } else {
            later += 1;
        }
    }
    assert_eq!((first, later), (1600, 640));
}
