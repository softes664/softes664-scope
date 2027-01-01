// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! This Linux as a [`Host`]: files of `/sys` and `/proc`, `tc`, and the system calls of the modules
//! below, one in each function.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use signal_hook::consts::{SIGINT, SIGTERM};
use softes664_capture_agent::ends::OsError;
use softes664_capture_agent::sysfs::Sysfs;
use softes664_capture_agent::system::PciIds;

use crate::clocks::Clocks;
use crate::cores;
use crate::count;
use crate::host::{ClockReading, Host, PacketSocket, Qdisc};
use crate::kernel::{self, EthtoolWords, Part, Statistic};
use crate::locks;
use crate::run::Machine;
use socket::Socket;

mod child;
mod clock;
mod files;
mod ioctl;
pub(crate) mod processors;
mod rights;
mod socket;

/// The packet sockets of the machine.
const PACKET_SOCKETS: &str = "/proc/net/packet";

/// The machine this program runs on.
#[derive(Debug)]
pub struct Linux {
    agent_data: PathBuf,
    /// The ports have a card, by whose clock the frames go out and which counts them.
    has_cards: bool,
    /// The open sockets of each port.
    sockets: BTreeMap<String, Sockets>,
    /// The place of the count of each port among the statistics of its driver, once it was looked up.
    counts: BTreeMap<String, Statistic>,
    /// The program was told to end ([`Linux::heed_signals`]).
    told_to_end: Arc<AtomicBool>,
}

/// The sockets of a port.
#[derive(Debug)]
struct Sockets {
    /// For frames whose FCS the card makes.
    own_fcs: Socket,
    /// For those that bring one, if the port has any.
    given_fcs: Option<Socket>,
}

impl Linux {
    /// The machine, whose capture agent has its data folder at `agent_data`.
    #[must_use]
    pub fn new(agent_data: PathBuf) -> Linux {
        Linux {
            agent_data,
            has_cards: true,
            sockets: BTreeMap::new(),
            counts: BTreeMap::new(),
            told_to_end: Arc::default(),
        }
    }

    /// The same, for ports without a card, for tests on a pair of virtual ones: the frames go out as they
    /// are handed over, whatever their times, and the kernel counts them.
    #[must_use]
    pub fn without_cards(agent_data: PathBuf) -> Linux {
        Linux {
            has_cards: false,
            ..Linux::new(agent_data)
        }
    }

    /// From now on SIGTERM and SIGINT end this program no more: they are told by
    /// [`Machine::is_told_to_end`]. The handler does nothing but note that one came. The programs
    /// that this one starts take them as ever, and are in a group of their own.
    ///
    /// # Errors
    /// The system does not do it.
    pub fn heed_signals(&mut self) -> Result<(), OsError> {
        for signal in [SIGTERM, SIGINT] {
            let registered = signal_hook::flag::register(signal, Arc::clone(&self.told_to_end));
            registered.map_err(|error| failed("watch for the signals", &error))?;
        }
        Ok(())
    }
}

/// The failure of a frame for a port without open sockets, or without the one it needs.
fn not_open() -> OsError {
    failed("send of a frame", &"the socket is not open")
}

/// The file `file` of the interface `port`.
fn file_of(port: &str, file: &str) -> PathBuf {
    Path::new("/sys/class/net").join(port).join(file)
}

/// Asks the driver of `port`, by the request `words`, to read or to set `part`; gives its answer.
fn ask(port: &str, part: Part, mut words: EthtoolWords) -> Result<EthtoolWords, OsError> {
    let answer = ioctl::ethtool(port, &mut words);
    answer.map_err(|error| failed(&format!("ethtool, {}", part.name()), &error))?;
    Ok(words)
}

/// The place of `name` among the statistics of the driver of `port`.
fn find_statistic(port: &str, name: &str) -> Result<Statistic, OsError> {
    let failed = |why: &dyn ToString| failed("names of the statistics", &why.to_string());
    let mut words = kernel::statistics_count_request();
    ioctl::ethtool(port, &mut words).map_err(|error| failed(&error))?;
    let count = kernel::statistics_count(&words).map_err(|why| failed(&why))?;
    let mut words = kernel::statistics_names_request(count);
    ioctl::ethtool(port, &mut words).map_err(|error| failed(&error))?;
    Statistic::find(name, &words, count).map_err(|why| failed(&why))
}

/// The value of `statistic` of the driver of `port`, which has the card tell it.
fn read_statistic(port: &str, statistic: &Statistic) -> Result<u64, OsError> {
    let failed = |why: &dyn ToString| failed("read of the statistics", &why.to_string());
    let mut words = statistic.request();
    ioctl::ethtool(port, &mut words).map_err(|error| failed(&error))?;
    statistic.value(&words).map_err(|why| failed(&why))
}

/// The failure `why` of the work `what`.
fn failed(what: &str, why: &impl ToString) -> OsError {
    OsError {
        what: what.to_owned(),
        why: why.to_string(),
    }
}

impl Host for Linux {
    fn index(&mut self, port: &str) -> Result<Option<u32>, OsError> {
        let path = file_of(port, "ifindex");
        match files::number(&path) {
            Ok(index) => Ok(Some(index)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(files::unread(&path, &error)),
        }
    }

    fn card(&mut self, port: &str) -> Result<Option<PciIds>, OsError> {
        Sysfs::new(Path::new("/"), port).pci_ids()
    }

    fn may_sleep(&mut self, port: &str) -> Result<bool, OsError> {
        let path = file_of(port, "device/power/control");
        let control = files::text(&path).map_err(|error| files::unread(&path, &error))?;
        Ok(control != "on")
    }

    fn is_recorded(&mut self, port: &str) -> Result<bool, OsError> {
        locks::is_recorded(&self.agent_data, port)
    }

    fn packet_sockets(&mut self) -> Result<Vec<PacketSocket>, OsError> {
        let path = Path::new(PACKET_SOCKETS);
        let text = files::text(path).map_err(|error| files::unread(path, &error))?;
        kernel::packet_sockets(&text).map_err(|why| files::unread(path, &io::Error::other(why)))
    }

    fn qdiscs(&mut self, port: &str) -> Result<Vec<Qdisc>, OsError> {
        let text = child::tc(&["qdisc", "show", "dev", port])?;
        kernel::qdiscs(&text).map_err(|why| failed("tc qdisc show", &why))
    }

    fn ethtool(&mut self, port: &str, part: Part) -> Result<Vec<u32>, OsError> {
        let mut answer = ask(port, part, kernel::read_request(part))?;
        if part == Part::Link {
            let request = kernel::link_request(&answer);
            answer = ask(port, part, request.map_err(|why| failed("ethtool", &why))?)?;
        }
        let whole = kernel::structure(part, &answer).map(<[u32]>::to_vec);
        whole.ok_or_else(|| failed("ethtool", &"the answer is not whole"))
    }

    fn try_real_time(&mut self) -> Result<(), OsError> {
        rights::try_real_time().map_err(|error| failed("SCHED_FIFO", &error))
    }

    fn lock_memory(&mut self) -> Result<(), OsError> {
        rights::lock_memory().map_err(|error| failed("mlockall", &error))
    }

    fn is_on(&mut self, port: &str) -> Result<bool, OsError> {
        let flags = ioctl::flags(port).map_err(|error| failed("read of the flags", &error))?;
        Ok(flags & ioctl::UP != 0)
    }

    fn has_link(&mut self, port: &str) -> Result<bool, OsError> {
        let path = file_of(port, "carrier");
        match files::number(&path) {
            Ok(carrier) => Ok(carrier == 1),
            // A port that is switched off.
            Err(error) if error.raw_os_error() == Some(libc::EINVAL) => Ok(false),
            Err(error) => Err(files::unread(&path, &error)),
        }
    }

    fn clock_rate(&mut self, port: &str) -> Result<i64, OsError> {
        clock::rate(&file_of(port, "device/ptp"))
    }

    fn set_on(&mut self, port: &str, on: bool) -> Result<(), OsError> {
        let what = if on { "switch on" } else { "switch off" };
        let flags = ioctl::flags(port).map_err(|error| failed(what, &error))?;
        let flags = if on {
            flags | ioctl::UP
        } else {
            flags & !ioctl::UP
        };
        ioctl::set_flags(port, flags).map_err(|error| failed(what, &error))
    }

    fn set_ethtool(&mut self, port: &str, part: Part, words: &[u32]) -> Result<(), OsError> {
        let request = kernel::write_request(part, words)
            .ok_or_else(|| failed("ethtool", &"the setting is not whole"))?;
        ask(port, part, request).map(|_| ())
    }

    fn set_qdiscs(&mut self, port: &str) -> Result<(), OsError> {
        for arguments in kernel::sending_qdiscs(port, self.has_cards) {
            child::tc(&arguments)?;
        }
        Ok(())
    }

    fn remove_qdiscs(&mut self, port: &str) -> Result<(), OsError> {
        child::tc(&["qdisc", "del", "dev", port, "root"]).map(|_| ())
    }

    fn set_clock_rate(&mut self, port: &str, rate: i64) -> Result<(), OsError> {
        clock::set_rate(&file_of(port, "device/ptp"), rate)
    }

    fn read_clock(&mut self, port: &str) -> Result<ClockReading, OsError> {
        clock::read(&file_of(port, "device/ptp"))
    }

    fn link_losses(&mut self, port: &str) -> Result<u32, OsError> {
        let path = file_of(port, "carrier_down_count");
        files::number(&path).map_err(|error| files::unread(&path, &error))
    }

    fn restart_card(&mut self, port: &str) -> Result<(), OsError> {
        if !self.has_cards {
            return Ok(());
        }
        let answer = ioctl::ethtool(port, &mut kernel::restart_request());
        answer.map_err(|error| failed("restart of the card", &error))
    }

    fn raw_ns(&mut self) -> i64 {
        clock::raw_ns()
    }

    fn keep_to_one_core(&mut self) -> Result<(), OsError> {
        let shares = cores::of_this_machine().map_err(|error| failed("its cores", &error))?;
        let Some(shares) = shares else {
            return Ok(());
        };
        let kept = shares.sending.keep_this_thread();
        kept.map_err(|error| failed("sched_setaffinity", &error))
    }

    fn take_real_time(&mut self) -> Result<(), OsError> {
        rights::take_real_time().map_err(|error| failed("SCHED_FIFO", &error))
    }

    fn open_sockets(&mut self, port: &str, with_wrong_fcs: bool) -> Result<(), OsError> {
        let index = self.index(port)?;
        let index = index.ok_or_else(|| failed("packet socket", &"no such interface"))?;
        // Room for all frames that a card can hold is a right over the whole machine, which a test on
        // virtual ports need not have.
        let open = |given_fcs| {
            Socket::open(index, given_fcs, self.has_cards)
                .map_err(|error| failed("packet socket", &error))
        };
        let sockets = Sockets {
            own_fcs: open(false)?,
            given_fcs: with_wrong_fcs.then(|| open(true)).transpose()?,
        };
        self.sockets.insert(port.to_owned(), sockets);
        Ok(())
    }

    fn hand_over(
        &mut self,
        port: &str,
        bytes: &[u8],
        wrong_fcs: Option<[u8; 4]>,
        launch_ns: i64,
    ) -> Result<(), OsError> {
        let sockets = self.sockets.get(port).ok_or_else(not_open)?;
        let sent = match wrong_fcs {
            None => sockets.own_fcs.send(bytes, &[], launch_ns),
            Some(fcs) => {
                let socket = sockets.given_fcs.as_ref().ok_or_else(not_open)?;
                socket.send(bytes, &fcs, launch_ns)
            }
        };
        sent.map_err(|error| failed("send of a frame", &error))
    }

    fn frames_sent(&mut self, port: &str) -> Result<u64, OsError> {
        if !self.has_cards {
            let path = file_of(port, "statistics/tx_packets");
            let count = files::number(&path).map_err(|error| files::unread(&path, &error))?;
            return Ok(count.into());
        }
        let statistic = match self.counts.get(port) {
            Some(statistic) => *statistic,
            None => find_statistic(port, count::TX_PACKETS)?,
        };
        let sent = read_statistic(port, &statistic);
        // The number of the statistics goes by that of the queues: after a change the place is looked up anew.
        match sent {
            Ok(_) => self.counts.insert(port.to_owned(), statistic),
            Err(_) => self.counts.remove(port),
        };
        sent
    }

    fn wait(&mut self, time: Duration) {
        thread::sleep(time);
    }
}

impl Machine for Linux {
    fn keep_clocks(&mut self, ports: &[&str]) -> Clocks {
        // It asks nothing of the agent.
        Clocks::start(ports, Linux::new(PathBuf::new()))
    }

    fn is_told_to_end(&mut self) -> bool {
        self.told_to_end.load(Ordering::Relaxed)
    }

    fn say(&mut self, what: &str) {
        // Nobody has to listen.
        let _ = writeln!(io::stderr(), "softes664-traffic-sender: {what}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Linux has the interface `lo`, with the index 1 and without a card.
    #[test]
    fn the_loopback_interface_is_read() {
        let mut host = Linux::new(PathBuf::from("/nonexistent"));
        assert_eq!(host.index("lo"), Ok(Some(1)));
        assert_eq!(host.card("lo"), Ok(None));
        assert!(host.packet_sockets().is_ok());
        assert!(host.is_recorded("lo").is_err());
        assert_eq!(host.index("nosuch0"), Ok(None));
        assert_eq!(host.is_on("lo"), Ok(true));
        assert_eq!(host.has_link("lo"), Ok(true));
        assert!(host.clock_rate("lo").is_err());
        for part in Part::ALL {
            assert!(host.ethtool("nosuch0", part).is_err());
        }
        assert!(host.is_on("nosuch0").is_err());
        assert!(host.has_link("nosuch0").is_err());
        assert!(host.link_losses("lo").is_ok());
        assert!(host.link_losses("nosuch0").is_err());
        assert!(host.read_clock("lo").is_err());
        assert!(host.open_sockets("nosuch0", false).is_err());
        assert!(host.hand_over("lo", &[0; 60], None, 0).is_err());
        assert!(host.frames_sent("nosuch0").is_err());
        // Its driver has no statistics.
        assert!(host.frames_sent("lo").is_err());
    }

    #[test]
    fn the_raw_clock_goes_on() {
        let mut host = Linux::new(PathBuf::from("/nonexistent"));
        let before_ns = host.raw_ns();
        host.wait(Duration::from_millis(20));
        let passed_ns = host.raw_ns() - before_ns;
        assert!(
            (19_000_000..60_000_000_000).contains(&passed_ns),
            "{passed_ns}"
        );
    }
}
