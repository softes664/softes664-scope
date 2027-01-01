// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The decoders of softes664-scope: the frames of an End System and its configuration table, with
//! the predicates and numbers read from them and the rules between the records of a table.
//!
//! Input is taken strictly: a frame is read as far as its bytes go and no further, and a table with
//! a typed diagnostic, with its place, for each departure from the format; [`table::read`], for the
//! viewer, is the one exception. The crate has no dependency, reads no file, clock, environment or
//! network, keeps its collections in input order and never ends abnormally on its input: every read
//! is checked, and every arithmetic step on an input value is checked or saturates where the value
//! cannot reach the bound (each such step says why); no `as` conversion changes a value.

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

pub mod bytes;
pub mod crc;
pub mod frame;
pub mod jitter;
pub mod rules;
pub mod table;

#[cfg(test)]
#[expect(
    dead_code,
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes and stamps of a sample; a unit test needs no stamp"
)]
#[path = "../tests/common/mod.rs"]
mod common;
#[cfg(test)]
mod test_util;
