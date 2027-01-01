// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The places, the forms of the values and the order of the reasons.

use super::*;
use crate::pcapng::Resolution;

/// The lines of `reasons`.
fn lines(mut reasons: Reasons) -> Vec<String> {
    let mut out = Vec::new();
    reasons.write(&mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    out.split_terminator('\n').map(str::to_owned).collect()
}

/// Every kind of place, in the order of the lines.
fn places() -> Vec<Place> {
    let (small, large) = (Place::Frame(1), Place::Frame((1 << RANK_NUMBER_BITS) - 1));
    vec![
        small,
        Place::Frame(2),
        Place::Frame(10),
        large,
        Place::Compared(Net::A, 1),
        Place::Compared(Net::A, 1 << 40),
        Place::Compared(Net::B, 1),
        Place::Entry {
            period: 0,
            entry: 0xffff,
        },
        Place::Entry {
            period: 1,
            entry: 0,
        },
        Place::Entry {
            period: (1 << 44) - 1,
            entry: 7,
        },
        // By their records, not by their identifiers.
        Place::Vl {
            index: 0,
            id: 0xffff,
        },
        Place::Vl { index: 1, id: 0 },
        Place::Vl {
            index: 0xfffe,
            id: 0x0102,
        },
        Place::Run,
        Place::File(Role::Table),
        Place::File(Role::Capture),
        Place::File(Role::CaptureA),
        Place::File(Role::CaptureB),
    ]
}

#[test]
fn tor_txcap_141_the_ranks_of_the_places_have_their_order_and_give_them_back() {
    let places = places();
    assert!(places.is_sorted_by(|a, b| a < b));
    assert!(places.is_sorted_by(|a, b| a.rank() < b.rank()));
    for place in places {
        assert_eq!(Place::of_rank(place.rank()), place);
    }
}

#[test]
fn tor_txcap_141_reasons_stand_by_place_then_by_code_whatever_order_they_came_in() {
    let entry = |period, entry| Place::Entry { period, entry };
    let given = [
        (Code::Time013, Place::Run),
        (Code::Udp007, Place::Run),
        (Code::Eth003, Place::Frame(10)),
        (Code::Eth001, Place::Frame(10)),
        (Code::Seq001, Place::Frame(9)),
        (Code::Time001, Place::Run),
        (Code::File001, Place::File(Role::Table)),
        (Code::Dual014, Place::Vl { index: 0, id: 17 }),
        (Code::Time016, entry(10, 0)),
        (Code::Time017, entry(9, 4)),
        (Code::Time016, entry(9, 4)),
        (Code::Time017, entry(9, 3)),
    ];
    let want = [
        "reason failure SEQ-001 TOR-TXCAP-040 frame 9",
        "reason failure ETH-001 TOR-TXCAP-030 frame 10",
        "reason failure ETH-003 TOR-TXCAP-031 frame 10",
        "reason failure TIME-017 TOR-TXCAP-149 entry 1 9 3",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 9 4",
        "reason failure TIME-017 TOR-TXCAP-149 entry 1 9 4",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 10 0",
        "reason not-judged DUAL-014 TOR-TXCAP-127 vl 0x0011",
        "reason failure TIME-001 TOR-TXCAP-050 run",
        "reason failure TIME-013 TOR-TXCAP-050 run",
        "reason not-judged UDP-007 TOR-TXCAP-035 run",
        "reason input-error FILE-001 TOR-TXCAP-011 file table",
    ];
    for turn in 0..given.len() {
        let mut order = given;
        order.rotate_left(turn);
        // In one list, and in two joined to one.
        for split in 0..=order.len() {
            let mut all = Reasons::new(true);
            let mut rest = Reasons::new(true);
            for (i, (code, place)) in order.into_iter().enumerate() {
                let list = if i < split { &mut all } else { &mut rest };
                list.add(code, place, &[]);
            }
            all.append(rest);
            assert_eq!(lines(all), want);
        }
    }
}

/// Each form at its ends, by a code whose dictionary line has it.
#[test]
fn tor_txcap_157_each_value_has_the_form_of_its_key() {
    use Resolution::{Micros, Nanos};
    let shown = |code: Code, values: &[Value]| {
        let mut reasons = Reasons::new(true);
        reasons.add(code, Place::Frame(1), values);
        let line = lines(reasons).remove(0);
        line.split_once("frame 1").unwrap().1.to_owned()
    };
    let text = |form: Form, value: Value| {
        let mut out = Vec::new();
        value.write(&mut out, form).unwrap();
        String::from_utf8(out).unwrap()
    };
    let at = |ns, resolution| Value::Time(Some(Stamp { ns, resolution }));
    for (form, value, want) in [
        (Form::Number, Value::from(0), "0"),
        (Form::Number, Value::from(-3), "-3"),
        (Form::Record, Value::from(u64::MAX), "18446744073709551615"),
        (Form::Ns, Value::from(i64::MIN), "-9223372036854775808"),
        (Form::Hex2, Value::from(0_u8), "0x00"),
        (Form::Hex2, Value::from(0xaf_u8), "0xaf"),
        (Form::Hex4, Value::from(0xa_u16), "0x000a"),
        (Form::Hex8, Value::from(0x0300_0001_u32), "0x03000001"),
        (
            Form::Mac,
            Value::Mac([2, 0, 0xab, 0, 0, 0x20]),
            "02:00:ab:00:00:20",
        ),
        (Form::Ip, Value::Ip([10, 0, 0, 255]), "10.0.0.255"),
        (Form::Vl, Value::from(17_u16), "0x0011"),
        (Form::Vl, Value::from(0xffff_u16), "0xffff"),
        (Form::Time, at(1_000_000_001, Nanos), "1.000000001"),
        (Form::Time, at(1_000_001_999, Micros), "1.000001"),
        (Form::Time, at(0, Nanos), "0.000000000"),
        (Form::Time, at(i64::MAX, Micros), "9223372036.854775"),
        (Form::Time, at(-1, Nanos), "none"),
        (Form::Time, at(-1, Micros), "none"),
        (Form::Time, Value::Time(None), "none"),
    ] {
        assert_eq!(text(form, value), want);
    }
    let macs = [Value::Mac([0; 6]), Value::Mac([0xff; 6])];
    assert_eq!(
        shown(Code::Eth001, &macs),
        " found=00:00:00:00:00:00 expected=ff:ff:ff:ff:ff:ff"
    );
    assert_eq!(
        shown(Code::Eth003, &[Value::from(1), Value::from(0x0300_0000)]),
        " found=0x00000001 expected=0x03000000"
    );
}

#[test]
fn reasons_nobody_wants_are_not_taken() {
    let mut reasons = Reasons::default();
    assert!(!reasons.wanted());
    reasons.add(Code::Time001, Place::Run, &[]);
    assert!(reasons.is_empty());
    assert_eq!(lines(reasons), Vec::<String>::new());
}

/// The codes of the program that need the word `when` of the dictionary and no other.
fn needing(when: When) -> Vec<Code> {
    let all = Code::ALL.iter().copied();
    all.filter(|code| code.facts().when == [when]).collect()
}

/// Each word about the placement by itself: the codes that need it are taken where it holds and
/// nowhere else, those that need none of them everywhere, and all where nothing is known.
#[test]
fn tor_txcap_161_a_code_is_taken_where_its_word_holds() {
    let words = [
        When::Placed,
        When::Fitting,
        When::Sure,
        When::Unplaced,
        When::Told,
        When::Untold,
    ];
    let taken = |mut reasons: Reasons, code: Code| {
        reasons.add(code, Place::Run, &[]);
        !reasons.is_empty()
    };
    for word in words {
        let codes = needing(word);
        assert!(!codes.is_empty(), "{word:?}");
        for code in codes {
            let others = words.into_iter().filter(|w| *w != word).collect();
            assert!(taken(Reasons::of_run(vec![word]), code), "{code:?}");
            assert!(!taken(Reasons::of_run(others), code), "{code:?}");
            assert!(taken(Reasons::new(true), code), "{code:?}");
        }
    }
    // The words about a frame, a datagram or the BAG are asked where the condition is judged.
    for code in [Code::Eth001, Code::Eth006, Code::Time007] {
        assert!(taken(Reasons::of_run(vec![]), code), "{code:?}");
    }
    assert!(!taken(Reasons::of_run(vec![When::Placed]), Code::Udp005));
    assert!(taken(Reasons::of_run(vec![When::Sure]), Code::Udp005));
    // What was taken before stays.
    let mut found = Reasons::of_run(vec![When::Placed]);
    found.add(Code::Time013, Place::Run, &[]);
    let mut all = Reasons::of_run(vec![]);
    all.append(found);
    assert_eq!(lines(all), ["reason failure TIME-013 TOR-TXCAP-050 run"]);
}

/// More text than a piece holds, before and after another list is joined to it.
#[test]
fn a_text_in_several_pieces_stays_whole() {
    let count = 3 * PIECE_BYTES / 60;
    let list = |from: usize| {
        let mut reasons = Reasons::new(true);
        for record in from..from + count {
            let value = Value::from(u64::MAX - record as u64);
            reasons.add(Code::Time020, Place::Frame(record as u64), &[value; 3]);
        }
        assert!(reasons.pieces.len() > 1);
        reasons
    };
    let mut all = list(count + 1);
    all.append(list(1));
    let lines = lines(all);
    assert_eq!(lines.len(), 2 * count);
    for (line, record) in lines.iter().zip(1_u64..) {
        let value = u64::MAX - record;
        let want = format!(
            "reason failure TIME-020 TOR-TXCAP-152 frame {record} other={value} \
             distance={value} least={value}"
        );
        assert_eq!(*line, want);
    }
}
