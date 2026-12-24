// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Capture files of softes664-scope: the classic pcap reader, our pcapng
//! (reader, incremental writer, custom blocks), the old trio, `open`, synthetic long runs and
//! fault scenarios.

#![warn(missing_docs)]

pub mod blocks;
pub mod open;
pub mod pcap;
pub mod pcapng;
pub mod scenario;
pub mod synth;
pub mod trio;

pub use open::{OpenError, OpenErrorKind, Source, open, read};
