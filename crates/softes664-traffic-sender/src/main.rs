// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-traffic-sender`: serves one caller, who is connected to its standard input and output.
//!
//! Exit status of `serve`: 2 after a refusal, else 0, whatever was sent; but 1 when something was not
//! put back, or this program itself has failed after the beginning of the sending. What ended it goes
//! to standard error too. Of `put-back`: 0 when everything is as it was, 1 when something is not. Of
//! both: 2 for wrong arguments.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use softes664_traffic_sender::locks::{RUN_FOLDER, RunFolder};
use softes664_traffic_sender::serve::Installed;

/// Sends prepared traffic files out of network ports, each frame at its time by the clock of the card.
#[derive(Debug, Parser)]
#[command(version)]
enum Arguments {
    /// Serve the one caller that is connected to standard input and output.
    Serve {
        /// The configuration file of the capture recorder: its lines for sending name the cards.
        #[arg(long, value_name = "FILE")]
        config: PathBuf,
        /// The data folder of the capture agent, with the locks of the ports it records on.
        #[arg(long, value_name = "FOLDER")]
        agent_data: PathBuf,
        /// The folder for the notes of what is changed, the lock and the marks of the ports.
        #[arg(long, value_name = "FOLDER", default_value = RUN_FOLDER)]
        run: PathBuf,
        /// The ports that may be sent on.
        #[arg(required = true, value_name = "PORT")]
        ports: Vec<String>,
    },
    /// Put back what a sending has changed, after a program that was killed.
    PutBack {
        /// The folder with the notes of that sending.
        #[arg(long, value_name = "FOLDER", default_value = RUN_FOLDER)]
        run: PathBuf,
    },
}

fn main() -> ExitCode {
    let (status, said) = match Arguments::parse() {
        Arguments::Serve {
            config,
            agent_data,
            run,
            ports,
        } => {
            let run = RunFolder::new(run);
            system::serve(&Installed { config, ports, run }, agent_data)
        }
        Arguments::PutBack { run } => system::put_back(&RunFolder::new(run)),
    };
    // The exit status alone still tells the end when standard error cannot be written.
    let _ = writeln!(std::io::stderr(), "softes664-traffic-sender: {said}");
    ExitCode::from(status)
}

/// The commands on this system; each gives the exit status and the line for standard error.
#[cfg(target_os = "linux")]
mod system {
    use std::io;
    use std::path::PathBuf;

    use softes664_traffic_sender::locks::RunFolder;
    use softes664_traffic_sender::refuse::Refusal;
    use softes664_traffic_sender::request::{Input, WITHIN};
    use softes664_traffic_sender::run::End;
    use softes664_traffic_sender::serve::Installed;
    use softes664_traffic_sender::{put_back, serve, sys::Linux};

    pub(super) fn serve(installed: &Installed, agent_data: PathBuf) -> (u8, String) {
        let mut host = Linux::new(agent_data);
        // A request that nobody can end is not taken.
        if let Err(error) = host.heed_signals() {
            return (1, error.to_string());
        }
        let input = Input::new(io::stdin());
        let end = serve::serve(input, &mut io::stdout(), installed, &mut host, WITHIN);
        (status(&end), said(&end))
    }

    fn status(end: &End) -> u8 {
        let has_failed = end.begun && matches!(end.why, Some(Refusal::Failed(_)));
        if has_failed || !end.left.is_empty() {
            1
        } else if end.begun || end.why.is_none() {
            0
        } else {
            2
        }
    }

    fn said(end: &End) -> String {
        let mut said = if end.begun { "ended" } else { "nothing sent" }.to_owned();
        if let Some(why) = &end.why {
            said = format!("{said}: {why}");
        }
        if !end.left.is_empty() {
            said = format!("{said}; not put back: {}", end.left.join("; "));
        }
        said
    }

    pub(super) fn put_back(run: &RunFolder) -> (u8, String) {
        let lock = match run.lock() {
            Ok(Some(lock)) => lock,
            Ok(None) => return (1, "a sending or another put-back runs".to_owned()),
            Err(error) => return (1, error.to_string()),
        };
        // Nothing here looks at the agent: a port with notes is marked, and the agent leaves it alone.
        let mut host = Linux::new(PathBuf::new());
        let outcome = put_back::put_back(run, &mut host);
        drop(lock);
        match outcome {
            Ok(outcome) if outcome.left.is_empty() && outcome.gone.is_empty() => {
                (0, "everything is as it was".to_owned())
            }
            Ok(outcome) if outcome.left.is_empty() => {
                let gone = outcome.gone.join(" and ");
                (
                    0,
                    format!("everything is as it was; no longer there: {gone}"),
                )
            }
            Ok(outcome) => (1, format!("not put back: {}", outcome.left.join("; "))),
            Err(error) => (1, format!("not put back: {error}")),
        }
    }
}

/// Another system has no such ports.
#[cfg(not(target_os = "linux"))]
mod system {
    use std::path::PathBuf;

    use softes664_traffic_sender::locks::RunFolder;
    use softes664_traffic_sender::serve::Installed;

    pub(super) fn serve(_: &Installed, _: PathBuf) -> (u8, String) {
        (2, "it sends on Linux alone".to_owned())
    }

    pub(super) fn put_back(_: &RunFolder) -> (u8, String) {
        (1, "it sends on Linux alone".to_owned())
    }
}
