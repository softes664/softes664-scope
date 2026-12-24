// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A `start` of the agent: its checks, the cards set to its speed and switched on, and the capture
//! started then.

use base64::Engine as _;
use scope_core::model::Meta;
use scope_core::table;

use super::capture::{Capture, Plan};
use super::ports::{self, Port};
use super::speed::Changed;
use super::{Agent, tcpdump};
use crate::remote::proto::{Event, Start};

/// A running capture and the cards it has changed. They are put back when this is dropped, after
/// the capture.
pub(super) struct Run {
    pub capture: Capture,
    pub cards: Changed,
    /// The reservation it was started in; it ends with it.
    pub reservation: Option<String>,
}

/// The refusal of a `start` or `reserve` of `end_system`, which the capture `file` captures.
pub(super) fn being_captured(end_system: &str, file: &str) -> String {
    format!("End System {end_system} is being captured ({file}); stop it first")
}

impl Agent {
    /// Runs a `start` and gives its answer. An End System that is reserved by another client or
    /// being captured is refused before its cards are looked at.
    pub(super) fn start(&mut self, s: &Start) -> Result<Event, String> {
        let ports = self.chosen_ports(&s.ports)?;
        let end_system = &ports[0].end_system;
        self.may_start(end_system, s.reservation.as_deref())?;
        if let Some(c) = self.captures.of(end_system) {
            return Err(being_captured(end_system, &c.file));
        }
        let plan = self.plan(s, ports)?;
        let cards = self.cfg.cards.set(&plan.ports, s.speed_mbps)?;
        self.run_id += 1;
        let started = Capture::start(
            &plan,
            self.run_id,
            &self.cfg,
            &self.given,
            &self.tx,
            &self.rx,
            &mut self.pending,
        );
        let capture = match started {
            Ok(capture) => capture,
            Err(e) => {
                return Err(match cards.put_back() {
                    Ok(()) => e,
                    Err(cards) => format!("{e}; {cards}"),
                });
            }
        };
        let file = capture.file.clone();
        self.given.insert(file.clone());
        self.captures.add(Run {
            capture,
            cards,
            reservation: s.reservation.clone(),
        });
        Ok(Event::Started { file })
    }

    /// The ports `names`: known, each once, and of one End System; at least one.
    fn chosen_ports(&self, names: &[String]) -> Result<Vec<Port>, String> {
        let mut ports: Vec<Port> = Vec::new();
        for name in names {
            if ports.iter().any(|p| &p.name == name) {
                return Err(format!("port {name} given twice"));
            }
            let Some(p) = self.cfg.file.ports.iter().find(|p| &p.name == name) else {
                return Err(format!(
                    "port {name} unknown (not in the agent's configuration)"
                ));
            };
            ports.push(p.clone());
        }
        let first = &ports.first().ok_or("no port given")?.end_system;
        if let Some(other) = ports.iter().find(|p| &p.end_system != first) {
            return Err(format!(
                "the ports belong to two End Systems: {first} and {}",
                other.end_system
            ));
        }
        Ok(ports)
    }

    /// Refuses a port the agent cannot capture on: one that is not there, or whose card does not
    /// stamp the frames (no other stamps take the place of the card's). One without link is fine: a
    /// capture is normally started before the board is powered.
    fn check_port(&self, name: &str) -> Result<(), String> {
        if !ports::present(&self.cfg.file.sysfs, name) {
            return Err(format!("port {name} is not present on the host"));
        }
        if !tcpdump::hw_stamps(tcpdump::tstamp_command(&self.cfg.file.tcpdump, name)) {
            return Err(format!(
                "port {name} has no hardware time stamps (tcpdump -J lists no adapter_unsynced)"
            ));
        }
        Ok(())
    }

    /// Checks a `start` of `ports` and turns it into a plan.
    fn plan(&self, s: &Start, ports: Vec<Port>) -> Result<Plan, String> {
        self.cfg.cards.check(&ports, s.speed_mbps)?;
        for p in &ports {
            self.check_port(&p.name)?;
        }
        // no MAC (unreadable or malformed `address`): the interface block has none
        let macs = ports
            .iter()
            .map(|p| ports::mac(&self.cfg.file.sysfs, &p.name))
            .collect();
        let end_system = ports[0].end_system.clone();
        if s.periods == Some(0) {
            return Err("periods must be at least 1".into());
        }
        let table = table_bytes(s)?;
        let meta = Meta {
            board: Some(end_system.clone()),
            note: s.note.clone(),
            speed_mbps: Some(s.speed_mbps),
            periods: s.periods,
            ..Meta::default()
        };
        Ok(Plan {
            ports,
            macs,
            filter: s.filter.clone(),
            end_system,
            meta,
            table,
            pcap: s.pcap,
        })
    }
}

/// The table of a `start`, which must be one of format version 5; `None` without one.
fn table_bytes(s: &Start) -> Result<Option<Vec<u8>>, String> {
    let Some(b64) = &s.table_b64 else {
        return Ok(None);
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("table: bad base64: {e}"))?;
    table::parse(&bytes).map_err(|e| format!("table: {e}"))?;
    Ok(Some(bytes))
}
