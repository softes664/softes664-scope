// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn a_frame_or_vl_that_does_not_exist_is_an_error() {
    let err = |faults| scenario(4, faults).frames().unwrap_err();
    let e = err(vec![Fault::Shift {
        net: Nets::B,
        vl: VL17,
        nth: 64,
        ns: 1,
    }]);
    assert_eq!(
        e,
        Cause::NoFrame {
            net: Net::B,
            vl: VL17,
            nth: 64
        }
        .of(0)
    );
    assert!(e.to_string().contains("faults[0]"), "{e}");
    let e = err(vec![
        Fault::FcsBad {
            net: Nets::A,
            vl: VL17,
            nth: 0,
        },
        Fault::IpChecksum {
            net: Nets::A,
            vl: 99,
            nth: 0,
        },
    ]);
    assert_eq!(e, Cause::NoVl { vl: 99 }.of(1));
    // a range past the last `nth` there can be
    let e = err(vec![Fault::Drop {
        net: Nets::A,
        vl: VL17,
        nth: u32::MAX,
        count: 1,
    }]);
    assert!(
        matches!(
            e,
            ScenarioError::Fault {
                cause: Cause::NoFrame { nth: u32::MAX, .. },
                ..
            }
        ),
        "{e:?}"
    );
    // a dropped frame is gone for the faults after it
    let e = err(vec![
        Fault::Drop {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            count: 1,
        },
        Fault::Sn {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            value: 0,
        },
    ]);
    assert!(
        matches!(
            e,
            ScenarioError::Fault {
                fault: 1,
                cause: Cause::NoFrame { .. }
            }
        ),
        "{e:?}"
    );
    let e = err(vec![Fault::SrcMac {
        net: Nets::A,
        vl: VL17,
        nth: 20,
        byte: 6,
        value: 0,
    }]);
    assert_eq!(e, Cause::Field("byte").of(0));
}

#[test]
fn udp_dst_on_a_second_fragment_is_an_error() {
    let e = scenario(
        4,
        vec![Fault::UdpDst {
            net: Nets::Both,
            vl: VL19,
            nth: 41,
            value: 1,
        }],
    )
    .frames()
    .unwrap_err();
    assert_eq!(
        e,
        Cause::NoUdpHeader {
            net: Net::A,
            vl: VL19,
            nth: 41
        }
        .of(0)
    );
}

#[test]
fn frames_overlapping_on_the_wire_are_an_error() {
    // VL 17's frame 16 (period 1 at 2 ms) moved onto VL 19's at the period start
    let e = scenario(
        4,
        vec![Fault::Shift {
            net: Nets::A,
            vl: VL17,
            nth: 16,
            ns: -2_000_000 + 1_000,
        }],
    )
    .frames()
    .unwrap_err();
    assert_eq!(
        e,
        ScenarioError::Overlap {
            net: Net::A,
            first: Named {
                vl: VL19,
                nth: Some(32),
                t_ns: 128_000_000
            },
            next: Named {
                vl: VL17,
                nth: Some(16),
                t_ns: 128_001_000
            }
        }
    );
    // the extra frame of VL 17 1 ms after frame 20 would meet VL 18's at the same time
    let e = scenario(
        4,
        vec![Fault::Extra {
            net: Nets::Both,
            vl: VL17,
            after_nth: 20,
            ns: 1_000_000,
        }],
    )
    .frames()
    .unwrap_err();
    assert!(
        matches!(e, ScenarioError::Overlap { net: Net::A, .. }),
        "{e:?}"
    );
    let e = scenario(
        4,
        vec![Fault::Shift {
            net: Nets::A,
            vl: VL19,
            nth: 0,
            ns: -1,
        }],
    )
    .frames()
    .unwrap_err();
    assert!(matches!(e, ScenarioError::BeforeStart { .. }), "{e:?}");
}

#[test]
fn frames_may_meet_at_the_end_of_the_wire_time() {
    // VL 17's frame 16 moved to start the moment VL 19's frame 32 has left the wire
    let base = base4();
    let (p19, p17) = (get(&base, Net::A, VL19, 32), get(&base, Net::A, VL17, 16));
    let end = p19.t_ns + wire_ns(p19.bytes.len(), 100);
    let at = |ns| {
        scenario(
            4,
            vec![Fault::Shift {
                net: Nets::A,
                vl: VL17,
                nth: 16,
                ns,
            }],
        )
        .frames()
    };
    assert!(at(end - p17.t_ns).is_ok());
    assert!(matches!(
        at(end - p17.t_ns - 1),
        Err(ScenarioError::Overlap { .. })
    ));
}

#[test]
fn a_frame_on_the_wire_past_the_latest_time_meets_the_next() {
    // A's frames 62 and 63 of VL 17 moved to 1 ns apart at the latest time an i64 holds
    let base = base4();
    let to = |nth, at: i64| Fault::Shift {
        net: Nets::A,
        vl: VL17,
        nth,
        ns: at - get(&base, Net::A, VL17, nth).t_ns,
    };
    let e = err(vec![to(62, i64::MAX - 1), to(63, i64::MAX)]);
    assert!(
        matches!(
            e,
            ScenarioError::Overlap {
                net: Net::A,
                first: Named { vl: VL17, .. },
                next: Named { vl: VL17, .. }
            }
        ),
        "{e:?}"
    );
}

/// The error of 4 periods of the synth table with `faults`.
fn err(faults: Vec<Fault>) -> ScenarioError {
    scenario(4, faults).frames().unwrap_err()
}

fn field(field: &'static str) -> ScenarioError {
    Cause::Field(field).of(0)
}

#[test]
fn fields_out_of_range_are_errors() {
    let drop0 = Fault::Drop {
        net: Nets::A,
        vl: VL17,
        nth: 20,
        count: 0,
    };
    let burst0 = Fault::Burst {
        net: Nets::A,
        vl: VL17,
        after_nth: 20,
        count: 0,
    };
    assert_eq!(err(vec![drop0]), field("count"));
    assert_eq!(err(vec![burst0]), field("count"));
    for delta in [-200, 70_000, i32::MIN, i32::MAX] {
        let f = Fault::IpLen {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            delta,
        };
        assert_eq!(err(vec![f]), field("delta"), "{delta}");
    }
    let far = Fault::Shift {
        net: Nets::A,
        vl: VL17,
        nth: 20,
        ns: i64::MAX,
    };
    assert_eq!(err(vec![far]), field("ns"));
    for networks in [0, 4] {
        let f = Fault::VlNetworks { vl: VL17, networks };
        assert_eq!(err(vec![f]), field("networks"), "{networks}");
    }
    let f = Fault::VlNetworks {
        vl: 99,
        networks: NETWORK_A,
    };
    assert_eq!(err(vec![f]), Cause::NoVl { vl: 99 }.of(0));
}

#[test]
fn shift_from_past_an_earlier_frame_or_the_latest_time_is_an_error() {
    let from = |nth, ns| Fault::ShiftFrom {
        net: Nets::Both,
        vl: VL17,
        nth,
        ns,
    };
    // frames 19 and 20 of VL 17 are 8 ms apart
    let base = base4();
    let apart = get(&base, Net::A, VL17, 20).t_ns - get(&base, Net::A, VL17, 19).t_ns;
    assert_eq!(err(vec![from(20, -apart - 600_000)]), field("ns"));
    assert_eq!(err(vec![from(20, -apart)]), field("ns"));
    // 1 ns after it the order holds, and the wire is what is in the way
    let e = err(vec![from(20, -apart + 1)]);
    assert!(matches!(e, ScenarioError::Overlap { .. }), "{e:?}");
    assert_eq!(err(vec![from(20, i64::MAX)]), field("ns"));
    // only the last frame would pass the latest time
    let last = get(&base, Net::A, VL17, 63).t_ns;
    assert_eq!(err(vec![from(20, i64::MAX - last + 1)]), field("ns"));
    // the first frame of the VL has none before it, but T0
    let e = err(vec![from(0, -2_000_001)]);
    assert!(matches!(e, ScenarioError::BeforeStart { .. }), "{e:?}");
    let e = err(vec![from(64, 1)]);
    assert!(
        matches!(
            e,
            ScenarioError::Fault {
                cause: Cause::NoFrame { nth: 64, .. },
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn restart_outside_the_run_or_with_a_gap_below_0_is_an_error() {
    let restart = |at_ns, gap_ns| Fault::Restart {
        at_ns,
        gap_ns,
        lost_net: None,
        lost: None,
    };
    // 4 periods of 128 ms
    let end = 4 * PERIOD_NS;
    for at_ns in [-1, end, i64::MIN, i64::MAX] {
        assert_eq!(err(vec![restart(at_ns, 0)]), field("at_ns"), "{at_ns}");
    }
    for gap_ns in [-1, i64::MIN, i64::MAX] {
        assert_eq!(err(vec![restart(0, gap_ns)]), field("gap_ns"), "{gap_ns}");
    }
    for at_ns in [0, end - 1] {
        assert!(scenario(4, vec![restart(at_ns, 0)]).frames().is_ok());
    }
    // the run of a second restart ends with the schedule sent again
    let again = |at_ns| vec![restart(100_000_000, 50_000_000), restart(at_ns, 0)];
    let end = 150_000_000 + end;
    assert!(scenario(4, again(end - 1)).frames().is_ok());
    assert_eq!(err(again(end)), Cause::Field("at_ns").of(1));
}

#[test]
fn a_table_without_speed_or_unread_is_an_error() {
    let mut b = synth::table_bytes();
    b[36..40].fill(0);
    let s = Scenario {
        table: b,
        periods: 1,
        data: Data::Offsets,
        faults: vec![],
    };
    assert_eq!(s.frames(), Err(ScenarioError::NoSpeed));
    let s = Scenario {
        table: vec![0; 8],
        periods: 1,
        data: Data::Offsets,
        faults: vec![],
    };
    let e = s.frames().unwrap_err();
    assert!(matches!(e, ScenarioError::Table(_)), "{e:?}");
    assert!(std::error::Error::source(&e).is_some());
}
