// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frame a viewer starts on (`view --at <MS> --vl <N> --net A|B`): the VL frame nearest to a
//! time, and the parsers of the arguments.

use std::fmt;
use std::str::FromStr;

use crate::frame::{FrameKind, Net, fmt_vl};
use crate::model::Run;

/// Why no frame was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickError {
    /// The VL has no row in any channel of the run; `present` lists those that do, ascending.
    UnknownVl {
        /// The VL asked for.
        vl: u16,
        /// The VLs of the run.
        present: Vec<u16>,
    },
    /// No channel is on the network; `present` lists the networks of the channels.
    UnknownNet {
        /// The network asked for.
        net: Net,
        /// The networks of the run's channels, A first.
        present: Vec<Net>,
    },
    /// No frame can be picked: an empty run, only other traffic, a VL with only frames sent by
    /// the capture host or none at all (a table row), or no frame on the chosen network.
    NoMatchingFrames {
        /// The VL asked for.
        vl: Option<u16>,
        /// The network asked for.
        net: Option<Net>,
    },
}

/// `items` joined with `, `, or `none`.
fn list(items: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = items.collect();
    if all.is_empty() {
        "none".into()
    } else {
        all.join(", ")
    }
}

/// Writes `VL 20 is not in the run; present: VL 17, VL 18` (also [`crate::query::FindError`]'s).
pub(crate) fn write_unknown_vl(
    f: &mut fmt::Formatter<'_>,
    vl: u16,
    present: &[u16],
) -> fmt::Result {
    write!(
        f,
        "{} is not in the run; present: {}",
        fmt_vl(vl),
        list(present.iter().map(|&v| fmt_vl(v)))
    )
}

/// Writes `network B has no channel; present: A` (also [`crate::query::FindError`]'s).
pub(crate) fn write_unknown_net(
    f: &mut fmt::Formatter<'_>,
    net: Net,
    present: &[Net],
) -> fmt::Result {
    write!(
        f,
        "network {} has no channel; present: {}",
        net.name(),
        list(present.iter().map(|n| n.name().to_owned()))
    )
}

/// Splits a decimal number, an optional minus (`-` or U+2212), digits, and optionally `.` and
/// digits, into whether it is negative, its whole digits and its fraction digits (empty without
/// `.`); `None` for any other text.
pub(crate) fn split_decimal(s: &str) -> Option<(bool, &str, &str)> {
    let (neg, body) = match s.strip_prefix('-').or_else(|| s.strip_prefix('\u{2212}')) {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let (whole, frac) = match body.split_once('.') {
        Some((w, f)) if is_digits(f) => (w, f),
        Some(_) => return None,
        None => (body, ""),
    };
    is_digits(whole).then_some((neg, whole, frac))
}

/// Whether `s` is one or more ASCII digits (no sign, no `0x`).
pub(crate) fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

impl fmt::Display for PickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVl { vl, present } => write_unknown_vl(f, *vl, present),
            Self::UnknownNet { net, present } => write_unknown_net(f, *net, present),
            Self::NoMatchingFrames { vl, net } => {
                match vl {
                    Some(v) => write!(f, "{} has no frame to pick", fmt_vl(*v))?,
                    None => f.write_str("no VL frame to pick")?,
                }
                if let Some(n) = net {
                    write!(f, " on {}", n.name())?;
                }
                f.write_str(" (frames sent by the capture host are not picked)")
            }
        }
    }
}

impl std::error::Error for PickError {}

/// The VL frame nearest to `t_ns` (ns on the viewer's axis), as (channel, frame).
///
/// Only VL frames count: other traffic, unparsed frames and frames sent by the capture host are
/// skipped. `vl` keeps one VL, `net` the channels of one network. A tie goes to the earlier
/// frame, then to the lower channel. A time outside the run takes the nearest frame.
///
/// # Errors
///
/// [`PickError::UnknownNet`] when no channel is on `net` (checked first),
/// [`PickError::UnknownVl`] when `vl` has no VL row in any channel,
/// [`PickError::NoMatchingFrames`] when no frame qualifies.
pub fn pick(
    run: &Run,
    t_ns: i64,
    vl: Option<u16>,
    net: Option<Net>,
) -> Result<(usize, u32), PickError> {
    if let Some(n) = net
        && !run.channels.iter().any(|c| c.net == Some(n))
    {
        let mut present: Vec<Net> = run.channels.iter().filter_map(|c| c.net).collect();
        present.sort_unstable();
        present.dedup();
        return Err(PickError::UnknownNet { net: n, present });
    }
    if let Some(v) = vl {
        // every VL frame has a row, so the rows are the VLs of the run
        let mut present: Vec<u16> = run
            .channels
            .iter()
            .flat_map(|c| c.vls.iter().map(|r| r.vl_id))
            .collect();
        present.sort_unstable();
        present.dedup();
        if present.binary_search(&v).is_err() {
            return Err(PickError::UnknownVl { vl: v, present });
        }
    }
    // key: (distance, time, channel, frame); the smallest wins
    let mut best: Option<(u64, i64, usize, u32)> = None;
    for (c, ch) in run.channels.iter().enumerate() {
        if net.is_some_and(|n| Some(n) != ch.net) {
            continue;
        }
        for (i, f) in ch.frames.iter().enumerate() {
            if f.kind != FrameKind::Data || f.from_host || vl.is_some_and(|v| v != f.vl) {
                continue;
            }
            let Ok(i) = u32::try_from(i) else { break };
            let key = (f.t_ns.abs_diff(t_ns), f.t_ns, c, i);
            if best.is_none_or(|b| key < b) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, c, i)| (c, i))
        .ok_or(PickError::NoMatchingFrames { vl, net })
}

/// Parses a time in ms (`12`, `12.5`, `−0.25`) to integer ns without going through `f64`.
///
/// The form is an optional minus (`-` or U+2212), digits, and optionally `.` and digits.
/// Digits beyond the 6th decimal round half away from zero. The range is that of `i64` ns.
///
/// # Errors
///
/// A text naming the value when it is not of that form or does not fit in `i64` ns.
pub fn parse_ms(s: &str) -> Result<i64, String> {
    let bad = || format!("`{s}` is not a time in ms (e.g. 12.5)");
    let (neg, whole, frac) = split_decimal(s).ok_or_else(bad)?;
    let too_big = || format!("`{s}` ms is out of range");
    // i128 holds every i64 ns with room for the fraction and the rounding step
    let mut ns: i128 = whole
        .parse::<i64>()
        .map(|ms| i128::from(ms) * 1_000_000)
        .map_err(|_| too_big())?;
    let mut scale = 100_000_i128;
    for (k, b) in frac.bytes().enumerate() {
        let d = i128::from(b - b'0');
        if k < 6 {
            ns += d * scale;
            scale /= 10;
        } else {
            ns += i128::from(d >= 5);
            break;
        }
    }
    i64::try_from(if neg { -ns } else { ns }).map_err(|_| too_big())
}

/// A network name that is neither `A` nor `B`; it holds the text given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseNetError(pub String);

impl fmt::Display for ParseNetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not a network (A or B)", self.0)
    }
}

impl std::error::Error for ParseNetError {}

impl FromStr for Net {
    type Err = ParseNetError;

    /// Parses a network name, `A` or `B` (either case).
    fn from_str(s: &str) -> Result<Self, ParseNetError> {
        match s {
            "A" | "a" => Ok(Self::A),
            "B" | "b" => Ok(Self::B),
            _ => Err(ParseNetError(s.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests;
