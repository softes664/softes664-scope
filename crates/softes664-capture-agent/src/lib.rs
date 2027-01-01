// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The capture recorder of softes664: it records the frames received on one network interface into
//! one pcapng file for the capture analyzer (TOR-CAPAG).
//!
//! What it takes from outside is its request, its configuration file, the frames and the facts of
//! the system; `allowed.txt` lists every crate, system function and system module it uses. No
//! input ends it abnormally: every read is checked, and so is every arithmetic step on a value
//! from outside. Its three ends and their exit statuses are in [`ends`].

#![deny(unsafe_code)]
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
    clippy::cast_sign_loss,
    clippy::undocumented_unsafe_blocks
)]
#![warn(missing_docs)]

pub mod card;
pub mod clock;
pub mod config;
pub mod damage;
pub mod driver;
pub mod drops;
pub mod ends;
pub mod environment;
pub mod ethtool;
pub mod losses;
mod native;
pub mod netlink;
pub mod output;
pub mod pcapng;
pub mod ptp;
pub mod readings;
pub mod record;
pub mod request;
pub mod settings;
pub mod setup;
pub mod setup_line;
pub mod sha256;
pub mod slots;
pub mod sys;
pub mod sysfs;
pub mod system;

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times and counters of the simulated host"
)]
mod sim;
#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the random numbers"
)]
mod test_util;
