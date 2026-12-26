// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The block walk of the tests: reads a capture by the byte rules the analyzer states
//! (TOR-TXCAP-102) and shares no constant and no code with the writer it judges.

#![expect(
    clippy::arithmetic_side_effects,
    reason = "test code on files of the tests: an overflow is a failed test"
)]

/// One block of a capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    /// Its type.
    pub(crate) kind: u32,
    /// Its fixed fields, those after the first block length.
    pub(crate) fixed: Vec<u8>,
    /// The packet data of an Enhanced Packet Block, without its padding.
    pub(crate) data: Vec<u8>,
    /// Its options in their order, code and value, without `opt_endofopt`.
    pub(crate) options: Vec<(u16, Vec<u8>)>,
    /// Whether an option list was there, ended by `opt_endofopt`.
    pub(crate) list_ended: bool,
}

impl Block {
    /// The codes of its options, in their order.
    pub(crate) fn codes(&self) -> Vec<u16> {
        self.options.iter().map(|(code, _)| *code).collect()
    }

    /// The value of the option `code` as text; empty without the option.
    pub(crate) fn text(&self, code: u16) -> String {
        let value = self.options.iter().find(|(own, _)| *own == code);
        value.map_or_else(String::new, |(_, value)| {
            String::from_utf8(value.clone()).expect("the text is UTF-8")
        })
    }

    /// The 64-bit value of the option `code`.
    pub(crate) fn number(&self, code: u16) -> Option<u64> {
        let (_, value) = self.options.iter().find(|(own, _)| *own == code)?;
        Some(u64::from_le_bytes(value.as_slice().try_into().ok()?))
    }

    /// The 32-bit fixed field at `at`, counted from the first fixed field.
    pub(crate) fn word(&self, at: usize) -> u32 {
        le32(&self.fixed, at)
    }

    /// The timestamp at `at` of the fixed fields: the upper 32 bits first, then the lower.
    pub(crate) fn stamp(&self, at: usize) -> u64 {
        u64::from(self.word(at)) << 32 | u64::from(self.word(at + 4))
    }
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// `bytes` rounded up to 32 bits.
fn padded(bytes: usize) -> usize {
    bytes.div_ceil(4) * 4
}

/// The blocks of the little endian capture `file`, or what breaks the byte rules and where.
pub(crate) fn walk(file: &[u8]) -> Result<Vec<Block>, String> {
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < file.len() {
        let rest = &file[at..];
        if rest.len() < 12 {
            return Err(format!("{at}: {} bytes are no block", rest.len()));
        }
        let total = le32(rest, 4) as usize;
        if total < 12 || !total.is_multiple_of(4) || total > rest.len() {
            return Err(format!("{at}: block length {total} of {}", rest.len()));
        }
        if le32(rest, total - 4) as usize != total {
            return Err(format!("{at}: the two block lengths differ"));
        }
        blocks
            .push(block(le32(rest, 0), &rest[8..total - 4]).map_err(|why| format!("{at}: {why}"))?);
        at += total;
    }
    Ok(blocks)
}

/// The block of the type `kind` with `body` between its lengths.
fn block(kind: u32, body: &[u8]) -> Result<Block, String> {
    // The fixed fields after the block length: SHB 16 bytes, IDB 8, EPB 20, ISB 12.
    let fixed_bytes = match kind {
        0x0A0D_0D0A => 16,
        1 => 8,
        6 => 20,
        5 => 12,
        other => return Err(format!("block type {other:#x}")),
    };
    if body.len() < fixed_bytes {
        return Err(format!("{} bytes of fixed fields", body.len()));
    }
    let (fixed, mut rest) = body.split_at(fixed_bytes);
    let mut data = Vec::new();
    if kind == 6 {
        let captured = le32(fixed, 12) as usize;
        if padded(captured) > rest.len() {
            return Err(format!("captured length {captured}"));
        }
        data = rest[..captured].to_vec();
        if rest[captured..padded(captured)].iter().any(|&b| b != 0) {
            return Err("the padding of the data is not 0".to_owned());
        }
        rest = &rest[padded(captured)..];
    }
    let (options, list_ended) = options(rest)?;
    Ok(Block {
        kind,
        fixed: fixed.to_vec(),
        data,
        options,
        list_ended,
    })
}

/// The options of a block and whether `opt_endofopt` ended them.
#[expect(clippy::type_complexity, reason = "a list of options and one mark")]
fn options(mut rest: &[u8]) -> Result<(Vec<(u16, Vec<u8>)>, bool), String> {
    let mut options: Vec<(u16, Vec<u8>)> = Vec::new();
    while !rest.is_empty() {
        let (code, bytes) = (le16(rest, 0), usize::from(le16(rest, 2)));
        let end = 4 + padded(bytes);
        if end > rest.len() {
            return Err(format!("option {code} runs past its block"));
        }
        if rest[4 + bytes..end].iter().any(|&b| b != 0) {
            return Err(format!("the padding of option {code} is not 0"));
        }
        if code == 0 {
            return if bytes == 0 && rest.len() == 4 {
                Ok((options, true))
            } else {
                Err("opt_endofopt is not the end".to_owned())
            };
        }
        if options.iter().any(|(own, _)| *own == code) {
            return Err(format!("option {code} stands twice"));
        }
        options.push((code, rest[4..4 + bytes].to_vec()));
        rest = &rest[end..];
    }
    Ok((options, false))
}

#[test]
fn the_walk_finds_broken_bytes() {
    // An Interface Statistics Block with one option of 2 bytes, written by hand from the draft.
    let good: Vec<u8> = [
        [5, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0],
        [b'h', b'i', 0, 0, 0, 0, 0, 0, 36, 0, 0, 0],
    ]
    .concat();
    let blocks = walk(&good).unwrap();
    assert_eq!(blocks[0].options, [(1, b"hi".to_vec())]);
    assert!(blocks[0].list_ended);
    // The type, either length, the option's length and its padding, the end of the list.
    for (at, byte) in [
        (0, 9),
        (4, 32),
        (4, 37),
        (32, 32),
        (22, 20),
        (26, 1),
        (28, 1),
        (30, 4),
    ] {
        let mut bad = good.clone();
        bad[at] = byte;
        assert!(walk(&bad).is_err(), "byte {at} = {byte}");
    }
    assert!(walk(&good[..30]).is_err());
}
