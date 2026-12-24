// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The End Systems and their channels among the ports the agent lists.

use crate::remote::proto::{Network, PortInfo};

/// The End Systems of `ports`, each once, in the order of the agent's configuration.
#[must_use]
pub fn end_systems(ports: &[PortInfo]) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for p in ports {
        if !names.contains(&p.end_system.as_str()) {
            names.push(&p.end_system);
        }
    }
    names
}

/// The ports of the End System `name`, channel A before B.
#[must_use]
pub fn ports_of<'a>(ports: &'a [PortInfo], name: &str) -> Vec<&'a PortInfo> {
    [Network::A, Network::B]
        .into_iter()
        .flat_map(|net| {
            ports
                .iter()
                .filter(move |p| p.end_system == name && p.network == net)
        })
        .collect()
}
