// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! P7 field layout of every `tx_100` frame: the fields cover each record once, every byte has a
//! field, the first fragment has the UDP group and later fragments do not, the VL and the
//! sequence number are those of the frame.

mod common;

use common::{data_dir, records};
use scope_core::frame::{self, FrameKind, fmt_vl};
use scope_core::layout::{Group, field_at, layout};

fn field_value<'a>(groups: &'a [Group], name: &str) -> Option<&'a str> {
    groups
        .iter()
        .flat_map(|g| &g.fields)
        .find(|f| f.name == name)
        .map(|f| f.value.as_str())
}

#[test]
fn layout_of_every_tx100_frame_covers_its_record() {
    let pcap = std::fs::read(data_dir().join("tx_100.pcap")).unwrap();
    let recs = records(&pcap);
    let mut frames: Vec<_> = recs
        .iter()
        .map(|&(stamp, b)| frame::parse(b, stamp, None, Some([0x03, 0, 0, 0])))
        .collect();
    frame::number_fragments(&mut frames);
    assert!(!frames.is_empty(), "no frames parsed from tx_100.pcap");

    let mut first_fragments = 0;
    for (f, &(_, b)) in frames.iter().zip(&recs) {
        assert_eq!(f.kind, FrameKind::Data);
        let groups = layout(b, f.kind);
        let names: Vec<&str> = groups.iter().map(|g| g.name).collect();

        let mut at = 0;
        for fld in groups.iter().flat_map(|g| &g.fields) {
            assert_eq!(fld.bytes.start, at, "frame {}: {}", f.t_ns, fld.name);
            at = fld.bytes.end;
        }
        assert_eq!(at, b.len(), "frame {}: record covered", f.t_ns);
        for i in 0..b.len() {
            let (g, k) = field_at(&groups, i).expect("every byte has a field");
            assert!(groups[g].fields[k].bytes.contains(&i));
        }

        assert_eq!(
            field_value(&groups, "Destination: Virtual Link Identifier"),
            Some(fmt_vl(f.vl).as_str())
        );
        assert!(
            field_value(&groups, "Source: Interface_ID").is_some_and(|v| v.starts_with('A')),
            "frame {}",
            f.t_ns
        );
        assert_eq!(
            field_value(&groups, "Sequence Number"),
            Some(f.sn.to_string().as_str())
        );
        if f.frag_off == 0 {
            first_fragments += 1;
            assert_eq!(
                names,
                ["Ethernet", "IPv4", "UDP", "UDP payload", "Sequence Number"],
                "frame {}",
                f.t_ns
            );
        } else {
            assert!(!names.contains(&"UDP"), "frame {}", f.t_ns);
            let payload = groups.iter().find(|g| g.name == "UDP payload").unwrap();
            assert_eq!(payload.fields[0].bytes.start, 34, "frame {}", f.t_ns);
        }
    }
    assert!(first_fragments > 0);
}
