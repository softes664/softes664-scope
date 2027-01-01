// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which processors send and which record on a machine that does both: the last core for the thread that
//! sends, the others for the recorders. So these two never wait for each other. All else, the other
//! threads of the sender, the agent and its guards too, may still run on any core and hold them up.
//!
//! The traffic sender and the capture agent both go by [`of_this_machine`] and need no agreement.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

/// The folder with a folder of each processor.
const PROCESSORS: &str = "/sys/devices/system/cpu";
/// The files with the processors of a core, in the folder of each of them; the second is the older name.
const OF_CORE: [&str; 2] = ["core_cpus_list", "thread_siblings_list"];

/// The bits of a word of [`Processors`].
const WORD: usize = libc::c_ulong::BITS as usize;
/// A set holds the processors below this number, as `cpu_set_t` does.
const MOST: usize = 1024;

/// A set of processors, in the form of the kernel (`sched_setaffinity(2)`).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Processors(pub(crate) [libc::c_ulong; MOST / WORD]);

impl Processors {
    /// The set in `text`, a list of the kernel such as `0-2,4`; `None` when it is none, or is empty.
    #[must_use]
    pub fn from_list(text: &str) -> Option<Processors> {
        let mut set = Processors::default();
        for range in text.trim_end().split(',') {
            let (first, last) = range.split_once('-').unwrap_or((range, range));
            let (first, last) = (number(first)?, number(last)?);
            if first > last {
                return None;
            }
            for processor in first..=last {
                set.0[processor / WORD] |= 1 << (processor % WORD);
            }
        }
        Some(set)
    }

    /// Has the calling thread run on these processors alone, and the threads and programs that it starts
    /// from then on. It allocates nothing: a program may call it between fork and exec.
    ///
    /// # Errors
    /// The system does not do it: none of them can be used, or this system is no Linux.
    pub fn keep_this_thread(&self) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        return crate::sys::processors::keep_this_thread(self);
        #[cfg(not(target_os = "linux"))]
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Their numbers, in order.
    fn numbers(&self) -> impl Iterator<Item = usize> {
        (0..MOST).filter(|number| self.0[number / WORD] >> (number % WORD) & 1 == 1)
    }

    /// Those that are in this set and, by `also`, in `other` too or not.
    fn and(&self, other: &Processors, also: bool) -> Processors {
        let words = std::array::from_fn(|n| {
            let other = if also { other.0[n] } else { !other.0[n] };
            self.0[n] & other
        });
        Processors(words)
    }

    fn is_empty(&self) -> bool {
        *self == Processors::default()
    }
}

/// The numbers in a row.
impl fmt::Debug for Processors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.numbers()).finish()
    }
}

/// The number of a processor.
fn number(text: &str) -> Option<usize> {
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let number = text.parse().ok().filter(|_| is_number)?;
    (number < MOST).then_some(number)
}

/// The processors of a machine with two cores or more, by what they are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shares {
    /// Those of the last core, for the thread that sends.
    pub sending: Processors,
    /// All others, for the recorders.
    pub recording: Processors,
}

/// The shares of the processors that the calling thread may use; `None` when they are of one core, or
/// this system is no Linux: then nothing is to be set.
///
/// # Errors
/// The system does not tell them, or what it tells makes no sense. Nothing is to be set either.
pub fn of_this_machine() -> io::Result<Option<Shares>> {
    shares(&allowed()?, |processor| {
        of_core(Path::new(PROCESSORS), processor)
    })
}

/// The processors that the calling thread may use; none are known of another system than Linux.
#[cfg_attr(
    not(target_os = "linux"),
    expect(
        clippy::unnecessary_wraps,
        reason = "asking the system for them can fail on Linux"
    )
)]
fn allowed() -> io::Result<Processors> {
    #[cfg(target_os = "linux")]
    return crate::sys::processors::allowed();
    #[cfg(not(target_os = "linux"))]
    Ok(Processors::default())
}

/// Shares out the processors `allowed`; `of_core` gives the list of all processors of the core of one.
///
/// The core for sending is the one whose first processor has the highest number: the system gives most of
/// its own work to the first ones.
fn shares(
    allowed: &Processors,
    of_core: impl Fn(usize) -> io::Result<String>,
) -> io::Result<Option<Shares>> {
    // By the first processor of each, also when that one may not be used.
    let mut cores: BTreeMap<usize, Processors> = BTreeMap::new();
    for processor in allowed.numbers() {
        let text = of_core(processor)?;
        let nonsense = || io::Error::other(format!("processor {processor} is of core {text:?}"));
        let core = Processors::from_list(&text).ok_or_else(nonsense)?;
        let first = core.numbers().next().ok_or_else(nonsense)?;
        let is_new = |other: &Processors| core.and(other, true).is_empty();
        let known = cores.get(&first) == Some(&core) || cores.values().all(is_new);
        if !known || !core.numbers().any(|number| number == processor) {
            return Err(nonsense());
        }
        cores.insert(first, core);
    }
    let Some((_, last)) = cores.pop_last().filter(|_| !cores.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(Shares {
        sending: allowed.and(&last, true),
        recording: allowed.and(&last, false),
    }))
}

/// The list of the processors of the core of `processor`, from the files below `folder`.
fn of_core(folder: &Path, processor: usize) -> io::Result<String> {
    let folder = folder.join(format!("cpu{processor}/topology"));
    let read = |name: &str| {
        let path = folder.join(name);
        fs::read_to_string(&path)
            .map_err(|error| io::Error::other(format!("read of {}: {error}", path.display())))
    };
    let [name, older] = OF_CORE;
    read(name).or_else(|_| read(older))
}

#[cfg(test)]
mod tests;
