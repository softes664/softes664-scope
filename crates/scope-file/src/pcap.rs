// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Classic pcap reader (the old trio's `.pcap`), on the decoder in `decode`.
//!
//! Magic `0xA1B2C3D4` (us stamps) and `0xA1B23C4D` (ns stamps), either byte order; link type
//! Ethernet (1) only. A record cut by the end of the file gives the records before it and a
//! `FileTruncated` warning (the Python reference raises instead).

use scope_core::model::{RawChannel, Warning, WarningKind};

mod decode;

pub use decode::{
    Capture, HEADER_LEN, LINKTYPE_ETHERNET, PcapError, PcapHeader, RECORD_HEADER_LEN, Record,
    decode,
};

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

/// Incremental reader of a classic pcap byte stream (tcpdump's `-w -` output).
///
/// Unlike [`read`], it does not judge the stamp precision or the link type: it exposes them in
/// [`stream::Header`], and the caller (the capture agent) refuses what it cannot use.
pub mod stream {
    use std::fmt;
    use std::io::{self, Read};

    use super::decode::{decode_header, decode_record_header};
    use super::{HEADER_LEN, PcapError, RECORD_HEADER_LEN};

    /// The global header of the stream (`nanos`, `big_endian`, `snaplen`, `linktype` and the
    /// rest of the file header).
    pub use super::PcapHeader as Header;

    /// One record of the stream.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Record {
        /// Stamp in ns since the epoch.
        pub stamp_ns: i64,
        /// Length of the frame on the wire.
        pub orig_len: u32,
        /// The captured bytes.
        pub data: Vec<u8>,
    }

    /// Why the stream cannot be read further.
    #[derive(Debug)]
    pub enum StreamError {
        /// The stream ended inside the 24-byte global header.
        Short,
        /// The first 4 bytes are no pcap magic (either byte order).
        Magic(u32),
        /// The stream ended inside a record, after `records` whole records.
        Truncated {
            /// Whole records read.
            records: u64,
        },
        /// The underlying reader failed (or, kind `InvalidData`, a header error of the decoder
        /// other than these).
        Io(io::Error),
    }

    impl fmt::Display for StreamError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Short => write!(f, "pcap stream ended inside its 24-byte header"),
                Self::Magic(m) => write!(f, "not a pcap stream (magic 0x{m:08x})"),
                Self::Truncated { records } => {
                    write!(
                        f,
                        "pcap stream ended inside a record after {records} records"
                    )
                }
                Self::Io(e) => write!(f, "reading the pcap stream: {e}"),
            }
        }
    }

    impl std::error::Error for StreamError {}

    /// Reads records from a classic pcap stream, one at a time.
    pub struct Reader<R: Read> {
        inner: R,
        header: Header,
        records: u64,
    }

    impl<R: Read> Reader<R> {
        /// Reads the global header.
        ///
        /// # Errors
        /// `Short` when the stream ends inside the header, `Magic` without a pcap magic, `Io`.
        pub fn new(mut inner: R) -> Result<Self, StreamError> {
            let mut head = [0u8; HEADER_LEN];
            if fill(&mut inner, &mut head)? < HEADER_LEN {
                return Err(StreamError::Short);
            }
            // The header step judges no link type today; should it, its error keeps its own text.
            let header = decode_header(&head).map_err(|e| match e {
                PcapError::Magic(m) => StreamError::Magic(m),
                PcapError::Short => StreamError::Short,
                PcapError::LinkType(_) => {
                    StreamError::Io(io::Error::new(io::ErrorKind::InvalidData, e))
                }
            })?;
            Ok(Self {
                inner,
                header,
                records: 0,
            })
        }

        /// The global header.
        #[must_use]
        pub fn header(&self) -> &Header {
            &self.header
        }

        /// The next record; `None` at the end of the stream on a record boundary.
        ///
        /// # Errors
        /// `Truncated` when the stream ends inside a record, `Io`.
        pub fn next_record(&mut self) -> Result<Option<Record>, StreamError> {
            let truncated = StreamError::Truncated {
                records: self.records,
            };
            let mut head = [0u8; RECORD_HEADER_LEN];
            match fill(&mut self.inner, &mut head)? {
                0 => return Ok(None),
                RECORD_HEADER_LEN => {}
                _ => return Err(truncated),
            }
            let Some(rh) = decode_record_header(&self.header, &head) else {
                return Err(truncated);
            };
            let caplen = u64::from(rh.caplen);
            // `take` + `read_to_end` grows the buffer with the data actually read, so a corrupt
            // caplen does not allocate gigabytes up front.
            let mut data = Vec::new();
            let got = (&mut self.inner)
                .take(caplen)
                .read_to_end(&mut data)
                .map_err(StreamError::Io)?;
            if (got as u64) < caplen {
                return Err(truncated);
            }
            self.records += 1;
            Ok(Some(Record {
                stamp_ns: rh.stamp_ns(self.header.nanos),
                orig_len: rh.origlen,
                data,
            }))
        }
    }

    /// Reads until `buf` is full or the stream ends; returns the bytes read.
    fn fill<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize, StreamError> {
        let mut n = 0;
        while n < buf.len() {
            match r.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(StreamError::Io(e)),
            }
        }
        Ok(n)
    }
}
