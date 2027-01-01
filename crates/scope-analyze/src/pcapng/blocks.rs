// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The blocks of a pcapng file: its byte order, the walk from block to block and the fields of
//! one block (TOR-TXCAP-004, 102). What a block holds is read by the parent and by `options`.

use scope_decode::bytes::{be16, be32, be64, le16, le32, le64};

use super::{PcapngError, PcapngErrorKind};
use crate::result::codes::Code;

/// The unit every block, option and packet is padded to, bytes (draft 3.1, 3.5, 4.3).
const ALIGNMENT: usize = 4;
/// Offset of the first block total length (draft 3.1, Figure 1).
const AT_LENGTH: usize = 4;
/// The bytes of a block without its body: type and both total lengths (draft 3.1).
const EMPTY_BLOCK_LEN: usize = 12;
/// The bytes of the block total length at the end of a block (draft 3.1).
const LAST_LENGTH_LEN: usize = 4;
/// Offset of the byte-order magic in the Section Header Block (draft 4.1, Figure 9).
const AT_MAGIC: usize = 8;
/// The byte-order magic (draft 4.1).
const MAGIC: u32 = 0x1A2B_3C4D;

/// A type of block and what each block of it holds.
pub(super) struct BlockForm {
    /// Its block type.
    pub(super) code: u32,
    /// The bytes of its fixed fields, between the first total length and the packet data or the
    /// options.
    fixed_len: usize,
}

/// The Section Header Block (draft 4.1); its type reads the same in both byte orders.
pub(super) const SECTION: BlockForm = BlockForm {
    code: 0x0A0D_0D0A,
    fixed_len: 16,
};
/// The Interface Description Block (draft 4.2).
pub(super) const INTERFACE: BlockForm = BlockForm {
    code: 1,
    fixed_len: 8,
};
/// The Enhanced Packet Block (draft 4.3).
pub(super) const PACKET: BlockForm = BlockForm {
    code: 6,
    fixed_len: 20,
};
/// The Interface Statistics Block (draft 4.6).
pub(super) const STATISTICS: BlockForm = BlockForm {
    code: 5,
    fixed_len: 12,
};

/// `len` with its padding to 32 bits; `None` when that is no `usize`.
pub(super) fn padded(len: usize) -> Option<usize> {
    len.checked_next_multiple_of(ALIGNMENT)
}

/// The byte order of a section (draft 3.6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ByteOrder {
    /// Least significant byte first.
    Little,
    /// Most significant byte first.
    Big,
}

impl ByteOrder {
    /// The `u16` at `at` of `bytes`.
    fn u16(self, bytes: &[u8], at: usize) -> Option<u16> {
        match self {
            ByteOrder::Little => le16(bytes, at),
            ByteOrder::Big => be16(bytes, at),
        }
    }

    /// The `u32` at `at` of `bytes`.
    pub(super) fn u32(self, bytes: &[u8], at: usize) -> Option<u32> {
        match self {
            ByteOrder::Little => le32(bytes, at),
            ByteOrder::Big => be32(bytes, at),
        }
    }

    /// The `u64` at `at` of `bytes`.
    fn u64(self, bytes: &[u8], at: usize) -> Option<u64> {
        match self {
            ByteOrder::Little => le64(bytes, at),
            ByteOrder::Big => be64(bytes, at),
        }
    }
}

/// One whole block, its two total lengths equal and its fixed fields present. An offset in it
/// counts from its first byte, as the figures of the draft do.
#[derive(Debug, Clone, Copy)]
pub(super) struct Block<'a> {
    /// File offset of the block.
    offset: usize,
    /// All its bytes.
    bytes: &'a [u8],
    /// The byte order of its numbers.
    pub(super) order: ByteOrder,
}

impl<'a> Block<'a> {
    /// The defect `kind`, `code` in the result file, at offset `at` of the block.
    pub(super) fn error(&self, at: usize, kind: PcapngErrorKind, code: Code) -> PcapngError {
        PcapngError {
            // `at` lies in the block and the block in the file, so the sum is at most its length.
            offset: self.offset.saturating_add(at),
            record: None,
            kind,
            code,
        }
    }

    /// The `u16` at `at`; a cut block when the block ends before it.
    pub(super) fn u16(&self, at: usize) -> Result<u16, PcapngError> {
        self.field(self.order.u16(self.bytes, at))
    }

    /// The `u32` at `at`; a cut block when the block ends before it.
    pub(super) fn u32(&self, at: usize) -> Result<u32, PcapngError> {
        self.field(self.order.u32(self.bytes, at))
    }

    /// The `u64` at `at`; a cut block when the block ends before it.
    pub(super) fn u64(&self, at: usize) -> Result<u64, PcapngError> {
        self.field(self.order.u64(self.bytes, at))
    }

    fn field<T>(&self, value: Option<T>) -> Result<T, PcapngError> {
        value.ok_or_else(|| self.error(0, PcapngErrorKind::CutBlock, Code::Cap020))
    }

    /// The bytes from `at` to the last total length; none when that comes first.
    pub(super) fn body_from(&self, at: usize) -> &'a [u8] {
        let end = self.bytes.len().saturating_sub(LAST_LENGTH_LEN);
        self.bytes.get(at..end).unwrap_or_default()
    }
}

/// A walk over the blocks of a file, each taken whole and by its expected type.
pub(super) struct Walk<'a> {
    file: &'a [u8],
    order: ByteOrder,
    /// File offset of the next block.
    at: usize,
    /// The number of blocks taken.
    taken: usize,
}

impl<'a> Walk<'a> {
    /// Begins at the Section Header Block of `file`, whose byte-order magic gives the byte order.
    pub(super) fn new(file: &'a [u8]) -> Result<Self, PcapngError> {
        let mut walk = Walk {
            file,
            order: ByteOrder::Big,
            at: 0,
            taken: 0,
        };
        let found = walk.next_type()?;
        if found != SECTION.code {
            return Err(walk.error(0, PcapngErrorKind::BlockType(found), Code::Cap001));
        }
        let magic = ByteOrder::Big.u32(file, AT_MAGIC);
        let magic = magic.ok_or_else(|| walk.cut())?;
        if magic == MAGIC.swap_bytes() {
            walk.order = ByteOrder::Little;
        } else if magic != MAGIC {
            let kind = PcapngErrorKind::ByteOrderMagic(magic);
            return Err(walk.error(AT_MAGIC, kind, Code::Cap003));
        }
        Ok(walk)
    }

    /// The type of the next block.
    pub(super) fn next_type(&self) -> Result<u32, PcapngError> {
        let rest = self.rest();
        if rest.is_empty() {
            let code = match self.taken {
                0 => Code::Cap001,
                1 => Code::Cap006,
                _ => Code::Cap016,
            };
            return Err(self.error(0, PcapngErrorKind::MissingBlock, code));
        }
        self.order.u32(rest, 0).ok_or_else(|| self.cut())
    }

    /// Takes the next block, which has to be one of `form`.
    ///
    /// Implements: TOR-TXCAP-102
    pub(super) fn block(&mut self, form: &BlockForm) -> Result<Block<'a>, PcapngError> {
        let found = self.next_type()?;
        if found != form.code {
            let code = match (self.taken, found) {
                (0, _) => Code::Cap001,
                (1, _) => Code::Cap006,
                (_, code) if code == SECTION.code => Code::Cap002,
                (_, code) if code == INTERFACE.code => Code::Cap007,
                _ => Code::Cap013,
            };
            return Err(self.error(0, PcapngErrorKind::BlockType(found), code));
        }
        let cut = self.cut();
        let rest = self.rest();
        let first = self.order.u32(rest, AT_LENGTH).ok_or(cut)?;
        let len = usize::try_from(first).map_err(|_| cut)?;
        // The sum of two small constants.
        let least = EMPTY_BLOCK_LEN.saturating_add(form.fixed_len);
        if len < least || !len.is_multiple_of(ALIGNMENT) {
            let code = if len.is_multiple_of(ALIGNMENT) {
                Code::Cap020
            } else {
                Code::Cap018
            };
            return Err(self.error(AT_LENGTH, PcapngErrorKind::BlockLength(first), code));
        }
        let bytes = rest.get(..len).ok_or(cut)?;
        // The block holds at least its two total lengths.
        let at_last = len.saturating_sub(LAST_LENGTH_LEN);
        let last = self.order.u32(bytes, at_last).ok_or(cut)?;
        if first != last {
            let kind = PcapngErrorKind::BlockLengths { first, last };
            return Err(self.error(AT_LENGTH, kind, Code::Cap017));
        }
        let block = Block {
            offset: self.at,
            bytes,
            order: self.order,
        };
        // The block lies in the file, so its end is at most the length of the file.
        self.at = self.at.saturating_add(len);
        self.taken = self.taken.saturating_add(1);
        Ok(block)
    }

    /// The bytes after the blocks taken so far.
    pub(super) fn rest(&self) -> &'a [u8] {
        self.file.get(self.at..).unwrap_or_default()
    }

    /// The defect of a next block that runs past the end of the file.
    fn cut(&self) -> PcapngError {
        self.error(0, PcapngErrorKind::CutBlock, Code::Cap019)
    }

    /// The defect `kind`, `code` in the result file, at offset `at` of the next block.
    fn error(&self, at: usize, kind: PcapngErrorKind, code: Code) -> PcapngError {
        PcapngError {
            // `at` is the offset of a field in a block header, `self.at` at most the file's length.
            offset: self.at.saturating_add(at),
            record: None,
            kind,
            code,
        }
    }
}
