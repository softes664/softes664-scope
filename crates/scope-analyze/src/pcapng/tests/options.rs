// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The options of each block: their list, types, lengths and values (TOR-TXCAP-102 to 104).

use super::*;
use crate::agent_capture::Value;

/// One type of option a block takes.
struct Allowed {
    block: usize,
    code: u16,
    name: &'static str,
    /// The one length its type has, or `None` for any.
    length: Option<u16>,
    required: bool,
    /// A value it takes.
    valid: fn() -> Value,
}

/// A value of 8 bytes 0.
fn zero() -> Value {
    Value::U64(0)
}

/// A value of 8 bytes the decoder does not judge.
fn count() -> Value {
    Value::U64(0x0102_0304_0506_0708)
}

fn text() -> Value {
    Value::Bytes(b"any text".to_vec())
}

fn agent() -> Value {
    Value::Bytes(b"softes664-capture-agent 0.3.1".to_vec())
}

fn setup() -> Value {
    Value::Bytes(SETUP.as_bytes().to_vec())
}

fn card() -> Value {
    Value::Bytes(b"8086:150e".to_vec())
}

fn mark() -> Value {
    Value::Bytes(b"softes664-link/1 losses=1".to_vec())
}

fn totals() -> Value {
    Value::Bytes(b"softes664-link/1 losses=1 damaged=0".to_vec())
}

/// Every option of TOR-TXCAP-103 and 104, with the lengths of tables 1 to 4 and 8 of the draft.
const ALLOWED: [Allowed; 20] = [
    option(SHB, 2, "shb_hardware", None, false, text),
    option(SHB, 3, "shb_os", None, false, text),
    option(SHB, 4, "shb_userappl", None, true, agent),
    option(IDB, 1, "opt_comment", None, true, setup),
    option(IDB, 2, "if_name", None, false, text),
    option(IDB, 9, "if_tsresol", Some(1), false, || {
        Value::Bytes(vec![6])
    }),
    option(IDB, 13, "if_fcslen", Some(1), false, || {
        Value::Bytes(vec![0])
    }),
    option(IDB, 14, "if_tsoffset", Some(8), false, zero),
    option(IDB, 15, "if_hardware", None, true, card),
    option(EPB, 1, "opt_comment", None, false, mark),
    option(EPB, 2, "epb_flags", Some(4), false, || Value::U32(0)),
    option(EPB, 4, "epb_dropcount", Some(8), false, zero),
    option(ISB, 1, "opt_comment", None, true, totals),
    option(ISB, 2, "isb_starttime", Some(8), false, count),
    option(ISB, 3, "isb_endtime", Some(8), false, count),
    option(ISB, 4, "isb_ifrecv", Some(8), false, count),
    option(ISB, 5, "isb_ifdrop", Some(8), true, zero),
    option(ISB, 6, "isb_filteraccept", Some(8), false, count),
    option(ISB, 7, "isb_osdrop", Some(8), true, zero),
    option(ISB, 8, "isb_usrdeliv", Some(8), false, count),
];

const fn option(
    block: usize,
    code: u16,
    name: &'static str,
    length: Option<u16>,
    required: bool,
    valid: fn() -> Value,
) -> Allowed {
    Allowed {
        block,
        code,
        name,
        length,
        required,
        valid,
    }
}

impl Allowed {
    /// The option with its valid value.
    fn opt(&self) -> Opt {
        Opt {
            code: self.code,
            len: None,
            value: (self.valid)(),
        }
    }
}

#[test]
fn tor_txcap_103_104_each_option_the_agent_may_write_is_taken() {
    for a in &ALLOWED {
        takes(a.name, |c| put(c, a.block, a.opt()));
    }
    takes("all of them", |c| {
        for a in &ALLOWED {
            put(c, a.block, a.opt());
        }
    });
}

#[test]
fn tor_txcap_103_104_a_block_without_a_required_option_is_refused() {
    for a in &ALLOWED {
        let drop = |c: &mut AgentCapture| options(c, a.block).retain(|o| o.code != a.code);
        if a.required {
            let kind = PcapngErrorKind::MissingOption(a.name);
            refuses(a.name, (a.block, 0), kind, drop);
        } else {
            takes(a.name, drop);
        }
    }
    let first = [
        (SHB, "shb_userappl"),
        (IDB, "opt_comment"),
        (ISB, "opt_comment"),
    ];
    for (block, name) in first {
        for list in [vec![], vec![Opt::end()]] {
            let kind = PcapngErrorKind::MissingOption(name);
            refuses("no option", (block, 0), kind, |c| {
                options(c, block).clone_from(&list);
            });
        }
    }
    takes("a packet without an option", |c| options(c, EPB).clear());
}

#[test]
fn tor_txcap_103_104_an_option_of_any_other_type_is_refused() {
    for block in [SHB, IDB, EPB, ISB] {
        // Every type the draft gives a name to, custom options, local types and byte-swapped ones.
        let others = [2988, 2989, 19372, 19373, 0x8001, 0xFFFF, 0x0100, 0x0200];
        for code in (1..=300).chain(others) {
            if ALLOWED.iter().any(|a| (a.block, a.code) == (block, code)) {
                continue;
            }
            let at = (block, options_at(block));
            let kind = PcapngErrorKind::UnknownOption(code);
            refuses("another type", at, kind, |c| {
                options(c, block).insert(0, Opt::bytes(code, [0; 8]));
            });
        }
    }
}

#[test]
fn tor_txcap_102_the_list_ends_at_the_block_end_or_at_its_end_option() {
    for block in [SHB, IDB, EPB, ISB] {
        takes("without opt_endofopt", |c| {
            assert_eq!(options(c, block).pop().map(|o| o.code), Some(0));
        });
    }
}

#[test]
fn tor_txcap_102_nothing_follows_the_end_option() {
    for block in [SHB, IDB, EPB, ISB] {
        let len = blocks_of(&sample(Order::Big))[block].len();
        // The end option of the sample is the last 4 bytes before the last length.
        let kind = PcapngErrorKind::AfterOptions;
        refuses("a second end", (block, len - 4), kind, |c| {
            options(c, block).push(Opt::end());
        });
        refuses("an option after the end", (block, len - 4), kind, |c| {
            options(c, block).push(Opt::bytes(3, "x"));
        });
        for length in [1, 4, u16::MAX] {
            let kind = PcapngErrorKind::OptionLength {
                name: "opt_endofopt",
                length,
            };
            refuses("an end with a length", (block, len - 6), kind, |c| {
                options(c, block).last_mut().unwrap().len = Some(length);
            });
        }
    }
}

#[test]
fn tor_txcap_102_no_option_is_given_twice() {
    for a in &ALLOWED {
        let written = match (a.valid)() {
            Value::Bytes(b) => b.len().next_multiple_of(4),
            Value::U32(_) => 4,
            Value::U64(_) => 8,
        };
        let second = options_at(a.block) + 4 + written;
        let kind = PcapngErrorKind::RepeatedOption(a.name);
        refuses(a.name, (a.block, second), kind, |c| {
            put(c, a.block, a.opt());
            options(c, a.block).insert(1, a.opt());
        });
    }
}

#[test]
fn tor_txcap_102_an_option_has_the_length_of_its_type() {
    for a in &ALLOWED {
        let at = (a.block, options_at(a.block) + 2);
        let Some(fixed) = a.length else { continue };
        for length in (0..=12).filter(|l| *l != fixed) {
            let kind = PcapngErrorKind::OptionLength {
                name: a.name,
                length,
            };
            refuses(a.name, at, kind, |c| {
                put(c, a.block, Opt::bytes(a.code, vec![0; length.into()]));
            });
        }
    }
}

#[test]
fn tor_txcap_102_a_text_option_has_any_length() {
    // The three whose text nothing judges.
    for (block, code, name) in [
        (SHB, 2, "shb_hardware"),
        (SHB, 3, "shb_os"),
        (IDB, 2, "if_name"),
    ] {
        for len in [0, 1, 2, 3, 4, 5, 65_535] {
            takes(name, |c| {
                put(c, block, Opt::bytes(code, vec![0xFF; len]));
            });
        }
    }
}

#[test]
fn tor_txcap_102_the_value_of_an_option_fits_in_the_block() {
    // A text option as the last one of its list, its value padded to 32 bits.
    let cases = [
        (SHB, 3, "shb_os", "Linux 6."),
        (IDB, 2, "if_name", "enp1s0f0"),
        (EPB, 1, "opt_comment", "softes664-link/1 losses=1"),
        (ISB, 1, "opt_comment", "softes664-link/1 losses=1 damaged=0"),
    ];
    for (block, code, name, text) in cases {
        let last = |c: &mut AgentCapture, len: Option<u16>| {
            let list = options(c, block);
            list.retain(|o| o.code != code && o.code != 0);
            list.push(Opt {
                len,
                ..Opt::bytes(code, text)
            });
        };
        let mut c = sample(Order::Big);
        last(&mut c, None);
        let len = blocks_of(&c)[block].len();
        takes(name, |c| last(c, None));
        let written = text.len().next_multiple_of(4);
        let most = u16::try_from(written).unwrap();
        for length in [most + 1, most + 4, most + 5, u16::MAX] {
            let kind = PcapngErrorKind::CutOption(name);
            // The option's length field: before the value and the last length.
            let at = (block, len - 4 - written - 2);
            refuses(name, at, kind, |c| last(c, Some(length)));
        }
    }
}

#[test]
fn tor_txcap_103_the_writer_is_the_capture_agent_with_its_version() {
    let userappl = |text: &[u8]| {
        let option = Opt::bytes(4, text);
        move |c: &mut AgentCapture| put(c, SHB, option.clone())
    };
    let long = "1".repeat(32);
    for version in ["0", "0.3.1", "1.0-rc.1+build", "azAZ09.+-", &long] {
        let text = format!("softes664-capture-agent {version}");
        let setup = SETUP.replace("agent=0.3.1", &format!("agent={version}"));
        takes(&text, |c| {
            userappl(text.as_bytes())(c);
            put(c, IDB, Opt::bytes(1, &setup));
        });
    }
    let too_long = format!("softes664-capture-agent {long}1");
    let refused: [&[u8]; 18] = [
        b"",
        b"softes664-capture-agent",
        b"softes664-capture-agent ",
        b"softes664-capture-agent  1",
        // Another byte in the place of the blank.
        b"softes664-capture-agent\t0.3.1",
        b"softes664-capture-agent_0.3.1",
        b"softes664-capture-agent/0.3.1",
        b"softes664-capture-agent 1 ",
        b"softes664-capture-agent 1 2",
        b"softes664-capture-agent 1_2",
        b"softes664-capture-agent 1/2",
        b"softes664-capture-agent 1\n",
        b"softes664-capture-agent 1\0",
        b"softes664-capture-agent \xC3\xA9",
        b"Softes664-capture-agent 1",
        b" softes664-capture-agent 1",
        b"dumpcap 4.4.0",
        too_long.as_bytes(),
    ];
    for text in refused {
        let what = String::from_utf8_lossy(text);
        let kind = PcapngErrorKind::OptionValue("shb_userappl");
        refuses(&what, (SHB, options_at(SHB) + 4), kind, userappl(text));
    }
}

#[test]
fn tor_txcap_103_the_resolution_is_us_or_ns() {
    // Every value of the byte; those from 0x80 are powers of 2.
    for v in 0..=u8::MAX {
        let set = |c: &mut AgentCapture| put(c, IDB, Opt::bytes(9, [v]));
        let expected = match v {
            6 => Resolution::Micros,
            9 => Resolution::Nanos,
            _ => {
                let kind = PcapngErrorKind::OptionValue("if_tsresol");
                refuses("resolution", (IDB, options_at(IDB) + 4), kind, set);
                continue;
            }
        };
        let mut c = sample(Order::Big);
        set(&mut c);
        assert_eq!(decode(&c.bytes()).map(|c| c.resolution), Ok(expected));
    }
    let mut c = sample(Order::Big);
    options(&mut c, IDB).retain(|o| o.code != 9);
    let got = decode(&c.bytes()).map(|c| c.resolution);
    assert_eq!(got, Ok(Resolution::Micros), "absent");
}

#[test]
fn tor_txcap_103_104_an_option_that_must_be_0_is_0() {
    let at = |block| (block, options_at(block) + 4);
    for v in 1..=u8::MAX {
        let kind = PcapngErrorKind::OptionValue("if_fcslen");
        refuses("FCS length", at(IDB), kind, |c| {
            put(c, IDB, Opt::bytes(13, [v]));
        });
    }
    let zeros = [
        (IDB, 14, "if_tsoffset"),
        (EPB, 4, "epb_dropcount"),
        (ISB, 5, "isb_ifdrop"),
        (ISB, 7, "isb_osdrop"),
    ];
    for (block, code, name) in zeros {
        for bit in 0..64 {
            let kind = PcapngErrorKind::OptionValue(name);
            refuses(name, at(block), kind, |c| {
                put(c, block, Opt::u64(code, 1 << bit));
            });
        }
    }
}

#[test]
fn tor_txcap_104_each_bit_of_the_packet_flags_is_judged() {
    // Table 5 of the draft: bit 0 (inbound), 2 to 4 (reception type), 9 and 10 (checksum).
    let taken = [0, 2, 3, 4, 9, 10];
    for bit in 0..32 {
        let set = |c: &mut AgentCapture| put(c, EPB, Opt::u32(2, 1 << bit));
        if taken.contains(&bit) {
            takes("flags", set);
        } else {
            let kind = PcapngErrorKind::OptionValue("epb_flags");
            refuses("flags", (EPB, options_at(EPB) + 4), kind, set);
        }
    }
    let every: u32 = taken.iter().map(|bit| 1 << bit).sum();
    takes("all of them", |c| put(c, EPB, Opt::u32(2, every)));
    // Direction 11, no value of the draft.
    let kind = PcapngErrorKind::OptionValue("epb_flags");
    refuses("direction 11", (EPB, options_at(EPB) + 4), kind, |c| {
        put(c, EPB, Opt::u32(2, 3));
    });
}
