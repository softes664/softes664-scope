// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The matcher on the hand-built run of `two_nets`.

use super::*;

#[test]
fn an_empty_query_matches_every_frame_in_time_order() {
    let r = two_nets();
    let all = matches(&r, "");
    assert_eq!(
        all,
        vec![
            fr(&r, 0, 0),
            fr(&r, 1, 0),
            fr(&r, 0, 1),
            fr(&r, 0, 2),
            fr(&r, 1, 1),
            fr(&r, 1, 2),
            fr(&r, 1, 3),
            fr(&r, 1, 4),
            fr(&r, 0, 3),
            fr(&r, 0, 4),
            fr(&r, 0, 5),
        ]
    );
}

#[test]
fn target_gives_its_time_and_channel() {
    let r = two_nets();
    assert_eq!(fr(&r, 1, 2).t_ns(), 2500);
    assert_eq!(fr(&r, 1, 2).channel(), 1);
    let entry = Target::Slot {
        channel: 1,
        vl_row: 1,
        slot: 0,
        t_ns: 4000,
    };
    assert_eq!((entry.t_ns(), entry.channel()), (4000, 1));
}

#[test]
fn vl_keeps_the_vl_frames_of_those_vls() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "vl 17"),
        vec![fr(&r, 0, 0), fr(&r, 1, 0), fr(&r, 1, 1), fr(&r, 0, 3)]
    );
    assert_eq!(
        matches(&r, "vl 17,18"),
        vec![
            fr(&r, 0, 0),
            fr(&r, 1, 0),
            fr(&r, 0, 2),
            fr(&r, 1, 1),
            fr(&r, 0, 3)
        ]
    );
    assert_eq!(matches(&r, "vl 19"), vec![], "a row without frames");
}

#[test]
fn net_keeps_the_channels_of_that_network() {
    let r = two_nets();
    let b: Vec<Target> = (0..5).map(|i| fr(&r, 1, i)).collect();
    assert_eq!(matches(&r, "net B"), b);
    assert_eq!(matches(&r, "net a").len(), 6);
}

#[test]
fn sn_keeps_vl_frames_with_that_sn() {
    let r = two_nets();
    assert_eq!(matches(&r, "sn 2"), vec![fr(&r, 0, 2), fr(&r, 1, 1)]);
    assert_eq!(
        matches(&r, "sn 1..2"),
        vec![fr(&r, 0, 0), fr(&r, 1, 0), fr(&r, 0, 2), fr(&r, 1, 1)]
    );
    assert_eq!(matches(&r, "sn 0"), vec![], "other traffic has no SN");
}

#[test]
fn t_at_a_time_gives_the_frames_containing_it() {
    let r = two_nets();
    // A 3 has no wire time: it contains only its start; B 2 ends at 3000, which it does not
    // contain
    assert_eq!(
        matches(&r, "t 3000ns"),
        vec![fr(&r, 1, 3), fr(&r, 1, 4), fr(&r, 0, 3)]
    );
    assert_eq!(matches(&r, "t 3050ns"), vec![fr(&r, 1, 3), fr(&r, 1, 4)]);
    assert_eq!(matches(&r, "t 2000ns"), vec![fr(&r, 0, 2), fr(&r, 1, 1)]);
    assert_eq!(matches(&r, "t -1ns"), vec![]);
}

#[test]
fn t_over_a_range_gives_the_frames_starting_in_it() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "t 2000..2600ns"),
        vec![fr(&r, 0, 2), fr(&r, 1, 1), fr(&r, 1, 2), fr(&r, 1, 3)]
    );
    assert_eq!(
        matches(&r, "t 0.002..0.0026"),
        matches(&r, "t 2..2.6us"),
        "the same range in ms and us"
    );
}

#[test]
fn len_compares_the_captured_bytes() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "len 100"),
        vec![fr(&r, 0, 0), fr(&r, 1, 0), fr(&r, 1, 1)]
    );
    assert_eq!(matches(&r, "len >100"), vec![fr(&r, 0, 2), fr(&r, 0, 3)]);
    assert_eq!(matches(&r, "len >=300"), vec![fr(&r, 0, 3)]);
    assert_eq!(
        matches(&r, "len <=66"),
        vec![fr(&r, 0, 1), fr(&r, 1, 3), fr(&r, 0, 4)]
    );
    assert_eq!(matches(&r, "len <60"), vec![fr(&r, 0, 4)]);
    assert_eq!(
        matches(&r, "len 60..80"),
        vec![fr(&r, 0, 1), fr(&r, 1, 2), fr(&r, 1, 3), fr(&r, 0, 5)]
    );
}

#[test]
fn each_traffic_word_keeps_its_frames() {
    let r = two_nets();
    assert_eq!(matches(&r, "arp"), vec![fr(&r, 0, 1)]);
    assert_eq!(matches(&r, "icmp"), vec![fr(&r, 1, 2)]);
    assert_eq!(matches(&r, "tcp"), vec![fr(&r, 1, 3)]);
    assert_eq!(matches(&r, "udp"), vec![fr(&r, 1, 4)]);
    assert_eq!(matches(&r, "tftp"), vec![fr(&r, 0, 5)]);
    assert_eq!(
        matches(&r, "other"),
        vec![
            fr(&r, 0, 1),
            fr(&r, 1, 2),
            fr(&r, 1, 3),
            fr(&r, 1, 4),
            fr(&r, 0, 5)
        ]
    );
    assert_eq!(matches(&r, "unparsed"), vec![fr(&r, 0, 4)]);
    assert_eq!(matches(&r, "vlframes"), matches(&r, "vl 17,18"));
    assert_eq!(
        matches(&r, "host"),
        vec![fr(&r, 0, 1), fr(&r, 1, 2), fr(&r, 0, 5)]
    );
}

#[test]
fn traffic_words_together_are_an_or_group() {
    let r = two_nets();
    assert_eq!(matches(&r, "arp tftp"), vec![fr(&r, 0, 1), fr(&r, 0, 5)]);
    assert_eq!(
        matches(&r, "vlframes arp"),
        vec![
            fr(&r, 0, 0),
            fr(&r, 1, 0),
            fr(&r, 0, 1),
            fr(&r, 0, 2),
            fr(&r, 1, 1),
            fr(&r, 0, 3)
        ]
    );
    assert_eq!(matches(&r, "unparsed host").len(), 4);
}

#[test]
fn terms_are_anded() {
    let r = two_nets();
    assert_eq!(matches(&r, "vl 17 net B sn 2"), vec![fr(&r, 1, 1)]);
    assert_eq!(
        matches(&r, "net A len >100 t 2..3.5us"),
        vec![fr(&r, 0, 2), fr(&r, 0, 3)]
    );
    assert_eq!(matches(&r, "host net B"), vec![fr(&r, 1, 2)]);
    assert_eq!(matches(&r, "vl 17 arp"), vec![]);
}

#[test]
fn an_unknown_vl_lists_the_vls_present() {
    let r = two_nets();
    let e = find(&r, &parse("vl 17,20").unwrap()).unwrap_err();
    assert_eq!(
        e,
        FindError::UnknownVl {
            vl: 20,
            present: vec![17, 18, 19]
        }
    );
    assert_eq!(
        e.to_string(),
        "VL 20 is not in the run; present: VL 17, VL 18, VL 19"
    );
}

#[test]
fn an_unknown_network_lists_the_networks_present() {
    let mut r = two_nets();
    r.channels.truncate(1);
    let e = find(&r, &parse("vl 20 net B").unwrap()).unwrap_err();
    assert_eq!(
        e,
        FindError::UnknownNet {
            net: Net::B,
            present: vec![Net::A]
        }
    );
    assert_eq!(e.to_string(), "network B has no channel; present: A");
}

#[test]
fn first_from_is_the_first_target_at_or_after_a_time() {
    let r = two_nets();
    let all = matches(&r, "");
    assert_eq!(first_from(&all, i64::MIN), Some(0));
    assert_eq!(first_from(&all, 2000), Some(3));
    assert_eq!(first_from(&all, 2001), Some(5));
    assert_eq!(first_from(&all, 5000), Some(10));
    assert_eq!(first_from(&all, 5001), None);
    assert_eq!(first_from(&[], 0), None);
}

#[test]
fn next_wraps_both_ways() {
    assert_eq!(next(0, None, false), None);
    assert_eq!(next(0, Some(0), true), None);
    assert_eq!(next(3, None, false), Some(0));
    assert_eq!(next(3, None, true), Some(2));
    assert_eq!(next(3, Some(1), false), Some(2));
    assert_eq!(next(3, Some(2), false), Some(0));
    assert_eq!(next(3, Some(1), true), Some(0));
    assert_eq!(next(3, Some(0), true), Some(2));
    assert_eq!(next(1, Some(0), false), Some(0));
}
