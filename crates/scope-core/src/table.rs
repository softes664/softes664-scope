// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Configuration table, format version 5: the decoder's table ([`scope_decode::table`])
//! with the viewer's error. [`parse`] gives the table or the one reason the viewer cannot use it.

use std::fmt;

use scope_decode::table::{TableDiagnostic, TableDiagnosticKind, TablePlace, decode_first_of};

pub use scope_decode::table::{
    ACT_TX, DIR_TX, DST_MULTICAST, DST_UNICAST, Entry, H_SPEED, MODE_SAP, NETWORK_A, NETWORK_B,
    PERIOD_MS, PortDef, Table, TableError as FormatError, VERSION, VlDef, check_head,
};

/// Why the viewer cannot use a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    /// The decoder cannot read it.
    Format(FormatError),
    /// Schedule entry `entry` is at `time_us`, not inside the 128 ms period.
    EntryTime {
        /// Index of the entry.
        entry: usize,
        /// Its time, us.
        time_us: u32,
    },
}

impl From<FormatError> for TableError {
    fn from(e: FormatError) -> Self {
        Self::Format(e)
    }
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(e) => e.fmt(f),
            Self::EntryTime { entry, time_us } => write!(
                f,
                "table entry {entry} at {time_us} us is outside the {PERIOD_MS} ms period"
            ),
        }
    }
}

impl std::error::Error for TableError {}

/// Parses a table of format version [`VERSION`] for the viewer.
///
/// The decoder's other diagnostics (header size, total size, CRC, layout, field values,
/// references) leave the table usable.
///
/// # Errors
/// [`FormatError::NotTable`] for a short header or a wrong magic, [`FormatError::Version`] for a
/// version other than [`VERSION`], [`FormatError::Short`] when its VL, port or entry records run
/// past the end, [`TableError::EntryTime`] for the first schedule entry at or after 128 ms (the
/// slot match takes every entry to lie inside one period).
pub fn parse(b: &[u8]) -> Result<Table, TableError> {
    // The others are not kept: a damaged table may have several in each of millions of entries.
    let d = decode_first_of(b, |g| matches!(g.kind, TableDiagnosticKind::EntryTime(_)))?;
    if let Some(&TableDiagnostic {
        place: TablePlace::Entry(entry),
        kind: TableDiagnosticKind::EntryTime(time_us),
    }) = d.diagnostics.first()
    {
        return Err(TableError::EntryTime {
            entry: usize::try_from(entry).unwrap_or(usize::MAX),
            time_us,
        });
    }
    Ok(d.table)
}

#[cfg(test)]
mod tests {
    use scope_decode::table::{ENTRY_LEN, HEADER_LEN, decode};

    use super::*;

    const TX100: &[u8] = include_bytes!("../../../tests/data/tx_100.table.bin");
    /// Offset of `tx_100`'s schedule entries.
    const ENTRIES: usize = 0x118;

    /// `tx_100`'s bytes with schedule entry `i` at `time_us` (its CRC not written again).
    fn entry_at(i: usize, time_us: u32) -> Vec<u8> {
        let at = ENTRIES + ENTRY_LEN * i;
        let mut b = TX100.to_vec();
        b[at..at + 4].copy_from_slice(&time_us.to_be_bytes());
        b
    }

    #[test]
    fn table_is_the_decoded_one() {
        assert_eq!(parse(TX100), Ok(decode(TX100).unwrap().table));
    }

    #[test]
    fn fatal_errors_and_their_texts() {
        assert_eq!(parse(&[]), Err(FormatError::NotTable.into()));
        assert_eq!(parse(&TX100[..HEADER_LEN]), Err(FormatError::Short.into()));
        let mut b = TX100.to_vec();
        b[5] = 4;
        assert_eq!(parse(&b), Err(FormatError::Version(4).into()));
        let texts = [
            (FormatError::NotTable, "not a configuration table"),
            (
                FormatError::Version(4),
                "table format version 4, expected 5",
            ),
            (FormatError::Short, "table shorter than its counts"),
        ];
        for (e, text) in texts {
            assert_eq!(TableError::from(e).to_string(), text);
        }
    }

    #[test]
    fn entry_outside_the_period_is_fatal() {
        let e = TableError::EntryTime {
            entry: 1,
            time_us: 128_000,
        };
        assert_eq!(parse(&entry_at(1, 128_000)), Err(e));
        assert_eq!(
            e.to_string(),
            "table entry 1 at 128000 us is outside the 128 ms period"
        );
        // the first of two, in a table with a wrong TTL and a reserved byte set in each entry
        let mut b = entry_at(1, 130_000);
        b[46] = 0;
        for entry in b[ENTRIES..].as_chunks_mut::<ENTRY_LEN>().0 {
            entry[7] = 1;
        }
        let at = ENTRIES + ENTRY_LEN * 4;
        b[at..at + 4].copy_from_slice(&129_000u32.to_be_bytes());
        assert!(matches!(
            parse(&b),
            Err(TableError::EntryTime { entry: 1, .. })
        ));
    }

    #[test]
    fn other_diagnostics_leave_the_table_usable() {
        // a wrong CRC (the edit is not covered by a new one) and an RX entry naming VL index 3
        let mut b = entry_at(1, 127_999);
        let at = ENTRIES + ENTRY_LEN + 4;
        b[at..at + 2].copy_from_slice(&3u16.to_be_bytes());
        let d = decode(&b).unwrap();
        assert_eq!(d.diagnostics.len(), 2, "{:?}", d.diagnostics);
        let t = parse(&b).unwrap();
        assert_eq!(t, d.table);
        assert_eq!(t.entries[1].time_us, 127_999);
    }
}
