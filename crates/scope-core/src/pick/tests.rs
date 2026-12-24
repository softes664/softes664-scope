// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::{Frame, Proto};
use crate::model::{Channel, CopySkew, Meta, VlRow};

fn frame(t_ns: i64, vl: u16, kind: FrameKind) -> Frame {
    Frame {
        t_ns,
        wire_ns: None,
        captured: 64,
        bytes: 0..0,
        kind,
        net: None,
        net_from_iface: false,
        vl,
        sn: 0,
        ip_id: 0,
        frag_off: 0,
        more_frags: false,
        frag_k: 0,
        frag_n: 0,
        udp: None,
        slot: None,
        late_ns: None,
        twin: None,
        copy_skew_ns: None,
        from_host: false,
    }
}

fn data(t_ns: i64, vl: u16) -> Frame {
    frame(t_ns, vl, FrameKind::Data)
}

fn channel(net: Net, frames: Vec<Frame>) -> Channel {
    let mut vls: Vec<VlRow> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        if f.kind != FrameKind::Data {
            continue;
        }
        let i = u32::try_from(i).unwrap();
        match vls.iter_mut().find(|r| r.vl_id == f.vl) {
            Some(r) => r.frames.push(i),
            None => vls.push(VlRow {
                vl_id: f.vl,
                bag_ns: 0,
                lmax: 0,
                slots: Vec::new(),
                frames: vec![i],
            }),
        }
    }
    Channel {
        net,
        iface: net.name().to_lowercase(),
        fit: None,
        frames,
        vls,
        data: Vec::new(),
        twins: None,
        ends: crate::model::Ends::default(),
    }
}

fn run(channels: Vec<Channel>) -> Run {
    Run {
        meta: Meta::default(),
        table: None,
        channels,
        warnings: Vec::new(),
        stats: None,
        table_file: None,
        origin_channel: None,
        copy_skew: CopySkew::NotApplicable,
        periods_used: false,
    }
}

/// A: VL 17 at 0, 1000, 2000 ns, VL 18 at 1500; B: VL 17 at 1200.
fn two_nets() -> Run {
    run(vec![
        channel(
            Net::A,
            vec![data(0, 17), data(1000, 17), data(1500, 18), data(2000, 17)],
        ),
        channel(Net::B, vec![data(1200, 17)]),
    ])
}

#[test]
fn the_nearest_frame_of_the_vl_is_picked() {
    let r = two_nets();
    assert_eq!(pick(&r, 900, Some(17), Some(Net::A)), Ok((0, 1)));
    assert_eq!(pick(&r, 1900, Some(17), Some(Net::A)), Ok((0, 3)));
    assert_eq!(pick(&r, 1450, Some(18), None), Ok((0, 2)));
}

#[test]
fn a_tie_goes_to_the_earlier_frame() {
    let r = two_nets();
    assert_eq!(pick(&r, 500, Some(17), Some(Net::A)), Ok((0, 0)));
    assert_eq!(pick(&r, 1500, Some(17), Some(Net::A)), Ok((0, 1)));
}

#[test]
fn a_tie_at_the_same_time_goes_to_the_lower_channel() {
    let r = run(vec![
        channel(Net::A, vec![data(100, 17)]),
        channel(Net::B, vec![data(100, 17)]),
    ]);
    assert_eq!(pick(&r, 100, Some(17), None), Ok((0, 0)));
}

#[test]
fn without_a_net_every_channel_counts() {
    let r = two_nets();
    assert_eq!(pick(&r, 1150, Some(17), None), Ok((1, 0)));
    assert_eq!(pick(&r, 1150, Some(17), Some(Net::A)), Ok((0, 1)));
}

#[test]
fn a_time_outside_the_run_picks_the_nearest_frame() {
    let r = two_nets();
    assert_eq!(pick(&r, -5_000_000, Some(17), Some(Net::A)), Ok((0, 0)));
    assert_eq!(pick(&r, i64::MAX, Some(17), Some(Net::A)), Ok((0, 3)));
    assert_eq!(pick(&r, i64::MIN, None, None), Ok((0, 0)));
}

#[test]
fn without_a_vl_the_nearest_vl_frame_of_any_vl() {
    let r = two_nets();
    assert_eq!(pick(&r, 1450, None, Some(Net::A)), Ok((0, 2)));
    assert_eq!(pick(&r, 1250, None, None), Ok((1, 0)));
}

#[test]
fn other_traffic_host_and_unparsed_frames_are_never_picked() {
    let mut host = data(1000, 17);
    host.from_host = true;
    let r = run(vec![channel(
        Net::A,
        vec![
            data(0, 17),
            frame(990, 0, FrameKind::Other(Proto::Arp)),
            host,
            frame(
                1010,
                17,
                FrameKind::Unparsed(crate::frame::Unparsed::NotUdp),
            ),
            data(3000, 17),
        ],
    )]);
    assert_eq!(pick(&r, 1000, None, None), Ok((0, 0)));
    assert_eq!(pick(&r, 1000, Some(17), None), Ok((0, 0)));
}

#[test]
fn an_unknown_vl_names_the_vls_present() {
    let r = two_nets();
    let e = pick(&r, 0, Some(99), None).unwrap_err();
    assert_eq!(
        e,
        PickError::UnknownVl {
            vl: 99,
            present: vec![17, 18]
        }
    );
    let text = e.to_string();
    assert!(
        text.contains("VL 99") && text.contains("VL 17, VL 18"),
        "{text}"
    );
}

#[test]
fn an_unknown_net_names_the_networks_present() {
    let r = run(vec![channel(Net::A, vec![data(0, 17)])]);
    let e = pick(&r, 0, None, Some(Net::B)).unwrap_err();
    assert_eq!(
        e,
        PickError::UnknownNet {
            net: Net::B,
            present: vec![Net::A]
        }
    );
    assert!(e.to_string().contains("present: A"), "{e}");
}

#[test]
fn no_matching_frame_is_its_own_error() {
    let none = PickError::NoMatchingFrames {
        vl: None,
        net: None,
    };
    assert_eq!(pick(&run(vec![]), 0, None, None), Err(none.clone()));
    let other = run(vec![channel(
        Net::A,
        vec![frame(0, 0, FrameKind::Other(Proto::Tcp))],
    )]);
    assert_eq!(pick(&other, 0, None, None), Err(none));
    // VL 18 is known (on A) but has no frame on B
    let r = two_nets();
    let e = pick(&r, 0, Some(18), Some(Net::B)).unwrap_err();
    assert_eq!(
        e,
        PickError::NoMatchingFrames {
            vl: Some(18),
            net: Some(Net::B)
        }
    );
    assert!(
        e.to_string().starts_with("VL 18 has no frame to pick on B"),
        "{e}"
    );
}

#[test]
fn a_vl_with_a_row_but_no_pickable_frame_is_known() {
    // a table row without frames
    let mut r = two_nets();
    r.channels[0].vls.push(VlRow {
        vl_id: 20,
        bag_ns: 4_000_000,
        lmax: 64,
        slots: Vec::new(),
        frames: Vec::new(),
    });
    let want = Err(PickError::NoMatchingFrames {
        vl: Some(20),
        net: None,
    });
    assert_eq!(pick(&r, 0, Some(20), None), want);
    // only frames sent by the capture host
    let mut host = data(500, 21);
    host.from_host = true;
    let r = run(vec![channel(Net::A, vec![data(0, 17), host])]);
    assert_eq!(
        pick(&r, 0, Some(21), None),
        Err(PickError::NoMatchingFrames {
            vl: Some(21),
            net: None
        })
    );
}

#[test]
fn an_unknown_net_is_reported_before_an_unknown_vl() {
    let r = run(vec![channel(Net::A, vec![data(0, 17)])]);
    assert!(matches!(
        pick(&r, 0, Some(99), Some(Net::B)),
        Err(PickError::UnknownNet { net: Net::B, .. })
    ));
}

#[test]
fn at_parses_ms_to_ns() {
    assert_eq!(parse_ms("0"), Ok(0));
    assert_eq!(parse_ms("12"), Ok(12_000_000));
    assert_eq!(parse_ms("12.5"), Ok(12_500_000));
    assert_eq!(parse_ms("0.000001"), Ok(1));
    assert_eq!(parse_ms("1.234567"), Ok(1_234_567));
    assert_eq!(parse_ms("-0.25"), Ok(-250_000));
    assert_eq!(parse_ms("\u{2212}0.25"), Ok(-250_000));
}

#[test]
fn at_rounds_beyond_6_decimals_half_away_from_zero() {
    assert_eq!(parse_ms("0.0000005"), Ok(1));
    assert_eq!(parse_ms("0.0000004999"), Ok(0));
    assert_eq!(parse_ms("1.9999995"), Ok(2_000_000));
    assert_eq!(parse_ms("-0.0000005"), Ok(-1));
}

#[test]
fn at_refuses_junk() {
    for s in [
        "",
        "-",
        ".5",
        "1.",
        "1e3",
        "+1",
        " 1",
        "1 ",
        "abc",
        "1.2.3",
        "0x10",
        "--1",
        "99999999999999999",
        "\u{2212}",
        "\u{2212}-1",
        "-\u{2212}1",
    ] {
        assert!(parse_ms(s).is_err(), "{s:?} accepted");
    }
}

#[test]
fn at_refuses_values_beyond_i64_ns() {
    assert_eq!(parse_ms("9223372036854.775807"), Ok(i64::MAX));
    assert_eq!(parse_ms("-9223372036854.775808"), Ok(i64::MIN));
    assert_eq!(parse_ms("9223372036854.7758074"), Ok(i64::MAX));
    for s in [
        // the fraction overflows
        "9223372036854.775808",
        // the rounding step overflows
        "9223372036854.7758075",
        "-9223372036854.775809",
        "9223372036855",
    ] {
        assert!(parse_ms(s).is_err(), "{s:?} accepted");
    }
}

#[test]
fn net_parses_a_and_b() {
    assert_eq!("A".parse(), Ok(Net::A));
    assert_eq!("b".parse(), Ok(Net::B));
    assert_eq!("C".parse::<Net>(), Err(ParseNetError("C".into())));
}
