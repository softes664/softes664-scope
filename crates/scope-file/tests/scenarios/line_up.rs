// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The line-up: the recordings of a capture against the planned frames, matched by content, and their
//! times against a straight line per recording, the lines of A and B against each other. A recording of
//! the bench has its own clock and jitter; one made of the planned frames lies on them.

use super::*;
use scope_core::model::{Channel, Frame};
use scope_core::text::sign;

/// The first bytes of the destination MAC of every frame a scenario sends: the constant field of the
/// catalogue's table.
const VL_DESTINATION: [u8; 4] = [3, 0, 0, 0];

/// Most a frame may be away from its recording's line, ns: about ten times the worst spread scope
/// measured on the sender's runs after a line fit (0.39 us), and twenty times under the smallest
/// time a fault sets (100 us).
const TOLERANCE_NS: f64 = 5_000.0;

/// Most the clock of a recording may run fast or slow against the planned times, parts per million.
/// Both clocks are crystals running free, each commonly within 50 ppm of its rate; measured bench
/// runs stay under 1.4 ppm. A rate past it is a sender that does not keep the schedule's time.
const MAX_RATE_PPM: f64 = 100.0;

/// Most the offset between the port clocks may be wrong, ns: ten times under the smallest time between A
/// and B a fault sets (100 us). Measured bench runs have 1.3 us.
const MAX_CLOCK_ERROR_NS: i64 = 10_000;

/// A capture of a scenario as it opens, with the planned frame of each frame in it.
pub(super) struct Lined<'a> {
    pub(super) run: Run,
    pub(super) frames: &'a Frames,
    /// Per channel of the run.
    sent: Vec<Sent<'a>>,
}

/// The frames of a channel that the scenario sent: the network they were sent on, and each frame with
/// the planned one.
struct Sent<'a> {
    net: Net,
    frames: Vec<(Frame, &'a Planned)>,
}

impl<'a> Lined<'a> {
    /// Opens the capture of the frames `frames` that the recording at `path` belongs to.
    ///
    /// A recording holds the planned frames of one network byte for byte, in order, whatever network its
    /// name says, and each network is in one recording. Its times must lie on one line against the
    /// planned times, each within [`TOLERANCE_NS`], at a rate within [`MAX_RATE_PPM`], and the two lines
    /// must keep A and B as planned ([`together`]).
    ///
    /// # Errors
    /// What of this does not hold, with the file, network or frame; a capture without the table of the
    /// frames or without one of the two recordings.
    pub(super) fn open(path: &Path, frames: &'a Frames) -> Result<Self, String> {
        let source =
            scope_file::open::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
        match &source.table_bytes {
            None => return Err(format!("{}: the capture has no table", path.display())),
            Some(bytes) if *bytes != frames.table => {
                return Err(format!(
                    "{}: the table of the capture is not that of the scenario",
                    path.display()
                ));
            }
            Some(_) => {}
        }
        let run = source.into_run();
        for net in [Net::A, Net::B] {
            if channel_of(&run, net).is_none() {
                return Err(format!(
                    "{}: the capture has no recording of network {}",
                    path.display(),
                    net.name()
                ));
            }
        }
        let (sent, lines): (Vec<_>, Vec<_>) = run
            .channels
            .iter()
            .map(|ch| {
                let sent = by_content(ch, &frames.planned)?;
                let line = on_line(ch, &sent.frames)?;
                Ok((sent, line))
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .unzip();
        if let ([one, other], [a, b]) = (&sent[..], &lines[..]) {
            if one.net == other.net {
                return Err(format!(
                    "{} and {} both carry network {}'s frames",
                    run.channels[0].iface,
                    run.channels[1].iface,
                    one.net.name()
                ));
            }
            let (a, b) = if one.net == Net::A { (a, b) } else { (b, a) };
            // not the offsets as read: the run leaves those out that cannot be right
            together(run.aligned.and_then(|aligned| aligned.error_ns), a, b)?;
        }
        Ok(Self { run, frames, sent })
    }

    /// The network whose frames the recording of `file` holds.
    pub(super) fn carried(&self, file: Net) -> Net {
        self.of_file(file).net
    }

    /// The frames of the scenario in the recording of `file`, each with the planned one.
    pub(super) fn sent(&self, file: Net) -> &[(Frame, &'a Planned)] {
        &self.of_file(file).frames
    }

    /// The planned frame of the record `record` of the recording of `file`.
    pub(super) fn planned(&self, file: Net, record: u32) -> Option<&'a Planned> {
        let mut sent = self.sent(file).iter();
        sent.find(|(f, _)| f.record == record).map(|&(_, p)| p)
    }

    fn of_file(&self, file: Net) -> &Sent<'a> {
        &self.sent[channel_of(&self.run, file).expect("both recordings are there")]
    }
}

/// The channel of `run` read from the recording of `file`.
pub(super) fn channel_of(run: &Run, file: Net) -> Option<usize> {
    let of_file = |c: &Channel| c.file.as_ref().is_some_and(|f| f.net == Some(file));
    run.channels.iter().position(of_file)
}

/// The frames of `frames` a recording of network `net` holds, in planned order: a frame planned with
/// a wrong FCS is never recorded.
fn sent_on(frames: &[Planned], net: Net) -> Vec<&Planned> {
    let of_net = frames.iter().filter(|p| p.net == net && !p.bad_fcs);
    let mut sent: Vec<&Planned> = of_net.collect();
    sent.sort_by_key(|p| p.t_ns);
    sent
}

/// Checks that the lines `a` and `b` of networks A and B stay at one time offset from the plan:
/// [`TOLERANCE_NS`] and the error `error_ns` of the port clocks' offset apart at most, at the first and
/// the last planned time of the run. Measured bench runs stay under 0.4 us with an error of 1.3 us,
/// some sixteen times under the limit, which is as far under the smallest time between A and B a
/// fault sets (100 us). An error above [`MAX_CLOCK_ERROR_NS`] would let too much through.
///
/// # Errors
/// The distance, or that the offset of the port clocks is not known or not well enough.
fn together(error_ns: Option<i64>, a: &LineFit, b: &LineFit) -> Result<(), String> {
    let error_ns = error_ns.ok_or(
        "the offset of the port clocks is not known, so the time between networks A and B cannot be \
         checked",
    )?;
    if error_ns > MAX_CLOCK_ERROR_NS {
        return Err(format!(
            "the offset of the port clocks is known to {error_ns} ns only, more than \
             {MAX_CLOCK_ERROR_NS} ns, so the time between networks A and B cannot be checked"
        ));
    }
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
fn ns(t: f64) -> String {
    format!("{}{:.0} ns", sign(t < 0.0), t.abs())
}

/// The network whose frames `ch` carries, byte for byte and in order, and those frames. Whatever else
/// reached the port, a frame whose destination does not begin with [`VL_DESTINATION`], is left out: the
/// agent records it, and no scenario sends it.
fn by_content<'a>(ch: &Channel, frames: &'a [Planned]) -> Result<Sent<'a>, String> {
    let is_ours = |f: &&Frame| ch.data[f.bytes.clone()].starts_with(&VL_DESTINATION);
    let received: Vec<&Frame> = ch.frames.iter().filter(is_ours).collect();
    let mut why = Vec::new();
    for net in [Net::A, Net::B] {
        let sent = sent_on(frames, net);
        match first_difference(ch, &received, &sent) {
            None => {
                let frames = received.into_iter().cloned().zip(sent).collect();
                return Ok(Sent { net, frames });
            }
            Some(d) => why.push(format!("{}: {d}", net.name())),
        }
    }
    Err(format!(
        "{}: its frames are neither network's ({})",
        ch.iface,
        why.join("; ")
    ))
}

/// Where the frames `received` of `ch` first differ from `sent`; `None` when they are the same.
fn first_difference(ch: &Channel, received: &[&Frame], sent: &[&Planned]) -> Option<String> {
    let mut both = received.iter().zip(sent);
    let k = both.position(|(f, p)| ch.data[f.bytes.clone()] != p.bytes[..]);
    let counts = format!("{} frames captured, {} sent", received.len(), sent.len());
    match k {
        Some(k) => Some(format!(
            "{counts}, frame {k} differs from {}",
            frame_text(sent[k])
        )),
        None if received.len() != sent.len() => Some(counts),
        None => None,
    }
}

/// A planned frame in a message: VL, SN and planned time.
pub(super) fn frame_text(p: &Planned) -> String {
    format!("VL {} SN {} planned {} ns", p.vl, p.sn(), p.t_ns)
}

/// The line through a recording's frame times against their planned times.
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

/// Checks the times of the frames `sent` of `ch` against their planned times: a least-squares line
/// (offset and rate) through them, its rate within [`MAX_RATE_PPM`] of 1 and each frame within
/// [`TOLERANCE_NS`] of it. Returns the line.
fn on_line(ch: &Channel, sent: &[(Frame, &Planned)]) -> Result<LineFit, String> {
    let (Some((f0, p0)), Some((_, last))) = (sent.first(), sent.last()) else {
        return Err(format!("{}: no frame", ch.iface));
    };
    // From the first frame, so the times keep their nanoseconds as f64.
    let xy: Vec<(f64, f64)> = sent
        .iter()
        .map(|(f, p)| ((p.t_ns - p0.t_ns) as f64, (f.t_ns - f0.t_ns) as f64))
        .collect();
    let (offset, rate) = least_squares(&xy);
    for (k, ((x, y), (_, p))) in xy.iter().zip(sent).enumerate() {
        let off = y - (offset + rate * x);
        if off.abs() > TOLERANCE_NS {
            return Err(format!(
                "{}: frame {k} ({}) is {} off the recording's line, more than {TOLERANCE_NS:.0} ns",
                ch.iface,
                frame_text(p),
                ns(off)
            ));
        }
    }
    let ppm = (rate - 1.0) * 1e6;
    if ppm.abs() > MAX_RATE_PPM {
        return Err(format!(
            "{}: its clock runs {}{:.2} ppm off the planned times, more than {MAX_RATE_PPM:.0} ppm",
            ch.iface,
            sign(ppm < 0.0),
            ppm.abs()
        ));
    }
    Ok(LineFit {
        start_ns: f0.t_ns - p0.t_ns,
        offset,
        rate,
        first_ns: p0.t_ns,
        last_ns: last.t_ns,
    })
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
