// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rules between the records of a configuration table (TOR-TXCAP-096, 097), from the library:
//! [`scope_decode::rules`] says which they are. The tests here hold each of them.

pub use scope_decode::rules::{EntryGap, RuleDiagnostic, RuleKind, entry_gaps, rules};

#[cfg(test)]
mod tests;
