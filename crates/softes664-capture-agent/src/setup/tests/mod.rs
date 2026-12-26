// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The set-up on the simulated host: a request with its configuration file, the set-up made, and
//! what every refusal has to leave behind.

mod mode;
mod order;
mod refusals;
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times of the simulated host"
)]
mod wait;

use std::cell::Ref;
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::config::cases::CFG_1;
use crate::ends::End;
use crate::sim::{Call, Host, Sim, There};

/// The card of the simulated port.
const CARD: &str = "8086:1521";

/// A set-up that was made or refused.
struct Run {
    answer: Result<Recording, Refusal>,
    host: Rc<RefCell<Host>>,
    /// The system, whose socket stays open.
    sim: Sim,
}

impl Run {
    fn host(&self) -> Ref<'_, Host> {
        self.host.borrow()
    }

    fn calls(&self) -> Vec<Call> {
        self.host().calls()
    }

    /// The place of `call` among the calls.
    fn place(&self, call: Call) -> usize {
        let calls = self.calls();
        let place = calls.iter().position(|other| *other == call);
        place.unwrap_or_else(|| panic!("no {call:?} in {calls:?}"))
    }

    fn has(&self, call: Call) -> bool {
        self.calls().contains(&call)
    }

    /// The recording.
    fn recording(&self) -> &Recording {
        self.answer.as_ref().unwrap()
    }

    /// Asserts the end of a refusal: exit status 2, one line with `words`, no file of the recorder
    /// and no socket that ever received.
    fn assert_refused(&self, words: &[&str]) {
        let end = End::Refused(self.answer.as_ref().unwrap_err().clone());
        assert_eq!(end.status(), 2);
        let line = end.line().unwrap();
        for word in words {
            assert!(line.contains(word), "{word:?} is not in {line:?}");
        }
        assert_ne!(self.host().there, There::Own, "{line}");
        let socket = &self.host().socket;
        assert!(!socket.as_ref().is_some_and(|s| s.receives), "{line}");
    }

    /// Asserts that no setting of the port was changed: none of 017, no stamp filter.
    fn assert_nothing_changed(&self) {
        let is_change = |call: &Call| {
            matches!(
                call,
                Call::Correct(_) | Call::SetStampFilterAll | Call::Create
            )
        };
        let calls = self.calls();
        assert!(!calls.iter().any(is_change), "{calls:?}");
        assert!(!calls.contains(&Call::OpenSocket), "{calls:?}");
    }
}

/// A request for `mode` whose configuration file, made in `folder`, holds `config`.
fn request(mode: Option<Mode>, folder: &Path, config: &str) -> Request {
    let path = folder.join("capag.conf");
    fs::write(&path, config).unwrap();
    Request {
        interface: "p1a".to_owned(),
        config: path,
        output: "run/x1.pcapng".into(),
        mode,
    }
}

/// Makes the set-up on `host` for `mode` with the configuration file `config`.
fn run_with(host: Host, mode: Option<Mode>, config: &str) -> Run {
    let folder = tempfile::tempdir().unwrap();
    let request = request(mode, folder.path(), config);
    let (mut sim, mut file, host) = host.run();
    let answer = make(&request, &mut sim, &mut file);
    Run { answer, host, sim }
}

/// Makes the set-up on `host` for `mode` with CFG-1.
fn run(host: Host, mode: Option<Mode>) -> Run {
    run_with(host, mode, CFG_1)
}

/// Lines `from` to `to` of CFG-1, counted from 0, `to` not included.
fn lines(from: usize, to: usize) -> String {
    CFG_1.split_inclusive('\n').take(to).skip(from).collect()
}
