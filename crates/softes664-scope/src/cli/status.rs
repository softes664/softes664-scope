// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `status`: whether the agent captures anything or holds a reservation, for people and for the
//! tools that switch the capture machine off. One line per capture and per reservation, or `free`.
//! Exit status 0: free; 3: something is captured, reserved or not put back yet; 1: the agent was
//! not reached. Only 0 means free. A copy that is being fetched does not count: cut, it leaves the
//! agent's file whole.

// They panic when the output is gone.
#![deny(clippy::print_stdout, clippy::print_stderr)]

use std::io::{self, Write as _};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use crate::remote::address::Address;
use crate::remote::client::{Session, Status, Timeouts};

/// The address of the agent on this machine, where `status` and `reserve` run by default.
pub const DEFAULT_HOST: &str = "unix:///run/softes664-scope/agent.sock";

/// Exit status when something is captured, reserved or not put back yet.
const BUSY: u8 = 3;

/// Arguments of `status`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// Address of the agent: `unix:///path/agent.sock`, or
    /// `ssh://[user@]host[:port][/path/agent.sock]` through ssh.
    #[arg(long, value_name = "ADDR", value_parser = Address::parse, default_value = DEFAULT_HOST)]
    pub host: Address,
}

pub fn run(a: &Args) -> ExitCode {
    let status = Session::open(&a.host, Timeouts::default(), &AtomicBool::new(false))
        .and_then(|mut s| s.status(None));
    match status {
        Ok(status) => {
            let lines = lines(&status);
            let free = lines.is_empty();
            let text = if free {
                "free".into()
            } else {
                lines.join("\n")
            };
            let _ = writeln!(io::stdout(), "{text}");
            if free {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(BUSY)
            }
        }
        Err(e) => {
            elog!("softes664-scope status: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A line per capture (`es-1: capture NAME, 12 s`) and per reservation (`es-1, es-2: reserved by
/// WHO: WHY (ID, 61 s)`, with `, connection lost` when its holder is gone and may come back), the
/// captures first; last one per End System whose cards are not put back yet, which is not free either.
fn lines(status: &Status) -> Vec<String> {
    let captures = status.captures.iter().map(|c| {
        let secs = c.elapsed_ms / 1000;
        format!("{}: capture {}, {secs} s", c.end_system, c.capture)
    });
    let reservations = status.reservations.iter().map(|r| {
        let secs = r.held_ms / 1000;
        let (who, why, id) = (&r.who, &r.why, &r.id);
        let end_systems = r.end_systems.join(", ");
        let lost = if r.lost { ", connection lost" } else { "" };
        format!("{end_systems}: reserved by {who}: {why} ({id}, {secs} s{lost})")
    });
    let owed = status.owed.iter();
    let owed = owed.map(|o| format!("{}: {}", o.end_system, o.why));
    captures.chain(reservations).chain(owed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::address::DEFAULT_SOCKET;
    use crate::remote::proto::{Owed, Reservation, Running};

    #[test]
    fn the_default_host_is_the_agents_socket() {
        let Address::Unix(path) = Address::parse(DEFAULT_HOST).unwrap() else {
            panic!("not a unix address")
        };
        assert_eq!(path, std::path::Path::new(DEFAULT_SOCKET));
    }

    #[test]
    fn a_line_per_capture_and_per_reservation() {
        let empty = Status {
            captures: Vec::new(),
            last: Vec::new(),
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        };
        assert_eq!(lines(&empty), Vec::<String>::new());
        let status = Status {
            captures: vec![Running {
                capture: "x".into(),
                end_system: "es-1".into(),
                ports: vec!["cap0".into()],
                elapsed_ms: 12_900,
                frames: [].into(),
                size: 0,
                max_mb: 2000,
                errors: Vec::new(),
            }],
            reservations: vec![
                Reservation {
                    id: "5f3a91c2-1".into(),
                    end_systems: vec!["es-1".into(), "es-2".into()],
                    who: "deploy".into(),
                    why: "new agent version".into(),
                    held_ms: 61_000,
                    lost: false,
                },
                Reservation {
                    id: "5f3a91c2-2".into(),
                    end_systems: vec!["es-3".into()],
                    who: "alice@laptop".into(),
                    why: "board test".into(),
                    held_ms: 5_000,
                    lost: true,
                },
            ],
            max_capture_mb: 2000,
            owed: vec![Owed {
                end_system: "es-4".into(),
                why: "its cards are not put back yet".into(),
            }],
            ..empty
        };
        assert_eq!(
            lines(&status),
            [
                "es-1: capture x, 12 s",
                "es-1, es-2: reserved by deploy: new agent version (5f3a91c2-1, 61 s)",
                "es-3: reserved by alice@laptop: board test (5f3a91c2-2, 5 s, connection lost)",
                "es-4: its cards are not put back yet",
            ]
        );
    }
}
