// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated output file, whose steps can fail or take their time.
//!
//! Input: the steps of the program and what else happens at the path. Output: the bytes written
//! and what is at the path. A file that takes the place of the program's own at the path leaves
//! that one open and written, as a real one.

use std::cell::RefCell;
use std::io::{self, ErrorKind};
use std::rc::Rc;

use super::{Call, Host, Trouble};
use crate::output::Output;

/// What is at the output path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum There {
    Nothing,
    /// The file the program made.
    Own,
    /// A file of somebody else with these bytes.
    Other(Vec<u8>),
}

/// The file the program made.
#[derive(Debug, Default)]
pub(super) struct Own {
    pub(super) bytes: Vec<u8>,
    made: bool,
    open: bool,
}

/// The output file of the simulated host.
#[derive(Debug)]
pub(crate) struct SimFile {
    host: Rc<RefCell<Host>>,
}

/// The error of a step made to fail.
fn made_to_fail() -> io::Error {
    io::Error::other("made to fail")
}

impl SimFile {
    pub(super) fn of(host: &Rc<RefCell<Host>>) -> SimFile {
        SimFile {
            host: Rc::clone(host),
        }
    }

    /// Does `step` on the host as the call `call`, unless that has a trouble.
    fn step(&self, call: Call, step: impl FnOnce(&mut Host) -> io::Result<()>) -> io::Result<()> {
        let mut host = self.host.borrow_mut();
        match host.begin(call) {
            None => step(&mut host),
            Some(_) => Err(made_to_fail()),
        }
    }
}

/// Whether a file can be made at the path.
fn free(host: &Host) -> io::Result<()> {
    if host.there != There::Nothing {
        Err(ErrorKind::AlreadyExists.into())
    } else if host.folder {
        Ok(())
    } else {
        Err(ErrorKind::NotFound.into())
    }
}

fn open(host: &Host) -> io::Result<()> {
    if host.file.open {
        Ok(())
    } else {
        Err(io::Error::other("not open"))
    }
}

impl Output for SimFile {
    fn look(&mut self) -> io::Result<()> {
        self.step(Call::Look, |host| free(host))
    }

    fn create(&mut self) -> io::Result<()> {
        self.step(Call::Create, |host| {
            free(host)?;
            host.there = There::Own;
            (host.file.made, host.file.open) = (true, true);
            Ok(())
        })
    }

    fn remove(&mut self) -> io::Result<()> {
        self.step(Call::Remove, |host| {
            if host.file.made && host.there == There::Own {
                host.there = There::Nothing;
                (host.file.made, host.file.open) = (false, false);
            }
            Ok(())
        })
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut host = self.host.borrow_mut();
        let trouble = host.begin(Call::Append(bytes.len()));
        let ns = host.write_ns;
        host.pass(ns);
        open(&host)?;
        let room = host.room_bytes - host.file.bytes.len();
        let written = match trouble {
            None => &bytes[..bytes.len().min(room)],
            Some(Trouble::FailsAfter(count)) => &bytes[..count],
            Some(_) => &[],
        };
        host.file.bytes.extend(written);
        if trouble.is_some() {
            Err(made_to_fail())
        } else if written.len() < bytes.len() {
            Err(ErrorKind::StorageFull.into())
        } else {
            Ok(())
        }
    }

    fn sync(&mut self) -> io::Result<()> {
        self.step(Call::Sync, |host| open(host))
    }

    fn cut_back(&mut self, bytes: u64) -> io::Result<()> {
        self.step(Call::CutBack(bytes), |host| {
            if !host.file.open && host.there != There::Own {
                return Err(io::Error::other("another file is at the path"));
            }
            let bytes = usize::try_from(bytes).unwrap();
            assert!(bytes <= host.file.bytes.len(), "a cut back adds nothing");
            host.file.bytes.truncate(bytes);
            Ok(())
        })
    }

    /// The file is closed whatever the answer is.
    fn close(&mut self) -> io::Result<()> {
        let was_open = open(&self.host.borrow());
        let answer = self.step(Call::Close, |_| Ok(()));
        self.host.borrow_mut().file.open = false;
        was_open.and(answer)
    }
}
