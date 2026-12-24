// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::Path;

use scope_core::model::{CopySkew, Run, WarningKind};

use super::*;
use crate::scenario::tests::catalogue;
use crate::scenario::{Fault, Nets};

fn by_id(id: &str) -> Entry {
    catalogue().into_iter().find(|e| e.id == id).unwrap()
}

/// One record of a schedule file.
#[derive(Debug, PartialEq, Eq)]
struct Record {
    t_ns: u64,
    len: u16,
    flags: u8,
    bytes: Vec<u8>,
}

/// Reads a schedule file: its version, network code and records.
fn read_schedule(b: &[u8]) -> (u16, u16, Vec<Record>) {
    assert_eq!(&b[..8], SCHEDULE_MAGIC);
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let (version, net) = (u16_at(8), u16_at(10));
    let mut out = Vec::new();
    let mut i = 12;
    while i < b.len() {
        let t_ns = u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        let len = u16_at(i + 8);
        let flags = b[i + 10];
        let end = i + 11 + usize::from(len);
        out.push(Record {
            t_ns,
            len,
            flags,
            bytes: b[i + 11..end].to_vec(),
        });
        i = end;
    }
    assert_eq!(i, b.len(), "a record runs past the end");
    (version, net, out)
}

fn schedule(net: Net, frames: &[Planned]) -> Vec<u8> {
    let mut b = Vec::new();
    write_schedule(&mut b, net, frames).unwrap();
    b
}

fn capture(e: &Entry) -> Vec<u8> {
    let f = e.scenario.frames().unwrap();
    write_capture(Vec::new(), e, &f).unwrap()
}

/// The run of scenario `e`'s synthetic capture, written to a file in `dir` and opened.
fn open_capture(e: &Entry, dir: &Path) -> Run {
    let path = dir.join(format!("{}.scope.pcapng", e.id));
    std::fs::write(&path, capture(e)).unwrap();
    crate::open(&path).unwrap()
}

#[test]
fn schedule_round_trip() {
    let mut e = by_id("FS-02");
    e.scenario.faults = vec![Fault::FcsBad {
        net: Nets::A,
        vl: 17,
        nth: 20,
    }];
    let f = e.scenario.frames().unwrap();
    for (net, code) in [(Net::A, 0), (Net::B, 1)] {
        let b = schedule(net, &f.planned);
        let (version, got_net, records) = read_schedule(&b);
        assert_eq!((version, got_net), (SCHEDULE_VERSION, code));
        let want: Vec<Record> = f
            .planned
            .iter()
            .filter(|p| p.net == net)
            .map(|p| {
                let mut bytes = p.bytes.clone();
                if p.bad_fcs {
                    bytes.extend_from_slice(&(!crc32(&p.bytes)).to_le_bytes());
                }
                Record {
                    t_ns: u64::try_from(p.t_ns).unwrap(),
                    len: u16::try_from(bytes.len()).unwrap(),
                    flags: u8::from(p.bad_fcs),
                    bytes,
                }
            })
            .collect();
        assert_eq!(records, want);
        assert_eq!(records.len(), 4 * 56);
    }
    let (_, _, a) = read_schedule(&schedule(Net::A, &f.planned));
    let bad: Vec<&Record> = a.iter().filter(|r| r.flags == FLAG_OWN_FCS).collect();
    assert_eq!(bad.len(), 1);
    let p = f.planned.iter().find(|p| p.bad_fcs).unwrap();
    // the length counts the frame's own FCS, which is not its right one
    let n = p.bytes.len();
    assert_eq!(usize::from(bad[0].len), n + 4);
    assert_eq!(&bad[0].bytes[..n], &p.bytes[..]);
    assert_ne!(bad[0].bytes[n..], crc32(&p.bytes).to_le_bytes());
}

#[test]
fn a_restart_is_in_the_schedule_files_and_the_capture() {
    let mut e = by_id("FS-01");
    let (at_ns, gap_ns) = (254_000_000, 107_300_000);
    e.scenario.faults = vec![Fault::Restart { at_ns, gap_ns }];
    let f = e.scenario.frames().unwrap();
    let cap = crate::pcapng::read(&capture(&e)).unwrap();
    for (net, c) in [Net::A, Net::B].into_iter().zip(&cap.channels) {
        let (_, _, records) = read_schedule(&schedule(net, &f.planned));
        let at = u64::try_from(at_ns).unwrap();
        let again = at + u64::try_from(gap_ns).unwrap();
        let (before, after) = records.split_at(records.partition_point(|r| r.t_ns < at));
        assert_ne!(before, []);
        // the first frame of the table, SN 0, when the schedule begins again
        assert_eq!((after[0].t_ns, after[0].bytes.last()), (again, Some(&0)));
        assert_eq!(after.len(), 4 * 56);
        assert_eq!(c.stamps.len(), records.len());
        assert!(c.stamps.is_sorted());
    }
    // the periods of one run of the End System
    assert_eq!(cap.meta.unwrap().periods, Some(4));
}

#[test]
fn every_scenario_table_decodes_without_diagnostics() {
    for e in catalogue() {
        let t = e.scenario.frames().unwrap().table;
        let d = scope_decode::table::decode(&t).unwrap();
        assert_eq!(d.diagnostics, [], "{}", e.id);
    }
}

#[test]
fn schedule_of_no_frames_is_its_header() {
    let b = schedule(Net::B, &[]);
    assert_eq!(b.len(), 12);
    assert_eq!(read_schedule(&b), (1, 1, Vec::new()));
}

#[test]
fn schedule_refuses_a_frame_before_t0() {
    let p = Planned {
        net: Net::A,
        t_ns: -1,
        bytes: vec![0; 60],
        bad_fcs: false,
        vl: 17,
        nth: None,
        due_ns: None,
        run: 0,
    };
    let e = write_schedule(Vec::new(), Net::A, &[p]).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn schedule_refuses_a_frame_too_long_and_writes_nothing() {
    let ok = Planned {
        net: Net::A,
        t_ns: 0,
        bytes: vec![0; 60],
        bad_fcs: false,
        vl: 17,
        nth: None,
        due_ns: None,
        run: 0,
    };
    // 65,535 bytes fit; with their own FCS they do not
    let long = Planned {
        t_ns: 1_000_000,
        bytes: vec![0; 65_535],
        ..ok.clone()
    };
    let mut out = Vec::new();
    assert_eq!(
        write_schedule(&mut out, Net::A, &[ok.clone(), long.clone()]).unwrap(),
        2
    );
    let bad = Planned {
        bad_fcs: true,
        ..long
    };
    let mut out = Vec::new();
    let e = write_schedule(&mut out, Net::A, &[ok, bad]).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(out.len(), 0);
}

#[test]
fn fs_01_capture_opens_clean_with_both_channels() {
    let dir = tempfile::tempdir().unwrap();
    let e = by_id("FS-01");
    let run = open_capture(&e, dir.path());
    assert!(run.warnings.is_empty(), "{:?}", run.warnings);
    let nets: Vec<Net> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Net::A, Net::B]);
    assert!(run.channels.iter().all(|c| c.frames.len() == 4 * 56));
    assert_eq!(run.meta.lb_source, None);
    assert_eq!((run.meta.lb_a_ns, run.meta.lb_b_ns), (None, None));
    assert_eq!(run.meta.periods, Some(4));
    assert_eq!(run.meta.speed_mbps, Some(100));
    let CopySkew::Measured { pairs, max_ns, .. } = run.copy_skew else {
        panic!("{:?}", run.copy_skew);
    };
    assert_eq!((pairs, max_ns), (4 * 56, Some(0)));
}

#[test]
fn capture_stamps_frames_after_their_planned_time() {
    let e = by_id("FS-01");
    let f = e.scenario.frames().unwrap();
    let cap = crate::pcapng::read(&capture(&e)).unwrap();
    let c = &cap.channels[0];
    let first = f.planned.iter().find(|p| p.net == Net::A).unwrap();
    assert_eq!(c.stamps[0], START_UTC_NS + first.t_ns + CAPTURE_DELAY_NS);
    assert_eq!(&c.data[c.ranges[0].clone()], &first.bytes[..]);
    assert_eq!(cap.table.as_deref(), Some(f.table.as_slice()));
}

#[test]
fn capture_refuses_a_stamp_past_i64_and_writes_nothing() {
    // A's last frame of VL 17 moved as far as a planned time may go
    let e = Entry {
        scenario: crate::scenario::Scenario {
            faults: vec![Fault::Shift {
                net: Nets::A,
                vl: 17,
                nth: 63,
                ns: 9_000_000_000_000_000_000,
            }],
            ..by_id("FS-01").scenario
        },
        ..by_id("FS-01")
    };
    let f = e.scenario.frames().unwrap();
    let mut out = Vec::new();
    let err = write_capture(&mut out, &e, &f).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(out.len(), 0);
}

#[test]
fn swap_ports_sets_the_ports_the_other_way() {
    let e = by_id("FS-14");
    let cap = crate::pcapng::read(&capture(&e)).unwrap();
    let ports: Vec<_> = cap
        .channels
        .iter()
        .map(|c| (c.iface.as_str(), c.net))
        .collect();
    assert_eq!(
        ports,
        [("synth-a", Some(Net::B)), ("synth-b", Some(Net::A))]
    );
    // each channel takes its frames' network and says the port is set as the other
    let dir = tempfile::tempdir().unwrap();
    let run = open_capture(&e, dir.path());
    let nets: Vec<Net> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Net::A, Net::B]);
    assert_eq!(run.warnings.len(), 2, "{:?}", run.warnings);
    assert!(
        run.warnings
            .iter()
            .all(|w| matches!(w.kind, WarningKind::PortNetworkDiffers { .. }))
    );
}

#[test]
fn capture_leaves_out_a_frame_with_a_bad_fcs() {
    let e = by_id("FS-26");
    let cap = crate::pcapng::read(&capture(&e)).unwrap();
    let n: Vec<usize> = cap.channels.iter().map(|c| c.stamps.len()).collect();
    assert_eq!(n, [4 * 56 - 1, 4 * 56]);
}

#[test]
fn same_scenario_gives_same_bytes() {
    for id in ["FS-02", "FS-38"] {
        let e = by_id(id);
        assert_eq!(capture(&e), capture(&e), "{id}");
        let (f, g) = (e.scenario.frames().unwrap(), e.scenario.frames().unwrap());
        for net in [Net::A, Net::B] {
            assert_eq!(schedule(net, &f.planned), schedule(net, &g.planned), "{id}");
        }
    }
}

/// FNV-1a 64 of `parts`, one after the other.
fn digest(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in parts.iter().flat_map(|p| p.iter()) {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// What each scenario version sends: the digest of its A and B schedule files (the frames the
/// sender sends) and the digest of its table. A scenario's frames change only with a new version,
/// and then its line here changes with it. Its table follows the base table too: a new base
/// table that changes no frame (such as a new table format version) renews the table digests
/// and keeps the versions.
const SENT: &[(&str, u32, u64, u64)] = &[
    ("FS-01", 1, 0xc7b3_6f21_7f9d_d854, 0x7a0a_3329_9abf_c1d0),
    ("FS-02", 1, 0x7c7e_ec13_6978_dbec, 0x7a0a_3329_9abf_c1d0),
    ("FS-03", 1, 0x357d_bda5_3eb4_d8ac, 0x7a0a_3329_9abf_c1d0),
    ("FS-04", 1, 0x9a17_eaf7_8bd8_d874, 0x7a0a_3329_9abf_c1d0),
    ("FS-05", 1, 0x5ec2_c6c4_0011_f180, 0x7a0a_3329_9abf_c1d0),
    ("FS-06", 1, 0xbfd8_e665_45a5_6aa2, 0x7a0a_3329_9abf_c1d0),
    ("FS-07", 1, 0x577e_f1ff_b3cf_82ab, 0x7a0a_3329_9abf_c1d0),
    ("FS-08", 1, 0x44c5_983f_0611_5870, 0x7a0a_3329_9abf_c1d0),
    ("FS-09", 1, 0x1cf7_aba4_e374_d8e1, 0x7a0a_3329_9abf_c1d0),
    ("FS-10", 1, 0xd3c7_724b_e67f_ecd4, 0x7a0a_3329_9abf_c1d0),
    ("FS-11", 1, 0x3a90_3a3e_c771_0fc6, 0x7a0a_3329_9abf_c1d0),
    ("FS-12", 1, 0x9425_c264_0eea_4634, 0x7a0a_3329_9abf_c1d0),
    ("FS-13", 2, 0x7421_7450_e106_283d, 0x7a0a_3329_9abf_c1d0),
    ("FS-14", 1, 0xc7b3_6f21_7f9d_d854, 0x7a0a_3329_9abf_c1d0),
    ("FS-15", 1, 0xc24b_e56c_1df9_4a2c, 0x0e5f_012e_5350_2786),
    ("FS-16", 1, 0x357d_bda5_3eb4_d8ac, 0x7a0a_3329_9abf_c1d0),
    ("FS-17", 2, 0x3c92_e696_030b_1d44, 0x7a0a_3329_9abf_c1d0),
    ("FS-18", 2, 0xeab1_448c_0b89_47eb, 0x7a0a_3329_9abf_c1d0),
    ("FS-19", 2, 0xe221_a172_4534_324c, 0x7a0a_3329_9abf_c1d0),
    ("FS-20", 2, 0x31eb_4e84_eec5_bf9c, 0x7a0a_3329_9abf_c1d0),
    ("FS-21", 2, 0x308a_bb28_bb83_96ec, 0x7a0a_3329_9abf_c1d0),
    ("FS-22", 2, 0xb8b8_d5ad_f446_75a4, 0x7a0a_3329_9abf_c1d0),
    ("FS-23", 2, 0x56a5_2019_52d9_b160, 0x7a0a_3329_9abf_c1d0),
    ("FS-24", 2, 0xbf6b_08a3_33ca_edcc, 0x7a0a_3329_9abf_c1d0),
    ("FS-25", 3, 0x2a66_4df2_89b4_2003, 0x7a0a_3329_9abf_c1d0),
    ("FS-26", 2, 0x4e00_5bde_ae0f_a0e9, 0x7a0a_3329_9abf_c1d0),
    ("FS-27", 2, 0x08c8_69a6_348e_3d95, 0x7a0a_3329_9abf_c1d0),
    ("FS-28", 2, 0xf43a_1f23_ab17_ad6c, 0x7a0a_3329_9abf_c1d0),
    ("FS-29", 2, 0x1681_f2cb_6c2b_279a, 0x7a0a_3329_9abf_c1d0),
    ("FS-30", 2, 0x7af8_4b72_abb9_84ec, 0x7a0a_3329_9abf_c1d0),
    ("FS-31", 1, 0x3b74_d13f_0136_20a4, 0x7a0a_3329_9abf_c1d0),
    ("FS-32", 1, 0xdcfa_673a_f77f_f3a5, 0x7a0a_3329_9abf_c1d0),
    ("FS-33", 1, 0xeb23_eb9c_17cf_eec8, 0x7a0a_3329_9abf_c1d0),
    ("FS-34", 1, 0x1d75_5fe7_df35_2694, 0x7a0a_3329_9abf_c1d0),
    ("FS-35", 1, 0x8abc_627d_1ad8_d4e4, 0x0e5f_012e_5350_2786),
    ("FS-36", 2, 0x6fff_02a3_4ad7_1694, 0x7a0a_3329_9abf_c1d0),
    ("FS-37", 1, 0x55e6_5141_f670_84e4, 0x7a0a_3329_9abf_c1d0),
    ("FS-38", 1, 0xcd30_fb56_548d_4de4, 0x7a0a_3329_9abf_c1d0),
    ("FS-39", 1, 0xf343_438a_05bf_37e4, 0x7a0a_3329_9abf_c1d0),
    ("FS-40", 1, 0x2d31_370f_4ea2_50cc, 0x7a0a_3329_9abf_c1d0),
    ("FS-41", 1, 0xc8e7_f22a_37a8_16b0, 0x7a0a_3329_9abf_c1d0),
    ("FS-42", 1, 0x749a_7023_9da6_2d94, 0x7a0a_3329_9abf_c1d0),
    ("FS-43", 1, 0x3ff4_5ae6_c027_2934, 0x7a0a_3329_9abf_c1d0),
    ("FS-44", 1, 0x6294_e983_4084_a07f, 0x7a0a_3329_9abf_c1d0),
    ("FS-45", 1, 0x32e9_59f8_e5cb_58a4, 0x7a0a_3329_9abf_c1d0),
];

#[test]
fn every_scenario_version_keeps_its_bytes() {
    let es = catalogue();
    assert_eq!(es.len(), SENT.len());
    for (e, &(id, version, frames, table)) in es.iter().zip(SENT) {
        assert_eq!((e.id.as_str(), e.version), (id, version));
        let f = e.scenario.frames().unwrap();
        let (a, b) = (schedule(Net::A, &f.planned), schedule(Net::B, &f.planned));
        let got = digest(&[&a, &b]);
        assert_eq!(got, frames, "{id} v{version} schedule files: {got:#018x}");
        let got = digest(&[&f.table]);
        assert_eq!(got, table, "{id} v{version} table: {got:#018x}");
    }
}

#[test]
fn write_files_writes_the_four_files() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("new");
    let e = by_id("FS-02");
    let f = e.scenario.frames().unwrap();
    assert_eq!(write_files(&out, &e, &f).unwrap(), [224, 223]);
    let read = |name: &str| std::fs::read(out.join(name)).unwrap();
    assert_eq!(read("FS-02.A.sch"), schedule(Net::A, &f.planned));
    assert_eq!(read("FS-02.B.sch"), schedule(Net::B, &f.planned));
    assert_eq!(read("FS-02.table.bin"), f.table);
    assert_eq!(read("FS-02.scope.pcapng"), capture(&e));
}

#[test]
fn write_files_leaves_no_file_for_a_frame_it_cannot_hold() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = by_id("FS-02");
    // the last frame of the one period, 65,535 bytes with a wrong FCS of its own
    e.scenario.faults = vec![
        Fault::Length {
            net: Nets::A,
            vl: 19,
            nth: 31,
            len: 65_535,
        },
        Fault::FcsBad {
            net: Nets::A,
            vl: 19,
            nth: 31,
        },
    ];
    e.scenario.periods = 1;
    let f = e.scenario.frames().unwrap();
    let err = write_files(dir.path(), &e, &f).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
