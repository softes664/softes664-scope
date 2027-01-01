// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A whole connection on the simulated machine. As its time passes the clocks are looked at, the caller
//! hears and speaks, and what a test has asked for happens; nothing takes the time that it tells of.

use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use scope_core::frame::Net;
use scope_file::traffic::{self, Frame, Traffic};
use softes664_capture_agent::ends::OsError;
use softes664_capture_agent::system::PciIds;

use super::{SimHost, os_error};
use crate::clocks::{Clocks, LOOK_EVERY, Worker};
use crate::host::{ClockReading, Host, PacketSocket, Qdisc};
use crate::kernel::Part;
use crate::locks::RunFolder;
use crate::proto::{self, Answer, Command, PortAsked, Prepare};
use crate::request::Input;
use crate::run::{End, Machine};
use crate::serve::{Installed, serve};

/// The lines for the cards of the simulated machine.
pub(crate) const CONFIG: &str = "card=8086:1533 send=launchtime evidence=test\n";
/// No run takes so long.
const LONGEST: Duration = Duration::from_hours(1);
/// More than a request takes that is there already.
const WITHIN: Duration = Duration::from_secs(20);

/// What happens at a time.
type Event = Box<dyn FnOnce(&mut Stage) + Send>;

/// The machine with what goes on around it.
pub(crate) struct Stage {
    pub(crate) host: SimHost,
    /// The time since the connection.
    now: Duration,
    /// In the order of their times.
    events: Vec<(Duration, Event)>,
    /// What happens so long after the first answer with this name.
    reactions: Vec<(&'static str, Duration, Event)>,
    /// Who looks at the clocks, and the time to the next look.
    clocks: Option<(Worker, Duration)>,
    /// The caller, as long as it is connected.
    pub(crate) caller: Option<SyncSender<io::Result<Vec<u8>>>>,
    pub(crate) output: Output,
    pub(crate) heard: Vec<Heard>,
    pub(crate) told_to_end: bool,
    pub(crate) journal: Vec<String>,
    /// The system keeps the sending thread to its core when it asks.
    pub(crate) may_keep_to_core: bool,
    /// What the sending thread has asked for itself, in its order.
    pub(crate) asked: Vec<&'static str>,
    /// How long the thread that asks for its real-time priority waits until it gets it, and runs again.
    pub(crate) priority_takes: Duration,
    /// How much faster than the time of the machine its time passes; `None` when nothing waits.
    pub(crate) pace: Option<u32>,
}

/// An answer that the caller has heard.
#[derive(Debug, Clone)]
pub(crate) struct Heard {
    pub(crate) at: Duration,
    pub(crate) answer: Answer,
    /// How many changes of the machine there were until then.
    pub(crate) changes: usize,
}

/// What is said to the caller; `None` when it does not listen any more.
#[derive(Debug, Clone)]
pub(crate) struct Output(pub(crate) Arc<Mutex<Option<Vec<u8>>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.0.lock().unwrap().as_mut() {
            Some(said) => said.write(bytes),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The name of `answer`.
pub(crate) fn name(answer: &Answer) -> &'static str {
    match answer {
        Answer::Hello { .. } => "hello",
        Answer::Ready {} => "ready",
        Answer::Begun {} => "begun",
        Answer::Sent { .. } => "sent",
        Answer::Ended { .. } => "ended",
        Answer::Refused { .. } => "refused",
    }
}

/// The traffic of `net` with a frame at each of `times`, in us.
pub(crate) fn traffic(net: Net, times: impl IntoIterator<Item = u64>) -> Traffic {
    let frame = |(place, us): (u32, u64)| {
        let mut bytes = vec![0x5A; 60];
        bytes[..4].copy_from_slice(&place.to_be_bytes());
        Frame {
            t_ns: us * 1_000,
            bytes,
            bad_fcs: false,
        }
    };
    Traffic {
        net,
        speed_mbps: 100,
        periods: 1,
        tool: "scope-traffic 1".to_owned(),
        table_sha256: [1; 32],
        scenario_sha256: None,
        frames: (0..).zip(times).map(frame).collect(),
    }
}

/// The request to send `files` on `tx1` and `tx2` at 100 Mb/s, all its bytes.
pub(crate) fn request(files: &[Traffic]) -> Vec<u8> {
    let files: Vec<Vec<u8>> = files.iter().map(|f| traffic::write(f).unwrap()).collect();
    let port = |(port, file): (&str, &Vec<u8>)| PortAsked {
        port: port.to_owned(),
        bytes: file.len() as u64,
    };
    let prepare = Command::Prepare(Prepare {
        speed_mbps: 100,
        ports: ["tx1", "tx2"].into_iter().zip(&files).map(port).collect(),
    });
    let mut bytes = Vec::new();
    proto::write_line(&mut bytes, &prepare).unwrap();
    bytes.extend(files.concat());
    bytes
}

impl Stage {
    pub(crate) fn new() -> Stage {
        Stage {
            host: SimHost::new(),
            now: Duration::ZERO,
            events: Vec::new(),
            reactions: Vec::new(),
            clocks: None,
            caller: None,
            output: Output(Arc::new(Mutex::new(Some(Vec::new())))),
            heard: Vec::new(),
            told_to_end: false,
            journal: Vec::new(),
            may_keep_to_core: true,
            asked: Vec::new(),
            priority_takes: Duration::ZERO,
            pace: None,
        }
    }

    /// Has `event` happen at `at`.
    pub(crate) fn at(
        mut self,
        at: Duration,
        event: impl FnOnce(&mut Stage) + Send + 'static,
    ) -> Stage {
        self.plan(at, Box::new(event));
        self
    }

    /// Has `event` happen so long `after` the first answer with the name `answer`.
    pub(crate) fn on(
        mut self,
        answer: &'static str,
        after: Duration,
        event: impl FnOnce(&mut Stage) + Send + 'static,
    ) -> Stage {
        self.reactions.push((answer, after, Box::new(event)));
        self
    }

    /// The caller says `command`.
    pub(crate) fn say_command(&mut self, command: &Command) {
        let mut line = Vec::new();
        proto::write_line(&mut line, command).unwrap();
        let caller = self.caller.as_ref().expect("the caller is there");
        caller.send(Ok(line)).unwrap();
    }

    /// Serves a caller that has said `said` and stays connected, with `folder` as the folder of the
    /// program and `config` in the configuration file.
    pub(crate) fn serve(&mut self, folder: &Path, config: Option<&str>, said: Vec<u8>) -> End {
        let (caller, input) = Input::by_hand();
        caller.send(Ok(said)).unwrap();
        self.caller = Some(caller);
        let mut output = self.output.clone();
        self.serve_on(folder, config, input, &mut output)
    }

    /// The same for the caller behind `input` and `output`.
    pub(crate) fn serve_on(
        &mut self,
        folder: &Path,
        config: Option<&str>,
        input: Input,
        output: &mut (impl Write + Send),
    ) -> End {
        let installed = Installed {
            config: folder.join("recorder.conf"),
            ports: vec!["tx1".to_owned(), "tx2".to_owned()],
            run: RunFolder::new(folder.to_owned()),
        };
        if let Some(config) = config {
            std::fs::write(&installed.config, config).unwrap();
        }
        self.host.run = Some(folder.to_owned());
        let end = serve(input, output, &installed, self, WITHIN);
        self.hear();
        end
    }

    /// The machine has let time pass by itself since its raw time was `before_ns`.
    fn go_on_since(&mut self, before_ns: i64) {
        let ns = self.host.system.raw_ns() - before_ns;
        self.now += Duration::from_nanos(ns.unsigned_abs());
    }

    fn plan(&mut self, at: Duration, event: Event) {
        let place = self.events.partition_point(|(other, _)| *other <= at);
        self.events.insert(place, (at, event));
    }

    /// The caller hears what was said since the last time.
    fn hear(&mut self) {
        let said = self.output.0.lock().unwrap().as_mut().map(std::mem::take);
        for line in said.unwrap_or_default().split_inclusive(|&b| b == b'\n') {
            let answer = proto::read_answer(line.strip_suffix(b"\n").unwrap()).unwrap();
            let (at, name) = (self.now, name(&answer));
            self.heard.push(Heard {
                at,
                answer,
                changes: self.host.changes.len(),
            });
            let (now, later) = std::mem::take(&mut self.reactions)
                .into_iter()
                .partition(|(to, ..)| *to == name);
            self.reactions = later;
            for (_, after, event) in now {
                self.plan(at + after, event);
            }
        }
    }

    fn do_what_is_due(&mut self) {
        while self.events.first().is_some_and(|(at, _)| *at <= self.now) {
            self.events.remove(0).1(self);
        }
    }

    /// The time passes, from one thing that happens to the next.
    fn pass(&mut self, time: Duration) {
        self.hear();
        let end = self.now + time;
        assert!(end < LONGEST, "it does not end");
        self.do_what_is_due();
        while self.now < end {
            self.clocks.take_if(|(worker, _)| worker.is_told_to_end());
            let mut step = end.saturating_sub(self.now);
            if let Some((_, to_look)) = self.clocks {
                step = step.min(to_look);
            }
            if let Some((at, _)) = self.events.first() {
                step = step.min(at.saturating_sub(self.now));
            }
            self.host.wait(step);
            self.now += step;
            self.do_what_is_due();
            if let Some((worker, to_look)) = &mut self.clocks {
                *to_look -= step;
                if to_look.is_zero() {
                    let before_ns = self.host.system.raw_ns();
                    worker.look(&mut self.host);
                    *to_look = LOOK_EVERY;
                    self.go_on_since(before_ns);
                }
            }
        }
        if let Some(pace) = self.pace {
            thread::sleep(time / pace);
        }
    }
}

impl Machine for Stage {
    fn keep_clocks(&mut self, ports: &[&str]) -> Clocks {
        let (clocks, mut worker) = Clocks::without_a_thread(ports);
        worker.look(&mut self.host);
        self.clocks = Some((worker, LOOK_EVERY));
        clocks
    }

    fn is_told_to_end(&mut self) -> bool {
        self.told_to_end
    }

    fn say(&mut self, what: &str) {
        self.journal.push(what.to_owned());
    }
}

/// Passes these methods on to the simulated machine.
macro_rules! passes_on {
    ($($name:ident($($given:ident: $kind:ty),*) -> $answer:ty;)*) => {
        $(fn $name(&mut self, $($given: $kind),*) -> Result<$answer, OsError> {
            let before_ns = self.host.system.raw_ns();
            let answer = self.host.$name($($given),*);
            self.go_on_since(before_ns);
            answer
        })*
    };
}

impl Host for Stage {
    passes_on! {
        index(port: &str) -> Option<u32>;
        card(port: &str) -> Option<PciIds>;
        may_sleep(port: &str) -> bool;
        is_recorded(port: &str) -> bool;
        packet_sockets() -> Vec<PacketSocket>;
        qdiscs(port: &str) -> Vec<Qdisc>;
        ethtool(port: &str, part: Part) -> Vec<u32>;
        try_real_time() -> ();
        lock_memory() -> ();
        is_on(port: &str) -> bool;
        has_link(port: &str) -> bool;
        clock_rate(port: &str) -> i64;
        set_on(port: &str, on: bool) -> ();
        set_ethtool(port: &str, part: Part, words: &[u32]) -> ();
        set_qdiscs(port: &str) -> ();
        remove_qdiscs(port: &str) -> ();
        set_clock_rate(port: &str, rate: i64) -> ();
        read_clock(port: &str) -> ClockReading;
        link_losses(port: &str) -> u32;
        restart_card(port: &str) -> ();
        open_sockets(port: &str, with_wrong_fcs: bool) -> ();
        hand_over(port: &str, bytes: &[u8], wrong_fcs: Option<[u8; 4]>, launch_ns: i64) -> ();
        frames_sent(port: &str) -> u64;
    }

    fn raw_ns(&mut self) -> i64 {
        self.host.raw_ns()
    }

    fn keep_to_one_core(&mut self) -> Result<(), OsError> {
        self.asked.push("core");
        self.may_keep_to_core.then_some(()).ok_or_else(os_error)
    }

    fn take_real_time(&mut self) -> Result<(), OsError> {
        self.asked.push("priority");
        self.pass(self.priority_takes);
        self.host.take_real_time()
    }

    fn wait(&mut self, time: Duration) {
        self.pass(time);
    }
}
