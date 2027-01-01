// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's configuration file, `agent.toml`: the socket, the data folder, the programs
//! and the capture ports.

use std::fs;
use std::io::Write;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use softes664_traffic_sender::locks::RUN_FOLDER;
use toml::Spanned;

use super::access;
use super::faults::faults;
use super::ports::{self, Network, Port};
use crate::remote::address::{DEFAULT_SOCKET, check_socket_length};
use crate::remote::proto::{MAX_END_SYSTEM_LEN, hex, valid_end_system};

/// The configuration file when the command line names none: the one of the installed service.
pub const DEFAULT_PATH: &str = "/etc/softes664-scope/agent.toml";

/// The capture recorder when the file names none.
const DEFAULT_RECORDER: &str = "/usr/local/bin/softes664-capture-agent";

/// The capture recorder's configuration file when the file names none.
const DEFAULT_RECORDER_CONFIG: &str = "/etc/softes664-scope/capture-recorder.conf";

/// The data folder when the file names none.
const DEFAULT_DATA_DIR: &str = "/var/lib/softes664-scope";

/// The maximum size of a capture, MB, when neither the file nor the `start` names one.
const DEFAULT_MAX_CAPTURE_MB: NonZeroU32 = NonZeroU32::new(2000).unwrap();

/// What an `agent.toml` says, with the defaults filled in; every path is absolute.
#[derive(Debug, PartialEq, Eq)]
pub struct FileConfig {
    /// The unix socket to listen on.
    pub socket: PathBuf,
    /// The folder that holds `captures/`.
    pub data_dir: PathBuf,
    /// The capture recorder.
    pub recorder: PathBuf,
    /// The capture recorder's configuration file, a line per card that it can record with.
    pub recorder_config: PathBuf,
    /// The sysfs root.
    pub sysfs: PathBuf,
    /// The folder in which the traffic sender marks the ports it sends on.
    pub sender_run: PathBuf,
    /// The maximum size of a capture whose `start` names none, MB (10^6 bytes).
    pub max_capture_mb: NonZeroU32,
    /// The capture ports in file order, at least one.
    pub ports: Vec<Port>,
}

impl FileConfig {
    /// The names of the ports whose card is there now, in file order.
    pub fn there(&self) -> Vec<&str> {
        self.ports
            .iter()
            .map(|p| p.name.as_str())
            .filter(|name| ports::present(&self.sysfs, name))
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    socket: Option<String>,
    data_dir: Option<String>,
    recorder: Option<String>,
    recorder_config: Option<String>,
    sysfs: Option<String>,
    sender_run: Option<String>,
    max_capture_mb: Option<NonZeroU32>,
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
/// absolute, a socket path too long for the system, a maximum size that is no whole number of MB from 1
/// on, no port, or a port with a bad value.
pub fn parse(text: &str) -> Result<FileConfig, String> {
    let raw: RawConfig = toml::from_str(text).map_err(|e| e.to_string())?;
    let socket = absolute("socket", raw.socket, DEFAULT_SOCKET)?;
    check_socket_length(&socket).map_err(|e| format!("socket: {e}"))?;
    Ok(FileConfig {
        socket,
        data_dir: absolute("data_dir", raw.data_dir, DEFAULT_DATA_DIR)?,
        recorder: absolute("recorder", raw.recorder, DEFAULT_RECORDER)?,
        recorder_config: absolute(
            "recorder_config",
            raw.recorder_config,
            DEFAULT_RECORDER_CONFIG,
        )?,
        sysfs: absolute("sysfs", raw.sysfs, ports::DEFAULT_SYSFS)?,
        sender_run: absolute("sender_run", raw.sender_run, RUN_FOLDER)?,
        max_capture_mb: raw.max_capture_mb.unwrap_or(DEFAULT_MAX_CAPTURE_MB),
        ports: checked_ports(text, raw.port)?,
    })
}

/// An `agent.toml` as read.
#[derive(Debug)]
pub struct Loaded {
    pub file: FileConfig,
    /// The sha256 of the bytes read (lowercase hex), whatever becomes of the file afterwards.
    pub sha256: String,
}

/// Reads and parses the `agent.toml` at `path`.
///
/// # Errors
/// A message naming the file when it cannot be read or parsed.
pub fn load(path: &Path) -> Result<Loaded, String> {
    fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            let sha256 = hex(&Sha256::digest(&text));
            parse(&text).map(|file| Loaded { file, sha256 })
        })
        .map_err(|e| format!("{}: {}", path.display(), e.trim_end()))
}

/// The [`faults`] of `cfg`, read from the file at `path`: a line each, which names the file.
pub fn fault_lines(path: &Path, cfg: &FileConfig) -> Vec<String> {
    faults(cfg)
        .iter()
        .map(|fault| format!("{}: {fault}", path.display()))
        .collect()
}

/// What `agent --check` checks a file with in place of what the file names, so that a file can be
/// checked before the recorder and its configuration are installed where it says.
#[derive(Debug, Default, clap::Args)]
pub struct Instead {
    /// With --check: this capture recorder instead of the one that the file names.
    #[arg(long, value_name = "PATH", requires = "check")]
    recorder: Option<PathBuf>,
    /// With --check: this configuration file of the capture recorder instead of the one that the
    /// file names.
    #[arg(long, value_name = "PATH", requires = "check")]
    recorder_config: Option<PathBuf>,
}

/// `agent --check`: prints the ports of the file at `path` to `out`, or to `err` why it is refused:
/// the mistake in it, or every one of its [`faults`], with the recorder and its configuration of
/// `instead`. Returns the exit code. Notes go to `err` too: packet steering that is on, and that the
/// agent's access is not looked at here.
pub fn check(path: &Path, instead: &Instead, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let checked = load(path)
        .map_err(|e| vec![e])
        .and_then(|Loaded { file: mut cfg, .. }| {
            if let Some(recorder) = &instead.recorder {
                cfg.recorder.clone_from(recorder);
            }
            if let Some(config) = &instead.recorder_config {
                cfg.recorder_config.clone_from(config);
            }
            let lines = fault_lines(path, &cfg);
            if lines.is_empty() {
                Ok(cfg)
            } else {
                Err(lines)
            }
        });
    let cfg = match checked {
        Ok(cfg) => cfg,
        Err(lines) => {
            for e in lines {
                let _ = writeln!(err, "agent: {e}");
            }
            return crate::EXIT_USAGE;
        }
    };
    for note in notes(&cfg) {
        let _ = writeln!(err, "agent: note: {note}");
    }
    for p in &cfg.ports {
        let line = writeln!(out, "{}  {}  {}", p.name, p.end_system, p.network);
        if let Err(e) = line {
            let _ = writeln!(err, "agent: stdout: {e}");
            return 1;
        }
    }
    0
}

/// What `--check` says of a good file with a card that is there now.
fn notes(cfg: &FileConfig) -> Vec<String> {
    let there = cfg.there();
    if there.is_empty() {
        return Vec::new();
    }
    let steered = there.into_iter().flat_map(|name| {
        let on = access::steered(&cfg.sysfs, name).into_iter();
        on.map(move |s| format!("port {name}: {s}: {}", s.path.display()))
    });
    let at_the_start =
        "the access to the cards and to the recorder is checked at the start of the agent";
    steered.chain([at_the_start.to_owned()]).collect()
}

/// The path of `key`, or `default` when the file does not name it.
fn absolute(key: &str, value: Option<String>, default: &str) -> Result<PathBuf, String> {
    let value = value.unwrap_or_else(|| default.into());
    if Path::new(&value).is_absolute() {
        Ok(value.into())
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
