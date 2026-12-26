// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The wait of the agent at its start until the recorder can record on its ports. At a boot a driver,
//! or the rule that opens a clock to the agent's group, may come after the service.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::config::{self, FileConfig};
use super::{Msg, access, told_to_end};

/// How long the agent looks again before it gives up; `SCOPE_TEST_READY_MS` shortens it.
const LIMIT: Duration = Duration::from_secs(20);

/// The variable that shortens [`LIMIT`] in tests.
const LIMIT_ENV: &str = "SCOPE_TEST_READY_MS";

/// Between two looks.
const EVERY: Duration = Duration::from_millis(500);

/// How the wait ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ready {
    /// Nothing is wrong.
    Yes,
    /// Something still is, and it was logged.
    No,
    /// A signal asked the agent to end.
    Ended,
}

/// Waits until nothing keeps the recorder from recording on the ports of `file`, which was read from
/// `path`: neither a fault of the cards, the recorder and its configuration file nor one of the
/// agent's access. Nothing is touched meanwhile. A [`Msg::Shutdown`] from `rx` ends the wait.
pub fn wait(path: &Path, file: &FileConfig, rx: &Receiver<Msg>) -> Ready {
    let look = || {
        let mut lines = config::fault_lines(path, file);
        lines.extend(access::denied(file));
        lines
    };
    let limit = crate::remote::test_ms(LIMIT_ENV, LIMIT);
    until_ready(look, rx, limit, |line| elog!("agent: {line}"))
}

/// Calls `look`, which gives what is wrong, every [`EVERY`] until it gives nothing or `limit` is
/// over; `say` gets what is wrong at the first look and at the last.
fn until_ready(
    look: impl Fn() -> Vec<String>,
    rx: &Receiver<Msg>,
    limit: Duration,
    mut say: impl FnMut(&str),
) -> Ready {
    let t0 = Instant::now();
    let first = look();
    if first.is_empty() {
        return Ready::Yes;
    }
    for line in &first {
        say(line);
    }
    let shown = limit.as_secs_f64();
    say(&format!("not ready to record, looking again for {shown} s"));
    loop {
        let left = limit.saturating_sub(t0.elapsed());
        if told_to_end(rx, EVERY.min(left)) {
            return Ready::Ended;
        }
        let lines = look();
        if lines.is_empty() {
            say("ready to record now");
            return Ready::Yes;
        }
        if t0.elapsed() >= limit {
            say(&format!("still not ready to record after {shown} s:"));
            for line in &lines {
                say(line);
            }
            return Ready::No;
        }
    }
}

#[cfg(test)]
mod tests;
