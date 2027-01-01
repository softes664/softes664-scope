// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A `start` of the agent: its checks, the cards set to its speed and switched on, and the capture
//! started then.

use scope_file::capture::{FORMAT, Note};
use softes664_traffic_sender::locks::RunFolder;

use super::Agent;
use super::capture::{Capture, NotStarted, Plan, now_ns};
use super::owed::{self, Owed};
use super::port_lock::{self, Watch};
use super::ports::{self, Port};
use super::speed::Changed;
use crate::remote::proto::{Event, Finished, RefusedPort, Start, utc_time};

/// A running capture and the cards it has changed. They are put back when this is dropped, after
/// the capture.
pub(super) struct Run {
    pub capture: Capture,
    pub cards: Changed,
    /// The reservation it was started in; it ends with it.
    pub reservation: Option<String>,
}

/// The refusal of a `start` or `reserve` of `end_system`, which the capture `name` captures.
pub(super) fn being_captured(end_system: &str, name: &str) -> String {
    format!("End System {end_system} is being captured ({name}); stop it first")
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
    /// Runs a `start` and gives its answer. An End System that is reserved by another client,
    /// being captured, or whose cards are still to be put back is refused before its cards are
    /// looked at.
    pub(super) fn start(&mut self, s: &Start) -> Result<Event, NotStarted> {
        let ports = self.chosen_ports(&s.ports)?;
        let end_system = &ports[0].end_system;
        self.may_start(end_system, s.reservation.as_deref())?;
        if let Some(c) = self.captures.of(end_system) {
            return Err(being_captured(end_system, &c.name).into());
        }
        // also on a free channel: the result of that capture would lose its place in `last`
        owed::not_owed(&self.owed, end_system)?;
        let mut plan = self.plan(s, ports)?;
        let cards = self.cfg.cards.set(&plan.ports, s.speed_mbps)?;
        plan.note.cards_set = utc_time(now_ns());
        self.run_id += 1;
        let end_system = plan.note.end_system.clone();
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
            Err(failed) => {
                let Finished { cards, waits, .. } = self.settle_or_owe(Owed {
                    finished: Finished {
                        end_system,
                        ..Finished::default()
                    },
                    left: *failed.left,
                    cards,
                });
                return Err(NotStarted {
                    why: waits.map_or(failed.why.clone(), |w| format!("{}; {w}", failed.why)),
                    refused: failed.refused,
                    cards,
                    ..NotStarted::default()
                });
            }
        };
        let name = capture.name.clone();
        self.given.insert(name.clone());
        self.captures.add(Run {
            capture,
            cards,
            reservation: s.reservation.clone(),
        });
        Ok(Event::Started { capture: name })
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
                ..NotStarted::default()
            });
        }
        self.cfg.cards.check(&ports, s.speed_mbps)?;
        let data_dir = &self.cfg.file.data_dir;
        let sender = RunFolder::new(self.cfg.file.sender_run.clone());
        let locks = ports.iter().map(|p| {
            let lock = port_lock::take(data_dir, &p.name)?;
            // The traffic sender marks a port and then looks at this lock: of two that begin at once
            // one refuses.
            port_lock::not_sent_on(&sender, &p.name)?;
            Ok((lock, Watch::open(data_dir, &p.name)?))
        });
        let locks = locks.collect::<Result<Vec<_>, String>>()?;
        Ok(Plan {
            note: Box::new(Note {
                format: FORMAT,
                agent: env!("CARGO_PKG_VERSION").into(),
                end_system: ports[0].end_system.clone(),
                speed_mbps: s.speed_mbps,
                ports: Vec::new(),
                clocks: None,
                cards_set: String::new(),
                cards_back: None,
                reached_max_mb: None,
                agent_toml_sha256: self.cfg.file_sha256.clone(),
            }),
            ports,
            max_mb: s.max_mb.unwrap_or(self.cfg.file.max_capture_mb).get(),
            locks,
        })
    }
}
