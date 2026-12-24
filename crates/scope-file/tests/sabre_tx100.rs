// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The first bench capture (`sabre`, `es_tx` run `tx_100` with the agent, 45 s; no `periods`, no
//! Lb, 2240 VL frames, ARP and TFTP frames of the board's U-Boot load, frames of the host).
//! Regression input for the slot window, other traffic and host frames.

use std::path::{Path, PathBuf};

use scope_core::frame::{FrameKind, Proto};
use scope_core::layout;
use scope_core::model::{Net, Run, WarningKind, other_counts};
use scope_file::open;

/// The committed bench capture.
fn sabre_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng")
}

fn sabre() -> Run {
    open(&sabre_path()).expect("sabre_tx100 opens")
}

/// Slots of VL `vl_id` on network A that are not outside the traffic.
fn inside_slots(run: &Run, vl_id: u16) -> usize {
    run.channels[0]
        .vls
        .iter()
        .filter(|r| r.vl_id == vl_id)
        .flat_map(|r| &r.slots)
        .filter(|s| !s.outside)
        .count()
}

/// [`sabre`] with frame `nth` of VL 17 moved `by` ns; also the frame's index in its channel.
fn sabre_moved(nth: usize, by: i64) -> (Run, u32) {
    let mut src = scope_file::read(&sabre_path()).expect("sabre_tx100 reads");
    let ch = &mut src.channels[0];
    // the destination MAC of VL 17
    let of_vl = |k: &usize| ch.data[ch.ranges[*k].clone()].starts_with(&[3, 0, 0, 0, 0, 17]);
    let k = (0..ch.stamps.len())
        .filter(of_vl)
        .nth(nth)
        .expect("a frame");
    ch.stamps[k] += by;
    let before = ch.stamps.iter().filter(|&&s| s < ch.stamps[k]).count();
    (src.into_run(), u32::try_from(before).expect("an index"))
}

#[test]
fn one_frame_out_of_time_makes_no_other_late() {
    let good = sabre();
    assert_eq!(good.count(WarningKind::Late), 0);
    for (nth, by) in [0, 1, 300, 639]
        .into_iter()
        .flat_map(|n| [(n, 2_200_000), (n, -400_000)])
    {
        let (run, moved) = sabre_moved(nth, by);
        let what = format!("frame {nth} of VL 17 moved {by} ns");
        let late = run.warnings.iter().filter(|w| w.kind == WarningKind::Late);
        let late: Vec<_> = late.map(|w| w.frame).collect();
        let want = if by > 0 { vec![Some(moved)] } else { vec![] };
        assert_eq!(late, want, "{what}");
        let frames = &run.channels[0].frames;
        let lateness = frames[moved as usize].late_ns.expect("a slot");
        assert!((lateness - by).abs() < 100_000, "{what}: {lateness}");
        assert_eq!(
            run.warnings.len(),
            good.warnings.len() + want.len(),
            "{what}"
        );
    }
}

#[test]
fn model_unknown_periods_no_slots_outside_the_traffic() {
    let run = sabre();
    assert_eq!(run.count(WarningKind::Missing), 0);
    assert_eq!(inside_slots(&run, 0x11), 640);
    assert_eq!(inside_slots(&run, 0x12), 320);
    assert_eq!(inside_slots(&run, 0x13), 1280);
}

#[test]
fn other_traffic_is_arp_and_tftp_not_unparsed() {
    let run = sabre();
    assert_eq!(run.count(WarningKind::Unparsed), 0);
    assert_eq!(run.count(WarningKind::Other), 79);
    assert_eq!(
        other_counts(&run, Net::A),
        vec![(Proto::Arp, 6), (Proto::Tftp, 73)]
    );
    let other_b = other_counts(&run, Net::B);
    assert!(other_b.is_empty(), "{other_b:?}");
}

#[test]
fn no_mac_option_means_no_host_frames() {
    // the bench capture predates `if_MACaddr`: no channel MAC, so no frame is marked as sent by
    // the host, whatever its source MAC
    let src = scope_file::read(&sabre_path()).expect("sabre_tx100 reads");
    assert_eq!(src.channels[0].mac, None);
    let run = sabre();
    assert_eq!(run.count(WarningKind::HostFrame), 0);
    assert!(run.channels[0].frames.iter().all(|f| !f.from_host));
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
