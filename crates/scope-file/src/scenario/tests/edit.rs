// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn drop_removes_frames_of_the_networks_named() {
    let base = base4();
    let both = run(vec![Fault::Drop {
        net: Nets::Both,
        vl: VL17,
        nth: 20,
        count: 1,
    }]);
    assert_rest_same(
        &base,
        &both.planned,
        &[(Net::A, VL17, 20), (Net::B, VL17, 20)],
    );
    assert_eq!(both.planned.len(), base.len() - 2);
    assert!(
        both.touched
            .iter()
            .all(|t| t.change == Change::Removed && t.sn == 20)
    );
    assert_eq!(both.touched.len(), 2);

    let a = run(vec![Fault::Drop {
        net: Nets::A,
        vl: VL17,
        nth: 20,
        count: 2,
    }]);
    assert_rest_same(&base, &a.planned, &[(Net::A, VL17, 20), (Net::A, VL17, 21)]);
    assert_eq!(count(&a.planned, Net::A, VL17), 62);
    assert_eq!(count(&a.planned, Net::B, VL17), 64);
}

#[test]
fn shift_moves_only_the_time() {
    let base = base4();
    let got = run(vec![Fault::Shift {
        net: Nets::B,
        vl: VL18,
        nth: 10,
        ns: -600_000,
    }]);
    assert_rest_same(&base, &got.planned, &[(Net::B, VL18, 10)]);
    let (was, now) = (
        get(&base, Net::B, VL18, 10),
        get(&got.planned, Net::B, VL18, 10),
    );
    assert_eq!(now.bytes, was.bytes);
    assert_eq!(now.t_ns, was.t_ns - 600_000);
    assert_eq!(got.touched[0].change, Change::Moved { from_ns: was.t_ns });
}

#[test]
fn shift_from_moves_the_frame_and_all_later_ones_of_its_vl() {
    let base = base4();
    for (net, nets) in [
        (Nets::A, &[Net::A][..]),
        (Nets::B, &[Net::B][..]),
        (Nets::Both, &[Net::A, Net::B][..]),
    ] {
        for ns in [2_200_000, -600_000] {
            let got = run(vec![Fault::ShiftFrom {
                net,
                vl: VL17,
                nth: 20,
                ns,
            }]);
            let moved: Vec<_> = nets
                .iter()
                .flat_map(|&n| (20..64).map(move |nth| (n, VL17, nth)))
                .collect();
            assert_eq!(got.planned.len(), base.len());
            assert_rest_same(&base, &got.planned, &moved);
            // each one recorded as moved, in the order of the networks and frames
            assert_eq!(got.touched.len(), moved.len());
            for (t, &(n, vl, nth)) in got.touched.iter().zip(&moved) {
                let (was, now) = (get(&base, n, vl, nth), get(&got.planned, n, vl, nth));
                assert_eq!((now.t_ns, &now.bytes), (was.t_ns + ns, &was.bytes));
                assert_eq!((t.net, t.vl, t.sn, t.t_ns), (n, vl, now.sn(), now.t_ns));
                assert_eq!(t.change, Change::Moved { from_ns: was.t_ns });
            }
        }
    }
}

#[test]
fn shift_from_goes_by_the_times_the_faults_before_it_left() {
    // frame 22 was sent before frame 20, so it is not one of the later frames
    let was = |nth| get(&base4(), Net::A, VL17, nth).t_ns;
    let got = run(vec![
        Fault::Shift {
            net: Nets::A,
            vl: VL17,
            nth: 22,
            ns: -18_600_000,
        },
        Fault::ShiftFrom {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            ns: 600_000,
        },
    ]);
    let now = |nth| get(&got.planned, Net::A, VL17, nth).t_ns;
    assert_eq!(now(22), was(22) - 18_600_000);
    for nth in (20..64).filter(|&n| n != 22) {
        assert_eq!(now(nth), was(nth) + 600_000, "nth {nth}");
    }
}

/// Time of the restarts below: between two frames of `tx_100`'s schedule.
const AT: i64 = 254_000_000;
/// Time without frames after it.
const GAP: i64 = 107_300_000;
const RESTART: Fault = Fault::Restart {
    at_ns: AT,
    gap_ns: GAP,
    lost_net: None,
    lost: None,
};

/// The frames of `fs` with their times counted from `from`, without their `nth` and the numbers of
/// their messages, as of one run.
fn counted_from(fs: &[Planned], from: i64) -> Vec<Planned> {
    fs.iter()
        .map(|p| Planned {
            t_ns: p.t_ns - from,
            nth: None,
            due_ns: p.due_ns.map(|t| t - from),
            run: 0,
            message: synth::Message { n: 0, ..p.message },
            ..p.clone()
        })
        .collect()
}

#[test]
fn restart_sends_the_base_schedule_again() {
    let base = base4();
    let got = run(vec![RESTART]);
    let (kept, cut): (Vec<_>, Vec<_>) = base.iter().cloned().partition(|p| p.t_ns < AT);
    let (before, again): (Vec<_>, Vec<_>) = got.planned.iter().cloned().partition(|p| p.t_ns < AT);
    assert_eq!(before, kept);
    // all the periods of the scenario, SNs and IPv4 identifications from their beginning
    assert_eq!(counted_from(&again, AT + GAP), counted_from(&base, 0));
    assert!(again.iter().all(|p| p.nth.is_none()));
    let touched = |change| got.touched.iter().filter(move |t| t.change == change);
    assert_eq!(touched(Change::Removed).count(), cut.len());
    assert!(touched(Change::Removed).all(|t| t.t_ns >= AT && t.t_ns < AT + GAP + AT));
    let added: Vec<_> = touched(Change::Added)
        .map(|t| (t.net, t.vl, t.sn, t.ip_id, t.t_ns))
        .collect();
    let mut want: Vec<_> = again
        .iter()
        .map(|p| (p.net, p.vl, p.sn(), p.ip_id(), p.t_ns))
        .collect();
    want.sort_by_key(|&(net, .., t_ns)| (t_ns, net));
    assert_eq!(added, want);
    assert_eq!(got.touched.len(), cut.len() + again.len());
}

#[test]
fn restart_removes_a_frame_planned_at_its_time() {
    let at = get(&base4(), Net::A, VL17, 20).t_ns;
    for (at_ns, left) in [(at, 20), (at + 1, 21)] {
        let got = run(vec![Fault::Restart {
            at_ns,
            gap_ns: 1_000_000,
            lost_net: None,
            lost: None,
        }]);
        for net in [Net::A, Net::B] {
            let before = |p: &&Planned| p.net == net && p.vl == VL17 && p.t_ns <= at;
            assert_eq!(got.planned.iter().filter(before).count(), left);
        }
    }
}

#[test]
fn restart_keeps_the_networks_of_the_edited_table() {
    let got = run(vec![
        RESTART,
        Fault::VlNetworks {
            vl: VL17,
            networks: NETWORK_A,
        },
    ]);
    assert_eq!(count(&got.planned, Net::B, VL17), 0);
    assert_eq!(count(&got.planned, Net::A, VL17), 32 + 64);
}

#[test]
fn restart_sees_the_frames_as_the_faults_before_it_left_them() {
    // the last frame before the restart, held up past it, is never sent
    let last = Fault::Shift {
        net: Nets::Both,
        vl: VL17,
        nth: 31,
        ns: 5_500_000,
    };
    let got = run(vec![last, RESTART]);
    assert_eq!(count(&got.planned, Net::A, VL17), 31 + 64);
    // and the frames after it are no frames of the base schedule for the faults after it
    let lost = Fault::Drop {
        net: Nets::A,
        vl: VL17,
        nth: 40,
        count: 1,
    };
    assert!(matches!(
        scenario(4, vec![RESTART, lost]).frames(),
        Err(ScenarioError::Fault {
            fault: 1,
            cause: Cause::NoFrame { .. }
        })
    ));
}

#[test]
fn a_second_restart_counts_the_run_from_the_first() {
    // 600 ms is past the 512 ms of the first schedule, but within the one sent again
    let at_ns = 600_000_000;
    let second = Fault::Restart {
        at_ns,
        gap_ns: 0,
        lost_net: None,
        lost: None,
    };
    let got = run(vec![RESTART, second]);
    let one = run(vec![RESTART]).planned;
    let (before, again): (Vec<_>, Vec<_>) =
        got.planned.iter().cloned().partition(|p| p.t_ns < at_ns);
    let kept: Vec<_> = one.into_iter().filter(|p| p.t_ns < at_ns).collect();
    assert_eq!(before, kept);
    assert_eq!(counted_from(&again, at_ns), counted_from(&base4(), 0));
}

#[test]
fn dst_vl_writes_the_destination_mac() {
    let (b, g) = edited_a(
        Fault::DstVl {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            to: 99,
        },
        VL17,
        20,
    );
    assert_eq!(diff(&b.bytes, &g.bytes), [5]);
    assert_eq!(g.bytes[4..6], [0, 99]);
}

#[test]
fn src_mac_sets_one_byte() {
    let (b, g) = edited_a(
        Fault::SrcMac {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            byte: 1,
            value: 0x55,
        },
        VL17,
        20,
    );
    assert_eq!(diff(&b.bytes, &g.bytes), [7]);
    assert_eq!(g.bytes[7], 0x55);
}

#[test]
fn sn_sets_one_frame_only() {
    let (b, g) = edited_a(
        Fault::Sn {
            net: Nets::A,
            vl: VL17,
            nth: 21,
            value: 20,
        },
        VL17,
        21,
    );
    assert_eq!(diff(&b.bytes, &g.bytes), [b.bytes.len() - 1]);
    assert_eq!(g.sn(), 20);
}

#[test]
fn sn_from_counts_on_from_the_value() {
    let base = base4();
    let got = run(vec![Fault::SnFrom {
        net: Nets::A,
        vl: VL17,
        nth: 20,
        value: 0,
    }]);
    let changed: Vec<_> = (20..64).map(|n| (Net::A, VL17, n)).collect();
    assert_rest_same(&base, &got.planned, &changed);
    for nth in 20..64 {
        let (b, g) = (
            get(&base, Net::A, VL17, nth),
            get(&got.planned, Net::A, VL17, nth),
        );
        assert_eq!(g.sn(), (nth - 20) as u8);
        assert_eq!(
            diff(&b.bytes, &g.bytes).len(),
            usize::from(b.sn() != g.sn())
        );
    }
    assert_eq!(got.touched.len(), 44);
}

#[test]
fn sn_swap_swaps_two_frames() {
    let base = base4();
    let got = run(vec![Fault::SnSwap {
        net: Nets::A,
        vl: VL17,
        nth: 20,
    }]);
    assert_rest_same(
        &base,
        &got.planned,
        &[(Net::A, VL17, 20), (Net::A, VL17, 21)],
    );
    assert_eq!(get(&got.planned, Net::A, VL17, 20).sn(), 21);
    assert_eq!(get(&got.planned, Net::A, VL17, 21).sn(), 20);
}

#[test]
fn length_pads_or_cuts_and_keeps_the_sn_last() {
    for len in [136u16, 50] {
        let base = base4();
        let got = run(vec![Fault::Length {
            net: Nets::Both,
            vl: VL17,
            nth: 20,
            len,
        }]);
        assert_rest_same(
            &base,
            &got.planned,
            &[(Net::A, VL17, 20), (Net::B, VL17, 20)],
        );
        assert_eq!(got.touched.len(), 2);
        for net in [Net::A, Net::B] {
            let (b, g) = (get(&base, net, VL17, 20), get(&got.planned, net, VL17, 20));
            let len = usize::from(len);
            assert_eq!(g.bytes.len(), len);
            assert_eq!(g.sn(), b.sn());
            let n = len.min(b.bytes.len()) - 1;
            let d = diff(&b.bytes[..n], &g.bytes[..n]);
            // IPv4 total length, its checksum, UDP length
            assert!(
                d.iter().all(|&i| [16, 17, 24, 25, 38, 39].contains(&i)),
                "{d:?}"
            );
            assert!(ip_valid(g));
            assert_eq!(usize::from(ip_len(g)), len - 1 - ETH_HDR);
            assert_eq!(usize::from(udp_len(g)), len - 1 - ETH_HDR - IP_HDR);
        }
        assert!(
            got.touched
                .iter()
                .all(|t| t.change == Change::Changed && t.sn == 20)
        );
    }
    let short = scenario(
        4,
        vec![Fault::Length {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            len: (ETH_HDR + IP_HDR + UDP_HDR) as u16,
        }],
    );
    assert_eq!(short.frames(), Err(Cause::Field("len").of(0)));
}

#[test]
fn length_of_a_short_message_leaves_its_padding_out_of_the_lengths() {
    // VL 17's port (index 0) sends 1-byte messages: 43 bytes padded to 60
    let mut table = synth::table_bytes();
    let port_off = u32::from_be_bytes([table[60], table[61], table[62], table[63]]) as usize;
    table[port_off..port_off + 2].copy_from_slice(&1u16.to_be_bytes());
    let headers = ETH_HDR + IP_HDR + UDP_HDR;
    // padded on: the 10 bytes added join the datagram, the padding stays; cut into the padding
    // only: the datagram whole; cut into the datagram: its message byte gone
    for (len, total) in [(70u16, 39u16), (50, 29), (headers as u16 + 1, 28)] {
        let f = Scenario {
            table: table.clone(),
            periods: 1,
            data: Data::Offsets,
            faults: vec![Fault::Length {
                net: Nets::A,
                vl: VL17,
                nth: 0,
                len,
            }],
        }
        .frames()
        .unwrap();
        let g = get(&f.planned, Net::A, VL17, 0);
        assert_eq!(g.bytes.len(), usize::from(len));
        assert_eq!(
            (ip_len(g), udp_len(g)),
            (total, total - IP_HDR as u16),
            "{len}"
        );
        assert!(ip_valid(g));
    }
}

fn ip_len(p: &Planned) -> u16 {
    u16::from_be_bytes([p.bytes[ETH_HDR + 2], p.bytes[ETH_HDR + 3]])
}

fn udp_len(p: &Planned) -> u16 {
    let at = ETH_HDR + IP_HDR + 4;
    u16::from_be_bytes([p.bytes[at], p.bytes[at + 1]])
}

#[test]
fn length_of_a_fragment_keeps_the_udp_length() {
    // VL 19's message 20: frame 40 (first fragment, more to come) and 41 (last, no UDP header)
    let base = base4();
    for (nth, len, min) in [
        (40u32, 600u16, ETH_HDR + IP_HDR + UDP_HDR + 1),
        (41, 200, ETH_HDR + IP_HDR + 1),
    ] {
        let got = run(vec![Fault::Length {
            net: Nets::A,
            vl: VL19,
            nth,
            len,
        }]);
        let (b, g) = (
            get(&base, Net::A, VL19, nth),
            get(&got.planned, Net::A, VL19, nth),
        );
        assert_eq!((g.bytes.len(), g.sn()), (usize::from(len), b.sn()));
        assert_eq!(usize::from(ip_len(g)), usize::from(len) - 1 - ETH_HDR);
        assert!(ip_valid(g));
        if nth == 40 {
            // the UDP length names the whole datagram, not this fragment
            assert_eq!(udp_len(g), udp_len(b));
        }
        let at_min = |len: usize| {
            scenario(
                4,
                vec![Fault::Length {
                    net: Nets::A,
                    vl: VL19,
                    nth,
                    len: len as u16,
                }],
            )
            .frames()
        };
        assert_eq!(at_min(min).unwrap().planned.len(), base.len());
        assert_eq!(at_min(min - 1), Err(Cause::Field("len").of(0)));
    }
}

#[test]
fn ip_checksum_is_broken() {
    let (b, g) = edited_a(
        Fault::IpChecksum {
            net: Nets::A,
            vl: VL17,
            nth: 20,
        },
        VL17,
        20,
    );
    assert_eq!(diff(&b.bytes, &g.bytes), [25]);
    assert!(!ip_valid(&g));
}

#[test]
fn a_broken_checksum_stays_broken_after_later_edits() {
    // a frame whose valid checksum is odd: the flipped bit 0 takes it one down, so a later
    // change worth +1 to the header sum would otherwise make it valid again
    let base = base4();
    let nth = (21..64)
        .find(|&n| get(&base, Net::A, VL17, n).bytes[ETH_HDR + 11] & 1 == 1)
        .unwrap();
    let broken = Fault::IpChecksum {
        net: Nets::A,
        vl: VL17,
        nth,
    };
    let extra = Fault::Extra {
        net: Nets::A,
        vl: VL17,
        after_nth: 20,
        ns: 500_000,
    };
    let ip_len = Fault::IpLen {
        net: Nets::A,
        vl: VL17,
        nth,
        delta: 1,
    };
    for later in [extra, ip_len] {
        let got = run(vec![broken.clone(), later.clone()]);
        assert!(!ip_valid(get(&got.planned, Net::A, VL17, nth)), "{later:?}");
        // the same edit alone keeps the header valid
        let alone = run(vec![later.clone()]);
        assert!(
            ip_valid(get(&alone.planned, Net::A, VL17, nth)),
            "{later:?}"
        );
    }
}

#[test]
fn ip_len_keeps_the_checksum_valid() {
    let (b, g) = edited_a(
        Fault::IpLen {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            delta: 4,
        },
        VL17,
        20,
    );
    let d = diff(&b.bytes, &g.bytes);
    assert!(d.iter().all(|i| [16, 17, 24, 25].contains(i)), "{d:?}");
    assert_eq!(
        u16::from_be_bytes([g.bytes[16], g.bytes[17]]),
        u16::from_be_bytes([b.bytes[16], b.bytes[17]]) + 4
    );
    assert!(ip_valid(&g));
}

#[test]
fn ip_dst_and_ip_proto_keep_the_checksum_valid() {
    let (b, g) = edited_a(
        Fault::IpDst {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            value: [224, 224, 0, 99],
        },
        VL17,
        20,
    );
    assert!(
        diff(&b.bytes, &g.bytes)
            .iter()
            .all(|i| [24, 25, 32, 33].contains(i))
    );
    assert_eq!(g.bytes[30..34], [224, 224, 0, 99]);
    assert!(ip_valid(&g));

    let (b, g) = edited_a(
        Fault::IpProto {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            value: 6,
        },
        VL17,
        20,
    );
    assert!(
        diff(&b.bytes, &g.bytes)
            .iter()
            .all(|i| [23, 24, 25].contains(i))
    );
    assert_eq!(g.bytes[23], 6);
    assert!(ip_valid(&g));
}

#[test]
fn udp_dst_sets_the_port() {
    let (b, g) = edited_a(
        Fault::UdpDst {
            net: Nets::A,
            vl: VL17,
            nth: 20,
            value: 2999,
        },
        VL17,
        20,
    );
    assert!(
        diff(&b.bytes, &g.bytes)
            .iter()
            .all(|i| [36, 37].contains(i))
    );
    assert_eq!(u16::from_be_bytes([g.bytes[36], g.bytes[37]]), 2999);
    assert!(ip_valid(&g));
}

#[test]
fn fcs_bad_marks_the_frame_and_keeps_its_bytes() {
    let fault = Fault::FcsBad {
        net: Nets::A,
        vl: VL17,
        nth: 20,
    };
    let (b, g) = edited_a(fault.clone(), VL17, 20);
    assert!(g.bad_fcs && !b.bad_fcs);
    assert_eq!(g.bytes, b.bytes);
    let t = run(vec![fault]).touched;
    assert_eq!((t[0].sn, t[0].ip_id), (20, 20));
}

#[test]
fn vl_networks_and_wrong_net() {
    let s = scenario(
        4,
        vec![
            Fault::VlNetworks {
                vl: VL17,
                networks: NETWORK_A,
            },
            Fault::WrongNet {
                vl: VL17,
                nth: 20,
                to: Net::B,
            },
        ],
    );
    let t = table::parse(&s.edited_table().unwrap()).unwrap();
    assert_eq!(t.vl_by_id(VL17).unwrap().networks, NETWORK_A);
    assert!(t.vl_by_id(VL18).unwrap().on_both());
    let got = s.frames().unwrap();
    assert_eq!(count(&got.planned, Net::A, VL17), 64);
    let on_b: Vec<&Planned> = got
        .planned
        .iter()
        .filter(|p| p.net == Net::B && p.vl == VL17)
        .collect();
    assert_eq!(on_b.len(), 1);
    let a = get(&got.planned, Net::A, VL17, 20);
    assert_eq!((on_b[0].t_ns, on_b[0].nth), (a.t_ns, None));
    assert_eq!(diff(&a.bytes, &on_b[0].bytes), [SRC_NET_AT]);
    assert_eq!(on_b[0].bytes[SRC_NET_AT], SRC_NET_B);
    assert_eq!(got.touched[0].change, Change::Added);
    assert_eq!(count(&got.planned, Net::B, VL18), 32);
}

#[test]
fn wrong_net_to_a_copies_b_s_frame() {
    let got = scenario(
        4,
        vec![
            Fault::VlNetworks {
                vl: VL17,
                networks: NETWORK_B,
            },
            Fault::WrongNet {
                vl: VL17,
                nth: 20,
                to: Net::A,
            },
        ],
    )
    .frames()
    .unwrap();
    let on_a: Vec<&Planned> = got
        .planned
        .iter()
        .filter(|p| p.net == Net::A && p.vl == VL17)
        .collect();
    assert_eq!(on_a.len(), 1);
    let b = get(&got.planned, Net::B, VL17, 20);
    assert_eq!((on_a[0].t_ns, on_a[0].nth), (b.t_ns, None));
    assert_eq!(diff(&b.bytes, &on_a[0].bytes), [SRC_NET_AT]);
    assert_eq!(on_a[0].bytes[SRC_NET_AT], SRC_NET_A);
}

#[test]
fn wrong_net_onto_a_vl_already_there_overlaps() {
    // VL 17 is on both networks: the copy meets B's own frame 20 at the same time
    let e = scenario(
        4,
        vec![Fault::WrongNet {
            vl: VL17,
            nth: 20,
            to: Net::B,
        }],
    )
    .frames()
    .unwrap_err();
    assert!(
        matches!(
            e,
            ScenarioError::Overlap {
                net: Net::B,
                first: Named { vl: VL17, .. },
                next: Named { vl: VL17, .. }
            }
        ),
        "{e:?}"
    );
}

#[test]
fn a_moved_frame_stays_due_when_the_base_schedule_sends_it() {
    let base = base4();
    assert!(base.iter().all(|p| p.due_ns == Some(p.t_ns) && p.run == 0));
    let (net, vl) = (Nets::A, VL17);
    let one = Fault::Shift {
        net,
        vl,
        nth: 20,
        ns: 2_200_000,
    };
    let rest = Fault::ShiftFrom {
        net,
        vl,
        nth: 30,
        ns: 600_000,
    };
    let got = run(vec![one, rest]).planned;
    for p in &base {
        let nth = p.nth.unwrap();
        let moved = match (p.net, p.vl, nth) {
            (Net::A, VL17, 20) => 2_200_000,
            (Net::A, VL17, 30..) => 600_000,
            _ => 0,
        };
        let q = get(&got, p.net, p.vl, nth);
        assert_eq!((q.due_ns, q.t_ns), (p.due_ns, p.t_ns + moved), "nth {nth}");
    }
}

#[test]
fn an_added_frame_is_never_due() {
    let (net, vl, after_nth) = (Nets::A, VL17, 20);
    let extra = Fault::Extra {
        net,
        vl,
        after_nth,
        ns: 500_000,
    };
    let burst = Fault::Burst {
        net,
        vl,
        after_nth,
        count: 3,
    };
    for (fault, n) in [(extra, 1), (burst, 3)] {
        let got = run(vec![fault.clone()]).planned;
        let (added, own): (Vec<_>, Vec<_>) = got.iter().partition(|p| p.nth.is_none());
        assert_eq!(added.len(), n);
        assert!(added.iter().all(|p| p.due_ns.is_none()), "{fault:?}");
        // the frames renumbered after it keep their times
        assert!(own.iter().all(|p| p.due_ns == Some(p.t_ns)), "{fault:?}");
    }
    let other_net = [
        Fault::VlNetworks {
            vl,
            networks: NETWORK_A,
        },
        Fault::WrongNet {
            vl,
            nth: 20,
            to: Net::B,
        },
    ];
    let got = run(other_net.into()).planned;
    let copy = got.iter().find(|p| p.nth.is_none()).unwrap();
    assert_eq!(copy.due_ns, None);
}

#[test]
fn a_frame_is_due_in_the_run_of_the_end_system_it_belongs_to() {
    let late = Fault::Shift {
        net: Nets::Both,
        vl: VL17,
        nth: 5,
        ns: 700_000,
    };
    let second = Fault::Restart {
        at_ns: AT + GAP + 100_000_000,
        gap_ns: 50_000_000,
        lost_net: None,
        lost: None,
    };
    let got = run(vec![late, RESTART, second]).planned;
    let starts = [0, AT + GAP, AT + GAP + 150_000_000];
    let base = base4();
    for (run, start) in (0u32..).zip(starts) {
        let frames: Vec<_> = got.iter().filter(|p| p.run == run).collect();
        assert_ne!(frames.len(), 0, "run {run}");
        for p in frames {
            let due = p.due_ns.unwrap();
            let held_up = (p.vl, p.nth) == (VL17, Some(5));
            assert_eq!(p.t_ns - due, if held_up { 700_000 } else { 0 });
            let mut sent = base.iter();
            assert!(
                sent.any(|q| (q.net, q.vl, q.sn(), q.t_ns) == (p.net, p.vl, p.sn(), due - start))
            );
        }
    }
    assert!(got.iter().all(|p| p.run < 3));
}
