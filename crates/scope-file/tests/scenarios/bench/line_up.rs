// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bench line-up: a bench capture's frames against the planned ones, matched by content, and
//! their times against a straight line per channel, the lines of A and B against each other.

use super::*;
use scope_core::model::{Channel, CopySkew};
use scope_core::text::{fmt_ppm, sign};

/// Most a frame may be away from its channel's line, ns: about ten times the worst spread scope
/// measured on the sender's runs after a line fit (0.39 us), and twenty times under the smallest
/// time a fault sets (100 us).
pub(super) const TOLERANCE_NS: f64 = 5_000.0;

/// Most the clock of a channel may run fast or slow against the planned times, parts per million.
/// Both clocks are crystals running free, each commonly within 50 ppm of its rate; measured bench
/// runs stay under 1.4 ppm. A rate past it is a sender that does not keep the schedule's time.
const MAX_RATE_PPM: f64 = 100.0;

/// The planned frames of each channel of bench run `run`, in the channel's frame order. A channel
/// carries the network whose planned frames it equals byte for byte, in order, whatever its
/// interface or network, and each network with planned frames has one channel. The times of a
/// channel must lie on one line against the planned times, each within [`TOLERANCE_NS`], at a
/// rate within [`MAX_RATE_PPM`], and the two lines must keep A and B as planned ([`together`]).
///
/// # Errors
/// What of this does not hold, with the channel, network or frame.
pub(super) fn line_up_bench<'a>(
    run: &Run,
    frames: &'a [Planned],
) -> Result<Vec<Vec<&'a Planned>>, String> {
    let mut out = Vec::new();
    let mut carried: BTreeMap<Net, (&str, Option<LineFit>)> = BTreeMap::new();
    for ch in &run.channels {
        let (net, sent) = by_content(ch, frames)?;
        let line = on_line(ch, &sent)?;
        if let Some((other, _)) = carried.insert(net, (&ch.iface, line)) {
            return Err(format!(
                "{other} and {} both carry network {}'s frames",
                ch.iface,
                net.name()
            ));
        }
        out.push(sent);
    }
    let mut lines = Vec::new();
    for net in [Net::A, Net::B] {
        match carried.get(&net) {
            Some((_, line)) => lines.extend(*line),
            None if sent_on(frames, net).is_empty() => {}
            None => {
                return Err(format!(
                    "no channel carries network {}'s frames",
                    net.name()
                ));
            }
        }
    }
    if let [a, b] = lines[..] {
        together(run, &a, &b)?;
    }
    Ok(out)
}

/// Checks that the lines `a` and `b` of networks A and B stay at one time offset from the plan:
/// [`TOLERANCE_NS`] and the error of the port clocks' offset apart at most, at the first and the
/// last planned time of the run. Measured bench runs stay under 0.4 us with an error of 1.3 us,
/// some sixteen times under the limit, which is as far under the smallest time between A and B a
/// fault sets (100 us). Nothing is checked when no VL is on both networks, for scope then has no
/// time between A and B either.
///
/// # Errors
/// The distance, or that the port clocks were not read, so that it is not known.
fn together(run: &Run, a: &LineFit, b: &LineFit) -> Result<(), String> {
    let error_ns = match run.copy_skew {
        CopySkew::Measured { error_ns, .. } => error_ns,
        CopySkew::NotApplicable => return Ok(()),
        CopySkew::NoClocks => {
            return Err(
                "the offset of the port clocks is not known, so the time between networks A and \
                 B cannot be checked"
                    .to_owned(),
            );
        }
    };
    let limit = TOLERANCE_NS + error_ns as f64;
    for at in [a.first_ns.min(b.first_ns), a.last_ns.max(b.last_ns)] {
        let off = (b.start_ns - a.start_ns) as f64 + b.late_ns(at) - a.late_ns(at);
        if off.abs() > limit {
            return Err(format!(
                "network B is {} off network A at planned time {at} ns, more than {limit:.0} ns",
                ns(off)
            ));
        }
    }
    Ok(())
}

/// A time in a message, whole ns.
pub(super) fn ns(t: f64) -> String {
    format!("{}{:.0} ns", sign(t < 0.0), t.abs())
}

/// The network whose frames `ch` carries, byte for byte and in order, and its planned frames.
pub(super) fn by_content<'a>(
    ch: &Channel,
    frames: &'a [Planned],
) -> Result<(Net, Vec<&'a Planned>), String> {
    let mut why = Vec::new();
    for net in [Net::A, Net::B] {
        let sent = sent_on(frames, net);
        match first_difference(ch, &sent) {
            None => return Ok((net, sent)),
            Some(d) => why.push(format!("{}: {d}", net.name())),
        }
    }
    Err(format!(
        "{}: its frames are neither network's ({})",
        ch.iface,
        why.join("; ")
    ))
}

/// Where the frames of `ch` first differ from `sent`; `None` when they are the same.
fn first_difference(ch: &Channel, sent: &[&Planned]) -> Option<String> {
    let k = ch
        .frames
        .iter()
        .zip(sent)
        .position(|(f, p)| ch.data[f.bytes.clone()] != p.bytes[..]);
    let counts = format!("{} frames captured, {} sent", ch.frames.len(), sent.len());
    match k {
        Some(k) => Some(format!(
            "{counts}, frame {k} differs from {}",
            planned(sent[k])
        )),
        None if ch.frames.len() != sent.len() => Some(counts),
        None => None,
    }
}

/// A planned frame in a message: VL, SN and planned time.
pub(super) fn planned(p: &Planned) -> String {
    format!("VL {} SN {} planned {} ns", p.vl, p.sn(), p.t_ns)
}

/// The line through a channel's frame times against their planned times.
#[derive(Clone, Copy)]
struct LineFit {
    /// The stamp of the first frame minus its planned time, ns.
    start_ns: i64,
    /// Offset of the line at the first frame against its stamp, ns.
    offset: f64,
    /// Rate of the line.
    rate: f64,
    /// Planned times of the first and the last frame, ns.
    first_ns: i64,
    last_ns: i64,
}

impl LineFit {
    /// The line's time at planned time `at` minus `at` and [`Self::start_ns`], ns.
    fn late_ns(&self, at: i64) -> f64 {
        self.offset + (self.rate - 1.0) * (at - self.first_ns) as f64
    }
}

/// Checks the times of `ch`'s frames against their planned times `sent`: a least-squares line
/// (offset and rate) through them, its rate within [`MAX_RATE_PPM`] of 1 and each frame within
/// [`TOLERANCE_NS`] of it. Returns the line (`None` without frames).
fn on_line(ch: &Channel, sent: &[&Planned]) -> Result<Option<LineFit>, String> {
    let (Some(f0), Some((p0, last))) = (ch.frames.first(), sent.first().zip(sent.last())) else {
        return Ok(None);
    };
    // From the first frame, so the times keep their nanoseconds as f64.
    let xy: Vec<(f64, f64)> = ch
        .frames
        .iter()
        .zip(sent)
        .map(|(f, p)| ((p.t_ns - p0.t_ns) as f64, (f.t_ns - f0.t_ns) as f64))
        .collect();
    let (offset, rate) = least_squares(&xy);
    for (k, ((x, y), p)) in xy.iter().zip(sent).enumerate() {
        let off = y - (offset + rate * x);
        if off.abs() > TOLERANCE_NS {
            return Err(format!(
                "{}: frame {k} ({}) is {} off the channel's line, more than {TOLERANCE_NS:.0} ns",
                ch.iface,
                planned(p),
                ns(off)
            ));
        }
    }
    let ppm = (rate - 1.0) * 1e6;
    if ppm.abs() > MAX_RATE_PPM {
        return Err(format!(
            "{}: its clock runs {} ppm off the planned times, more than {MAX_RATE_PPM:.0} ppm",
            ch.iface,
            fmt_ppm(ppm)
        ));
    }
    Ok(Some(LineFit {
        start_ns: f0.t_ns - p0.t_ns,
        offset,
        rate,
        first_ns: p0.t_ns,
        last_ns: last.t_ns,
    }))
}

/// Offset and rate of the least-squares line through `xy`; rate 1 when the `x` are all equal.
fn least_squares(xy: &[(f64, f64)]) -> (f64, f64) {
    let n = xy.len() as f64;
    let mx = xy.iter().map(|&(x, _)| x).sum::<f64>() / n;
    let my = xy.iter().map(|&(_, y)| y).sum::<f64>() / n;
    let sxx: f64 = xy.iter().map(|&(x, _)| (x - mx).powi(2)).sum();
    let sxy: f64 = xy.iter().map(|&(x, y)| (x - mx) * (y - my)).sum();
    let b = if sxx > 0.0 { sxy / sxx } else { 1.0 };
    (my - b * mx, b)
}
