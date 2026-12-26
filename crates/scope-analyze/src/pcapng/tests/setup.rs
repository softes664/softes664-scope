// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The set-up line of a capture (TOR-TXCAP-105).

use super::*;

/// The fields of the value line of [`SETUP`], from the text after TOR-TXCAP-105.
const FIELDS: &str = "card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
                      evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=\
                      cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e";
const MARKER: &str = "softes664-capture/1";
/// Where the set-up line begins in the interface block, when it is its first option.
const LINE: usize = 20;

/// Puts the set-up line `line` first in the interface block.
fn put_line(c: &mut AgentCapture, line: &[u8]) {
    put(c, IDB, Opt::bytes(1, line));
}

/// The example with the value of field `key` replaced by `value`.
fn with(key: &str, value: &[u8]) -> Vec<u8> {
    let at = place(key) + key.len() + 1;
    let rest = &SETUP[at..];
    let end = rest.find(' ').unwrap_or(rest.len());
    [&SETUP.as_bytes()[..at], value, &rest.as_bytes()[end..]].concat()
}

/// Where field `key` begins in the example.
fn place(key: &str) -> usize {
    SETUP.find(&format!(" {key}=")).unwrap() + 1
}

/// Asserts that `line` is refused at its byte `at` for `kind`.
fn refuses_line(line: &[u8], at: usize, kind: PcapngErrorKind) {
    let what = String::from_utf8_lossy(line);
    refuses(&what, (IDB, LINE + at), kind, |c| put_line(c, line));
}

/// Asserts that the example with `value` in field `key` is refused at that field.
fn refuses_value(key: &'static str, value: &[u8]) {
    let kind = PcapngErrorKind::CommentField(key);
    refuses_line(&with(key, value), place(key), kind);
}

/// The set-up of a capture with `line`, as its fields, acc and t.
fn read(order: Order, line: &[u8], edit: impl Fn(&mut AgentCapture)) -> (String, u32, u32) {
    let mut c = sample(order);
    put_line(&mut c, line);
    edit(&mut c);
    let file = c.bytes();
    match decode(&file) {
        Ok(c) => {
            let s = c.setup;
            (s.fields.to_owned(), s.stamp_acc_ns, s.timebase_ppb)
        }
        Err(e) => panic!("{}: {e:?}", String::from_utf8_lossy(line)),
    }
}

#[test]
fn tor_txcap_105_the_example_line_is_read() {
    for order in Order::BOTH {
        let got = read(order, SETUP.as_bytes(), |_| ());
        assert_eq!(got, (FIELDS.to_owned(), 2000, 5000), "{order:?}");
    }
}

#[test]
fn tor_txcap_105_the_accuracies_are_taken_up_to_their_bounds() {
    for value in [0, 1, 9, 10, 999_999, 1_000_000] {
        let line = with("stamp_acc_ns", value.to_string().as_bytes());
        assert_eq!(read(Order::Little, &line, |_| ()).1, value);
    }
    for value in [0, 1, 9, 10, 99_999, 100_000] {
        let line = with("timebase_ppb", value.to_string().as_bytes());
        assert_eq!(read(Order::Little, &line, |_| ()).2, value);
    }
}

#[test]
fn tor_txcap_105_a_number_is_decimal_without_a_leading_zero_and_in_its_range() {
    let long = "9".repeat(1000);
    let long_zero = "0".repeat(1000);
    let wrong = [
        "",
        "00",
        "01",
        "02000",
        "-0",
        "-1",
        "+0",
        "+5",
        "2.5",
        "2.0",
        "1e3",
        "0x10",
        "ff",
        "1_000",
        "1,000",
        "2000ns",
        "2000\n",
        "\t2000",
        "2000\0",
        "\u{0663}",
        "\u{FF12}",
        // 2^32 and 2^64, and one more: what a sum that wraps would take for 0 and 1.
        "4294967296",
        "4294967297",
        "18446744073709551616",
        "18446744073709551617",
        "340282366920938463463374607431768211457",
        &long,
        &long_zero,
    ];
    for value in wrong {
        refuses_value("stamp_acc_ns", value.as_bytes());
        refuses_value("timebase_ppb", value.as_bytes());
    }
    for value in ["1000001", "1000010", "4294967295"] {
        refuses_value("stamp_acc_ns", value.as_bytes());
    }
    for value in ["100001", "1000000", "4294967295"] {
        refuses_value("timebase_ppb", value.as_bytes());
    }
}

#[test]
fn tor_txcap_105_the_marker_names_the_line_and_its_version() {
    let fields = FIELDS.as_bytes();
    let wrong: [&[u8]; 9] = [
        b"",
        b"softes664-capture/2",
        b"softes664-capture/",
        b"softes664-capture/10",
        b"softes664-capture/1=",
        b"softes664-capture",
        b"Softes664-capture/1",
        b"softes664-link/1",
        b"\nsoftes664-capture/1",
    ];
    let kind = PcapngErrorKind::CommentField(MARKER);
    for marker in wrong {
        refuses_line(&[marker, b" ", fields].concat(), 0, kind);
    }
    refuses_line(fields, 0, kind);
    refuses_line(b"", 0, kind);
    refuses_line(b"any text", 0, kind);
}

#[test]
fn tor_txcap_105_the_card_is_two_groups_of_4_lower_case_hex_digits() {
    let card = |text: &'static str| move |c: &mut AgentCapture| put(c, IDB, Opt::bytes(15, text));
    for value in ["8086:150e", "0000:ffff", "9abc:def0"] {
        let line = with("card", value.as_bytes());
        assert!(read(Order::Little, &line, card(value)).0.contains(value));
    }
    let wrong = [
        "",
        ":",
        "8086:150E",
        "ABCD:150e",
        "808:150e",
        "8086:50e",
        "08086:150e",
        "8086:0150e",
        "8086",
        "8086150e",
        "80861:50e",
        "8086-150e",
        "8086:150g",
        "8086::150e",
        "8086:150e:",
        "0x86:150e",
        "8086:150\n",
        "8086:15\u{e9}",
    ];
    for value in wrong {
        // The card of the interface is the same, so only the form is wrong.
        let line = with("card", value.as_bytes());
        let at = (IDB, LINE + place("card"));
        refuses(value, at, PcapngErrorKind::CommentField("card"), |c| {
            card(value)(c);
            put_line(c, &line);
        });
    }
}

#[test]
fn tor_txcap_105_the_card_is_the_one_of_the_interface() {
    let others: [&[u8]; 8] = [
        b"8086:150f",
        b"8087:150e",
        b"150e:8086",
        b"8086:150E",
        b"8086:150e ",
        b"8086:150e\0",
        b"8086:150",
        b"",
    ];
    for hardware in others {
        // Both orders of the two options; the line begins the first or follows the other one.
        refuses("card first", (IDB, LINE), PcapngErrorKind::Card, |c| {
            put(c, IDB, Opt::bytes(15, hardware));
            put_line(c, SETUP.as_bytes());
        });
        let after = LINE + 4 + hardware.len().next_multiple_of(4);
        refuses("card last", (IDB, after), PcapngErrorKind::Card, |c| {
            put_line(c, SETUP.as_bytes());
            put(c, IDB, Opt::bytes(15, hardware));
        });
    }
}

#[test]
fn tor_txcap_105_only_adapter_stamps_are_taken() {
    let wrong = [
        "",
        "host",
        "Adapter",
        "ADAPTER",
        "adapte",
        "adapters",
        "adapter\n",
        "adapter,host",
    ];
    for value in wrong {
        refuses_value("mode", value.as_bytes());
    }
}

#[test]
fn tor_txcap_105_the_evidence_is_1_to_64_characters_of_its_set() {
    let set = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._:/-";
    let longest = "x".repeat(64);
    let (first, last) = (&set[..64], &set[set.len() - 64..]);
    for value in ["e", "-", first, last, &longest] {
        let line = with("evidence", value.as_bytes());
        let fields = read(Order::Little, &line, |_| ()).0;
        assert!(fields.contains(&format!(" evidence={value} agent=")));
    }
    refuses_value("evidence", b"");
    refuses_value("evidence", "x".repeat(65).as_bytes());
    for byte in (0..=u8::MAX).filter(|b| *b != b' ' && !set.as_bytes().contains(b)) {
        refuses_value("evidence", &[b'a', byte]);
    }
}

#[test]
fn tor_txcap_105_the_agent_is_the_version_of_the_writer() {
    let version = "1.2.3-rc.4+build.0123456789abcde";
    let writer = |c: &mut AgentCapture| {
        put(
            c,
            SHB,
            Opt::bytes(4, format!("softes664-capture-agent {version}")),
        );
    };
    let line = with("agent", version.as_bytes());
    let fields = read(Order::Little, &line, writer).0;
    assert!(fields.contains(&format!(" agent={version} ")));

    for other in ["0.3.2", "0.3", "0.3.1a", "00.3.1", "0.3.10", "v0.3.1"] {
        let line = with("agent", other.as_bytes());
        refuses_line(&line, 0, PcapngErrorKind::AgentVersion);
    }
    let long = "1".repeat(33);
    for wrong in ["", "0_3_1", "0.3.1\n", "0.3.1\0", "\u{e9}", &long] {
        refuses_value("agent", wrong.as_bytes());
    }
    refuses_value("agent", b"0.3.1\xFF");
}

#[test]
fn tor_txcap_105_the_configuration_hash_is_64_lower_case_hex_digits() {
    for digit in "0123456789abcdef".chars() {
        let hash = digit.to_string().repeat(64);
        let fields = read(
            Order::Little,
            &with("config_sha256", hash.as_bytes()),
            |_| (),
        )
        .0;
        assert!(fields.ends_with(&format!(" config_sha256={hash}")));
    }
    let digits = |n: usize| "a".repeat(n);
    let wrong = [
        String::new(),
        digits(63),
        digits(65),
        digits(128),
        "A".repeat(64),
        digits(63) + "F",
        digits(63) + "g",
        digits(63) + "\n",
        digits(64) + "\n",
        digits(64) + "\r\n",
        digits(64) + "\0",
        digits(62) + "\u{e9}",
    ];
    for value in wrong {
        refuses_value("config_sha256", value.as_bytes());
    }
}

#[test]
fn tor_txcap_105_the_fields_stand_in_their_order_each_once() {
    const KEYS: [&str; 7] = [
        "card",
        "mode",
        "stamp_acc_ns",
        "timebase_ppb",
        "evidence",
        "agent",
        "config_sha256",
    ];
    let fields: Vec<&str> = FIELDS.split(' ').collect();
    let line = |fields: &[&str]| format!("{MARKER} {}", fields.join(" ")).into_bytes();
    for (i, key) in KEYS.into_iter().enumerate() {
        let kind = PcapngErrorKind::CommentField(key);
        // Left out: the next field, or the end of the line, stands in its place.
        let mut without = fields.clone();
        without.remove(i);
        let without = line(&without);
        refuses_line(&without, place(key).min(without.len()), kind);
        // Exchanged with the next one.
        if i + 1 < KEYS.len() {
            let mut swapped = fields.clone();
            swapped.swap(i, i + 1);
            refuses_line(&line(&swapped), place(key), kind);
        }
        // Given twice: the second stands in the place of the next field or after the last one.
        let mut twice = fields.clone();
        twice.insert(i, fields[i]);
        let next = place(key) + fields[i].len();
        match KEYS.get(i + 1) {
            Some(k) => refuses_line(&line(&twice), next + 1, PcapngErrorKind::CommentField(k)),
            None => refuses_line(&line(&twice), next, PcapngErrorKind::AfterComment),
        }
        // Another key, or no sign after it.
        for other in [key.to_uppercase(), format!("{key}_"), format!(" {key}")] {
            let changed = SETUP.replace(&format!(" {key}="), &format!(" {other}="));
            refuses_line(changed.as_bytes(), place(key), kind);
        }
        let changed = SETUP.replace(&format!(" {key}="), &format!(" {key}"));
        refuses_line(changed.as_bytes(), place(key), kind);
    }
}

#[test]
fn tor_txcap_105_the_line_is_the_whole_comment() {
    for after in [" ", "  ", " \n", " x=1", " card=8086:150e"] {
        let line = [SETUP, after].concat();
        refuses_line(line.as_bytes(), SETUP.len(), PcapngErrorKind::AfterComment);
    }
    let refused = |line: &[u8]| {
        let mut c = sample(Order::Little);
        put_line(&mut c, line);
        let kind = refused(&c.bytes(), &String::from_utf8_lossy(line)).kind;
        let of_comment = matches!(
            kind,
            PcapngErrorKind::CommentField(_) | PcapngErrorKind::AfterComment
        );
        assert!(of_comment, "{kind:?}");
    };
    let example = SETUP.as_bytes();
    for at in 0..=example.len() {
        if at < example.len() {
            refused(&example[..at]);
        }
        for byte in *b" \t\n\r\0\xFF" {
            refused(&[&example[..at], &[byte], &example[at..]].concat());
        }
    }
}

#[test]
fn tor_txcap_011_a_wrong_set_up_line_comes_before_a_later_option() {
    let at = (IDB, LINE + place("mode"));
    refuses(
        "line first",
        at,
        PcapngErrorKind::CommentField("mode"),
        |c| {
            c.interface.options.insert(0, Opt::bytes(11, [0]));
            put_line(c, &with("mode", b"host"));
        },
    );
}
