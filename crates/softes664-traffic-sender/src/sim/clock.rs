// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated clocks: that of a port as the I210 and igb have it, and those of the machine, the raw one
//! and the system time. A port has an oscillator of its own, whose rate wanders a little against that of the
//! machine, and is read with a seeded noise.

use crate::host::ClockReading;

/// What a clock counts in: the fraction of a ns by which igb can change its rate
/// (`IGB_82580_BASE_PERIOD`), so that nothing is rounded but what the driver rounds.
const UNITS: i128 = 0x8_0000_0000;
/// `max_adj` of igb in ppb.
const MOST_PPB: i64 = 62_499_999;
/// The wander of an oscillator in a second, in ppb, at most.
const WANDER_PPB: i64 = 5;
/// The noise of a reading, its standard deviation, in ns.
const NOISE_NS: i64 = 100;
/// How long a reading takes, in ns: an estimate.
const WINDOW_NS: i64 = 2_000;
const SECOND_NS: i64 = 1_000_000_000;

/// Numbers that look random, the same for the same seed (splitmix64).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Random(pub(crate) u64);

impl Random {
    /// A number from 0 to below `bound`.
    pub(crate) fn below(&mut self, bound: i64) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((mixed ^ (mixed >> 31)) >> 1).cast_signed() % bound
    }

    /// A number near 0, as twelve equal ones make a normal one with the deviation `deviation`.
    fn normal(&mut self, deviation: i64) -> i64 {
        let sum: i64 = (0..12).map(|_| self.below(65_536)).sum();
        (sum - 6 * 65_536) * deviation / 65_536
    }
}

/// The clock of a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimClock {
    /// Its time in units.
    at: i128,
    /// The rate of its oscillator against that of the machine, in units per ns.
    crystal: i128,
    /// The deviation of a reading in ns.
    pub(crate) noise_ns: i64,
    /// How long one takes.
    pub(crate) window_ns: i64,
    random: Random,
}

impl SimClock {
    /// A clock that stands at `at_ns` and runs `ppb` faster than the oscillator of the machine.
    pub(crate) fn new(at_ns: i64, ppb: i64, seed: u64) -> SimClock {
        SimClock {
            at: i128::from(at_ns) * UNITS,
            crystal: i128::from(ppb) * UNITS / i128::from(SECOND_NS),
            noise_ns: NOISE_NS,
            window_ns: WINDOW_NS,
            random: Random(seed),
        }
    }

    /// Whether the driver takes `rate`, in 2^-16 ppm (`scaled_ppm_to_ppb` and `ptp_clock_adjtime`).
    pub(crate) fn takes(rate: i64) -> bool {
        (((1 + rate) * 125) >> 13).abs() <= MOST_PPB
    }

    /// `ns` of the machine's oscillator pass; the clock was told `rate` (`igb_ptp_adjfine_82580`).
    pub(crate) fn go_on(&mut self, ns: i64, rate: i64) {
        // As `diff_by_scaled_ppm`, which rounds towards 0.
        let told = UNITS * i128::from(rate) / (1_000_000 << 16);
        self.at += i128::from(ns) * (UNITS + self.crystal) * (UNITS + told) / UNITS;
        let wander = self.random.below(2 * WANDER_PPB * 1_000 + 1) - WANDER_PPB * 1_000;
        let wander = i128::from(wander * (ns / 1_000)) * UNITS;
        self.crystal += wander / (1_000 * 1_000_000 * i128::from(SECOND_NS));
    }

    /// Somebody sets it forward by `ns`. The driver reads it and writes the sum back, and what passes between
    /// is lost (`igb_ptp_adjtime_i210`); 1 to 3 us for these reads of a card are an estimate.
    pub(crate) fn step(&mut self, ns: i64) {
        let lost_ns = 1_000 + self.random.below(2_000);
        self.at += i128::from(ns - lost_ns) * UNITS;
    }

    /// The card restarts: the driver sets it to `system_ns` (`igb_ptp_reset`), a little late.
    pub(crate) fn restart(&mut self, system_ns: i64) {
        self.at = i128::from(system_ns) * UNITS;
        self.step(0);
    }

    /// Its time in ns, as it is in truth.
    pub(crate) fn ns(&self) -> i64 {
        i64::try_from(self.at / UNITS).unwrap()
    }

    /// It is read at `raw_ns`.
    pub(crate) fn read(&mut self, raw_ns: i64) -> ClockReading {
        ClockReading {
            raw_ns,
            card_ns: self.ns() + self.random.normal(self.noise_ns),
            window_ns: self.window_ns,
        }
    }
}

/// The clocks of the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimSystem {
    /// The system time, UTC, in units.
    at: i128,
    raw_ns: i64,
    /// How much faster the system time runs than the oscillator, in ppb: `adjtime` makes 500 000.
    pub(crate) slew_ppb: i64,
}

impl SimSystem {
    /// A system time that nobody moves, 12 ppm faster than the oscillator.
    pub(crate) fn new() -> SimSystem {
        SimSystem {
            at: 1_800_000_000_250_000_000 * UNITS,
            raw_ns: 86_400_000_000_000,
            slew_ppb: 12_000,
        }
    }

    /// UTC in ns.
    pub(crate) fn ns(&self) -> i64 {
        i64::try_from(self.at / UNITS).unwrap()
    }

    /// The time of the oscillator, `CLOCK_MONOTONIC_RAW`, in ns.
    pub(crate) fn raw_ns(&self) -> i64 {
        self.raw_ns
    }

    /// `ns` of the oscillator pass.
    pub(crate) fn go_on(&mut self, ns: i64) {
        self.raw_ns += ns;
        let ns = i128::from(ns);
        self.at += ns * UNITS + ns * UNITS * i128::from(self.slew_ppb) / i128::from(SECOND_NS);
    }

    /// Somebody sets it forward by `ns`.
    pub(crate) fn step(&mut self, ns: i64) {
        self.at += i128::from(ns) * UNITS;
    }
}
