// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The delays of the placed ES frames under the clock map (TOR-TXCAP-052): how far they spread,
//! over the network (TOR-TXCAP-095) and over the entries of each VL (TOR-TXCAP-094), and which
//! frame has the largest.
//!
//! All frames share the denominator of the slope, so the delays times it are integers that order
//! the delays exactly, and one pass over the frames serves the network and every VL. The offset of
//! the map moves every delay alike and is left out.

use std::collections::BTreeMap;

use super::PlacedFrame;
use super::hull::{Slope, Spread};

/// The delays of a set of ES frames.
#[derive(Debug, Clone)]
pub(crate) struct Extent {
    /// The index of the ES frame of the largest delay, of equal ones the earliest.
    pub latest: usize,
    /// The largest delay less the smallest.
    pub spread: Spread,
}

/// The delays of the ES frames of a placement.
#[derive(Debug, Clone)]
pub(crate) struct Delays {
    /// Those of all ES frames.
    pub network: Extent,
    /// The smallest one, in ns times the denominator of the slope and without the offset of the
    /// map, which makes it 0.
    least_ns_q: i128,
    /// Per VL record those of the ES frames on its entries, whatever VL they carry; a VL without
    /// such a frame is not in it.
    pub vls: BTreeMap<usize, Extent>,
}

impl Delays {
    /// The delays of `frames`, in file order, under a clock map of the slope `slope`; `None`
    /// without a frame or when a number is out of range.
    ///
    /// Implements: TOR-TXCAP-052, TOR-TXCAP-094, TOR-TXCAP-095
    pub(super) fn of(frames: &[PlacedFrame], slope: Slope) -> Option<Delays> {
        let mut network: Option<Ends> = None;
        let mut vls: BTreeMap<usize, Ends> = BTreeMap::new();
        for (index, frame) in frames.iter().enumerate() {
            let delay_ns_q = slope.delay(frame.point())?;
            let first = || Ends::at(index, delay_ns_q);
            network.get_or_insert_with(first).widen(index, delay_ns_q);
            let of_vl = vls.entry(frame.entry.vl).or_insert_with(first);
            of_vl.widen(index, delay_ns_q);
        }
        let extents = vls
            .into_iter()
            .map(|(vl, ends)| Some((vl, ends.extent(slope)?)));
        let network = network?;
        Some(Delays {
            network: network.extent(slope)?,
            least_ns_q: network.least_ns_q,
            vls: extents.collect::<Option<_>>()?,
        })
    }

    /// The delay of `frame`, one of these, in whole ns, rounded up; `slope` is the one they were
    /// made with.
    ///
    /// Implements: TOR-TXCAP-139
    pub(super) fn delay_ns(&self, frame: &PlacedFrame, slope: Slope) -> Option<i128> {
        let width = slope.delay(frame.point())?.checked_sub(self.least_ns_q)?;
        Some(Spread { width, q: slope.q }.ceil_ns())
    }
}

/// The smallest and the largest delay of the frames seen so far, in ns times q, the denominator of
/// the slope.
#[derive(Debug, Clone, Copy)]
struct Ends {
    /// The smallest.
    least_ns_q: i128,
    /// The largest.
    most_ns_q: i128,
    /// The index of the first frame that has the largest.
    latest: usize,
}

impl Ends {
    /// Those of the frame `index` alone, whose delay is `delay_ns_q`.
    fn at(index: usize, delay_ns_q: i128) -> Ends {
        Ends {
            least_ns_q: delay_ns_q,
            most_ns_q: delay_ns_q,
            latest: index,
        }
    }

    /// Takes in the frame `index`, later in the file than all before, whose delay is `delay_ns_q`.
    fn widen(&mut self, index: usize, delay_ns_q: i128) {
        self.least_ns_q = self.least_ns_q.min(delay_ns_q);
        if delay_ns_q > self.most_ns_q {
            (self.most_ns_q, self.latest) = (delay_ns_q, index);
        }
    }

    /// The delays seen, under `slope`; `None` when their spread is out of range.
    fn extent(self, slope: Slope) -> Option<Extent> {
        let width = self.most_ns_q.checked_sub(self.least_ns_q)?;
        Some(Extent {
            latest: self.latest,
            spread: Spread { width, q: slope.q },
        })
    }
}
