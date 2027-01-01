// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reader of a port: the recorder's file read along while it grows, its frames counted.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use scope_file::pcapng::{Block, Growing};

use super::now_ns;
use crate::agent::port_lock::Watch;
use crate::agent::{Msg, PIPE_BUF, store};

/// Between two looks at the file.
const EVERY: Duration = Duration::from_millis(50);

/// What the file of a port held at its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileEnd {
    /// All of it: its totals are the last block, `drops` the frames that socket and card dropped.
    Whole { drops: Option<u64> },
    /// No totals, or something after them.
    Cut,
    /// It could not be read to its end.
    Unread,
}

/// What the reader thread of a port reads and whom it tells.
pub(super) struct Reader {
    pub run_id: u64,
    pub port: usize,
    /// The recorder's file, which need not be there yet, or ever.
    pub path: PathBuf,
    /// The lock of the port.
    pub lock: Arc<Watch>,
    /// Told the port at its first frame.
    pub first_frame: Option<Sender<usize>>,
    /// Counts its frames.
    pub frames: Arc<AtomicU64>,
    pub main: Sender<Msg>,
}

/// The file as far as read.
#[derive(Default)]
struct Along {
    /// Once it was there.
    file: Option<File>,
    blocks: Growing,
    /// The drops in its totals, once those were read.
    drops: Option<u64>,
}

impl Reader {
    /// Reads the file until guard and recorder are gone and it is read to its end; then, after
    /// `errs`, the thread that reads their stderr, tells the end of the port. A file that cannot be
    /// read is told at once, and the port still ends with its recorder.
    pub fn run(mut self, errs: JoinHandle<()>) {
        let mut along = Along::default();
        let mut broken = false;
        let gone_ns = loop {
            // Looked at before the file: what the recorder wrote last is read after it is gone.
            let gone = self.lock.is_free().then(now_ns);
            if !broken && let Err(why) = self.read_on(&mut along, gone) {
                broken = true;
                self.tell(Msg::ReadFailed {
                    run_id: self.run_id,
                    port: self.port,
                    why,
                });
            }
            if let Some(at) = gone {
                break at;
            }
            thread::sleep(EVERY);
        };
        let end = match (broken, along.blocks.is_whole()) {
            (true, _) => FileEnd::Unread,
            (false, true) => FileEnd::Whole { drops: along.drops },
            (false, false) => FileEnd::Cut,
        };
        let _ = errs.join();
        self.tell(Msg::PortEnded {
            run_id: self.run_id,
            port: self.port,
            at_ns: gone_ns,
            end,
        });
    }

    /// The main thread may be gone at the end of the agent.
    fn tell(&self, msg: Msg) {
        let _ = self.main.send(msg);
    }

    /// Reads what the file has got since the last time; `gone` is when guard and recorder were seen to
    /// be gone, if they are.
    ///
    /// # Errors
    /// Why the file cannot be read any more.
    fn read_on(&mut self, along: &mut Along, gone: Option<i64>) -> Result<(), String> {
        let mut file = match along.file.take() {
            Some(file) => file,
            None => match store::open_regular(&self.path) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e.to_string()),
            },
        };
        let mut buf = vec![0; PIPE_BUF];
        loop {
            let n = match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.to_string()),
            };
            along.blocks.push(&buf[..n]);
            loop {
                match along.blocks.next() {
                    Ok(Some(block)) => self.take(&block, &mut along.drops, gone),
                    Ok(None) => break,
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
        along.file = Some(file);
        Ok(())
    }

    /// Counts `block`, or tells what it says. A recorder that was seen to be `gone` before its start was read recorded by then
    /// at the latest: the start gets that time, not the later one of the reading.
    fn take(&mut self, block: &Block, drops: &mut Option<u64>, gone: Option<i64>) {
        match block {
            Block::Interface { .. } => self.tell(Msg::Started {
                run_id: self.run_id,
                port: self.port,
                at_ns: gone.unwrap_or_else(now_ns),
            }),
            Block::Frame { .. } => {
                if let Some(first) = self.first_frame.take() {
                    let _ = first.send(self.port);
                }
                self.frames.fetch_add(1, Ordering::Relaxed);
            }
            Block::End { ifdrop, osdrop, .. } => {
                *drops = ifdrop.zip(*osdrop).and_then(|(i, o)| i.checked_add(o));
            }
        }
    }
}

#[cfg(test)]
mod tests;
