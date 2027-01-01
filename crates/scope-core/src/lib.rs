// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Core of softes664-scope: frame parsing, table of format version 5 or 6, console log, wire time, the run
//! model, the analyzer's result file and its schedule over a channel, search queries and the view
//! index math.
//!
//! No file I/O and no GUI live here.

#![warn(missing_docs)]

pub mod console;
pub mod frame;
pub mod judgement;
pub mod layer;
pub mod layout;
pub mod model;
pub mod pick;
pub mod query;
mod summary;
pub mod table;
pub mod text;
pub mod view;
pub mod wire;

#[cfg(test)]
mod test_util;
