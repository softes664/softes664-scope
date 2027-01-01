// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Capture files of softes664-scope: the recordings of a capture as they lie in their folder, the
//! classic pcap reader, our pcapng
//! (reader, incremental writer, custom blocks), the old trio, `open`, synthetic long runs, fault
//! scenarios and the traffic file that a sender plays.

#![warn(missing_docs)]

pub mod blocks;
pub mod capture;
pub mod open;
pub mod pcap;
pub mod pcapng;
pub mod results;
pub mod scenario;
mod sum;
pub mod synth;
pub mod traffic;
pub mod trio;

#[cfg(test)]
#[path = "../tests/common/table.rs"]
mod test_table;

pub use open::{OpenError, OpenErrorKind, Source, open, read};
