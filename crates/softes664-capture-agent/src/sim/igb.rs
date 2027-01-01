// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated card: an I350 as its driver igb and the ethtool layer of Linux 7.0 present it.
//!
//! Input: requests as bytes and what happens to the port. Output: the answers as bytes, laid out
//! by hand from `linux/ethtool.h`, and the state of the port. It follows `igb_ethtool.c`,
//! `igb_main.c`, `igb_ptp.c` and `net/ethtool/ioctl.c` where they surprise:
//!
//! - the counters of the card come into the statistics only while the link speed of the driver is
//!   not 0, and the register dump shows those of the last time;
//! - a change of the queues needs `other_count` 1, which igb reports only with MSI-X;
//! - a change of the queues or of rx-all restarts the port, and so the clock of the card.
//!
//! Not simulated: the periodic refresh of the statistics by the driver, which would hide that the
//! recorder forgot one, and whether a restart clears counters not yet read.

use super::names::{FEATURES, OF_A_QUEUE, STATISTICS};
use crate::ethtool::{Call, Request};

pub(super) const NOT_PERMITTED: &str = "operation not permitted";
const INVALID: &str = "invalid argument";
const NOT_SUPPORTED: &str = "operation not supported";
const OUT_OF_RANGE: &str = "numerical result out of range";

/// `HWTSTAMP_FILTER_ALL`.
pub(crate) const FILTER_ALL: i32 = 1;
/// The most queues of an I350 (`IGB_MAX_RX_QUEUES`).
const QUEUES_MAX: u32 = 8;
/// The 32-bit words of the register dump (`IGB_REGS_LEN`).
const DUMP_WORDS: usize = 740;
/// The version word of the dump: the form, the revision of the card, its device id.
const DUMP_VERSION: u32 = 1 << 24 | 1 << 16 | 0x1521;
/// The words of a mask of link modes (`__ETHTOOL_LINK_MODE_MASK_NU32` for 125 modes).
const MODE_WORDS: u8 = 4;

/// Frames that the card counts instead of delivering them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Of `rx_missed_errors`.
    pub(crate) missed: u64,
    /// Of `rx_errors`.
    pub(crate) errors: u64,
    /// Of RFC.
    pub(crate) rfc: u64,
    /// Of RJC.
    pub(crate) rjc: u64,
}

impl Counts {
    pub(crate) fn add(&mut self, more: Counts) {
        self.missed += more.missed;
        self.errors += more.errors;
        self.rfc += more.rfc;
        self.rjc += more.rjc;
    }
}

/// The clock of the card.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SimClock {
    /// How much faster than the clock of the host it runs.
    pub(crate) rate_ppb: i64,
    /// What it showed at `at_ns`.
    shown_ns: i64,
    /// The time of the host when it was set.
    at_ns: u64,
}

impl SimClock {
    /// Its time at `now_ns`.
    pub(crate) fn at(&self, now_ns: u64) -> i64 {
        let passed = i64::try_from(now_ns - self.at_ns).unwrap();
        // us times ppb over 10^6 are ns; the product stays within 64 bits for days.
        self.shown_ns + passed + passed / 1000 * self.rate_ppb / 1_000_000
    }

    /// Sets it to `shown_ns` at `now_ns`.
    pub(crate) fn set(&mut self, shown_ns: i64, now_ns: u64) {
        (self.shown_ns, self.at_ns) = (shown_ns, now_ns);
    }
}

/// The card with its driver.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "states of the card and of its kernel that a test sets each by itself"
)]
pub(crate) struct Igb {
    /// The name of the driver.
    pub(crate) driver: &'static str,
    /// Whether it has MSI-X.
    pub(crate) msix: bool,
    /// Its combined channels.
    pub(crate) queues: u32,
    /// The features that are on.
    pub(crate) on: Vec<&'static str>,
    /// The features the driver lets anybody change (`hw_features`).
    pub(crate) changeable: Vec<&'static str>,
    /// A name that is missing among the features, as on a kernel without it.
    pub(crate) without: Option<&'static str>,
    /// What the card has counted since the driver read it last.
    pub(crate) waiting: Counts,
    /// What the driver has read so far.
    pub(crate) read: Counts,
    /// Whether the card has a link, its register STATUS.
    pub(crate) link: bool,
    /// The link speed the driver keeps, 0 without a link.
    pub(crate) link_speed: u32,
    /// The carrier of the interface.
    pub(crate) carrier: bool,
    /// The loss count of the interface, `carrier_down_count`.
    pub(crate) losses: u64,
    /// `tx_timeout_count`.
    pub(crate) tx_timeouts: u64,
    /// The receive stamp filter in force.
    pub(crate) filter: i32,
    /// The transmit stamps in force.
    pub(crate) tx_type: u32,
    /// The filter the driver sets when all frames are asked for; `None` when it refuses.
    pub(crate) grants: Option<i32>,
    /// The words of a mask of link modes with which it gives the link settings; `None` when it
    /// takes no number.
    pub(crate) takes_mode_words: Option<u8>,
    /// The number of its clock, negative without one.
    pub(crate) clock_index: i32,
    pub(crate) clock: SimClock,
    /// The restarts of the port so far.
    pub(crate) restarts: u32,
    /// Whether the kernel is one before Linux 7.0, which gives all names and statistics there are,
    /// whatever number was asked for.
    pub(crate) gives_all: bool,
    /// The statistics it has besides those of igb.
    pub(crate) more_statistics: usize,
    /// Whether such a kernel has written behind the room of a request.
    pub(crate) overrun: bool,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn size(count: u32) -> usize {
    usize::try_from(count).unwrap()
}

impl Igb {
    /// A card with its link up and every setting as a recording needs it, but its stamp filter off.
    pub(crate) fn new(clock_ns: i64) -> Igb {
        Igb {
            driver: "igb",
            msix: true,
            queues: 1,
            on: vec!["tx-scatter-gather", "rx-checksum", "rx-vlan-filter"],
            changeable: vec!["rx-gro", "rx-vlan-hw-parse", "rx-all", "rx-checksum"],
            without: None,
            waiting: Counts::default(),
            read: Counts::default(),
            link: true,
            link_speed: 1000,
            carrier: true,
            losses: 1,
            tx_timeouts: 0,
            filter: 0,
            tx_type: 0,
            grants: Some(FILTER_ALL),
            takes_mode_words: Some(MODE_WORDS),
            clock_index: 2,
            clock: SimClock {
                rate_ppb: -22_700,
                shown_ns: clock_ns,
                at_ns: 0,
            },
            restarts: 0,
            gives_all: false,
            more_statistics: 0,
            overrun: false,
        }
    }

    /// `igb_update_stats`: nothing is read while the driver knows no link speed.
    fn refresh(&mut self) {
        if self.link_speed != 0 {
            self.read.add(std::mem::take(&mut self.waiting));
        }
    }

    /// `netif_carrier_off`: a carrier that is gone already is not counted again.
    pub(crate) fn carrier_off(&mut self) {
        if self.carrier {
            self.carrier = false;
            self.losses += 1;
        }
    }

    /// `igb_down` with its `igb_reset`: the link goes, and the clock begins anew from
    /// `system_time_ns`, the time of the system. The stamp filter stays.
    pub(crate) fn restart(&mut self, system_time_ns: i64, now_ns: u64) {
        self.carrier_off();
        self.refresh();
        self.link = false;
        self.link_speed = 0;
        self.clock.set(system_time_ns, now_ns);
        self.restarts += 1;
    }

    /// The names of a set, `ETH_SS_STATS` or `ETH_SS_FEATURES`.
    pub(crate) fn names(&self, set: u32) -> Vec<String> {
        if set == 4 {
            let hidden = |name: &str| self.without == Some(name);
            return FEATURES
                .iter()
                .map(|name| if hidden(name) { "" } else { name })
                .map(str::to_owned)
                .collect();
        }
        assert_eq!(set, 1, "a set of names that igb has");
        let mut names: Vec<String> = STATISTICS.iter().map(|&name| name.to_owned()).collect();
        for (way, texts) in OF_A_QUEUE {
            for queue in 0..self.queues {
                names.extend(
                    texts
                        .iter()
                        .map(|text| format!("{way}_queue_{queue}_{text}")),
                );
            }
        }
        names.extend((0..self.more_statistics).map(|number| format!("more_{number}")));
        names
    }

    /// The value of the statistic `name`; those the recorder does not read have one of their own.
    fn statistic(&self, name: &str) -> u64 {
        match name {
            "rx_missed_errors" => self.read.missed,
            "rx_errors" => self.read.errors,
            "tx_timeout_count" => self.tx_timeouts,
            _ => 0xDEAD_BEEF,
        }
    }

    /// The bits of `features` in two blocks of 32.
    fn bits(features: &[&str]) -> [u32; 2] {
        let mut blocks = [0; 2];
        for (place, name) in FEATURES.iter().enumerate() {
            if features.contains(name) {
                blocks[place / 32] |= 1 << (place % 32);
            }
        }
        blocks
    }

    /// Answers `request` as `dev_ioctl` does; `admin`: the program has `CAP_NET_ADMIN`. The port
    /// restarts at `now_ns`, when the system has the time `system_time_ns`.
    pub(crate) fn answer(
        &mut self,
        request: &mut Request,
        admin: bool,
        system_time_ns: i64,
        now_ns: u64,
    ) -> Result<(), &'static str> {
        let call = request.call();
        let bytes = request.room();
        match call {
            Call::StampFilterRead => {
                put(bytes, 4, &self.tx_type.to_ne_bytes());
                put(bytes, 8, &self.filter.to_ne_bytes());
                Ok(())
            }
            Call::StampFilterSet if !admin => Err(NOT_PERMITTED),
            Call::StampFilterSet => {
                assert_eq!(word(bytes, 0), 0, "flags");
                assert_eq!(word(bytes, 8), 1, "only all frames are asked for");
                self.filter = self.grants.ok_or(OUT_OF_RANGE)?;
                self.tx_type = word(bytes, 4);
                put(bytes, 8, &self.filter.to_ne_bytes());
                Ok(())
            }
            Call::Ethtool => match word(bytes, 0) {
                // ETHTOOL_GREGS, ETHTOOL_SFEATURES, ETHTOOL_SCHANNELS.
                0x04 | 0x3B | 0x3D if !admin => Err(NOT_PERMITTED),
                0x3B => self.set_features(bytes, system_time_ns, now_ns),
                0x3D => self.set_channels(bytes, system_time_ns, now_ns),
                _ => self.tell(bytes),
            },
        }
    }

    /// The requests that change nothing.
    fn tell(&mut self, bytes: &mut [u8]) -> Result<(), &'static str> {
        match word(bytes, 0) {
            // ETHTOOL_GDRVINFO: driver, version, fw_version.
            0x03 => {
                for (at, text) in [
                    (4, self.driver),
                    (36, "7.0.0-5-generic"),
                    (68, "1.63, 0x800009fa"),
                ] {
                    put(bytes, at, text.as_bytes());
                }
            }
            // ETHTOOL_GREGS: the dump, as far as it is asked for.
            0x04 => {
                let mut dump = vec![0; 4 * DUMP_WORDS];
                for (at, count) in [(90, self.read.rfc), (92, self.read.rjc)] {
                    // The words have 32 bits, the counts of the driver 64.
                    let count = u32::try_from(count & 0xFFFF_FFFF).unwrap();
                    put(&mut dump, 4 * at, &count.to_ne_bytes());
                }
                let asked = size(word(bytes, 8)).min(dump.len());
                put(bytes, 4, &DUMP_VERSION.to_ne_bytes());
                put(bytes, 8, &u32::try_from(asked).unwrap().to_ne_bytes());
                put(bytes, 12, &dump[..asked]);
            }
            // ETHTOOL_GSTRINGS: none when another number is asked for, but see `gives_all`.
            0x1B => {
                let names = self.names(word(bytes, 4));
                let given = self.given(word(bytes, 8), names.len());
                put(bytes, 8, &given.to_ne_bytes());
                for (i, name) in names.iter().take(size(given)).enumerate() {
                    let mut field = name.clone().into_bytes();
                    field.resize(32, 0);
                    self.give(bytes, 12 + 32 * i, &field);
                }
            }
            // ETHTOOL_GSTATS: the same rule; without values the card is not read either.
            0x1D => {
                let names = self.names(1);
                let given = self.given(word(bytes, 4), names.len());
                put(bytes, 4, &given.to_ne_bytes());
                if given != 0 {
                    self.refresh();
                }
                for (i, name) in names.iter().take(size(given)).enumerate() {
                    self.give(bytes, 8 + 8 * i, &self.statistic(name).to_ne_bytes());
                }
            }
            // ETHTOOL_GSSET_INFO: one set at a time.
            0x37 => {
                let mask = u64::from_ne_bytes(bytes[8..16].try_into().unwrap());
                let count = u32::try_from(self.names(mask.trailing_zeros()).len()).unwrap();
                put(bytes, 16, &count.to_ne_bytes());
            }
            // ETHTOOL_GFEATURES: available, requested, active, never_changed.
            0x3A => {
                let blocks = size(word(bytes, 4)).min(2);
                put(bytes, 4, &2_u32.to_ne_bytes());
                let (free, on) = (Igb::bits(&self.changeable), Igb::bits(&self.on));
                for block in 0..blocks {
                    let words = [free[block], on[block], on[block], 0].map(u32::to_ne_bytes);
                    put(bytes, 8 + 16 * block, &words.concat());
                }
            }
            // ETHTOOL_GCHANNELS: max_rx, max_tx, max_other, max_combined, then the counts.
            0x3C => {
                let other = u32::from(self.msix);
                let words = [0, 0, other, QUEUES_MAX, 0, 0, other, self.queues];
                put(bytes, 4, &words.map(u32::to_ne_bytes).concat());
            }
            // ETHTOOL_GET_TS_INFO.
            0x41 => put(bytes, 8, &self.clock_index.to_ne_bytes()),
            // ETHTOOL_GLINKSETTINGS: the number of mask words first, then the values; the speed is
            // read from the card.
            0x4C => {
                if Some(bytes[15]) == self.takes_mode_words {
                    let speed = if self.link { 1000 } else { u32::MAX };
                    put(bytes, 4, &speed.to_ne_bytes());
                } else {
                    bytes[4..48].fill(0);
                    bytes[15] = MODE_WORDS.wrapping_neg();
                }
            }
            _ => return Err(NOT_SUPPORTED),
        }
        Ok(())
    }

    /// How many of `there` values the kernel gives when `asked` are asked for.
    fn given(&self, asked: u32, there: usize) -> u32 {
        let there = u32::try_from(there).unwrap();
        if self.gives_all || asked == 0 || asked == there {
            there
        } else {
            0
        }
    }

    /// Writes `value`, one of all there are. A kernel that gives all does not know the room: what
    /// would lie behind it is only noted here.
    fn give(&mut self, bytes: &mut [u8], at: usize, value: &[u8]) {
        if self.gives_all && at + value.len() > bytes.len() {
            self.overrun = true;
        } else {
            put(bytes, at, value);
        }
    }

    /// `ethtool_set_features`: a fixed feature is passed over without an error.
    fn set_features(
        &mut self,
        bytes: &[u8],
        system_time_ns: i64,
        now_ns: u64,
    ) -> Result<(), &'static str> {
        if word(bytes, 4) != 2 {
            return Err(INVALID);
        }
        let rx_all_before = self.on.contains(&"rx-all");
        for (place, &name) in FEATURES.iter().enumerate() {
            let is_set = |at| word(bytes, 8 + 8 * (place / 32) + at) >> (place % 32) & 1 == 1;
            if is_set(0) && self.changeable.contains(&name) {
                self.on.retain(|&other| other != name);
                if is_set(4) {
                    self.on.push(name);
                }
            }
        }
        if self.on.contains(&"rx-all") != rx_all_before {
            self.restart(system_time_ns, now_ns);
        }
        Ok(())
    }

    /// `ethtool_set_channels`, then `igb_set_channels`.
    fn set_channels(
        &mut self,
        bytes: &[u8],
        system_time_ns: i64,
        now_ns: u64,
    ) -> Result<(), &'static str> {
        let [rx, tx, other, combined] = [20, 24, 28, 32].map(|at| word(bytes, at));
        let reported = u32::from(self.msix);
        if (rx, tx, other, combined) == (0, 0, reported, self.queues) {
            return Ok(());
        }
        let refused = rx > 0 || tx > 0 || other > reported || combined > QUEUES_MAX;
        if refused || combined == 0 || other != 1 {
            return Err(INVALID);
        }
        if combined != self.queues {
            self.queues = combined;
            self.restart(system_time_ns, now_ns);
        }
        Ok(())
    }
}
