// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What keeps the capture recorder from recording on the ports of an `agent.toml`, as far as it can
//! be told without rights: the cards and their drivers, the recorder and its configuration file.
//! Each is a mistake of the configuration, for which the agent does not start. Drivers and
//! configuration lines are judged by the recorder's own code. A card that is not there is not
//! judged. What the agent may do is looked at in [`super::access`].

use std::fmt;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use softes664_capture_agent::config::Config as RecorderConfig;
use softes664_capture_agent::driver::KnownDriver;
use softes664_capture_agent::request::Mode;
use softes664_capture_agent::system::PciIds;

use super::config::FileConfig;
use super::ports::{self, PciCard};

/// Something that keeps the recorder from recording; its `Display` is a line for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The card of the port `port`.
    Port { port: String, why: Unfit },
    /// The recorder is not at this path.
    NoRecorder(PathBuf),
    /// What is at the recorder's path cannot be seen, as in a folder that may not be entered.
    Unseen { program: PathBuf, why: String },
    /// The recorder at this path has no right to be run, for nobody.
    NotExecutable(PathBuf),
    /// The recorder's configuration file is refused, in the recorder's words.
    BadConfig { file: PathBuf, why: String },
}

/// Why the recorder cannot record with a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unfit {
    /// The interface has no PCI card.
    NoPci,
    /// What sysfs says of the card cannot be read.
    Unread(String),
    /// The recorder does not know the driver of the card (`None`: it has none).
    OtherDriver {
        card: PciIds,
        driver: Option<String>,
    },
    /// The recorder's configuration file has no line for the card with the card's own time stamps.
    NoLine { card: PciIds, file: PathBuf },
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Port { port, why } => write!(f, "port {port}: {why}"),
            Self::NoRecorder(program) => {
                write!(f, "the recorder is not there: {}", program.display())
            }
            Self::Unseen { program, why } => {
                write!(
                    f,
                    "the recorder cannot be looked at: {}: {why}",
                    program.display()
                )
            }
            Self::NotExecutable(program) => {
                write!(f, "the recorder is not executable: {}", program.display())
            }
            Self::BadConfig { file, why } => write!(f, "{}: {why}", file.display()),
        }
    }
}

impl fmt::Display for Unfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPci => f.write_str("this is no PCI network card"),
            Self::Unread(why) => write!(f, "this network card cannot be identified: {why}"),
            Self::OtherDriver { card, driver } => {
                write!(f, "this network card is not supported ({card}): ")?;
                match driver {
                    Some(driver) => write!(f, "its driver is {driver}")?,
                    None => f.write_str("it has no driver")?,
                }
                write!(f, ", the recorder needs {}", KnownDriver::names())
            }
            Self::NoLine { card, file } => write!(
                f,
                "this network card is not set up for recording: card {card} has no line for mode \
                 adapter in {}",
                file.display()
            ),
        }
    }
}

/// Every fault of the ports of `file` whose card is there now, in file order, then those of the
/// recorder and its configuration file. None of the two is looked at when no card is there. When
/// that file is unusable, no port is judged by its lines.
pub fn faults(file: &FileConfig) -> Vec<Fault> {
    let there = file.there();
    if there.is_empty() {
        return Vec::new();
    }
    let config = RecorderConfig::read(&file.recorder_config);
    let mut found: Vec<Fault> = there
        .into_iter()
        .filter_map(|name| {
            unfit(file, name, config.as_ref().ok()).map(|why| Fault::Port {
                port: name.to_owned(),
                why,
            })
        })
        .collect();
    match file.recorder.metadata() {
        Ok(program) if program.is_file() => {
            // whether the user of the service may run it, too, is looked at in `access`
            if program.permissions().mode() & 0o111 == 0 {
                found.push(Fault::NotExecutable(file.recorder.clone()));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => found.push(Fault::Unseen {
            program: file.recorder.clone(),
            why: e.to_string(),
        }),
        _ => found.push(Fault::NoRecorder(file.recorder.clone())),
    }
    if let Err(refusal) = config {
        found.push(Fault::BadConfig {
            file: file.recorder_config.clone(),
            why: refusal.to_string(),
        });
    }
    found
}

/// Why the recorder cannot record with the card of the port `name`, by the lines of `config` when it
/// could be read.
fn unfit(file: &FileConfig, name: &str, config: Option<&RecorderConfig>) -> Option<Unfit> {
    let PciCard { ids, driver } = match ports::pci_card(&file.sysfs, name) {
        Ok(Some(card)) => card,
        Ok(None) => return Some(Unfit::NoPci),
        // Taken away meanwhile: a card that is not there is not judged.
        Err(_) if !ports::present(&file.sysfs, name) => return None,
        Err(why) => return Some(Unfit::Unread(why)),
    };
    if driver.as_deref().and_then(KnownDriver::of).is_none() {
        return Some(Unfit::OtherDriver { card: ids, driver });
    }
    let has_line = config?.line_of(&ids.to_string(), Mode::Adapter).is_some();
    (!has_line).then(|| Unfit::NoLine {
        card: ids,
        file: file.recorder_config.clone(),
    })
}

#[cfg(test)]
mod tests;
