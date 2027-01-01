// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Growing`]: reads the pcapng file of the capture recorder while it is still written
//! (`docs/capture-recorder.md`, "What is in the file"). It does no I/O: the caller pushes the bytes
//! it has read, in pieces of any length, and takes the blocks that are whole by then.

use super::{
    EPB, IDB, MIN_BLOCK_LEN, OPT_COMMENT, PB, PcapngError, SHB, SPB, block_len, interface, options,
    packet, section_header, section_start,
};
use crate::blocks::u32_at;

/// Interface Statistics Block type.
pub const ISB: u32 = 5;
/// The most bytes of a block that [`Growing`] takes; a block of the recorder is far shorter.
pub const MAX_BLOCK_BYTES: u32 = 1 << 20;

/// Option codes.
const IF_HARDWARE: u16 = 15;
const ISB_IFDROP: u16 = 5;
const ISB_OSDROP: u16 = 7;

/// Bytes of a statistics block's body before its options: the interface and the time.
const ISB_FIELDS: usize = 12;
/// First word of the recorder's marks and totals.
const LINK_MARKER: &str = "softes664-link/1";
/// How the comment of a statistics block begins that holds a reading of the clock of the card, in any
/// version of its form.
const CLOCK_MARKER: &str = "softes664-clock/";

/// What a block of the recorder's file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// The interface described: with it the file has its first two blocks, and the recording runs.
    Interface {
        /// `if_name`; `if0` when the file gives none.
        name: String,
        /// `if_hardware`: the PCI ids of the card.
        card: Option<String>,
        /// The comment: the recorder's set-up line.
        comment: Option<String>,
    },
    /// A frame.
    Frame {
        /// Its stamp, ns.
        stamp_ns: i64,
        /// Its bytes from the destination MAC on, without FCS.
        data: Vec<u8>,
        /// The link losses since the frame before, where the recorder has marked them.
        losses: Option<u64>,
    },
    /// The closing block, the statistics block that ends a whole file; `None` for a number it does not give.
    End {
        /// Frames the card dropped (`isb_ifdrop`).
        ifdrop: Option<u64>,
        /// Frames the socket dropped (`isb_osdrop`).
        osdrop: Option<u64>,
        /// Link losses of the recording.
        losses: Option<u64>,
        /// Damaged frames of those losses.
        damaged: Option<u64>,
    },
}

/// Reader of a recorder's file that may still grow: [`push`](Self::push) the bytes, then call
/// [`next`](Self::next) until it gives `None`.
///
/// It judges the form of the blocks only. Whether the recording is good is told by the exit status
/// of the recorder.
#[derive(Debug, Default)]
pub struct Growing {
    /// Bytes pushed, from the start of a block on.
    buf: Vec<u8>,
    /// Bytes of `buf` read already.
    pos: usize,
    /// Bytes of the file before `buf`.
    before: u64,
    /// The section header block was read.
    section: bool,
    /// `if_tsresol` of the interface, once described.
    tsresol: Vec<u8>,
    /// The last block read was the closing block.
    ended: bool,
}

impl Growing {
    /// A reader before the first byte of the file.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes `bytes`, those that follow in the file on what was pushed before.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.drain(..self.pos);
        self.before += self.pos as u64;
        self.pos = 0;
        self.buf.extend_from_slice(bytes);
    }

    /// The next block that is whole; `None` until more bytes are pushed. Blocks of another kind are
    /// passed over, and so are the recorder's readings of the clock of the card.
    ///
    /// # Errors
    /// `PcapngError` when the file is not one the recorder writes: not a little-endian pcapng
    /// section with one Ethernet interface, a length that no block has or above
    /// [`MAX_BLOCK_BYTES`], two lengths of a block that differ, a block too short for its fields,
    /// one of an interface not described. The same error comes again at every further call.
    #[expect(
        clippy::should_implement_trait,
        reason = "`None` is no end here: more can come after a push"
    )]
    pub fn next(&mut self) -> Result<Option<Block>, PcapngError> {
        while let Some(len) = self.whole_block()? {
            let at = self.at();
            let block = &self.buf[self.pos..self.pos + len];
            let kind = u32_at(block, 0);
            let found = if self.section {
                read_block(kind, &block[8..len - 4], at, &mut self.tsresol)?
            } else {
                section_header(block)?;
                self.section = true;
                None
            };
            self.ended = matches!(found, Some(Block::End { .. }));
            self.pos += len;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Bytes of the file read so far, in whole blocks: where the next block begins, and after an error
    /// the one it is about.
    #[must_use]
    pub fn at(&self) -> u64 {
        self.before + self.pos as u64
    }

    /// Whether what was pushed is a whole file: its last block is the closing block, it was read with
    /// [`next`](Self::next), and nothing is left over. A reading of the clock as the last block, as a
    /// recorder that gave up can leave it, is no end.
    ///
    /// This speaks of the bytes pushed only. A recorder that fails at its very end takes its closing
    /// block back; so a file counts as whole only when the recorder has also ended with
    /// exit status 0.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.ended && self.pos == self.buf.len()
    }

    /// The length of the block at `pos`, once all of it is there.
    fn whole_block(&self) -> Result<Option<usize>, PcapngError> {
        let rest = &self.buf[self.pos..];
        if rest.len() < MIN_BLOCK_LEN {
            return Ok(None);
        }
        if !self.section {
            section_start(rest)?;
        }
        let at = self.at();
        let first = u32_at(rest, 4);
        let len = block_len(first)
            .filter(|_| first <= MAX_BLOCK_BYTES)
            .ok_or(PcapngError::Length { at, len: first })?;
        if rest.len() < len {
            return Ok(None);
        }
        let last = u32_at(rest, len - 4);
        if last != first {
            return Err(PcapngError::Lengths { at, first, last });
        }
        Ok(Some(len))
    }
}

/// Reads the body of a block of type `kind` at byte `at`, after the section header; `None` for a
/// kind that says nothing here. `tsresol` holds the `if_tsresol` of the interface and gets it from
/// its description.
fn read_block(
    kind: u32,
    body: &[u8],
    at: u64,
    tsresol: &mut Vec<u8>,
) -> Result<Option<Block>, PcapngError> {
    match kind {
        SHB => Err(PcapngError::Sections),
        PB | SPB => Err(PcapngError::PacketBlock(kind)),
        IDB if !tsresol.is_empty() => Err(PcapngError::Interfaces),
        IDB => {
            let (channel, res) = interface(body, 0)?;
            tsresol.push(res);
            let opts = options(body, 8);
            Ok(Some(Block::Interface {
                name: channel.iface,
                card: text(&opts, IF_HARDWARE),
                comment: text(&opts, OPT_COMMENT),
            }))
        }
        EPB => {
            let p = packet(body, at, tsresol)?;
            let mark = text(&options(body, p.options_at), OPT_COMMENT);
            Ok(Some(Block::Frame {
                stamp_ns: p.stamp_ns,
                data: p.bytes.to_vec(),
                losses: mark.and_then(|m| link_number(&m, "losses")),
            }))
        }
        ISB => {
            if body.len() < ISB_FIELDS {
                return Err(PcapngError::Statistics(at));
            }
            let iface = u32_at(body, 0);
            if iface as usize >= tsresol.len() {
                return Err(PcapngError::Interface(iface));
            }
            let opts = options(body, ISB_FIELDS);
            let totals = text(&opts, OPT_COMMENT).unwrap_or_default();
            if totals.starts_with(CLOCK_MARKER) {
                return Ok(None);
            }
            Ok(Some(Block::End {
                ifdrop: count(&opts, ISB_IFDROP),
                osdrop: count(&opts, ISB_OSDROP),
                losses: link_number(&totals, "losses"),
                damaged: link_number(&totals, "damaged"),
            }))
        }
        _ => Ok(None),
    }
}

/// The text of option `code`.
fn text(opts: &[(u16, &[u8])], code: u16) -> Option<String> {
    let (_, value) = opts.iter().find(|(c, _)| *c == code)?;
    Some(String::from_utf8_lossy(value).into_owned())
}

/// The 64-bit number of option `code`.
fn count(opts: &[(u16, &[u8])], code: u16) -> Option<u64> {
    let (_, value) = opts.iter().find(|(c, _)| *c == code)?;
    Some(u64::from_le_bytes((*value).try_into().ok()?))
}

/// The number `key` of a mark or of the totals (`softes664-link/1 losses=1 damaged=0`).
fn link_number(comment: &str, key: &str) -> Option<u64> {
    let mut words = comment.split(' ');
    if words.next() != Some(LINK_MARKER) {
        return None;
    }
    let value = words.find_map(|w| w.strip_prefix(key)?.strip_prefix('='))?;
    let digits = value.bytes().all(|b| b.is_ascii_digit());
    value.parse().ok().filter(|_| digits)
}

#[cfg(test)]
mod tests;
