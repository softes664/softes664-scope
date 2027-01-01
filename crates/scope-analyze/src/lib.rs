// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The capture analyzer of softes664-scope: the strict decoder of a capture, the rules and limits
//! of a table, the checks of a run and the comparison of the captures of both networks.
//!
//! Its frames and tables are read by `scope_decode`, its only dependency. The crate reads no clock,
//! environment or network, keeps its collections in input order and never ends abnormally on its
//! input: every read is checked, and every arithmetic step on an input value is checked or
//! saturates where the value cannot reach the bound (each such step says why); no `as` conversion
//! changes a value.

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
#![warn(missing_docs)]

pub mod checks;
pub mod cli;
pub mod compare;
pub mod host;
pub mod inputs;
pub mod limits;
pub mod out;
pub mod pcapng;
pub mod result;
pub mod rules;
pub mod run;
pub mod sha256;
pub mod word;

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes and stamps of the captures it builds"
)]
#[path = "../tests/common/pcapng.rs"]
mod agent_capture;
#[cfg(test)]
#[path = "../tests/common/result_form.rs"]
mod form;

/// Parts per billion in one.
const PPB_IN_ONE: i64 = 1_000_000_000;
/// Nanoseconds in a microsecond.
const NS_PER_US: i64 = 1000;
