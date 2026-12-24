// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the tests: the reader of the classic pcap file the `tx_100` sample is kept in. It
//! uses nothing of the crate, so the unit tests can take it in too.

/// One record of a classic pcap file.
#[derive(Debug, Clone, Copy)]
pub struct ClassicRecord<'a> {
    /// Its stamp, ns.
    pub stamp_ns: u64,
    /// The bytes of its frame.
    pub data: &'a [u8],
}

/// The records of the classic pcap file `pcap`, which has to be written as `tx_100.pcap` is:
/// little-endian, ns stamps, every frame whole. A file header of 24 bytes, then per record its
/// seconds, ns, captured and original length (32 bits each) and its data (draft-ietf-opsawg-pcap,
/// sections 4 and 5).
pub fn classic_records(pcap: &[u8]) -> Vec<ClassicRecord<'_>> {
    let word = |at: usize| u32::from_le_bytes(pcap[at..at + 4].try_into().unwrap());
    assert_eq!(word(0), 0xA1B2_3C4D, "a little-endian file of ns stamps");
    let mut out = Vec::new();
    let mut at = 24;
    while at < pcap.len() {
        let captured = word(at + 8);
        assert_eq!(captured, word(at + 12), "the record at byte {at} is whole");
        let end = at + 16 + usize::try_from(captured).unwrap();
        out.push(ClassicRecord {
            stamp_ns: u64::from(word(at)) * 1_000_000_000 + u64::from(word(at + 4)),
            data: &pcap[at + 16..end],
        });
        at = end;
    }
    out
}
