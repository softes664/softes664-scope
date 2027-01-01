// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Configuration table, format version 5 or 6: the decoder's table ([`scope_decode::table`]).
//! [`parse`] gives the table or the reason why it cannot be read.

pub use scope_decode::table::{
    ACT_TX, DIR_TX, Entry, H_SPEED, NETWORK_A, NETWORK_B, PERIOD_MS, PortDef, Table, TableError,
    VlDef,
};

/// One schedule period, ns.
pub const PERIOD_NS: i64 = PERIOD_MS * 1_000_000;

/// Parses a table of format version 5 or 6 for the viewer.
///
/// Whatever else is wrong in it (header size, total size, CRC, layout, field values, references, an entry
/// outside the period) leaves the table usable: what a table may hold is for the analyzer to say.
///
/// # Errors
/// [`TableError::NotTable`] for a short header or a wrong magic, [`TableError::Version`] for a
/// version other than 5 and 6, [`TableError::Short`] when its VL, port or entry records run
/// past the end.
pub fn parse(b: &[u8]) -> Result<Table, TableError> {
    scope_decode::table::read(b)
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

    /// `tx_100`'s bytes with format version `v` (the CRC does not cover it).
    fn of_version(v: u8) -> Vec<u8> {
        let mut b = TX100.to_vec();
        b[5] = v;
        b
    }

    #[test]
    fn a_table_of_version_5_is_read_as_one_of_version_6() {
        assert_eq!(of_version(6), TX100);
        assert_eq!(parse(&of_version(5)), parse(TX100));
        assert!(parse(TX100).is_ok());
    }

    #[test]
    fn table_is_the_decoded_one() {
        assert_eq!(parse(TX100), Ok(decode(TX100).unwrap().table));
    }

    #[test]
    fn fatal_errors_and_their_texts() {
        assert_eq!(parse(&[]), Err(TableError::NotTable));
        assert_eq!(parse(&TX100[..HEADER_LEN]), Err(TableError::Short));
        for v in [4, 7] {
            assert_eq!(parse(&of_version(v)), Err(TableError::Version(v.into())));
        }
        let texts = [
            (TableError::NotTable, "not a configuration table"),
            (TableError::Version(4), "table format version 4, expected 6"),
            (TableError::Version(7), "table format version 7, expected 6"),
            (TableError::Short, "table shorter than its counts"),
        ];
        for (e, text) in texts {
            assert_eq!(e.to_string(), text);
        }
    }

    #[test]
    fn a_table_with_an_entry_at_any_time_is_read() {
        for time_us in [127_999, 128_000, u32::MAX] {
            let b = entry_at(1, time_us);
            let t = parse(&b).unwrap();
            assert_eq!(t, decode(&b).unwrap().table);
            assert_eq!(t.entries[1].time_us, time_us);
        }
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
