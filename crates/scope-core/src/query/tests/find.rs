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
    assert_eq!(matches(&r, "net A t -1..10000ns").len(), 6, "no slot");
}

#[test]
fn target_gives_its_time_and_channel() {
    let r = two_nets();
    assert_eq!(fr(&r, 1, 2).t_ns(), 2500);
    assert_eq!(fr(&r, 1, 2).channel(), 1);
    assert_eq!(sl(&r, 1, 1, 0).t_ns(), 4000);
    assert_eq!(sl(&r, 1, 1, 0).channel(), 1);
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
fn bare_warn_gives_each_warned_frame_and_slot_once() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "warn"),
        vec![
            fr(&r, 1, 0),
            fr(&r, 0, 1),
            fr(&r, 0, 2),
            sl(&r, 0, 0, 1),
            fr(&r, 1, 1),
            fr(&r, 1, 2),
            fr(&r, 1, 3),
            fr(&r, 1, 4),
            fr(&r, 0, 3),
            sl(&r, 1, 0, 2),
            fr(&r, 0, 4),
            sl(&r, 1, 1, 0),
            fr(&r, 0, 5),
        ]
    );
}

#[test]
fn a_slot_sorts_after_a_frame_at_the_same_time() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "warn net A t 2000ns"),
        vec![fr(&r, 0, 2), sl(&r, 0, 0, 1)]
    );
}

#[test]
fn one_frame_with_two_warnings_is_one_target() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "warn late,unmatched"),
        vec![fr(&r, 0, 2), fr(&r, 0, 3)]
    );
    assert_eq!(matches(&r, "warn late"), vec![fr(&r, 0, 3)]);
}

#[test]
fn each_warning_key_finds_what_it_names() {
    let r = two_nets();
    assert_eq!(matches(&r, "warn unparsed"), vec![fr(&r, 0, 4)]);
    assert_eq!(matches(&r, "warn other"), matches(&r, "other"));
    assert_eq!(matches(&r, "warn incomplete_message"), vec![fr(&r, 1, 0)]);
    assert_eq!(matches(&r, "warn copy_skew"), vec![fr(&r, 1, 0)]);
    assert_eq!(
        matches(&r, "warn network_from_interface"),
        vec![fr(&r, 1, 1)]
    );
}

#[test]
fn a_warning_with_a_payload_is_found_by_its_key() {
    let mut r = two_nets();
    let ch = r.channels.clone();
    r.warnings.extend([
        on_frame(WarningKind::SnRejected { psn: 20 }, Net::A, 0, &ch, 2),
        on_frame(WarningKind::SnRestart, Net::B, 1, &ch, 1),
        on_frame(WarningKind::NetworksMixed { frames: 3 }, Net::B, 1, &ch, 3),
    ]);
    assert_eq!(matches(&r, "warn sn_rejected"), vec![fr(&r, 0, 2)]);
    assert_eq!(matches(&r, "warn sn_restart"), vec![fr(&r, 1, 1)]);
    assert_eq!(matches(&r, "warn networks_mixed"), vec![fr(&r, 1, 3)]);
}

#[test]
fn a_frame_check_warning_is_found_by_its_key() {
    let kinds = [
        (WarningKind::FrameShort, "frame_short"),
        (WarningKind::FrameLong { lmax: 128 }, "frame_long"),
        (WarningKind::SourceMac { mac: [2; 6] }, "source_mac"),
        (
            WarningKind::IpChecksum {
                found: 1,
                expected: 2,
            },
            "ip_checksum",
        ),
        (
            WarningKind::IpLength {
                total: 96,
                room: 92,
            },
            "ip_length",
        ),
        (
            WarningKind::IpDestination { addr: [10; 4] },
            "ip_destination",
        ),
        (WarningKind::UdpPorts, "udp_ports"),
    ];
    for (kind, key) in kinds {
        let mut r = two_nets();
        let ch = r.channels.clone();
        r.warnings.push(on_frame(kind, Net::B, 1, &ch, 1));
        assert_eq!(matches(&r, &format!("warn {key}")), vec![fr(&r, 1, 1)]);
    }
}

#[test]
fn copy_sn_differs_is_found_on_its_frame() {
    let mut r = two_nets();
    let ch = r.channels.clone();
    r.warnings.push(Warning {
        other: Some((0, 2)),
        ..on_frame(WarningKind::CopySnDiffers, Net::B, 1, &ch, 1)
    });
    assert_eq!(matches(&r, "warn copy_sn_differs"), vec![fr(&r, 1, 1)]);
}

#[test]
fn host_frame_is_one_per_channel_host_is_every_host_frame() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "warn host_frame"),
        vec![fr(&r, 0, 1), fr(&r, 1, 2)]
    );
    assert_eq!(matches(&r, "host").len(), 3);
}

#[test]
fn missing_and_copy_missing_give_slot_targets() {
    let r = two_nets();
    assert_eq!(
        matches(&r, "warn missing"),
        vec![sl(&r, 1, 0, 2), sl(&r, 1, 1, 0)]
    );
    assert_eq!(matches(&r, "warn copy_missing"), vec![sl(&r, 0, 0, 1)]);
    assert_eq!(
        matches(&r, "warn missing,copy_missing"),
        vec![sl(&r, 0, 0, 1), sl(&r, 1, 0, 2), sl(&r, 1, 1, 0)]
    );
}

#[test]
fn slot_targets_are_filtered_by_vl_net_and_t() {
    let r = two_nets();
    let q = "warn missing,copy_missing";
    assert_eq!(matches(&r, &format!("{q} vl 19")), vec![sl(&r, 1, 1, 0)]);
    assert_eq!(
        matches(&r, &format!("{q} vl 17")),
        vec![sl(&r, 0, 0, 1), sl(&r, 1, 0, 2)]
    );
    assert_eq!(matches(&r, &format!("{q} net A")), vec![sl(&r, 0, 0, 1)]);
    assert_eq!(
        matches(&r, &format!("{q} t 2500..3500ns")),
        vec![sl(&r, 1, 0, 2)]
    );
    assert_eq!(matches(&r, &format!("{q} t 4000ns")), vec![sl(&r, 1, 1, 0)]);
    assert_eq!(matches(&r, &format!("{q} t 4001ns")), vec![]);
}

#[test]
fn sn_len_and_traffic_words_exclude_slots() {
    let r = two_nets();
    assert_eq!(matches(&r, "warn missing sn 0..255"), vec![]);
    assert_eq!(matches(&r, "warn missing len >=0"), vec![]);
    assert_eq!(matches(&r, "warn missing vlframes"), vec![]);
    assert_eq!(
        matches(&r, "warn sn 1..3"),
        vec![fr(&r, 1, 0), fr(&r, 0, 2), fr(&r, 1, 1), fr(&r, 0, 3)]
    );
    assert_eq!(
        matches(&r, "warn vlframes"),
        vec![fr(&r, 1, 0), fr(&r, 0, 2), fr(&r, 1, 1), fr(&r, 0, 3)]
    );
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
    r.warnings.retain(|w| w.channel.is_none_or(|c| c == 0));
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
