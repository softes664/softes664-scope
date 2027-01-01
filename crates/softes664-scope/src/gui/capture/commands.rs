// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Commands`], the two commands of the user's own that a capture is started with: the capture waits for
//! the end of the first, and the second runs when the capture has ended. They are no children of the
//! session: a thread of their own goes on with them when the connection is gone or the window is not painted.

use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

use super::machine::Report;
use super::own::Found;
use super::steady::Steady;
use super::terminal::Terminal;
use super::words;
use crate::command::{self, UserCommand};
use crate::order::{AWAY, Order, Which};
use crate::remote::client;
use crate::signals;

/// How often the thread looks at the commands and the time.
const TURN: Duration = Duration::from_millis(100);

/// How long a command has to end after a SIGTERM before it is killed.
const KILL_AFTER: Duration = Duration::from_secs(5);

/// The most characters of a command in its popup.
const NAME: usize = 40;

/// The exit status of a shell that does not find the program.
const NOT_FOUND: u8 = 127;

/// The commands of a capture, one for the life of the dialog, shared by the dialog, the session's thread
/// and the thread of the commands. No call waits, but [`Commands::quit`] for a command that is just being
/// started.
pub struct Commands {
    /// The user's home folder.
    pub(super) home: Option<PathBuf>,
    /// Without a session the capture has ended after this time, [`AWAY`]; the tests shorten it.
    pub(super) away: Duration,
    /// [`KILL_AFTER`]; the tests shorten it.
    pub(super) kill_after: Duration,
    /// No command starts any more. Held while one is started; locked before `state`, never after it.
    quit: Mutex<bool>,
    state: Mutex<State>,
}

/// What the dialog shows of the commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// A command is still to run or to end.
    pub at_work: bool,
    /// While one runs, and after a failure until [`Commands::close`].
    pub popup: Option<Popup>,
}

/// What the popup shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub which: Which,
    /// As [`name`].
    pub name: String,
    /// How long it has been running; `None` when all is over and the popup waits for the user.
    pub lasts: Option<Duration>,
    /// It got a signal and is still there.
    pub ending: bool,
    pub terminal: Terminal,
    /// The lines of the terminal that are no output: the commands themselves.
    pub prompts: Vec<String>,
    /// How the commands failed or that they were cancelled.
    pub told: Vec<String>,
}

/// As long as it lives a session is up or being opened.
pub struct InSession(Arc<Commands>);

struct State {
    /// How many [`InSession`] live.
    sessions: usize,
    /// The agent has answered a command sent then.
    heard: Steady,
    /// The thread runs.
    thread: bool,
    work: Work,
}

/// The commands of one capture.
#[derive(Default)]
struct Work {
    order: Order,
    before: Option<One>,
    after: Option<One>,
    log: Option<PathBuf>,
    /// The name of the capture, once it is known.
    capture: Option<String>,
    terminal: Terminal,
    /// As [`Popup::told`].
    told: Vec<String>,
}

#[derive(Default)]
struct One {
    line: String,
    /// The user wants its end.
    cancelled: bool,
    /// While it runs.
    runs: Option<Runs>,
}

struct Runs {
    command: UserCommand,
    since: Steady,
    /// Since when it has a SIGTERM from here; it ends only with all it has started then.
    signalled: Option<Steady>,
}

/// What the thread does next.
enum Step {
    Start(Which),
    Wait,
    Done,
}

impl Commands {
    pub fn new() -> Self {
        Self {
            home: client::home(),
            away: AWAY,
            kill_after: KILL_AFTER,
            quit: Mutex::new(false),
            state: Mutex::new(State {
                sessions: 0,
                heard: Steady::now(),
                thread: false,
                work: Work::default(),
            }),
        }
    }

    /// The End System is reserved for a capture with these commands, if any: the first one runs from now on.
    /// What they write goes to the file `log`, a new one. Takes the place of those before.
    pub fn begin(self: &Arc<Self>, before: Option<String>, after: Option<String>, log: PathBuf) {
        let quit = lock(&self.quit);
        if *quit {
            return;
        }
        let one = |line| One {
            line,
            ..One::default()
        };
        let mut work = Work {
            order: Order::new(before.is_some(), after.is_some()),
            before: before.map(one),
            after: after.map(one),
            ..Work::default()
        };
        if work.order.at_work() {
            let _ = fs::remove_file(&log);
            work.log = Some(log);
        }
        let mut state = self.now();
        state.heard = Steady::now();
        work.terminal.number = state.work.terminal.number;
        state.work = work;
        if state.work.order.at_work() && !state.thread {
            state.thread = true;
            let commands = Arc::clone(self);
            thread::spawn(move || commands.run());
        }
    }

    /// As [`Order::may_start`].
    pub fn may_start(&self) -> Option<bool> {
        self.now().work.order.may_start()
    }

    /// The user wants the end of the command `which`, if it runs: it gets a SIGTERM, and a SIGKILL if that
    /// does not end it. No capture is made after the first one.
    pub fn cancel(&self, which: Which) {
        let work = &mut self.now().work;
        if work.order.current() != Some(which) {
            return;
        }
        if which == Which::Before {
            work.order.cancel();
        }
        if let Some(one) = work.one(which) {
            one.cancelled = true;
            one.terminate();
        }
    }

    /// As [`Order::no_capture`].
    pub fn no_capture(&self) {
        self.now().work.order.no_capture();
    }

    /// Takes note of what the session's thread reports, before the dialog gets it.
    pub fn on(&self, report: &Report) {
        if let Report::Kept(place) = report {
            self.move_log(place.commands_log());
        }
        let mut state = self.now();
        let State { heard, work, .. } = &mut *state;
        match report {
            Report::Started { capture } => work.capture = Some(capture.clone()),
            Report::Heard(sent) => *heard = (*heard).max(*sent),
            // else a recorder may still need the link
            Report::Stopped(finished) if finished.waits.is_none() => work.order.capture_over(),
            Report::Connected { found, .. } => match found {
                Found::Nothing(_) => work.order.capture_over(),
                Found::Running { running, .. } => {
                    // the name is not known after a start without an answer
                    let own = work.capture.get_or_insert_with(|| running.capture.clone());
                    if *own != running.capture {
                        work.order.capture_over();
                    }
                }
                Found::Ended { .. } => {}
            },
            _ => {}
        }
    }

    /// The capture has its folder: the log goes there, to `to`.
    fn move_log(&self, to: PathBuf) {
        let from = {
            let work = &self.now().work;
            work.log.clone().filter(|_| !work.order.is_over())
        };
        let Some(from) = from else { return };
        // without a first command there is none yet
        if fs::rename(&from, &to).is_ok() || !from.exists() {
            self.now().work.log = Some(to);
        }
    }

    /// A session is being opened: until the guard is dropped the capture does not count as ended for want
    /// of an answer.
    pub fn session(self: &Arc<Self>) -> InSession {
        self.now().sessions += 1;
        InSession(Arc::clone(self))
    }

    /// The viewer ends: a command that runs gets a SIGTERM, and none starts any more.
    pub fn quit(&self) {
        let mut quit = lock(&self.quit);
        *quit = true;
        let work = &mut self.now().work;
        work.order.quit();
        for one in [&mut work.before, &mut work.after].into_iter().flatten() {
            one.terminate();
        }
    }

    /// From now on a signal that ends the viewer does so only after [`Commands::quit`].
    pub fn quit_on_signals(self: &Arc<Self>) -> io::Result<()> {
        let ending = signals::ending().into_iter();
        let mut signals = Signals::new(ending.filter(|&s| !signals::ignored(s)))?;
        let commands = Arc::clone(self);
        thread::spawn(move || {
            for signal in signals.forever() {
                commands.quit();
                let _ = emulate_default_handler(signal);
            }
        });
        Ok(())
    }

    pub fn look(&self) -> Look {
        let state = self.now();
        Look {
            at_work: state.thread,
            popup: state.work.popup(),
        }
    }

    /// The user has read what failed.
    pub fn close(&self) {
        self.now().work.told.clear();
    }

    /// Ends what a test has started.
    #[cfg(test)]
    pub(super) fn kill(&self) {
        self.quit();
        let work = &mut self.now().work;
        for one in [&mut work.before, &mut work.after].into_iter().flatten() {
            one.end(Duration::ZERO);
        }
    }

    /// The state, with the commands that have ended by now marked so.
    fn now(&self) -> MutexGuard<'_, State> {
        let mut state = lock(&self.state);
        for which in [Which::Before, Which::After] {
            state.work.look_at(which);
        }
        state
    }

    /// The thread: goes on until nothing is left to do.
    fn run(&self) {
        loop {
            let step = self.step();
            self.read();
            match step {
                Step::Start(which) => self.start(which),
                Step::Wait => thread::sleep(TURN),
                Step::Done => {
                    self.now().thread = false;
                    return;
                }
            }
        }
    }

    /// Reads what the popup shows of the log.
    fn read(&self) {
        let (log, mut terminal) = {
            let work = &self.now().work;
            let shows = work.order.current().is_some() || !work.told.is_empty();
            let Some(log) = work.log.clone().filter(|_| shows) else {
                return;
            };
            (log, work.terminal.clone())
        };
        if terminal.read(&log).is_ok() {
            self.now().work.terminal = terminal;
        }
    }

    fn step(&self) -> Step {
        let mut state = self.now();
        if state.sessions == 0 && Steady::now().since(state.heard) >= self.away {
            state.work.order.capture_over();
        }
        let work = &mut state.work;
        if work.order.is_over()
            && let Some(before) = &mut work.before
        {
            before.terminate();
        }
        for one in [&mut work.before, &mut work.after].into_iter().flatten() {
            one.end(self.kill_after);
        }
        if let Some(which) = work.order.take_next() {
            return Step::Start(which);
        }
        if work.order.at_work() {
            return Step::Wait;
        }
        Step::Done
    }

    /// Starts a command, unless the viewer ends. The state is free meanwhile: a folder on
    /// a slow disk would hold up the window.
    fn start(&self, which: Which) {
        let quit = lock(&self.quit);
        if *quit {
            return self.now().work.order.ended(which, true);
        }
        let (line, log) = {
            let work = &mut self.now().work;
            let log = work.log.clone();
            let Some(one) = work.one(which) else { return };
            (one.line.clone(), log)
        };
        let log = log.and_then(|log| open_log(&log, &line).ok());
        let from = log.as_ref().map_or(0, |(_, from)| *from);
        {
            // behind a failure the second one goes on in the terminal of the first
            let work = &mut self.now().work;
            if work.told.is_empty() {
                work.terminal = work.terminal.next(&line, from);
            }
        }
        let started = spawn(&line, self.home.as_deref(), log.map(|(file, _)| file));
        let work = &mut self.now().work;
        match started {
            Ok(command) => {
                if let Some(one) = work.one(which) {
                    one.runs = Some(Runs {
                        command,
                        since: Steady::now(),
                        signalled: None,
                    });
                }
            }
            Err(how) => work.has_ended(which, &how),
        }
    }
}

impl Drop for InSession {
    fn drop(&mut self) {
        self.0.now().sessions -= 1;
    }
}

impl Work {
    fn one(&mut self, which: Which) -> Option<&mut One> {
        match which {
            Which::Before => self.before.as_mut(),
            Which::After => self.after.as_mut(),
        }
    }

    /// Marks the command as ended if it runs no more.
    fn look_at(&mut self, which: Which) {
        let Some(runs) = self.one(which).and_then(|one| one.runs.as_mut()) else {
            return;
        };
        // after a signal it has ended only with all it has started
        let how = match runs.command.ended() {
            _ if runs.signalled.is_some() && runs.command.group_left() => return,
            Ok(None) => return,
            Ok(Some(status)) => Ok(status),
            Err(_) => Ok(u8::MAX),
        };
        self.has_ended(which, &how);
    }

    /// The command has ended as `how` says: its exit status, or why `sh` was not started.
    fn has_ended(&mut self, which: Which, how: &Result<u8, String>) {
        let both = self.before.is_some() && self.after.is_some();
        let Some(one) = self.one(which) else { return };
        let signalled = one.runs.take().is_some_and(|runs| runs.signalled.is_some());
        let why = match how {
            _ if one.cancelled => "was cancelled".to_owned(),
            _ if signalled => "was ended".to_owned(),
            Ok(0) => String::new(),
            _ => words::script_failed(how),
        };
        // with two of them it has to say which
        let name = both.then(|| format!(" {}", name(&one.line)));
        let then = match which {
            Which::Before => " No capture was made.",
            Which::After => "",
        };
        self.order.ended(which, why.is_empty());
        if !why.is_empty() {
            let name = name.unwrap_or_default();
            self.told.push(format!("The script{name} {why}.{then}"));
        }
    }

    fn popup(&self) -> Option<Popup> {
        let current = self.order.current();
        if current.is_none() && self.told.is_empty() {
            return None;
        }
        let last = if self.after.is_some() {
            Which::After
        } else {
            Which::Before
        };
        let which = current.unwrap_or(last);
        let one = match which {
            Which::Before => self.before.as_ref()?,
            Which::After => self.after.as_ref()?,
        };
        let both = [&self.before, &self.after].into_iter().flatten();
        let runs = one.runs.as_ref();
        let lasts = runs.map(|runs| Steady::now().since(runs.since));
        // that of the first one is not to be seen when the second begins
        let is_new = current.is_some() && runs.is_none() && self.told.is_empty();
        let terminal = if is_new {
            self.terminal.next(&one.line, 0)
        } else {
            self.terminal.clone()
        };
        Some(Popup {
            which,
            name: name(&one.line),
            lasts: current.map(|_| lasts.unwrap_or_default()),
            ending: one.cancelled || runs.is_some_and(|runs| runs.signalled.is_some()),
            terminal,
            prompts: both.map(|one| prompt(&one.line)).collect(),
            told: self.told.clone(),
        })
    }
}

impl One {
    /// Sends a SIGTERM to the command and all it has started, if it runs and got none before.
    fn terminate(&mut self) {
        if let Some(runs) = self.runs.as_mut().filter(|runs| runs.signalled.is_none()) {
            runs.command.signal_group(libc::SIGTERM);
            runs.signalled = Some(Steady::now());
        }
    }

    /// Goes on with the end of a cancelled command, and kills what is left `long` after its SIGTERM.
    fn end(&mut self, long: Duration) {
        if self.cancelled {
            self.terminate();
        }
        if let Some(runs) = &mut self.runs
            && let Some(signalled) = runs.signalled
            && Steady::now().since(signalled) >= long
        {
            runs.command.signal_group(libc::SIGKILL);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What stands before the output of the command `line`.
pub fn prompt(line: &str) -> String {
    format!("$ {line}")
}

/// Opens the log and writes the command `line` there, on a line of its own; also where that begins.
fn open_log(path: &Path, line: &str) -> io::Result<(File, u64)> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut log = File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let mut last = *b"\n";
    if log.seek(SeekFrom::End(-1)).is_ok() {
        log.read_exact(&mut last)?;
    }
    if last != *b"\n" {
        writeln!(log)?;
    }
    let from = log.metadata()?.len();
    writeln!(log, "{}", prompt(line))?;
    Ok((log, from))
}

/// Starts `line`, whose output goes to `log` or nowhere; else the exit status that stands for the failure,
/// or why there is none.
fn spawn(
    line: &str,
    home: Option<&Path>,
    log: Option<File>,
) -> Result<UserCommand, Result<u8, String>> {
    let mut command = command::sh(line);
    command.stdin(Stdio::null());
    // else a Python script shows nothing before its end
    command.env("PYTHONUNBUFFERED", "1");
    match log.and_then(|log| Some((log.try_clone().ok()?, log))) {
        Some((out, err)) => command.stdout(out).stderr(err),
        None => command.stdout(Stdio::null()).stderr(Stdio::null()),
    };
    let dir = match folder(line, home) {
        Folder::Of(dir) => Some(dir),
        Folder::Home | Folder::Relative => home.map(Path::to_owned),
    };
    if let Some(dir) = &dir {
        command.current_dir(dir);
    }
    UserCommand::spawn_group(&mut command).map_err(|e| {
        if dir.is_some_and(|dir| !dir.is_dir()) {
            Ok(NOT_FOUND)
        } else {
            Err(e.to_string())
        }
    })
}

/// The folder a command runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// That of its program, given by the full path.
    Of(PathBuf),
    /// The user's home folder.
    Home,
    /// None: its program is given by a relative path.
    Relative,
}

/// The folder of the command `line` for a user whose home folder is `home`.
pub fn folder(line: &str, home: Option<&Path>) -> Folder {
    let line = line.trim_start_matches(is_blank);
    let Some(word) = first_word(line) else {
        return Folder::Home;
    };
    // in quotes `sh` does not read it as the home folder
    let path = match (line.strip_prefix("~/"), home) {
        (Some(_), Some(home)) => home.join(word[1..].trim_start_matches('/')),
        (None, _) if !line.starts_with('~') => PathBuf::from(&word),
        _ => return Folder::Home,
    };
    if path.is_absolute() {
        let dir = path.parent().map(Path::to_owned);
        return dir.map_or(Folder::Home, Folder::Of);
    }
    let is_name = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let sets_variable = word.split_once('=').is_some_and(|(name, _)| is_name(name));
    if word.contains('/') && !sets_variable {
        Folder::Relative
    } else {
        Folder::Home
    }
}

/// The program of `line` is given by a relative path: such a command is not run.
pub fn is_relative(line: &str) -> bool {
    // the home folder makes no difference to that
    folder(line, None) == Folder::Relative
}

/// What the popup calls the command `line`: the file of its script, or, when it is more than one program with its
/// arguments, the beginning of the line.
fn name(line: &str) -> String {
    let line = line.trim();
    let script = first_word(line).filter(|_| !line.contains([';', '&', '|', '<', '>', '\n']));
    let file = script.filter(|word| word.contains('/') && !word.contains('='));
    let file = file.and_then(|word| Some(Path::new(&word).file_name()?.to_str()?.to_owned()));
    let name = file.unwrap_or_else(|| line.to_owned());
    match name.char_indices().nth(NAME) {
        Some((at, _)) => format!("{}…", &name[..at]),
        None => name,
    }
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

/// The first word of `line` as `sh` reads it, without its quotes; `None` when that takes more than quotes
/// and backslashes.
fn first_word(line: &str) -> Option<String> {
    let mut word = String::new();
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('$' | '`' | '*' | '?' | '[' | '{', _) | ('\\', Some(_)) => return None,
            ('\\', None) => word.push(chars.next()?),
            (c, Some(q)) if c == q => quote = None,
            ('\'' | '"', None) => quote = Some(c),
            (c, None) if is_blank(c) || ";&|<>()".contains(c) => break,
            _ => word.push(c),
        }
    }
    quote.is_none().then_some(word)
}
