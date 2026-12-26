// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The writer thread of a capture: the frames of every port into its `.scope.pcapng` and, when asked
//! for, into the pcap of the port, then the stats block.

use std::fs::File;
use std::io::{self, Write as _};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::Duration;

use scope_file::blocks::{ClockOffsets, Stats};
use scope_file::pcap;
use scope_file::pcapng::Writer;

use crate::agent::Msg;

/// How often an idle writer thread checks whether its file was given up.
pub(super) const WRITER_POLL: Duration = Duration::from_millis(200);

/// Frames queued for the writer thread (all ports). A full queue blocks the port readers, so with a
/// slow disk they fall behind in the recorders' files, which do not wait for them, instead of the
/// agent's memory growing.
pub(super) const FRAME_QUEUE: usize = 1024;

/// The queue from the port readers to the writer thread, bounded ([`FRAME_QUEUE`]).
pub(super) fn frame_queue() -> (SyncSender<ToWriter>, Receiver<ToWriter>) {
    mpsc::sync_channel(FRAME_QUEUE)
}

/// To the writer thread.
pub(super) enum ToWriter {
    Frame {
        iface: u32,
        stamp_ns: i64,
        data: Vec<u8>,
    },
    /// Write the stats block, sync every file and end; replies what was written, or the first
    /// write error (then no stats block is written).
    Finish {
        drops: Vec<u64>,
        clocks: Option<ClockOffsets>,
        stop_utc_ns: i64,
        reply: Sender<io::Result<Written>>,
    },
}

/// The files of a capture that the writer thread writes.
pub(super) struct Output {
    /// The capture file.
    pub file: Writer<File>,
    /// The pcap of each port (name and file), by interface; none without them.
    pub pcaps: Vec<(String, File)>,
}

/// What a finished capture wrote.
#[derive(Debug)]
pub(super) struct Written {
    /// Frames per interface.
    pub frames: Vec<u64>,
    /// Bytes of the capture file.
    pub size: u64,
    /// Bytes of each pcap.
    pub pcap_sizes: Vec<u64>,
}

impl Output {
    /// Writes the header of every pcap.
    pub fn start_pcaps(&mut self) -> Result<(), (String, io::Error)> {
        let head = pcap::file_header();
        for (name, f) in &mut self.pcaps {
            f.write_all(&head).map_err(|e| (name.clone(), e))?;
        }
        Ok(())
    }

    /// Writes a frame of `iface` into the capture file `file` and the pcap of the port, and counts it
    /// in `counts` once it is in the first; a failure names the file.
    fn frame(
        &mut self,
        file: &str,
        counts: &[AtomicU64],
        iface: u32,
        stamp_ns: i64,
        data: &[u8],
    ) -> Result<(), (String, io::Error)> {
        let written = self.file.write_frame(iface, stamp_ns, data);
        written.map_err(|e| (file.to_owned(), e))?;
        counts[iface as usize].fetch_add(1, Ordering::Relaxed);
        let Some((name, f)) = self.pcaps.get_mut(iface as usize) else {
            return Ok(());
        };
        let mut record = Vec::with_capacity(pcap::RECORD_HEADER_LEN + data.len());
        pcap::push_record(stamp_ns, data, &mut record)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
            .and_then(|()| f.write_all(&record))
            .map_err(|e| (name.clone(), e))
    }

    /// Writes the stats block and syncs every file.
    fn finish(
        self,
        drops: Vec<u64>,
        clocks: Option<ClockOffsets>,
        stop_utc_ns: i64,
    ) -> io::Result<Written> {
        let frames = self.file.frames().to_vec();
        let stats = Stats {
            frames: frames.clone(),
            drops,
            stop_utc_ns: Some(stop_utc_ns),
            clocks,
        };
        let f = self.file.finish(&stats)?;
        f.sync_all()?;
        let size = f.metadata()?.len();
        let mut pcap_sizes = Vec::new();
        for (_, p) in &self.pcaps {
            p.sync_all()?;
            pcap_sizes.push(p.metadata()?.len());
        }
        Ok(Written {
            frames,
            size,
            pcap_sizes,
        })
    }
}

/// The writer thread: frames into the files until `Finish`, every sender is gone, or `abandon`
/// (checked at every message and every [`WRITER_POLL`]).
pub(super) fn write_loop(
    mut out: Output,
    rx: &Receiver<ToWriter>,
    counts: &[AtomicU64],
    abandon: &AtomicBool,
    run_id: u64,
    file: &str,
    main: &Sender<Msg>,
) {
    // The first write error: later frames are read and dropped (the readers never block on a dead
    // writer), and `Finish` answers with it.
    let mut failed: Option<io::Error> = None;
    loop {
        let m = match rx.recv_timeout(WRITER_POLL) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                if abandon.load(Ordering::SeqCst) {
                    return;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if abandon.load(Ordering::SeqCst) {
            // The stop or the failed start gave up on the file: dropping the queue unblocks the
            // readers.
            return;
        }
        let written = match m {
            _ if failed.is_some() && !matches!(m, ToWriter::Finish { .. }) => continue,
            ToWriter::Frame {
                iface,
                stamp_ns,
                data,
            } => out.frame(file, counts, iface, stamp_ns, &data),
            ToWriter::Finish {
                drops,
                clocks,
                stop_utc_ns,
                reply,
            } => {
                let result = match failed {
                    Some(e) => Err(io::Error::new(
                        e.kind(),
                        format!("a frame write failed during the capture ({e})"),
                    )),
                    None => out.finish(drops, clocks, stop_utc_ns),
                };
                let _ = reply.send(result);
                return;
            }
        };
        if let Err((name, e)) = written {
            let msg = format!("writing {name}: {e}; later frames are lost");
            let _ = main.send(Msg::WriteFailed { run_id, msg });
            failed = Some(e);
        }
    }
}
