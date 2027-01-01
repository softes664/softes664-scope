// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The traffic sender of softes664: it sends prepared traffic files out of one or two network ports,
//! each frame at its time by the clock of the card (TOR-CAPAG-038 to 045).
//!
//! It runs as long as one caller is connected, with the connection as its input and output: it reads
//! a request ([`request`]), looks at everything that can refuse it before it changes anything
//! ([`refuse`]) and answers in JSON lines ([`proto`]). What it asks of the system is the trait
//! [`host::Host`]. [`mod@run`] does what was asked for in its order: [`port`] makes the settings of a
//! port, [`clocks`] reads the clocks of the cards against that of the machine and looks at the links, and
//! [`mod@send`] hands the frames over.
//!
//! Every setting is noted in a file before it is made ([`notes`]), so that [`put_back`] can put it
//! back also when the program that made it was killed.

#![warn(missing_docs)]

pub mod clocks;
pub mod cores;
pub mod count;
pub mod host;
pub mod kernel;
pub mod launch;
pub mod locks;
pub mod notes;
pub mod port;
pub mod proto;
pub mod put_back;
pub mod refuse;
pub mod request;
pub mod run;
pub mod send;
pub mod serve;
#[cfg(test)]
mod sim;
#[cfg(target_os = "linux")]
pub mod sys;
