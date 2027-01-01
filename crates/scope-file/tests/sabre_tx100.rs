// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The first bench capture (`sabre`, `es_tx` run `tx_100` with the agent, 45 s; no `periods`, no
//! Lb, 2240 VL frames, ARP and TFTP frames of the board's U-Boot load, frames of the host).
//! Regression input for other traffic and host frames.

use std::path::{Path, PathBuf};

use scope_core::frame::{FrameKind, Proto};
use scope_core::layout;
use scope_core::model::{Net, Run};
use scope_core::table;
use scope_file::open;

/// The committed bench capture.
fn sabre_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng")
}

fn sabre() -> Run {
    open(&sabre_path()).expect("sabre_tx100 opens")
}

#[test]
fn other_traffic_is_arp_and_tftp_not_unparsed() {
    let run = sabre();
    let nets: Vec<_> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::A)]);
    let of_kind = |c: usize, kind| {
        let frames = run.channels[c].frames.iter();
        frames.filter(|f| f.kind == kind).count()
    };
    let kinds = [
        FrameKind::Data,
        FrameKind::Other(Proto::Arp),
        FrameKind::Other(Proto::Tftp),
    ];
    assert_eq!(kinds.map(|kind| of_kind(0, kind)), [2240, 6, 73]);
    assert_eq!(run.channels[0].frames.len(), 2240 + 79);
}

#[test]
fn no_mac_option_means_no_host_frames() {
    // the bench capture predates `if_MACaddr`: no channel MAC, so no frame is marked as sent by
    // the host, whatever its source MAC
    let src = scope_file::read(&sabre_path()).expect("sabre_tx100 reads");
    assert_eq!(src.channels[0].mac, None);
    let run = sabre();
    assert!(run.channels[0].frames.iter().all(|f| !f.from_host));
}

#[test]
fn its_table_of_version_5_is_read_as_that_of_tx_100() {
    let src = scope_file::read(&sabre_path()).expect("sabre_tx100 reads");
    let inside = src.table_bytes.expect("a table inside");
    let tx_100 = std::fs::read(sabre_path().with_file_name("tx_100.table.bin")).unwrap();
    assert_eq!((inside[5], tx_100[5]), (5, 6));
    assert!(src.table.is_some());
    assert_eq!(src.table, table::parse(&tx_100).ok());
}

/// Layout of every frame of the capture covers its record once; the ARP frames, the TFTP
/// request (file name) and the TFTP data frames have their protocol fields.
#[test]
fn layout_of_sabre_frames_by_protocol() {
    let run = sabre();
    let ch = &run.channels[0];
    let mut arp = 0;
    let mut rrq = 0;
    let mut data = 0;
    for f in &ch.frames {
        let rec = &ch.data[f.bytes.clone()];
        let groups = layout::layout(rec, f.kind);
        let mut at = 0;
        for fld in groups.iter().flat_map(|g| &g.fields) {
            assert_eq!(fld.bytes.start, at, "field {}", fld.name);
            at = fld.bytes.end;
        }
        assert_eq!(at, rec.len());
        let field = |name: &str| {
            groups
                .iter()
                .flat_map(|g| &g.fields)
                .find(|x| x.name == name)
                .map(|x| x.value.clone())
        };
        match f.kind {
            FrameKind::Other(Proto::Arp) => {
                arp += 1;
                assert_eq!(groups[1].name, "ARP");
                assert!(
                    field("Opcode").is_some_and(|v| v.ends_with("request") || v.ends_with("reply"))
                );
            }
            FrameKind::Other(Proto::Tftp) => {
                let op = field("Opcode").unwrap_or_default();
                if op == "1 RRQ" {
                    rrq += 1;
                    assert!(field("File name").is_some_and(|v| !v.is_empty()));
                } else if op == "3 DATA" {
                    data += 1;
                    assert!(field("File name").is_none());
                }
            }
            _ => {}
        }
    }
    assert_eq!(arp, 6);
    assert!(rrq >= 1, "a TFTP request with a file name");
    assert!(data >= 1, "a TFTP data frame");
}
