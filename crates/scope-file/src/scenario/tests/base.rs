// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn base_schedule_of_the_synth_table() {
    let f = run(vec![]);
    assert_eq!(f.touched, vec![]);
    for net in [Net::A, Net::B] {
        assert_eq!(count(&f.planned, net, VL17), 64);
        assert_eq!(count(&f.planned, net, VL18), 32);
        assert_eq!(count(&f.planned, net, VL19), 128);
    }
    // A's frames first, each network in planned order
    let (a, b) = f.planned.split_at(224);
    assert!(a.iter().all(|p| p.net == Net::A) && b.iter().all(|p| p.net == Net::B));
    assert!(a.windows(2).all(|w| w[0].t_ns < w[1].t_ns));
    // tx_100's entries: VL 19 at 0, VL 17 at 2 ms, VL 18 at 3 ms; VL 17 every 8 ms
    assert_eq!(get(a, Net::A, VL19, 0).t_ns, 0);
    assert_eq!(get(a, Net::A, VL17, 0).t_ns, 2_000_000);
    assert_eq!(get(a, Net::A, VL18, 0).t_ns, 3_000_000);
    assert_eq!(
        get(a, Net::A, VL17, 20).t_ns,
        128_000_000 + 2_000_000 + 4 * 8_000_000
    );
    // the copies differ only in the byte naming the network
    for p in a {
        let q = get(b, Net::B, p.vl, p.nth.unwrap());
        assert_eq!(q.t_ns, p.t_ns);
        assert_eq!(diff(&p.bytes, &q.bytes), [SRC_NET_AT]);
        assert_eq!(
            (p.bytes[SRC_NET_AT], q.bytes[SRC_NET_AT]),
            (SRC_NET_A, SRC_NET_B)
        );
        assert!(ip_valid(p));
        assert!(!p.bad_fcs);
    }
    // VL 19's message k is frames 2k and 2k + 1
    let (m0, m1) = (get(a, Net::A, VL19, 2), get(a, Net::A, VL19, 3));
    assert_eq!((m0.ip_id(), m1.ip_id()), (1, 1));
    assert_eq!((m0.bytes.len(), m1.bytes.len()), (1507, 571));
}

#[test]
fn sn_counts_from_0_and_wraps_from_255_to_1() {
    let f = scenario(17, vec![]).frames().unwrap();
    assert_eq!(count(&f.planned, Net::A, VL17), 272);
    for net in [Net::A, Net::B] {
        for nth in 0..272u32 {
            let want = if nth == 0 {
                0
            } else {
                ((nth - 1) % 255 + 1) as u8
            };
            assert_eq!(get(&f.planned, net, VL17, nth).sn(), want, "nth {nth}");
        }
    }
    assert_eq!(get(&f.planned, Net::A, VL17, 255).sn(), 255);
    assert_eq!(get(&f.planned, Net::A, VL17, 256).sn(), 1);
    // per VL: every fragment takes the next SN
    assert_eq!(get(&f.planned, Net::A, VL19, 41).sn(), 41);
}

#[test]
fn touched_frames_carry_their_message() {
    let base = base4();
    let got = run(vec![Fault::Drop {
        net: Nets::A,
        vl: VL19,
        nth: 41,
        count: 1,
    }]);
    // the last fragment shares its IPv4 identification with the first, still sent
    let first = get(&base, Net::A, VL19, 40);
    assert_eq!(got.touched.len(), 1);
    assert_eq!(got.touched[0].ip_id, first.ip_id());
    assert_eq!(get(&base, Net::A, VL19, 41).ip_id(), first.ip_id());
}

#[test]
fn source_mac_and_ip_source_follow_the_table() {
    let mut b = synth::table_bytes();
    b[44..46].copy_from_slice(&0x1234u16.to_be_bytes());
    // partition of the port of VL index 0 (VL 17)
    let port_off = u32::from_be_bytes([b[60], b[61], b[62], b[63]]) as usize;
    b[port_off + 15] = 5;
    let t = table::parse(&b).unwrap();
    assert_eq!(
        (t.user_id, t.ports[0].vl, t.ports[0].partition),
        (0x1234, 0, 5)
    );
    let f = Scenario {
        table: b,
        periods: 1,
        data: Data::Offsets,
        faults: vec![],
    }
    .frames()
    .unwrap();
    let p17 = get(&f.planned, Net::B, VL17, 0);
    assert_eq!(p17.bytes[6..12], [0x02, 0x00, 0x00, 0x12, 0x34, SRC_NET_B]);
    assert_eq!(p17.bytes[26..30], [10, 0x12, 0x34, 5]);
    assert!(ip_valid(p17));
    let p18 = get(&f.planned, Net::A, VL18, 0);
    assert_eq!(p18.bytes[26..30], [10, 0x12, 0x34, 1]);
}
