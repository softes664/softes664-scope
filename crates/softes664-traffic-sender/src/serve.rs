// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One connection from its first line to its last: `hello`, the request, what refuses it or the run of
//! it, the last answer.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use softes664_capture_agent::config::Config;

use crate::locks::{Lock, RunFolder};
use crate::proto::{self, Answer};
use crate::put_back::put_back;
use crate::refuse::{self, Asked, Refusal};
use crate::request::Input;
use crate::run::{self, End, Job, Machine};

/// What the installation gives the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The configuration file of the capture recorder, which says which cards can send.
    pub config: PathBuf,
    /// The ports that may be sent on.
    pub ports: Vec<String>,
    /// The folder of the notes, the lock and the marks.
    pub run: RunFolder,
}

/// Serves the caller behind `input` and `output`, whose request has to be whole after `within`. Gives
/// how it ended, which the caller was told if it was still there.
pub fn serve(
    mut input: Input,
    output: &mut (impl Write + Send),
    installed: &Installed,
    host: &mut (impl Machine + Send),
    within: Duration,
) -> End {
    let hello = Answer::Hello {
        proto: proto::PROTO,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    // A caller that is gone is seen as the end of its input.
    let _ = proto::write_line(output, &hello);
    let end = match accept(&mut input, installed, host, within) {
        // The lock goes before the last line: the next sending may begin on it.
        Ok((job, _lock)) => run::run(job, &mut input, output, &installed.run, host),
        Err(refusal) => End::refused(refusal),
    };
    let _ = proto::write_line(output, &end.answer());
    end
}

/// Reads the request and looks at everything that can refuse it. What an earlier run left changed is
/// put back before the look at the ports. Gives the lock of the folder too, held until it is dropped.
///
/// Implements: TOR-CAPAG-038, TOR-CAPAG-039
fn accept(
    input: &mut Input,
    installed: &Installed,
    host: &mut impl Machine,
    within: Duration,
) -> Result<(Job, Lock), Refusal> {
    let request = input.request(within, &mut || host.is_told_to_end());
    let request = request.map_err(Refusal::Request)?;
    // The one place that says where the path of the configuration file comes from.
    let config = &installed.config;
    let config = Config::read(config).map_err(Refusal::Config)?;
    let lock = installed.run.lock().map_err(Refusal::RunFolder)?;
    let lock = lock.ok_or(Refusal::Busy)?;
    let speed_mbps = request.speed_mbps;
    let files = refuse::read_files(request)?;
    let outcome = put_back(&installed.run, host).map_err(Refusal::RunFolder)?;
    if !outcome.left.is_empty() {
        return Err(Refusal::NotPutBack(outcome.left));
    }
    let ports: Vec<&str> = files.iter().map(|file| &*file.port).collect();
    let asked = Asked {
        speed_mbps,
        ports: &ports,
    };
    refuse::look(asked, &installed.ports, &config, host)?;
    input.nothing_more().map_err(Refusal::Request)?;
    Ok((Job { speed_mbps, files }, lock))
}

#[cfg(test)]
mod tests;
