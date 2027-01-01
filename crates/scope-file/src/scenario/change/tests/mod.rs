// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The scenario file of the traffic generator, most of it on the synth table over 4 periods of
//! 128 ms. There every VL is sent on both networks: VL 17 every 8 ms from 2 ms on, 107 bytes; VL 18
//! every 16 ms from 3 ms on; VL 19 every 4 ms from 0 on, messages of two frames.

use scope_core::table;

use super::*;
use crate::scenario::{Bytes, Fault, Scenario};
use crate::synth;
use crate::test_table::{mixed, row};

mod pairs;
mod refused;

/// End of the last period, ns.
const END_NS: i64 = 512_000_000;

/// The changes of a file with `changes` behind its `format`.
fn read(changes: &str) -> Result<Changes, ChangeError> {
    Changes::read(format!("format = 1\n{changes}").as_bytes())
}

/// The traffic of 4 periods of `table` with `changes`.
fn made_of(table: &[u8], changes: &str) -> Result<Generated, ChangeError> {
    let table = table::parse(table).unwrap();
    generate(&table, 4, Some(&read(changes)?))
}

/// The same of the synth table.
fn made(changes: &str) -> Result<Generated, ChangeError> {
    made_of(&synth::table_bytes(), changes)
}

/// The traffic of `changes`, which are taken.
fn taken(changes: &str) -> Generated {
    made(changes).unwrap_or_else(|e| panic!("{e}\n{changes}"))
}

/// Checks that `changes` are refused with `line`, also by the place it names.
fn refused(changes: &str, line: &str) {
    refused_of(&synth::table_bytes(), changes, line);
}

fn refused_of(table: &[u8], changes: &str, line: &str) {
    let e = made_of(table, changes).expect_err(changes);
    assert_eq!(e.to_string(), line, "{changes}");
    let place = line.strip_prefix("change ").and_then(|l| l.split_once(':'));
    assert_eq!(e.change, place.map(|(n, _)| n.parse().unwrap()));
}

/// A change of `kind` with `fields`, parted by `;`.
fn change(kind: &str, fields: &str) -> String {
    let fields = fields.replace(';', "\n");
    format!("[[change]]\nkind = \"{kind}\"\n{fields}\n")
}

/// A change of `kind` of the frame `nth` of VL 17 on network A.
fn on_a(kind: &str, nth: u32, fields: &str) -> String {
    change(
        kind,
        &format!("net = \"A\"; vl = 17; nth = {nth}; {fields}"),
    )
}

/// The same of the message in that frame, on both networks as a `message` has to be.
fn message(nth: u32, len: u16) -> String {
    let fields = format!("net = \"both\"; vl = 17; nth = {nth}; len = {len}");
    change("message", &fields)
}

fn silent(net: &str, from_ns: i64, to_ns: i64) -> String {
    let fields = format!("net = \"{net}\"; from_ns = {from_ns}; to_ns = {to_ns}");
    change("silent", &fields)
}

fn restart(at_ns: i64, gap_ns: i64, lost: &str) -> String {
    change(
        "restart",
        &format!("at_ns = {at_ns}; gap_ns = {gap_ns}; {lost}"),
    )
}

/// The example of the scenario file in the document of the traffic generator.
const EXAMPLE: &str = r#"
format = 1                                      # version of this form; another one is refused
title = "Copy on B 3 ms late, two frames lost"  # one line, may be left out

[[change]]
kind = "shift"
net = "B"          # "A", "B" or "both"
vl = 17            # vl_id of the table, not the index of its record; 0x0011 is the same
nth = 20           # place among the frames of the VL on that network, from 0
ns = 3_000_000

[[change]]
kind = "drop"
net = "A"
vl = 17
nth = 40
count = 2          # the frames from nth on; 1 when left out; "rest": to the last frame of the VL
"#;

/// The frames of 4 periods of the synth table with `faults` of the catalogue.
fn by_faults(faults: Vec<Fault>) -> Vec<Planned> {
    let scenario = Scenario {
        table: synth::table_bytes(),
        periods: 4,
        data: Data::Numbered,
        faults,
    };
    scenario.frames().unwrap().planned
}

#[test]
fn without_changes_the_traffic_is_the_schedule_and_the_list_is_empty() {
    let table = table::parse(&synth::table_bytes()).unwrap();
    let got = generate(&table, 4, None).unwrap();
    assert_eq!(got.planned, by_faults(vec![]));
    assert_eq!(got.list, "");
}

/// 0.28 us are left between two frames of it at 100 Mb/s.
#[test]
fn a_row_of_the_shortest_frames_is_made_at_its_times() {
    let table = table::parse(&row(64, 7).table(100)).unwrap();
    let planned = generate(&table, 3, None).unwrap().planned;
    for net in [Net::A, Net::B] {
        let of_net = planned.iter().filter(|p| p.net == net);
        let frames: Vec<_> = of_net.map(|p| (p.t_ns, p.bytes.len())).collect();
        let due = (0..3 * 64).map(|n| (n / 64 * 128_000_000 + 100_000 + n % 64 * 7_000, 60));
        assert_eq!(frames, due.collect::<Vec<_>>());
    }
}

/// A file, the faults of the catalogue that do the same, and the list of the file.
type Case = (String, Vec<Fault>, &'static str);

/// Checks that each file has the frames of its faults, and its list.
fn has_frames_and_list(cases: impl IntoIterator<Item = Case>) {
    for (file, faults, list) in cases {
        let got = taken(&file);
        assert_eq!(got.list, list, "{file}");
        assert!(got.planned == by_faults(faults), "{file}");
    }
}

#[test]
fn a_change_that_leaves_out_moves_or_repeats_has_its_frames_and_lines() {
    let (net, vl) = (Nets::A, 17);
    has_frames_and_list([
        (
            change("drop", "net = \"B\"; vl = 17; nth = 62; count = \"rest\""),
            vec![Fault::Drop {
                net: Nets::B,
                vl,
                nth: 62,
                count: 2,
            }],
            "1 drop net=B vl=17 sn=62 t_ns=498000000\n\
             1 drop net=B vl=17 sn=63 t_ns=506000000\n",
        ),
        (
            change(
                "shift",
                "net = \"both\"; vl = 0x0011; nth = 20; ns = 3_000_000",
            ),
            vec![Fault::Shift {
                net: Nets::Both,
                vl,
                nth: 20,
                ns: 3_000_000,
            }],
            "1 shift net=A vl=17 sn=20 t_ns=165000000\n\
             1 shift net=B vl=17 sn=20 t_ns=165000000\n",
        ),
        (
            on_a("repeat", 20, "count = 2; ns = 500_000"),
            vec![Fault::Repeat {
                net,
                vl,
                nth: 20,
                count: 2,
                ns: 500_000,
            }],
            "1 repeat net=A vl=17 sn=20 t_ns=162500000\n\
             1 repeat net=A vl=17 sn=21 t_ns=170500000\n",
        ),
    ]);
}

#[test]
fn a_change_of_what_is_in_a_frame_has_its_frames_and_lines() {
    let (net, vl) = (Nets::A, 17);
    has_frames_and_list([
        (
            on_a("sn", 10, "count = 4; value = 254"),
            [(10, 254), (11, 255), (12, 1), (13, 2)]
                .map(|(nth, value)| Fault::Sn {
                    net,
                    vl,
                    nth,
                    value,
                })
                .into(),
            "1 sn net=A vl=17 sn=254 t_ns=82000000\n\
             1 sn net=A vl=17 sn=255 t_ns=90000000\n\
             1 sn net=A vl=17 sn=1 t_ns=98000000\n\
             1 sn net=A vl=17 sn=2 t_ns=106000000\n",
        ),
        (
            // the copies on both networks have the same numbers
            change(
                "sn",
                "net = \"both\"; vl = 17; nth = 10; count = 2; value = 255",
            ),
            [(10, 255), (11, 1)]
                .map(|(nth, value)| Fault::Sn {
                    net: Nets::Both,
                    vl,
                    nth,
                    value,
                })
                .into(),
            "1 sn net=A vl=17 sn=255 t_ns=82000000\n\
             1 sn net=A vl=17 sn=1 t_ns=90000000\n\
             1 sn net=B vl=17 sn=255 t_ns=82000000\n\
             1 sn net=B vl=17 sn=1 t_ns=90000000\n",
        ),
        (
            on_a("bytes", 5, "at = 26; hex = \"0a0B 0c\""),
            vec![Fault::Bytes(Bytes {
                net,
                vl,
                nth: 5,
                count: 1,
                at: 26,
                hex: vec![0x0A, 0x0B, 0x0C],
                keep_checksum: false,
            })],
            "1 bytes net=A vl=17 sn=5 t_ns=42000000\n",
        ),
        (
            on_a("bytes", 5, "at = 24; hex = \"00 63\"; keep_checksum = true"),
            vec![Fault::Bytes(Bytes {
                net,
                vl,
                nth: 5,
                count: 1,
                at: 24,
                hex: vec![0, 0x63],
                keep_checksum: true,
            })],
            "1 bytes net=A vl=17 sn=5 t_ns=42000000\n",
        ),
        (
            on_a("length", 5, "len_with_fcs = 64"),
            vec![Fault::Length {
                net,
                vl,
                nth: 5,
                len: 60,
            }],
            "1 length net=A vl=17 sn=5 t_ns=42000000\n",
        ),
        (
            on_a("fcs_bad", 5, ""),
            vec![Fault::FcsBad { net, vl, nth: 5 }],
            "1 fcs_bad net=A vl=17 sn=5 t_ns=42000000\n",
        ),
        (
            // the messages that begin at 40 and 42, frame 43 behind the range
            change(
                "message",
                "net = \"both\"; vl = 19; nth = 40; count = 3; len = 2400",
            ),
            vec![Fault::Message {
                net: Nets::Both,
                vl: 19,
                nth: 40,
                count: 3,
                len: 2400,
            }],
            "1 message net=A vl=19 sn=40 t_ns=160000000\n\
             1 message net=A vl=19 sn=41 t_ns=164000000\n\
             1 message net=A vl=19 sn=42 t_ns=168000000\n\
             1 message net=A vl=19 sn=43 t_ns=172000000\n\
             1 message net=B vl=19 sn=40 t_ns=160000000\n\
             1 message net=B vl=19 sn=41 t_ns=164000000\n\
             1 message net=B vl=19 sn=42 t_ns=168000000\n\
             1 message net=B vl=19 sn=43 t_ns=172000000\n",
        ),
    ]);
}

/// Frames of [`mixed`] with 8 bytes more, the messages of VL 34 having 10 bytes: VL, `nth`, the
/// length asked for, and the frame.
const LONGER: [(u16, u32, u16, &str); 3] = [
    // a message in one frame
    (
        33,
        1,
        75,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 38 00 01 00 00 03 11 c9 9c 0a 02 03 05 e0 e0 00 21
         0b b9 0f a1 00 24 00 00
         00 00 00 01 00 00 00 14 00 21 0f a1
         00 00 00 01 00 0c 00 14
         00 00 00 00 00 00 00 00
         01",
    ),
    // the last fragment of a message
    (
        33,
        4,
        79,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 3c 00 00 00 16 03 11 c9 83 0a 02 03 05 e0 e0 00 21
         00 00 00 01 00 a8 00 c8 00 21 0f a3
         00 00 00 01 00 b4 00 c8 00 21 0f a3
         00 00 00 01 00 c0 00 c8
         00 00 00 00 00 00 00 00
         04",
    ),
    // a frame with 7 bytes of padding
    (
        34,
        3,
        72,
        "03 00 00 00 00 22 02 00 00 02 03 20 08 00
         45 10 00 2e 00 03 00 00 03 11 c9 a2 0a 02 03 06 e0 e0 00 22
         0b bd 0f a5 00 1a 00 00
         00 00 00 04 00 00 00 0a 00 22
         00 00 00 00 00 00 00
         00 00 00 00 00 00 00 00
         03",
    ),
];

#[test]
fn a_longer_frame_has_zero_bytes_before_its_sn() {
    let mut records = mixed();
    records.ports[4].max_msg = 10;
    let table = records.table(100);
    for (vl, nth, len, frame) in LONGER {
        let fields = format!("net = \"A\"; vl = {vl}; nth = {nth}; len_with_fcs = {len}");
        let got = made_of(&table, &change("length", &fields)).unwrap();
        let of_vl = |p: &&Planned| (p.net, p.vl, p.nth) == (Net::A, vl, Some(nth));
        let bytes = frame.split_whitespace();
        let bytes: Vec<u8> = bytes.map(|b| u8::from_str_radix(b, 16).unwrap()).collect();
        assert_eq!(
            got.planned.iter().find(of_vl).unwrap().bytes,
            bytes,
            "VL {vl}"
        );
    }
}

#[test]
fn a_silent_and_a_restart_have_their_frames_and_lines() {
    let of_silent = |net| Fault::Silent {
        net,
        from_ns: 160_000_000,
        to_ns: 164_000_000,
    };
    has_frames_and_list([
        (
            silent("A", 160_000_000, 164_000_000),
            vec![of_silent(Nets::A)],
            "1 silent net=A vl=19 sn=40 t_ns=160000000\n\
             1 silent net=A vl=17 sn=20 t_ns=162000000\n\
             1 silent net=A vl=18 sn=10 t_ns=163000000\n",
        ),
        (
            silent("both", 160_000_000, 164_000_000),
            vec![of_silent(Nets::Both)],
            "1 silent net=A vl=19 sn=40 t_ns=160000000\n\
             1 silent net=A vl=17 sn=20 t_ns=162000000\n\
             1 silent net=A vl=18 sn=10 t_ns=163000000\n\
             1 silent net=B vl=19 sn=40 t_ns=160000000\n\
             1 silent net=B vl=17 sn=20 t_ns=162000000\n\
             1 silent net=B vl=18 sn=10 t_ns=163000000\n",
        ),
    ]);

    // it begins anew at 501.5 ms, and the lost frames are among those left out before
    let of_restart = |lost_net| Fault::Restart {
        at_ns: 500_000_000,
        gap_ns: 1_500_000,
        lost_net: Some(lost_net),
        lost: Some(1),
    };
    has_frames_and_list([
        (
            restart(500_000_000, 1_500_000, "lost_net = \"A\"; lost = 1"),
            vec![of_restart(Net::A)],
            "1 restart net=A vl=19 sn=125 t_ns=500000000\n\
             1 restart net=A vl=19 sn=0 t_ns=501500000\n\
             1 restart net=A vl=17 sn=0 t_ns=503500000\n\
             1 restart net=A vl=19 sn=126 t_ns=504000000\n\
             1 restart net=A vl=18 sn=0 t_ns=504500000\n\
             1 restart net=A vl=17 sn=63 t_ns=506000000\n\
             1 restart net=A vl=19 sn=127 t_ns=508000000\n\
             1 restart net=B vl=19 sn=125 t_ns=500000000\n\
             1 restart net=B vl=19 sn=126 t_ns=504000000\n\
             1 restart net=B vl=17 sn=63 t_ns=506000000\n\
             1 restart net=B vl=19 sn=127 t_ns=508000000\n",
        ),
        (
            restart(500_000_000, 1_500_000, "lost_net = \"B\"; lost = 1"),
            vec![of_restart(Net::B)],
            "1 restart net=A vl=19 sn=125 t_ns=500000000\n\
             1 restart net=A vl=19 sn=126 t_ns=504000000\n\
             1 restart net=A vl=17 sn=63 t_ns=506000000\n\
             1 restart net=A vl=19 sn=127 t_ns=508000000\n\
             1 restart net=B vl=19 sn=125 t_ns=500000000\n\
             1 restart net=B vl=19 sn=0 t_ns=501500000\n\
             1 restart net=B vl=17 sn=0 t_ns=503500000\n\
             1 restart net=B vl=19 sn=126 t_ns=504000000\n\
             1 restart net=B vl=18 sn=0 t_ns=504500000\n\
             1 restart net=B vl=17 sn=63 t_ns=506000000\n\
             1 restart net=B vl=19 sn=127 t_ns=508000000\n",
        ),
    ]);
    // without a frame left out the list is empty, and the periods follow all the same
    let got = taken(&restart(END_NS - 1, 1, ""));
    assert_eq!((got.list.as_str(), got.planned.len()), ("", 2 * 448));
}

#[test]
fn rest_goes_to_the_last_frame_of_the_vl_for_every_kind_with_a_count() {
    for (kind, fields) in [
        ("drop", ""),
        ("shift", "ns = 1"),
        ("repeat", "ns = 500_000"),
        ("sn", "value = 0"),
        ("bytes", "at = 50; hex = \"00\""),
        ("length", "len_with_fcs = 64"),
        ("fcs_bad", ""),
    ] {
        let list = |count| taken(&on_a(kind, 60, &format!("count = {count}; {fields}"))).list;
        assert_eq!(list("\"rest\"").lines().count(), 4, "{kind}");
        assert_eq!(list("\"rest\""), list("4"), "{kind}");
        assert_eq!(list("1"), taken(&on_a(kind, 60, fields)).list, "{kind}");
    }
    let rest = message(60, 10) + "count = \"rest\"\n";
    assert_eq!(taken(&rest).list.lines().count(), 8);
    let past = on_a("drop", 64, "count = \"rest\"");
    refused(&past, "change 1: network A has no frame 64 of VL 17");
}

#[test]
fn a_vl_in_hexadecimal_is_the_same() {
    let hex = on_a("drop", 20, "").replace("17", "0x0011");
    assert_ne!(hex, on_a("drop", 20, ""));
    assert_eq!(read(&hex), read(&on_a("drop", 20, "")));
}

#[test]
fn a_message_between_the_frames_of_another_sub_vl_has_its_own_lines() {
    // VL 33 sends the message of 200 bytes in frames 0, 2 and 4
    let message = change("message", "net = \"both\"; vl = 33; nth = 0; len = 180");
    let got = made_of(&mixed().table(100), &message).unwrap();
    assert_eq!(
        got.list,
        "1 message net=A vl=33 sn=0 t_ns=0\n\
         1 message net=A vl=33 sn=2 t_ns=16000000\n\
         1 message net=A vl=33 sn=4 t_ns=32000000\n\
         1 message net=B vl=33 sn=0 t_ns=0\n\
         1 message net=B vl=33 sn=2 t_ns=16000000\n\
         1 message net=B vl=33 sn=4 t_ns=32000000\n"
    );
}

/// Numbers that look random, the same in every run (xorshift64).
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn a_damaged_file_gives_traffic_or_one_line() {
    let table = table::parse(&synth::table_bytes()).unwrap();
    let several = [
        EXAMPLE.to_owned(),
        on_a("sn", 3, "value = 254; count = 5").replace("17", "18"),
        on_a("bytes", 5, "at = 24; hex = \"00 63\"; keep_checksum = true"),
        on_a("length", 6, "len_with_fcs = 1518") + &on_a("fcs_bad", 7, ""),
        on_a("repeat", 8, "ns = 500000") + &message(12, 30),
        silent("A", 384_000_000, 390_000_000),
    ]
    .concat();
    let restart = format!(
        "format = 1\n{}",
        restart(9_000_000, 7, "lost_net = \"A\"; lost = 2")
    );
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (mut taken, mut refused) = (0, 0);
    for right in [&several, &restart] {
        generate(&table, 4, Some(&Changes::read(right.as_bytes()).unwrap())).unwrap();
        for _ in 0..1500 {
            let mut lines: Vec<Vec<u8>> = right.lines().map(|l| l.as_bytes().to_vec()).collect();
            let at = random.below(lines.len());
            match random.below(4) {
                0 => {
                    lines.remove(at);
                }
                1 => lines.insert(random.below(lines.len()), lines[at].clone()),
                2 => {
                    let end = random.below(lines[at].len() + 1);
                    lines[at].truncate(end);
                }
                _ => {
                    let byte = random.below(lines[at].len().max(1));
                    // most of them of the characters a value has
                    let new = match random.below(4) {
                        0 => random.below(256) as u8,
                        _ => b"0123456789-_\"= "[random.below(15)],
                    };
                    if let Some(b) = lines[at].get_mut(byte) {
                        *b = new;
                    }
                }
            }
            let made =
                Changes::read(&lines.join(&b'\n')).and_then(|c| generate(&table, 4, Some(&c)));
            match made {
                Ok(_) => taken += 1,
                Err(e) => {
                    refused += 1;
                    assert!(!e.to_string().contains(char::is_control), "{e:?}");
                }
            }
        }
    }
    assert!(
        taken > 300 && refused > 300,
        "{taken} taken, {refused} refused"
    );
}
