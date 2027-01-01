// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A builder of pcapng files for the tests: a valid capture of the capture agent by default, in
//! either byte order, with every field, option and length open to change.
//!
//! Its layout is written out from the figures of draft-ietf-opsawg-pcapng-06 and shares nothing
//! with the decoder under test. [`AgentCapture::of_classic`] makes one of the records of a classic
//! pcap file, the form the `tx_100` sample is kept in. The file includes nothing of the crate, so
//! the unit tests and the tests of the binary can both take it in.

/// The reader of a classic pcap file, that of the tests of `scope-decode`.
#[path = "../../../scope-decode/tests/common/mod.rs"]
mod classic;

use classic::classic_records;

/// The set-up line of a capture, the example of TOR-TXCAP-105.
pub const SETUP: &str = "softes664-capture/1 card=8086:150e mode=adapter stamp_acc_ns=2000 \
                         timebase_ppb=5000 evidence=VP-TX/CAP-1/example agent=0.3.1 \
                         config_sha256=\
                         cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e";

/// The byte order a file is written in (draft 3.6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Little,
    Big,
}

impl Order {
    /// Both orders.
    pub const BOTH: [Order; 2] = [Order::Little, Order::Big];

    fn u16(self, v: u16) -> [u8; 2] {
        match self {
            Order::Little => v.to_le_bytes(),
            Order::Big => v.to_be_bytes(),
        }
    }

    fn u32(self, v: u32) -> [u8; 4] {
        match self {
            Order::Little => v.to_le_bytes(),
            Order::Big => v.to_be_bytes(),
        }
    }

    fn u64(self, v: u64) -> [u8; 8] {
        match self {
            Order::Little => v.to_le_bytes(),
            Order::Big => v.to_be_bytes(),
        }
    }
}

/// How the numbers and the padding of a file are written.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub order: Order,
    /// The value of every padding byte (0 in a file as the draft wants it).
    pub pad: u8,
}

impl Style {
    /// Fills `out` up to a multiple of 4 bytes.
    fn pad(self, out: &mut Vec<u8>) {
        out.resize(out.len().next_multiple_of(4), self.pad);
    }
}

/// The type of a block and its two total length fields; `None` writes the real length.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub kind: u32,
    pub first_len: Option<u32>,
    pub last_len: Option<u32>,
}

impl Frame {
    /// A block of type `kind` with its real length at both ends.
    pub fn of(kind: u32) -> Frame {
        Frame {
            kind,
            first_len: None,
            last_len: None,
        }
    }

    /// The block around `body` (Figure 1).
    pub fn around(self, order: Order, body: &[u8]) -> Vec<u8> {
        let real = u32::try_from(body.len() + 12).unwrap();
        let mut out = Vec::new();
        out.extend(order.u32(self.kind));
        out.extend(order.u32(self.first_len.unwrap_or(real)));
        out.extend(body);
        out.extend(order.u32(self.last_len.unwrap_or(real)));
        out
    }
}

/// The value of an option.
#[derive(Debug, Clone)]
pub enum Value {
    Bytes(Vec<u8>),
    U32(u32),
    U64(u64),
}

/// One option (Figure 7).
#[derive(Debug, Clone)]
pub struct Opt {
    pub code: u16,
    /// The length written; `None` writes the length of the value.
    pub len: Option<u16>,
    pub value: Value,
}

impl Opt {
    /// `opt_endofopt`.
    pub fn end() -> Opt {
        Opt::bytes(0, [])
    }

    /// Option `code` holding `value` byte for byte.
    pub fn bytes(code: u16, value: impl AsRef<[u8]>) -> Opt {
        Opt::new(code, Value::Bytes(value.as_ref().to_vec()))
    }

    /// Option `code` holding a 32-bit number.
    pub fn u32(code: u16, value: u32) -> Opt {
        Opt::new(code, Value::U32(value))
    }

    /// Option `code` holding a 64-bit number.
    pub fn u64(code: u16, value: u64) -> Opt {
        Opt::new(code, Value::U64(value))
    }

    fn new(code: u16, value: Value) -> Opt {
        Opt {
            code,
            len: None,
            value,
        }
    }

    fn write(&self, style: Style, out: &mut Vec<u8>) {
        let value = match &self.value {
            Value::Bytes(b) => b.clone(),
            Value::U32(v) => style.order.u32(*v).to_vec(),
            Value::U64(v) => style.order.u64(*v).to_vec(),
        };
        let real = u16::try_from(value.len()).unwrap();
        out.extend(style.order.u16(self.code));
        out.extend(style.order.u16(self.len.unwrap_or(real)));
        out.extend(value);
        style.pad(out);
    }
}

/// `opt_comment` (3.5).
pub const COMMENT: u16 = 1;

/// Makes the comment among `options` hold `text`.
pub fn set_comment(options: &mut [Opt], text: &str) {
    let comment = options.iter_mut().find(|o| o.code == COMMENT).unwrap();
    *comment = Opt::bytes(COMMENT, text);
}

fn write_options(options: &[Opt], style: Style, out: &mut Vec<u8>) {
    for o in options {
        o.write(style, out);
    }
}

/// The Section Header Block (Figure 9).
#[derive(Debug, Clone)]
pub struct Section {
    pub frame: Frame,
    pub magic: u32,
    pub major: u16,
    pub minor: u16,
    pub length: i64,
    pub options: Vec<Opt>,
}

impl Section {
    fn block(&self, style: Style) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(style.order.u32(self.magic));
        body.extend(style.order.u16(self.major));
        body.extend(style.order.u16(self.minor));
        body.extend(style.order.u64(self.length.cast_unsigned()));
        write_options(&self.options, style, &mut body);
        self.frame.around(style.order, &body)
    }
}

/// The Interface Description Block (Figure 10).
#[derive(Debug, Clone)]
pub struct Interface {
    pub frame: Frame,
    pub link_type: u16,
    pub reserved: u16,
    pub snaplen: u32,
    pub options: Vec<Opt>,
}

impl Interface {
    fn block(&self, style: Style) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(style.order.u16(self.link_type));
        body.extend(style.order.u16(self.reserved));
        body.extend(style.order.u32(self.snaplen));
        write_options(&self.options, style, &mut body);
        self.frame.around(style.order, &body)
    }
}

/// An Enhanced Packet Block (Figure 11).
#[derive(Debug, Clone)]
pub struct Packet {
    pub frame: Frame,
    pub interface: u32,
    pub stamp: u64,
    /// The captured length written; `None` writes the length of `data`.
    pub captured: Option<u32>,
    /// The original length written; `None` writes the length of `data`.
    pub original: Option<u32>,
    pub data: Vec<u8>,
    pub options: Vec<Opt>,
}

impl Packet {
    /// A packet of the agent holding `data`, received at `stamp` units.
    pub fn at(stamp: u64, data: &[u8]) -> Packet {
        Packet {
            frame: Frame::of(6),
            interface: 0,
            stamp,
            captured: None,
            original: None,
            data: data.to_vec(),
            options: vec![Opt::u32(2, 1), Opt::end()],
        }
    }

    /// Marks `losses` on the packet, which has no mark yet, in front of its options.
    pub fn mark(&mut self, losses: u32) {
        let text = format!("softes664-link/1 losses={losses}");
        self.options.insert(0, Opt::bytes(COMMENT, text));
    }

    fn block(&self, style: Style) -> Vec<u8> {
        let real = u32::try_from(self.data.len()).unwrap();
        let mut body = Vec::new();
        body.extend(style.order.u32(self.interface));
        write_stamp(self.stamp, style, &mut body);
        body.extend(style.order.u32(self.captured.unwrap_or(real)));
        body.extend(style.order.u32(self.original.unwrap_or(real)));
        body.extend(&self.data);
        style.pad(&mut body);
        write_options(&self.options, style, &mut body);
        self.frame.around(style.order, &body)
    }
}

/// The two halves of a stamp, the upper one first in either byte order.
fn write_stamp(stamp: u64, style: Style, out: &mut Vec<u8>) {
    out.extend(style.order.u32(u32::try_from(stamp >> 32).unwrap()));
    out.extend(style.order.u32(u32::try_from(stamp & 0xFFFF_FFFF).unwrap()));
}

/// The Interface Statistics Block (Figure 14).
#[derive(Debug, Clone)]
pub struct Statistics {
    pub frame: Frame,
    pub interface: u32,
    /// The time the counters were taken, in the units of the packets' stamps.
    pub stamp: u64,
    pub options: Vec<Opt>,
}

/// The boot of the host in the clock blocks of [`Statistics::clock`].
pub const BOOT: &str = "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13";

impl Statistics {
    /// A clock block of the agent: the card clock stood at `card_ns` between the times `before_ns`
    /// and `after_ns` of the host clock, with the link up.
    pub fn clock(card_ns: u64, before_ns: u64, after_ns: u64) -> Statistics {
        let text = format!(
            "softes664-clock/1 before_ns={before_ns} after_ns={after_ns} link=up boot={BOOT}"
        );
        Statistics {
            frame: Frame::of(5),
            interface: 0,
            stamp: card_ns,
            options: vec![Opt::bytes(COMMENT, text), Opt::end()],
        }
    }

    fn block(&self, style: Style) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend(style.order.u32(self.interface));
        write_stamp(self.stamp, style, &mut body);
        write_options(&self.options, style, &mut body);
        self.frame.around(style.order, &body)
    }
}

/// A capture of the capture agent.
#[derive(Debug, Clone)]
pub struct AgentCapture {
    pub style: Style,
    pub section: Section,
    pub interface: Interface,
    pub packets: Vec<Packet>,
    /// The clock blocks, each before the packet of its index or, at their number, behind the last;
    /// the indices never fall.
    pub clocks: Vec<(usize, Statistics)>,
    pub statistics: Statistics,
}

impl AgentCapture {
    /// A valid capture in byte order `order`: ns stamps, no frame lost, `packets` in it, its
    /// counters taken with the last one.
    pub fn new(order: Order, packets: Vec<Packet>) -> AgentCapture {
        let last = packets.last().map_or(0, |p| p.stamp);
        AgentCapture {
            style: Style { order, pad: 0 },
            section: Section {
                frame: Frame::of(0x0A0D_0D0A),
                magic: 0x1A2B_3C4D,
                major: 1,
                minor: 0,
                length: -1,
                options: vec![
                    Opt::bytes(3, "Linux 6.12.57"),
                    Opt::bytes(4, "softes664-capture-agent 0.3.1"),
                    Opt::end(),
                ],
            },
            interface: Interface {
                frame: Frame::of(1),
                link_type: 1,
                reserved: 0,
                snaplen: 0,
                options: vec![
                    Opt::bytes(2, "enp1s0f0"),
                    Opt::bytes(9, [9]),
                    Opt::bytes(15, "8086:150e"),
                    Opt::bytes(COMMENT, SETUP),
                    Opt::end(),
                ],
            },
            packets,
            clocks: Vec::new(),
            statistics: Statistics {
                frame: Frame::of(5),
                interface: 0,
                stamp: last,
                options: vec![
                    Opt::u64(5, 0),
                    Opt::u64(7, 0),
                    Opt::bytes(COMMENT, "softes664-link/1 losses=0 damaged=0"),
                    Opt::end(),
                ],
            },
        }
    }

    /// A valid capture in byte order `order` of the records of `pcap` ([`classic_records`]).
    pub fn of_classic(order: Order, pcap: &[u8]) -> AgentCapture {
        let packets = classic_records(pcap)
            .iter()
            .map(|r| Packet::at(r.stamp_ns, r.data))
            .collect();
        AgentCapture::new(order, packets)
    }

    /// Sets the totals of the link: `losses` and `damaged` frames.
    pub fn set_totals(&mut self, losses: u32, damaged: u32) {
        let text = format!("softes664-link/1 losses={losses} damaged={damaged}");
        set_comment(&mut self.statistics.options, &text);
    }

    /// The blocks in file order, each made when it is asked for: section, interface, packets with
    /// the clock blocks among them, statistics.
    pub fn blocks(&self) -> impl Iterator<Item = Vec<u8>> {
        assert!(self.clocks.is_sorted_by_key(|(at, _)| *at));
        assert!(self.clocks.iter().all(|(at, _)| *at <= self.packets.len()));
        let packets = (0..=self.packets.len()).flat_map(|i| {
            let from = self.clocks.partition_point(|(at, _)| *at < i);
            let clocks = self.clocks[from..]
                .iter()
                .take_while(move |(at, _)| *at == i);
            let clocks = clocks.map(|(_, clock)| clock.block(self.style));
            clocks.chain(self.packets.get(i).map(|p| p.block(self.style)))
        });
        [
            self.section.block(self.style),
            self.interface.block(self.style),
        ]
        .into_iter()
        .chain(packets)
        .chain([self.statistics.block(self.style)])
    }

    /// The file. A large capture is not held twice, as its blocks and as the file.
    pub fn bytes(&self) -> Vec<u8> {
        let mut file = Vec::new();
        for block in self.blocks() {
            file.extend(block);
        }
        file
    }
}
