// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::Path;

use scope_core::frame::{FrameKind, Net};
use scope_core::model::Run;
use scope_core::query::Target;

use super::{ViewFlags, resolve};

fn tx100() -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open(&path).expect("tx_100 trio")
}

/// The first VL frame of channel 0 meeting `keep`, as a target.
fn first_vl(run: &Run, keep: impl Fn(u16, i64) -> bool) -> Target {
    let (i, f) = run.channels[0]
        .frames
        .iter()
        .enumerate()
        .find(|(_, f)| f.kind == FrameKind::Data && keep(f.vl, f.t_ns))
        .expect("a VL frame");
    Target::Frame {
        channel: 0,
        frame: u32::try_from(i).unwrap(),
        t_ns: f.t_ns,
    }
}

fn target(run: &Run, args: &ViewFlags) -> Target {
    resolve(run, args)
        .expect("a start")
        .target
        .expect("a target")
}

#[test]
fn find_with_at_gives_the_first_match_at_or_after_it() {
    let run = tx100();
    let args = ViewFlags {
        find: Some("vl 17".into()),
        at: Some(10_000_000),
        ..ViewFlags::default()
    };
    let start = resolve(&run, &args).unwrap();
    let want = first_vl(&run, |vl, t| vl == 17 && t >= 10_000_000);
    assert_eq!(start.target, Some(want));
    assert!(want.t_ns() > first_vl(&run, |vl, _| vl == 17).t_ns());
    assert_eq!(start.query.map(|q| q.to_string()).as_deref(), Some("vl 17"));
}

#[test]
fn find_with_at_after_the_last_match_wraps_to_the_first() {
    let run = tx100();
    let last = run.channels[0].frames.last().unwrap().t_ns;
    let args = ViewFlags {
        find: Some("vl 17".into()),
        at: Some(last + 1),
        ..ViewFlags::default()
    };
    assert_eq!(target(&run, &args), first_vl(&run, |vl, _| vl == 17));
}

#[test]
fn at_with_vl_and_no_find_picks_the_nearest_frame() {
    let run = tx100();
    let args = ViewFlags {
        at: Some(10_000_000),
        vl: Some(17),
        ..ViewFlags::default()
    };
    let start = resolve(&run, &args).unwrap();
    let (c, f) = scope_core::pick::pick(&run, 10_000_000, Some(17), None).unwrap();
    assert_eq!(
        start.target,
        Some(Target::Frame {
            channel: c,
            frame: f,
            t_ns: run.channels[c].frames[f as usize].t_ns,
        })
    );
    assert_eq!(start.query, None);
}

#[test]
fn vl_or_net_alone_gives_the_first_frame_of_the_query() {
    let run = tx100();
    let vl = ViewFlags {
        vl: Some(18),
        ..ViewFlags::default()
    };
    assert_eq!(target(&run, &vl), first_vl(&run, |vl, _| vl == 18));
    let net = ViewFlags {
        net: Some(Net::A),
        ..ViewFlags::default()
    };
    let start = resolve(&run, &net).unwrap();
    assert_eq!(start.target, Some(first_vl(&run, |_, _| true)));
    assert_eq!(
        start.query.map(|q| q.to_string()).as_deref(),
        Some("net A vlframes")
    );
}

#[test]
fn markers_pass_into_the_start_unchanged() {
    let run = tx100();
    let args = ViewFlags {
        m1: Some(-5_000_000),
        m2: Some(10_250_000),
        ..ViewFlags::default()
    };
    let start = resolve(&run, &args).unwrap();
    assert_eq!((start.m1, start.m2), (Some(-5_000_000), Some(10_250_000)));
    assert_eq!((start.target, start.query), (None, None));
    let with_find = ViewFlags {
        find: Some("vl 19".into()),
        ..args
    };
    let start = resolve(&run, &with_find).unwrap();
    assert_eq!((start.m1, start.m2), (Some(-5_000_000), Some(10_250_000)));
    assert!(start.target.is_some());
}

#[test]
fn errors_name_the_reason() {
    let run = tx100();
    let err = |find: &str, vl: Option<u16>| {
        resolve(
            &run,
            &ViewFlags {
                find: Some(find.into()),
                vl,
                ..ViewFlags::default()
            },
        )
        .unwrap_err()
    };
    assert!(err("foo", None).starts_with("foo: "));
    assert!(err("vl 99", None).contains("VL 99"));
    assert!(err("vl 17 len >2000", None).contains("nothing matches"));
    assert!(err("vl 17", Some(18)).contains("given twice"));
}
