// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's configuration file, `agent.toml`: the socket, the data folder, the table roots,
//! the programs and the capture ports.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::Spanned;

use super::ports::{self, Network, Port};
use crate::remote::address::{DEFAULT_SOCKET, check_socket_length};
use crate::remote::proto::{MAX_END_SYSTEM_LEN, valid_end_system};

/// The configuration file when the command line names none: the one of the installed service.
pub const DEFAULT_PATH: &str = "/etc/softes664-scope/agent.toml";

/// The data folder when the file names none.
const DEFAULT_DATA_DIR: &str = "/var/lib/softes664-scope";

/// What an `agent.toml` says, with the defaults filled in; every path is absolute.
#[derive(Debug, PartialEq, Eq)]
pub struct FileConfig {
    /// The unix socket to listen on.
    pub socket: PathBuf,
    /// The folder that holds `captures/` and `tables/`.
    pub data_dir: PathBuf,
    /// Globs of the table folders besides `tables/` of the data folder.
    pub table_roots: Vec<String>,
    /// The tcpdump to run.
    pub tcpdump: PathBuf,
    /// The sysfs root.
    pub sysfs: PathBuf,
    /// The capture ports in file order, at least one.
    pub ports: Vec<Port>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    socket: Option<String>,
    data_dir: Option<String>,
    #[serde(default)]
    table_roots: Vec<String>,
    tcpdump: Option<String>,
    sysfs: Option<String>,
    #[serde(default)]
    port: Vec<RawPort>,
}

/// A `[[port]]` entry as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPort {
    name: Spanned<String>,
    end_system: String,
    network: Network,
}

/// The configuration of an `agent.toml` text.
///
/// # Errors
/// A message naming the key (or the line of a syntax error): an unknown key, a path that is not
/// absolute, a socket path too long for the system, no port, or a port with a bad value.
pub fn parse(text: &str) -> Result<FileConfig, String> {
    let raw: RawConfig = toml::from_str(text).map_err(|e| e.to_string())?;
    let socket = absolute("socket", raw.socket, DEFAULT_SOCKET)?;
    check_socket_length(&socket).map_err(|e| format!("socket: {e}"))?;
    for root in &raw.table_roots {
        if root.is_empty() {
            return Err("table_roots: an entry is empty".into());
        }
        check_absolute("table_roots", root)?;
    }
    Ok(FileConfig {
        socket,
        data_dir: absolute("data_dir", raw.data_dir, DEFAULT_DATA_DIR)?,
        table_roots: raw.table_roots,
        tcpdump: absolute("tcpdump", raw.tcpdump, super::tcpdump::DEFAULT_TCPDUMP)?,
        sysfs: absolute("sysfs", raw.sysfs, ports::DEFAULT_SYSFS)?,
        ports: checked_ports(text, raw.port)?,
    })
}

/// Reads and parses the `agent.toml` at `path`.
///
/// # Errors
/// A message naming the file when it cannot be read or parsed.
pub fn load(path: &Path) -> Result<FileConfig, String> {
    fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|text| parse(&text))
        .map_err(|e| format!("{}: {}", path.display(), e.trim_end()))
}

/// `agent --check`: prints the ports of the file at `path` to `out`, or why it is refused to
/// `err`. Returns the exit code.
pub fn check(path: &Path, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let cfg = match load(path) {
        Ok(cfg) => cfg,
        Err(e) => {
            let _ = writeln!(err, "agent: {e}");
            return crate::EXIT_USAGE;
        }
    };
    for p in &cfg.ports {
        let line = writeln!(out, "{}  {}  {}", p.name, p.end_system, p.network);
        if let Err(e) = line {
            let _ = writeln!(err, "agent: stdout: {e}");
            return 1;
        }
    }
    0
}

/// The path of `key`, or `default` when the file does not name it.
fn absolute(key: &str, value: Option<String>, default: &str) -> Result<PathBuf, String> {
    let value = value.unwrap_or_else(|| default.into());
    check_absolute(key, &value)?;
    Ok(value.into())
}

fn check_absolute(key: &str, value: &str) -> Result<(), String> {
    if Path::new(value).is_absolute() {
        Ok(())
    } else {
        Err(format!("{key}: {value:?} is not an absolute path"))
    }
}

/// The ports `raw` of the file `text`, in file order: at least one, each name once, and at most one
/// port per End System and network.
fn checked_ports(text: &str, raw: Vec<RawPort>) -> Result<Vec<Port>, String> {
    let mut ports: Vec<Port> = Vec::with_capacity(raw.len());
    for p in raw {
        let port = Port {
            name: ports::checked_name(text, p.name, &ports)?,
            end_system: p.end_system,
            network: p.network,
        };
        check_port(&port, &ports).map_err(|e| format!("port {:?}: {e}", port.name))?;
        ports.push(port);
    }
    if ports.is_empty() {
        return Err("no port: at least one [[port]] is needed".into());
    }
    Ok(ports)
}

/// The values of `p`, after the ports `before` it: an End System name that a capture file name can
/// carry, and a network that this End System has not yet.
fn check_port(p: &Port, before: &[Port]) -> Result<(), String> {
    if !valid_end_system(&p.end_system) {
        return Err(format!(
            "end_system {:?} does not match [A-Za-z0-9_-][A-Za-z0-9_.-]{{0,{}}}",
            p.end_system,
            MAX_END_SYSTEM_LEN - 1
        ));
    }
    let same = |q: &&Port| q.end_system == p.end_system && q.network == p.network;
    if let Some(q) = before.iter().find(same) {
        return Err(format!(
            "end_system {:?} has port {:?} on network {} already",
            p.end_system, q.name, p.network
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
