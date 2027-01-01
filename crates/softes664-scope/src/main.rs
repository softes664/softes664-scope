// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-scope`: shows a capture of the softes664 End System channel on a
//! time axis against the schedule of the configuration table.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};
use scope_core::frame::Net;
use scope_core::pick::parse_ms;
use scope_core::query::parse_time;

/// `eprintln!` that ignores a failed write: stderr may be a closed pipe or terminal, and a running
/// capture must still be finished (the agent) or stopped and fetched (`capture`). The line goes out
/// in one `write` (`writeln!` on unbuffered stderr makes one per piece), so a short line on a pipe
/// is never split by another writer of the same pipe (the recorder under the guard).
macro_rules! elog {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let mut line = format!($($arg)*);
        line.push('\n');
        let _ = std::io::stderr().write_all(line.as_bytes());
    }};
}

mod cli {
    pub mod capture;
    pub mod info;
    pub mod pack;
    pub mod reserve;
    pub mod send;
    pub mod status;
}
#[cfg(feature = "gui")]
mod analyzer;
#[cfg(feature = "gui")]
mod gui;

mod agent;

mod command;

mod order;

mod private_folder;

mod process;

mod remote;

mod signals;

#[cfg(test)]
mod test_data;

mod verdict;

/// Exit code of a usage error: a bad argument, a subcommand that is not available, a `view`
/// start that finds no frame, a query that does not parse or names what the run lacks, an agent
/// configuration that is refused.
const EXIT_USAGE: u8 = 2;

#[derive(Debug, Parser)]
#[command(
    name = "softes664-scope",
    version,
    about = "Records, checks, displays and generates network traffic of an ARINC 664 Part 7 End System",
    after_help = "With no subcommand, `view` starts without a file."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Open the viewer, optionally with a capture.
    View {
        /// A `.scope.pcapng` file, the `.pcap` of a trio or of a board run's folder, or
        /// another pcap or pcapng file.
        path: Option<PathBuf>,
        #[command(flatten)]
        flags: ViewFlags,
    },
    /// Pack a capture (`.pcap` or `.pcapng`), its table and its console log into one
    /// `.scope.pcapng` file.
    Pack(cli::pack::Args),
    /// Print what a capture holds and the verdicts of the analyzer's results beside it; it judges
    /// nothing itself. The exit status does not tell the verdict.
    Info {
        /// A recording (`NAME-A.pcapng`, for the whole capture), a `.scope.pcapng` file, the
        /// `.pcap` of a trio or of a board run's folder, or another pcap or pcapng file.
        path: PathBuf,
        /// Print the summary as JSON (schema in `docs/info-json.md`).
        #[arg(long)]
        json: bool,
        /// List the matches of this query (e.g. "vl 17 sn 5") instead of the summary.
        #[arg(long, value_name = "QUERY")]
        find: Option<String>,
    },
    /// Capture through the agent at an address: start, stop (at Ctrl-C or after --seconds), fetch.
    /// Reserves the End System until the capture has ended; exit status 1 when somebody else holds it.
    /// Inside `reserve` (`SCOPE_RESERVATION` set) it captures in that reservation instead.
    Capture(cli::capture::Args),
    /// Run COMMAND while End Systems of the agent are reserved for it, the id in
    /// `SCOPE_RESERVATION`; exit status: COMMAND's (128 + n after signal n), 125 when they cannot
    /// be reserved or an argument is wrong, 126 when COMMAND cannot be run, 127 when it is not
    /// there.
    Reserve(cli::reserve::Args),
    /// Say whether the agent captures anything or holds a reservation; exit status: 0 free, 3
    /// something is captured or reserved, 1 the agent was not reached.
    Status(cli::status::Args),
    /// Have the traffic sender of this machine send prepared traffic files. Says `ready`, waits for the
    /// line `begin` on its input, says `begun` and what was `sent`, waits for `end`, says `ended`; the
    /// end of the input ends it at any time. Exit status: 0 every frame was sent and everything is put
    /// back, 1 frames were sent and something was not right, or the connection was lost after `begin`, 2
    /// no frame was sent, 3 all was sent, but something is not put back.
    Send(cli::send::Args),
    /// Run the capture agent, a server on the unix socket of its configuration file
    /// (`docs/agent-protocol.md`).
    Agent {
        /// The agent's configuration file (default: `/etc/softes664-scope/agent.toml`).
        #[arg(long, value_name = "PATH")]
        config: Option<PathBuf>,
        /// Only check the configuration file and print its ports; a bad file exits 2.
        #[arg(long)]
        check: bool,
        #[command(flatten)]
        instead: agent::Instead,
    },
    /// Run one capture program so that it ends with the agent (internal, started by `agent`).
    #[command(name = agent::guard::SUBCOMMAND, hide = true)]
    AgentGuard {
        /// The program and its arguments, after `--`.
        #[arg(last = true, required = true, value_name = "ARGV")]
        argv: Vec<OsString>,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return parse_error(&err),
    };
    match cli.command {
        None => view(None, &ViewFlags::default()),
        Some(Command::View { path, flags }) => view(path, &flags),
        Some(Command::Pack(args)) => cli::pack::run(&args),
        Some(Command::Info { path, json, find }) => cli::info::run(&path, json, find.as_deref()),
        Some(Command::Capture(args)) => cli::capture::run(&args),
        Some(Command::Reserve(args)) => cli::reserve::run(&args),
        Some(Command::Status(args)) => cli::status::run(&args),
        Some(Command::Send(args)) => cli::send::run(&args),
        Some(Command::Agent {
            config,
            check,
            instead,
        }) => agent::run(config.as_deref(), check, &instead),
        Some(Command::AgentGuard { argv }) => agent::guard::run(&argv),
    }
}

/// Prints a parse error; an unknown first argument also gets a hint to use `view <PATH>`. A usage
/// error of `reserve` exits with 125, the status of its own failures; COMMAND can end with it too.
fn parse_error(err: &clap::Error) -> ExitCode {
    let is_reserve = std::env::args_os().nth(1).is_some_and(|a| a == "reserve");
    if err.use_stderr() && is_reserve {
        let _ = err.print();
        return ExitCode::from(cli::reserve::OWN_FAILURE);
    }
    match err.kind() {
        ErrorKind::InvalidSubcommand | ErrorKind::UnknownArgument => {
            let _ = err.print();
            eprintln!("\nhint: to open a file, use `softes664-scope view <PATH>`");
            ExitCode::from(EXIT_USAGE)
        }
        _ => err.exit(),
    }
}

/// The start flags of `view` as given on the command line, which the GUI resolves
/// (`gui::start::resolve`); a build without the GUI refuses them.
#[derive(Debug, Clone, Default, PartialEq, Eq, clap::Args)]
pub struct ViewFlags {
    /// Start on the VL frame nearest to this time, ms as the viewer's axis shows it (e.g.
    /// 12.5), with its details open; with --find, on the first match at or after it.
    #[arg(long, value_name = "MS", requires = "path", allow_negative_numbers = true,
          value_parser = parse_ms)]
    pub at: Option<i64>,
    /// Only frames of this VL (decimal): the term `vl N` of the query.
    #[arg(long, value_name = "N", requires = "path")]
    pub vl: Option<u16>,
    /// Only frames of this network: the term `net A|B` of the query.
    #[arg(long, value_name = "A|B", requires = "path")]
    pub net: Option<Net>,
    /// Start on the first match of this query (e.g. "vl 17 sn 5"), with the search bar
    /// open.
    #[arg(long, value_name = "QUERY", requires = "path")]
    pub find: Option<String>,
    /// Set marker M1 at this time on the viewer's axis (10.25ms, 250us; a bare number is ms).
    #[arg(long, value_name = "T", requires = "path", allow_hyphen_values = true,
          value_parser = parse_time)]
    pub m1: Option<i64>,
    /// Set marker M2 at this time on the viewer's axis (10.25ms, 250us; a bare number is ms).
    #[arg(long, value_name = "T", requires = "path", allow_hyphen_values = true,
          value_parser = parse_time)]
    pub m2: Option<i64>,
}

#[cfg(feature = "gui")]
fn view(path: Option<PathBuf>, flags: &ViewFlags) -> ExitCode {
    gui::view(path, flags)
}

#[cfg(not(feature = "gui"))]
fn view(_path: Option<PathBuf>, _flags: &ViewFlags) -> ExitCode {
    eprintln!("softes664-scope: built without GUI");
    ExitCode::from(EXIT_USAGE)
}
