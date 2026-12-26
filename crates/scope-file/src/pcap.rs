// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Classic pcap reader (the old trio's `.pcap`), on the decoder in `decode`, and writer
//! ([`file_header`], [`push_record`]).
//!
//! Magic `0xA1B2C3D4` (us stamps) and `0xA1B23C4D` (ns stamps), either byte order; link type
//! Ethernet (1) only. A record cut by the end of the file gives the records before it and a
//! `FileTruncated` warning (the Python reference raises instead).

use scope_core::model::{RawChannel, Warning, WarningKind};

mod decode;
mod write;

pub use decode::{
    Capture, HEADER_LEN, LINKTYPE_ETHERNET, PcapError, PcapHeader, RECORD_HEADER_LEN, Record,
    decode,
};
pub use write::{RecordError, SNAPLEN, file_header, push_record};

/// Interface name given to the one interface of a classic pcap.
pub const IFACE: &str = "pcap";

/// The records of a classic pcap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pcap {
    /// All records as one interface (`IFACE`, network unknown); stamps in ns.
    pub channel: RawChannel,
    /// `FileTruncated` when the file ends inside a record.
    pub warnings: Vec<Warning>,
}

/// Reads a classic pcap from its bytes.
///
/// # Errors
/// `PcapError` when the file is shorter than its header, has no pcap magic or is not Ethernet.
pub fn read(data: &[u8]) -> Result<Pcap, PcapError> {
    let capture = decode(data)?;
    let mut channel = RawChannel::new(IFACE, None);
    for r in &capture.records {
        channel.push(r.stamp_ns, r.data);
    }
    let mut warnings = Vec::new();
    if capture.truncated {
        let frames = capture.records.len() as u64;
        warnings.push(Warning::run(WarningKind::FileTruncated { frames }));
    }
    Ok(Pcap { channel, warnings })
}
