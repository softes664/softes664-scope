// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn extra_adds_the_next_message_and_renumbers_the_rest() {
    let base = base4();
    let got = run(vec![Fault::Extra {
        net: Nets::Both,
        vl: VL17,
        after_nth: 20,
        ns: 500_000,
    }]);
    for net in [Net::A, Net::B] {
        let added: Vec<&Planned> = got
            .planned
            .iter()
            .filter(|p| p.net == net && p.nth.is_none())
            .collect();
        assert_eq!(added.len(), 1);
        let (prev, new) = (get(&base, net, VL17, 20), added[0]);
        assert_eq!(new.t_ns, prev.t_ns + 500_000);
        assert_eq!((new.vl, new.sn(), new.ip_id()), (VL17, 21, 21));
        assert_eq!(new.bytes.len(), prev.bytes.len());
        assert!(ip_valid(new));
        for nth in 0..64 {
            let (b, g) = (
                get(&base, net, VL17, nth),
                get(&got.planned, net, VL17, nth),
            );
            if nth <= 20 {
                assert_eq!(g, b);
            } else {
                // SN and IPv4 identification (and its checksum) move on by one
                assert_eq!((g.sn(), g.ip_id()), (synth::next_sn(b.sn()), b.ip_id() + 1));
                assert!(ip_valid(g));
                let d = diff(&b.bytes, &g.bytes);
                assert!(
                    d.iter().all(|&i| (18..20).contains(&i)
                        || (24..26).contains(&i)
                        || i == b.bytes.len() - 1),
                    "{d:?}"
                );
            }
        }
    }
    let others: Vec<_> = base.iter().filter(|p| p.vl != VL17).cloned().collect();
    assert_rest_same(&others, &got.planned, &[]);
    // per network: the added frame, then the 43 later frames renumbered
    let changes: Vec<Change> = got.touched.iter().map(|t| t.change).collect();
    let per_net: Vec<Change> = std::iter::once(Change::Added)
        .chain(std::iter::repeat_n(Change::Renumbered, 43))
        .collect();
    assert_eq!(changes, [per_net.clone(), per_net].concat());
}

#[test]
fn burst_sends_whole_messages_back_to_back() {
    let base = base4();
    let got = run(vec![Fault::Burst {
        net: Nets::A,
        vl: VL19,
        after_nth: 41,
        count: 16,
    }]);
    let added: Vec<&Planned> = got.planned.iter().filter(|p| p.nth.is_none()).collect();
    assert_eq!(added.len(), 16);
    let last = get(&base, Net::A, VL19, 41);
    let mut prev = last;
    for (k, p) in added.iter().enumerate() {
        assert_eq!(p.t_ns, prev.t_ns + wire_ns(prev.bytes.len(), 100));
        assert_eq!(p.sn(), 42 + k as u8);
        // 8 messages of two fragments, IPv4 identification 21 to 28
        assert_eq!(p.ip_id(), 21 + (k / 2) as u16);
        assert_eq!(p.bytes.len(), if k % 2 == 0 { 1507 } else { 571 });
        prev = p;
    }
    // every later frame of VL 19 on A: SN 16 and IPv4 identification 8 on
    for nth in 42..128 {
        let (b, g) = (
            get(&base, Net::A, VL19, nth),
            get(&got.planned, Net::A, VL19, nth),
        );
        let sn_on = (0..16).fold(b.sn(), |s, _| synth::next_sn(s));
        assert_eq!((g.sn(), g.ip_id()), (sn_on, b.ip_id() + 8), "nth {nth}");
        assert!(ip_valid(g));
    }
    // B and the other VLs are not touched
    let rest: Vec<_> = base
        .iter()
        .filter(|p| p.net == Net::B || p.vl != VL19 || p.nth.unwrap() <= 41)
        .cloned()
        .collect();
    assert_rest_same(&rest, &got.planned, &[]);
    let changes: Vec<Change> = got.touched.iter().map(|t| t.change).collect();
    let want = [vec![Change::Added; 16], vec![Change::Renumbered; 86]].concat();
    assert_eq!(changes, want);

    // 150 frames of VL 17 fit before the next entry
    let line = run(vec![Fault::Burst {
        net: Nets::Both,
        vl: VL17,
        after_nth: 17,
        count: 150,
    }]);
    assert_eq!(count(&line.planned, Net::B, VL17), 214);
}

#[test]
fn extra_and_burst_follow_only_a_frame_that_ends_a_message() {
    // VL 19's frame 40 is the first fragment of message 20
    for fault in [
        Fault::Extra {
            net: Nets::Both,
            vl: VL19,
            after_nth: 40,
            ns: 50_000,
        },
        Fault::Burst {
            net: Nets::A,
            vl: VL19,
            after_nth: 40,
            count: 2,
        },
    ] {
        assert_eq!(
            scenario(4, vec![fault]).frames(),
            Err(ScenarioError::Field {
                fault: 0,
                field: "after_nth"
            }),
            "{fault:?}"
        );
    }
}

#[test]
fn burst_of_part_of_a_message_leaves_it_open() {
    let base = base4();
    let got = run(vec![Fault::Burst {
        net: Nets::A,
        vl: VL19,
        after_nth: 41,
        count: 1,
    }]);
    let added: Vec<&Planned> = got.planned.iter().filter(|p| p.nth.is_none()).collect();
    assert_eq!(added.len(), 1);
    // the first fragment of message 21, more to come; its last fragment is never sent
    let p = added[0];
    assert_eq!((p.sn(), p.ip_id(), p.bytes.len()), (42, 21, 1507));
    assert_eq!(u16::from_be_bytes([p.bytes[20], p.bytes[21]]), 0x2000);
    let (b, g) = (
        get(&base, Net::A, VL19, 42),
        get(&got.planned, Net::A, VL19, 42),
    );
    assert_eq!((g.sn(), g.ip_id()), (43, b.ip_id() + 1));
}

#[test]
fn extra_needs_a_time_after_its_frame() {
    for ns in [0, -5, i64::MAX] {
        let e = scenario(
            4,
            vec![Fault::Extra {
                net: Nets::A,
                vl: VL17,
                after_nth: 20,
                ns,
            }],
        )
        .frames()
        .unwrap_err();
        assert_eq!(
            e,
            ScenarioError::Field {
                fault: 0,
                field: "ns"
            },
            "{ns}"
        );
    }
}

#[test]
fn extra_comes_before_the_vls_next_frame() {
    let extra = |after_nth, ns| {
        scenario(
            4,
            vec![Fault::Extra {
                net: Nets::A,
                vl: VL17,
                after_nth,
                ns,
            }],
        )
        .frames()
    };
    // VL 17 sends every 8 ms
    for ns in [8_000_000, 8_500_000, 16_500_000] {
        let e = extra(20, ns).unwrap_err();
        let field = ScenarioError::Field {
            fault: 0,
            field: "ns",
        };
        assert_eq!(e, field, "{ns}");
    }
    let got = extra(20, 7_000_000).unwrap();
    let a17 = |p: &&Planned| p.net == Net::A && p.vl == VL17;
    let mut sns: Vec<(i64, u8)> = got
        .planned
        .iter()
        .filter(a17)
        .map(|p| (p.t_ns, p.sn()))
        .collect();
    sns.sort_unstable();
    assert!(sns.windows(2).all(|w| w[1].1 == synth::next_sn(w[0].1)));
    // after the VL's last frame there is no next frame to reach
    assert!(extra(63, 16_500_000).is_ok());
}

#[test]
fn burst_after_a_frame_with_a_bad_fcs_reads_its_bytes() {
    let got = run(vec![
        Fault::FcsBad {
            net: Nets::A,
            vl: VL17,
            nth: 20,
        },
        Fault::Burst {
            net: Nets::A,
            vl: VL17,
            after_nth: 20,
            count: 2,
        },
    ]);
    let f20 = get(&got.planned, Net::A, VL17, 20);
    let added: Vec<&Planned> = got.planned.iter().filter(|p| p.nth.is_none()).collect();
    assert_eq!(added.len(), 2);
    assert_eq!((added[0].sn(), added[0].ip_id()), (21, 21));
    assert_eq!(added[0].t_ns, f20.t_ns + wire_ns(f20.bytes.len(), 100));
    assert!(f20.bad_fcs && !added[0].bad_fcs);
}

#[test]
fn a_burst_past_the_latest_time_is_refused() {
    // A's last frame of VL 17 moved to the latest time an i64 holds: no frame can follow it
    let last = get(&base4(), Net::A, VL17, 63).t_ns;
    let shift = Fault::Shift {
        net: Nets::A,
        vl: VL17,
        nth: 63,
        ns: i64::MAX - last,
    };
    let burst = Fault::Burst {
        net: Nets::A,
        vl: VL17,
        after_nth: 63,
        count: 2,
    };
    let e = scenario(4, vec![shift, burst]).frames().unwrap_err();
    assert_eq!(
        e,
        ScenarioError::Field {
            fault: 1,
            field: "count"
        }
    );
}

#[test]
fn burst_of_more_than_65_536_messages_does_not_overflow() {
    // VL 17 sends one frame a message: the message count wraps as the identification does, and
    // the burst, far longer than a period, is refused by the wire check
    let err = scenario(
        2,
        vec![Fault::Burst {
            net: Nets::A,
            vl: VL17,
            after_nth: 15,
            count: 65_537,
        }],
    )
    .frames()
    .unwrap_err();
    assert!(
        matches!(err, ScenarioError::Overlap { net: Net::A, .. }),
        "{err:?}"
    );
}
