// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A `start` of the agent: its checks, the cards set to its speed and switched on, and the capture
//! started then.

use base64::Engine as _;
use scope_core::model::Meta;
use scope_core::table;

use super::Agent;
use super::capture::{Capture, NotStarted, Plan, now_ns};
use super::owed::Owed;
use super::port_lock::{self, Watch};
use super::ports::{self, Port};
use super::speed::Changed;
use crate::remote::proto::{Event, Recorded, RefusedPort, Start, utc_time};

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

impl NotStarted {
    /// Says it on stderr.
    pub(super) fn log(&self) {
        let port = self.refused.as_ref();
        let port = port.map_or_else(String::new, |p| format!(", port {} cannot record", p.port));
        elog!("agent: not started{port}: {}", self.why);
    }
}

impl Agent {
    /// Runs a `start` and gives its answer. An End System that is reserved by another client or
    /// being captured is refused before its cards are looked at, and so is a port on which a
    /// recorder may still run.
    pub(super) fn start(&mut self, s: &Start) -> Result<Event, NotStarted> {
        let ports = self.chosen_ports(&s.ports)?;
        let end_system = &ports[0].end_system;
        self.may_start(end_system, s.reservation.as_deref())?;
        if let Some(c) = self.captures.of(end_system) {
            return Err(being_captured(end_system, &c.file).into());
        }
        let mut plan = self.plan(s, ports)?;
        let cards = self.cfg.cards.set(&plan.ports, s.speed_mbps)?;
        if let Some(r) = &mut plan.recorded {
            r.steps.cards_set = utc_time(now_ns());
        }
        self.run_id += 1;
        let end_system = plan.end_system.clone();
        let started = Capture::start(
            plan,
            self.run_id,
            &self.cfg,
            &self.given,
            &self.tx,
            &self.rx,
            &mut self.pending,
        );
        let capture = match started {
            Ok(capture) => capture,
            Err(NotStarted { why, refused, left }) => {
                let why = match left {
                    Some(left) => self.owe(Owed {
                        end_system,
                        file: None,
                        why,
                        left: *left,
                        cards,
                    }),
                    None => match cards.put_back() {
                        Ok(()) => why,
                        Err(cards) => format!("{why}; {cards}"),
                    },
                };
                return Err(NotStarted {
                    why,
                    refused,
                    left: None,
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

    /// Checks a `start` of `ports` and turns it into a plan, which holds the locks of the ports. A
    /// port that is not on the machine is refused; one without link is fine: a capture is normally
    /// started before the board is powered.
    fn plan(&self, s: &Start, ports: Vec<Port>) -> Result<Plan, NotStarted> {
        let sysfs = &self.cfg.file.sysfs;
        if let Some(gone) = ports.iter().find(|p| !ports::present(sysfs, &p.name)) {
            return Err(NotStarted {
                why: format!("port {} is not present on the host", gone.name),
                refused: Some(RefusedPort {
                    port: gone.name.clone(),
                    gone: true,
                }),
                left: None,
            });
        }
        self.cfg.cards.check(&ports, s.speed_mbps)?;
        for p in &ports {
            self.port_not_owed(&p.name)?;
        }
        // no MAC (unreadable or malformed `address`): the interface block has none
        let macs = ports.iter().map(|p| ports::mac(sysfs, &p.name)).collect();
        let end_system = ports[0].end_system.clone();
        if s.periods == Some(0) {
            return Err("periods must be at least 1".into());
        }
        let table = table_bytes(s)?;
        let data_dir = &self.cfg.file.data_dir;
        let locks = ports.iter().map(|p| {
            let lock = port_lock::take(data_dir, &p.name)?;
            Ok((lock, Watch::open(data_dir, &p.name)?))
        });
        let locks = locks.collect::<Result<Vec<_>, String>>()?;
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
            end_system,
            meta,
            table,
            pcap: s.pcap,
            recorded: s.recording.then(|| {
                Box::new(Recorded {
                    agent_toml_sha256: self.cfg.file_sha256.clone(),
                    ..Recorded::default()
                })
            }),
            locks,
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
