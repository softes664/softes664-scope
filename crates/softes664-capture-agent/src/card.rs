// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the recorder does with the card: which requests each question takes, in which order, and
//! what their answers say together (TOR-CAPAG-008, 011, 014, 015, 017, 020, 021, 027, 028, 032, 034).
//!
//! Input: the single answers of the system, by the trait [`Access`]. Output: the methods of
//! `System` that concern the card. `sys::Linux` and the simulated host of the tests both answer
//! them with this one [`Card`], so the tests run the requests and the order of the program itself.

use crate::driver::KnownDriver;
use crate::ends::OsError;
use crate::environment::Driver;
use crate::ethtool::{
    self, Channels, Counters, Features, LinkSettings, MaskWords, NameSet, Registers, Request,
    StampFilter, Statistics,
};
use crate::sysfs::Steering;
use crate::system::{CLOCK_SAMPLES, CardRead, ClockSample, LinkRead, LinkState, Refresh, Setting};

/// The single questions about one interface and its card that only the system answers.
#[expect(
    clippy::missing_errors_doc,
    reason = "every error is the answer of the system to the one thing the method asks"
)]
pub trait Access {
    /// The clock that times the reads.
    fn now_ns(&self) -> u64;
    /// Gives `request` to the driver for the work `what`; the answer.
    fn ask(&mut self, what: &str, request: Request) -> Result<Request, OsError>;
    /// The state of the interface that has the name now; `None` when none has.
    fn state(&mut self) -> Result<Option<LinkState>, OsError>;
    /// The loss count.
    fn loss_count(&mut self) -> Result<u64, OsError>;
    /// Whether the carrier is present.
    fn carrier(&mut self) -> Result<bool, OsError>;
    /// Whether `steering` is off in every receive queue.
    fn steering_is_off(&mut self, steering: Steering) -> Result<bool, OsError>;
    /// Switches `steering` off in every receive queue.
    fn switch_steering_off(&mut self, steering: Steering) -> Result<(), OsError>;
    /// Reads the clock `index` of the system between two reads of that of the host, several times.
    fn read_clock(&mut self, index: u32) -> Result<[ClockSample; CLOCK_SAMPLES], OsError>;
}

/// How a setting is reached.
enum Way {
    /// The channels of the interface.
    Channels,
    /// The feature of this name (`netdev_features_strings` of the kernel).
    Feature(&'static str),
    /// A file of each receive queue.
    Steering(Steering),
}

/// The way to `setting`.
fn way(setting: Setting) -> Way {
    match setting {
        Setting::Queues => Way::Channels,
        Setting::Gro => Way::Feature("rx-gro"),
        Setting::Lro => Way::Feature("rx-lro"),
        Setting::VlanStrip => Way::Feature("rx-vlan-hw-parse"),
        Setting::RxFcs => Way::Feature("rx-fcs"),
        Setting::RxAll => Way::Feature("rx-all"),
        Setting::RpsCpus => Way::Steering(Steering::Cpus),
        Setting::RpsFlowCnt => Way::Steering(Steering::Flows),
    }
}

/// The names in `set`.
fn names(access: &mut impl Access, set: NameSet) -> Result<Vec<String>, OsError> {
    let answer = access.ask("number of names", ethtool::name_count_request(set))?;
    let count = ethtool::name_count(answer.bytes())?;
    let answer = access.ask("names", ethtool::names_request(set, count))?;
    ethtool::names(answer.bytes(), count)
}

/// The channels of the interface.
///
/// Implements: TOR-CAPAG-017
fn channels(access: &mut impl Access) -> Result<Channels, OsError> {
    let answer = access.ask("read of the channels", ethtool::channels_request())?;
    Channels::read(answer.bytes())
}

/// What the card stamps.
///
/// Implements: TOR-CAPAG-015
fn stamp_filter(access: &mut impl Access) -> Result<StampFilter, OsError> {
    let answer = access.ask("read of the stamp filter", ethtool::stamp_filter_request())?;
    StampFilter::read(answer.bytes())
}

/// The counters that only the registers give.
///
/// Implements: TOR-CAPAG-020
fn registers(access: &mut impl Access, driver: KnownDriver) -> Result<Registers, OsError> {
    let dump = driver.register_dump();
    let answer = access.ask("read of the registers", ethtool::registers_request(dump))?;
    ethtool::registers(answer.bytes(), dump)
}

/// The link settings, or the size of the masks to ask for them with.
///
/// Implements: TOR-CAPAG-034
fn link_settings(access: &mut impl Access, words: MaskWords) -> Result<LinkSettings, OsError> {
    let request = ethtool::link_settings_request(words);
    let answer = access.ask("read of the link speed", request)?;
    ethtool::link_settings(answer.bytes(), words)
}

/// The card, with what the program has learnt of it that stays the same; at first nothing.
#[derive(Debug, Default)]
pub struct Card {
    /// The index the interface had first.
    index: Option<i32>,
    /// Where the counters lie among the statistics.
    statistics: Option<Statistics>,
    /// The size of the masks in the link settings.
    mask_words: MaskWords,
    /// The number of the clock of the card.
    clock: Option<u32>,
}

impl Card {
    /// The index the interface had at the first read of its state.
    ///
    /// # Errors
    /// Its state has not been read.
    pub fn index(&self) -> Result<i32, OsError> {
        self.index.ok_or_else(|| OsError {
            what: "index of the interface".to_owned(),
            why: "its state has not been read".to_owned(),
        })
    }

    /// The driver of the interface.
    ///
    /// # Errors
    /// It does not answer, or its answer is cut short.
    ///
    /// Implements: TOR-CAPAG-011, TOR-CAPAG-014
    pub fn driver(access: &mut impl Access) -> Result<Driver, OsError> {
        let answer = access.ask("read of the driver", ethtool::driver_request())?;
        ethtool::driver(answer.bytes())
    }

    /// The state of the interface; `None` when it does not exist.
    ///
    /// # Errors
    /// The state cannot be read, or another interface has the name now.
    ///
    /// Implements: TOR-CAPAG-011, TOR-CAPAG-017
    pub fn state(&mut self, access: &mut impl Access) -> Result<Option<LinkState>, OsError> {
        let Some(found) = access.state()? else {
            return Ok(None);
        };
        let first = *self.index.get_or_insert(found.index);
        if found.index == first {
            return Ok(Some(found));
        }
        Err(OsError {
            what: "state of the interface".to_owned(),
            why: format!(
                "another interface has its name: index {} instead of {first}",
                found.index
            ),
        })
    }

    /// Fails unless the name still belongs to the interface: the driver is asked by the name, and
    /// with another interface behind it the counters would be those of another card.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021
    fn still_has_its_name(&mut self, access: &mut impl Access) -> Result<(), OsError> {
        self.state(access)?.map(drop).ok_or_else(|| OsError {
            what: "state of the interface".to_owned(),
            why: "no interface has its name any more".to_owned(),
        })
    }

    /// Whether `setting` is as a recording needs it.
    ///
    /// # Errors
    /// It cannot be read.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn is_right(access: &mut impl Access, setting: Setting) -> Result<bool, OsError> {
        match way(setting) {
            Way::Channels => Ok(channels(access)?.is_one_queue()),
            Way::Feature(name) => {
                let features = Features::of(names(access, NameSet::Features)?);
                let answer = access.ask("read of the features", features.request())?;
                features.is_off(answer.bytes(), name)
            }
            Way::Steering(steering) => access.steering_is_off(steering),
        }
    }

    /// Makes `setting` of a card of `driver` as a recording needs it. Only a new read shows whether
    /// it is.
    ///
    /// # Errors
    /// The system does not take the change.
    ///
    /// Implements: TOR-CAPAG-017
    pub fn correct(
        access: &mut impl Access,
        driver: KnownDriver,
        setting: Setting,
    ) -> Result<(), OsError> {
        match way(setting) {
            Way::Channels => {
                let request = channels(access)?.change_request(driver.one_queue());
                access.ask("change of the channels", request)?;
            }
            Way::Feature(name) => {
                let features = Features::of(names(access, NameSet::Features)?);
                access.ask("change of a feature", features.off_request(name)?)?;
            }
            Way::Steering(steering) => access.switch_steering_off(steering)?,
        }
        Ok(())
    }

    /// Asks the card to stamp every frame it receives.
    ///
    /// # Errors
    /// The system does not grant it.
    ///
    /// Implements: TOR-CAPAG-008, TOR-CAPAG-015
    pub fn set_stamp_filter_all(access: &mut impl Access) -> Result<(), OsError> {
        let request = stamp_filter(access)?.all_request();
        access.ask("change of the stamp filter", request)?;
        Ok(())
    }

    /// Whether the card stamps every frame it receives.
    ///
    /// # Errors
    /// It cannot be read.
    ///
    /// Implements: TOR-CAPAG-015
    pub fn stamp_filter_is_all(access: &mut impl Access) -> Result<bool, OsError> {
        Ok(stamp_filter(access)?.is_all())
    }

    /// The loss count and then the carrier, with the times of the reads.
    ///
    /// # Errors
    /// One cannot be read.
    ///
    /// Implements: TOR-CAPAG-027, TOR-CAPAG-028
    pub fn link(access: &mut impl Access) -> Result<LinkRead, OsError> {
        let before_ns = access.now_ns();
        let count = access.loss_count()?;
        let after_ns = access.now_ns();
        let carrier = access.carrier()?;
        Ok(LinkRead {
            count,
            carrier,
            before_ns,
            after_ns,
            carrier_after_ns: access.now_ns(),
        })
    }

    /// The counters among the statistics, all from one read, which makes igb read the card
    /// (see [`crate::driver`]).
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-032
    fn counters(
        &mut self,
        access: &mut impl Access,
        driver: KnownDriver,
    ) -> Result<Counters, OsError> {
        let statistics = match self.statistics {
            Some(statistics) => statistics,
            None => Statistics::of(
                &names(access, NameSet::Statistics)?,
                &driver.counter_names(),
            )?,
        };
        self.statistics = Some(statistics);
        let answer = access.ask("read of the statistics", statistics.request())?;
        statistics.read(answer.bytes())
    }

    /// Whether the link speed is known, which the driver reads from the card.
    ///
    /// Implements: TOR-CAPAG-034
    fn speed_is_known(&mut self, access: &mut impl Access) -> Result<bool, OsError> {
        let mut settings = link_settings(access, self.mask_words)?;
        if let LinkSettings::MaskWords(words) = settings {
            self.mask_words = words;
            settings = link_settings(access, words)?;
        }
        match settings {
            LinkSettings::Speed(speed) => Ok(speed.is_some()),
            LinkSettings::MaskWords(_) => Err(OsError {
                what: "read of the link speed".to_owned(),
                why: "the driver does not take the size of the masks it names".to_owned(),
            }),
        }
    }

    /// Reads the counters of the card of `driver` between two reads of the link and then the link
    /// speed: the dump holds what the read of the statistics refreshed, and what comes after both
    /// shows whether it did. The name is looked at last, for all of them.
    ///
    /// # Errors
    /// A part cannot be read, the loss count fell, or another interface has the name.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-034
    pub fn read(
        &mut self,
        access: &mut impl Access,
        driver: KnownDriver,
    ) -> Result<CardRead, OsError> {
        let before_ns = access.now_ns();
        let before = Card::link(access)?;
        let counters = self.counters(access, driver)?;
        let registers = registers(access, driver)?;
        let link = Card::link(access)?;
        let refresh = Refresh::of(&before, &link, self.speed_is_known(access)?)?;
        self.still_has_its_name(access)?;
        Ok(CardRead {
            missed: counters.missed,
            errors: counters.errors,
            rfc: registers.rfc,
            rjc: registers.rjc,
            tx_timeouts: counters.tx_timeouts,
            link,
            refresh,
            before_ns,
            after_ns: access.now_ns(),
        })
    }

    /// The count of transmit timeouts of `driver` alone.
    ///
    /// # Errors
    /// It cannot be read, or another interface has the name.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn tx_timeouts(
        &mut self,
        access: &mut impl Access,
        driver: KnownDriver,
    ) -> Result<u64, OsError> {
        let counters = self.counters(access, driver)?;
        self.still_has_its_name(access)?;
        Ok(counters.tx_timeouts)
    }

    /// The clock of the card between two reads of that of the host, several times.
    ///
    /// # Errors
    /// The card has no clock, or it cannot be read.
    ///
    /// Implements: TOR-CAPAG-032
    pub fn clock(
        &mut self,
        access: &mut impl Access,
    ) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        let index = if let Some(index) = self.clock {
            index
        } else {
            let answer = access.ask("read of the stamping", ethtool::stamping_request())?;
            ethtool::clock_index(answer.bytes())?
        };
        self.clock = Some(index);
        access.read_clock(index)
    }
}

#[cfg(test)]
mod tests;
