// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The trace: what a warning names in planned terms, whether it gives that frame's or slot's
//! network and time, and whether a frame a fault touched explains it.

use super::*;
use checks::TxVls;
use copy_sn::Sent;
use late::Judged;
use scope_core::table;

/// What a warning names, in planned terms.
#[derive(Debug, Clone, Copy)]
pub(super) enum Target<'a> {
    /// A frame sent.
    Frame {
        /// The planned frame.
        p: &'a Planned,
        /// The other copy a `copy_skew` or `copy_sn_differs` also names.
        other: Option<&'a Planned>,
        /// Scope matched the frame as a stray copy ([`stray_shift`]): to the slot that shift
        /// gives, or to none; an `unmatched` one lacks that slot ([`lacks_slot`]).
        stray: bool,
        /// The frame an SN warning compares the frame's SN with ([`sn::predecessor`]); `None`
        /// for other kinds.
        prev: Option<&'a Planned>,
    },
    /// An empty slot.
    Slot {
        /// Network of the slot.
        net: Net,
        /// VL of the slot.
        vl: u16,
        /// Planned time of the slot from T0, ns.
        at: i64,
        /// The copy a `copy_missing` names on the other network, and the planned time of the slot
        /// scope put it in (`None` for none).
        other: Option<(&'a Planned, Option<i64>)>,
    },
    /// The whole run, a channel or a network.
    None,
    /// Nothing, from a warning without the references its kind carries ([`well_formed`]).
    Unnamed,
}

/// What a warning of a kind names, as scope makes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Names {
    /// A frame: its channel and the frame in it.
    Frame,
    /// An empty slot: its channel and `(VL row, slot index)`.
    Slot,
    /// The whole run, a channel or a network: no frame, no slot.
    Nothing,
}

/// What a warning of `kind` names.
fn names(kind: WarningKind) -> Names {
    use WarningKind as K;
    match kind {
        K::NetworkFromInterface
        | K::NetworksMixed { .. }
        | K::IncompleteMessage
        | K::CopySkew
        | K::CopySnDiffers
        | K::SnRejected { .. }
        | K::SnRestart
        | K::FrameShort
        | K::FrameLong { .. }
        | K::SourceMac { .. }
        | K::IpChecksum { .. }
        | K::IpLength { .. }
        | K::IpDestination { .. }
        | K::UdpPorts
        | K::Unmatched
        | K::Late
        | K::Unparsed
        | K::Other
        | K::HostFrame => Names::Frame,
        K::CopyMissing | K::Missing => Names::Slot,
        K::PortNetworkDiffers { .. }
        | K::SpeedUnknown
        | K::ConsoleUnusable
        | K::NoFit
        | K::PhaseAmbiguous
        | K::NoTable
        | K::TableUnusable(_)
        | K::NoConsole
        | K::PeriodsDropped { .. }
        | K::FileTruncated { .. }
        | K::Drops { .. }
        | K::DropsUnknown { .. }
        | K::StampsDropped { .. }
        | K::ClockOffsetUnusable { .. }
        | K::CopySkewUnchecked
        | K::LimitsImplausible
        | K::NoFrames { .. } => Names::Nothing,
    }
}

/// Whether `w` carries the references its kind names ([`names`]) and no others: a channel and a
/// frame, a channel and a slot, or neither frame nor slot; and the other copy of a `copy_skew`,
/// `copy_sn_differs` or `copy_missing`, of no other kind.
fn well_formed(w: &Warning) -> bool {
    let refs = match names(w.kind) {
        Names::Frame => w.channel.is_some() && w.frame.is_some() && w.slot.is_none(),
        Names::Slot => w.channel.is_some() && w.slot.is_some() && w.frame.is_none(),
        Names::Nothing => w.frame.is_none() && w.slot.is_none(),
    };
    let copy = matches!(
        w.kind,
        WarningKind::CopySkew | WarningKind::CopyMissing | WarningKind::CopySnDiffers
    );
    refs && w.other.is_some() == copy
}

/// The frames of `run` in planned terms ([`line_up`]).
pub(super) struct Lined<'a> {
    /// The planned frames of each channel, in the channel's frame order.
    pub(super) planned: Vec<Vec<&'a Planned>>,
    /// Time on the run's axis minus planned time of each channel, ns (`None` without frames).
    pub(super) offset: Vec<Option<i64>>,
}

/// The frames of `frames` a capture of network `net` holds, in planned order: a frame planned with
/// a wrong FCS is never captured.
pub(super) fn sent_on(frames: &[Planned], net: Net) -> Vec<&Planned> {
    let mut sent: Vec<&Planned> = frames
        .iter()
        .filter(|p| p.net == net && !p.bad_fcs)
        .collect();
    sent.sort_by_key(|p| p.t_ns);
    sent
}

/// The planned frames of each channel of `run`, in the channel's frame order, and the channel's
/// time offset: interface `synth-a` carries A's frames, `synth-b` B's (whatever network the
/// channel took). Panics when a channel's frames do not line up with the planned ones: the same
/// bytes, at one fixed time offset.
pub(super) fn line_up<'a>(run: &Run, frames: &'a [Planned]) -> Lined<'a> {
    let mut out = Lined {
        planned: Vec::new(),
        offset: Vec::new(),
    };
    for ch in &run.channels {
        let net = match ch.iface.as_str() {
            "synth-a" => Net::A,
            "synth-b" => Net::B,
            other => panic!("unknown interface {other}"),
        };
        let sent = sent_on(frames, net);
        assert_eq!(sent.len(), ch.frames.len(), "{}: frames", ch.iface);
        let delta = ch
            .frames
            .first()
            .zip(sent.first())
            .map(|(f, p)| f.t_ns - p.t_ns);
        if let Some(delta) = delta {
            for (k, (f, p)) in ch.frames.iter().zip(&sent).enumerate() {
                assert_eq!(f.t_ns - p.t_ns, delta, "{}: time offset", ch.iface);
                assert!(
                    ch.data[f.bytes.clone()] == p.bytes[..],
                    "{}: frame {k}",
                    ch.iface
                );
            }
        }
        out.planned.push(sent);
        out.offset.push(delta);
    }
    out
}

/// Where the periods of a run count from: for each run of the End System its first period and when
/// its table begins, ns from T0. A restart begins the table again, and its periods go on one past
/// the last one with a frame before it.
pub(super) struct Starts(Vec<(u32, i64)>);

impl Starts {
    /// By the planned frames of each channel, `planned`; `table` is the one scope read. A run whose
    /// first frames are not among them begins where the times of the rest fit the table's slots,
    /// within the period before its first one.
    pub(super) fn new(planned: &[Vec<&Planned>], table: Option<&table::Table>) -> Self {
        let mut due: BTreeMap<u32, Vec<&Planned>> = BTreeMap::new();
        for p in planned.iter().flatten().filter(|p| p.due_ns.is_some()) {
            due.entry(p.run).or_default().push(p);
        }
        let mut out = vec![(0, 0)];
        // where the runs so far end
        let (mut start, mut next) = (0, 0);
        for (run, frames) in due {
            let times = frames.iter().filter_map(|p| p.due_ns);
            let (first, last) = (times.clone().min().unwrap(), times.max().unwrap());
            if run > 0 {
                start = table.map_or(first, |t| table_start(t, &frames, first));
                out.push((next, start));
            }
            let periods = (last - start).div_euclid(PERIOD_NS) + 1;
            next += u32::try_from(periods).expect("a frame after the start");
        }
        Self(out)
    }

    /// Planned time from T0 of slot `k` of VL row `row` of channel `c` of `run`, ns.
    pub(super) fn slot_ns(&self, run: &Run, c: usize, (row, k): (u16, u32)) -> i64 {
        let slot = run.channels[c].vls[usize::from(row)].slots[k as usize];
        let table = run.table.as_ref().expect("a slot without a table");
        let entry = table.entries[usize::from(slot.entry)];
        let of_run = self.0.iter().rfind(|s| s.0 <= slot.period);
        let (first, start) = of_run.expect("period 0 is the first");
        let period = i64::from(slot.period - first);
        start + period * PERIOD_NS + i64::from(entry.time_us) * 1000
    }
}

/// When the table of the run of `frames` begins, ns from T0: the latest time within a period before
/// `first`, their first due time, that puts each of them on a slot of its VL in `t`.
fn table_start(t: &table::Table, frames: &[&Planned], first: i64) -> i64 {
    let slots = |vl: u16| {
        let of_vl = t
            .tx_entries()
            .filter(move |(_, e)| t.vls[usize::from(e.vl)].vl_id == vl);
        of_vl.map(|(_, e)| i64::from(e.time_us) * 1000)
    };
    let fits = |start: i64| {
        let on_slot = |p: &&Planned| {
            let at = p.due_ns.unwrap() - start;
            slots(p.vl).any(|ns| (at - ns).rem_euclid(PERIOD_NS) == 0)
        };
        frames.iter().all(on_slot)
    };
    let mut starts: Vec<i64> = frames
        .iter()
        .flat_map(|p| slots(p.vl).map(|ns| p.due_ns.unwrap() - ns))
        .collect();
    starts.retain(|&s| s <= first && first - s < PERIOD_NS);
    starts
        .into_iter()
        .filter(|&s| fits(s))
        .max()
        .expect("a start that fits the table")
}

/// What scope pairs two copies by: VL (destination MAC), SN, IPv4 identification and fragment
/// offset.
pub(super) fn copy_key(p: &Planned) -> (u16, u8, u16, u16) {
    let b = &p.bytes;
    let offset = u16::from_be_bytes([b[ETH_HDR + 6], b[ETH_HDR + 7]]) & 0x1FFF;
    (vl_of(p), p.sn(), p.ip_id(), offset)
}

/// Planned time from `p` to its copy, ns: the frame of `sent` on the other network with its
/// [`copy_key`] nearest in time, as scope pairs them; `None` without one.
fn copy_shift(sent: &[&Planned], p: &Planned) -> Option<i64> {
    let key = copy_key(p);
    sent.iter()
        .filter(|q| q.net != p.net && copy_key(q) == key)
        .map(|q| q.t_ns - p.t_ns)
        .min_by_key(|d| d.unsigned_abs())
}

/// The shift scope matches frame `i` of channel `c` by as a stray copy, from the planned frames
/// alone: the time to its copy, or for a frame without a copy [`neighbour_shift`]; `None` when 0
/// or not known.
fn stray_shift(planned: &[Vec<&Planned>], sent: &[&Planned], c: usize, i: usize) -> Option<i64> {
    let shift = copy_shift(sent, planned[c][i]).or_else(|| neighbour_shift(planned, sent, c, i))?;
    (shift != 0).then_some(shift)
}

/// The time to their copies that the frames of frame `i`'s VL just before and after it on
/// channel `c` share (one at an end of the VL); `None` when they differ or one has no copy.
fn neighbour_shift(
    planned: &[Vec<&Planned>],
    sent: &[&Planned],
    c: usize,
    i: usize,
) -> Option<i64> {
    let vl = planned[c][i].vl;
    let of_vl = |q: &&&Planned| q.vl == vl;
    let before = planned[c][..i].iter().rev().find(of_vl);
    let after = planned[c][i + 1..].iter().find(of_vl);
    let mut shifts = [before, after]
        .into_iter()
        .flatten()
        .map(|q| copy_shift(sent, q));
    let first = shifts.next()??;
    shifts.all(|d| d == Some(first)).then_some(first)
}

/// The planned frame `i` of channel `c`; `None` when the run has no such frame.
fn planned_at<'a>(planned: &[Vec<&'a Planned>], (c, i): (usize, u32)) -> Option<&'a Planned> {
    planned.get(c)?.get(i as usize).copied()
}

/// Whether frame `i` of channel `c`, of VL `vl`, lacks the slot at planned time `at`: there is
/// none, or scope put another frame in it.
fn lacks_slot(run: &Run, starts: &Starts, (c, i): (usize, u32), vl: u16, at: i64) -> bool {
    let rows = &run.channels[c].vls;
    let Some(row) = rows.iter().position(|r| r.vl_id == vl) else {
        return true;
    };
    let row16 = u16::try_from(row).unwrap();
    let mut slots = rows[row].slots.iter().zip(0u32..);
    slots
        .find(|&(_, k)| starts.slot_ns(run, c, (row16, k)) == at)
        .is_none_or(|(s, _)| s.frame.is_some_and(|j| j != i))
}

/// What warning `w` names; [`Target::Unnamed`] when one of its references is not in the run.
/// `planned` are the planned frames of each channel, in the channel's frame order, `sent` all of
/// them, `starts` their [`Starts`].
pub(super) fn target<'a>(
    run: &Run,
    planned: &[Vec<&'a Planned>],
    sent: &[&Planned],
    starts: &Starts,
    w: &Warning,
) -> Target<'a> {
    if !well_formed(w) {
        return Target::Unnamed;
    }
    let Some(c) = w.channel.filter(|_| names(w.kind) != Names::Nothing) else {
        return Target::None;
    };
    let Ok(other) = w
        .other
        .map(|o| planned_at(planned, o).ok_or(()))
        .transpose()
    else {
        return Target::Unnamed;
    };
    if let Some(i) = w.frame {
        let Some(p) = planned_at(planned, (c, i)) else {
            return Target::Unnamed;
        };
        let slot = run.channels[c].frames[i as usize].slot;
        let stray = stray_shift(planned, sent, c, i as usize).is_some_and(|d| {
            let at = p.t_ns + d;
            if w.kind == WarningKind::Unmatched {
                lacks_slot(run, starts, (c, i), p.vl, at)
            } else {
                slot.is_none_or(|s| starts.slot_ns(run, c, s) == at)
            }
        });
        let prev = sn::is_sn(w.kind)
            .then(|| sn::predecessor(run, planned, c, i))
            .flatten();
        return Target::Frame {
            p,
            other,
            stray,
            prev,
        };
    }
    let Some(slot) = w.slot else {
        return Target::None;
    };
    let ch = &run.channels[c];
    let Some(row) = ch.vls.get(usize::from(slot.0)) else {
        return Target::Unnamed;
    };
    if slot.1 as usize >= row.slots.len() {
        return Target::Unnamed;
    }
    let other = w.other.zip(other).map(|((oc, oi), o)| {
        let in_slot = run.channels[oc].frames[oi as usize].slot;
        (o, in_slot.map(|s| starts.slot_ns(run, oc, s)))
    });
    Target::Slot {
        net: planned[c].first().map_or(ch.net, |p| p.net),
        vl: row.vl_id,
        at: starts.slot_ns(run, c, slot),
        other,
    }
}

/// What the scenario's own table says of the frames, for the rules that hold only when scope read
/// the table.
struct TableRules {
    /// The VLs it sends.
    vls: TxVls,
    /// Which frames are late.
    late: Judged,
}

impl TableRules {
    /// The rules of the table `bytes` for the planned frames of each channel, `planned`.
    fn new(bytes: &[u8], planned: &[Vec<&Planned>]) -> Self {
        let limits = late::limits(&table::parse(bytes).expect("the scenario's table"));
        Self {
            vls: checks::tx_vls(bytes),
            late: Judged::new(planned, &limits),
        }
    }
}

/// Slack of a slot warning's time against the slot's planned time on the run's axis, ns: scope
/// places the slots by its clock fit, and the next slot of a VL is a BAG (1 ms or more) away.
const SLOT_SLACK_NS: i64 = 1_000;

/// Whether `w`, which names `target`, gives its network and time: a frame's network and stamp,
/// or a slot's network and planned time on the run's axis (within [`SLOT_SLACK_NS`]); a
/// `copy_skew` the pair scope makes ([`paired`]), a `copy_missing` the copy in the slot's
/// place on the other network ([`fills_slot`]), and an SN warning, a `late` one or one on a
/// length or header field what is true of its frame ([`sn::holds`], [`late::holds`],
/// [`checks::holds`] under the table's `rules`).
fn placed(
    run: &Run,
    lined: &Lined<'_>,
    sent: &Sent<'_>,
    rules: Option<&TableRules>,
    w: &Warning,
    target: Target<'_>,
) -> bool {
    let Some(c) = w.channel else {
        return matches!(target, Target::None);
    };
    match target {
        Target::None => true,
        Target::Unnamed => false,
        Target::Frame { p, other, prev, .. } => {
            let stamp = w.frame.map(|i| run.channels[c].frames[i as usize].t_ns);
            let pair = match w.kind {
                WarningKind::CopySkew => other.is_some_and(|o| paired(run, sent, w, p, o)),
                WarningKind::CopySnDiffers => {
                    other.is_some_and(|o| copy_sn::holds(run, &lined.planned, sent, w, p, o))
                }
                _ => true,
            };
            let sn = !sn::is_sn(w.kind) || sn::holds(w, p, prev);
            let check =
                !checks::is_check(w.kind) || checks::holds(run, w, p, rules.map(|r| &r.vls));
            let late = w.kind != WarningKind::Late || late::holds(w, rules.map(|r| &r.late));
            w.net == Some(p.net) && Some(w.t_ns) == stamp && pair && sn && check && late
        }
        Target::Slot {
            net, vl, at, other, ..
        } => {
            let on_axis = lined.offset[c].map(|o| at + o);
            let copy = w.kind != WarningKind::CopyMissing
                || other.is_some_and(|(o, o_at)| fills_slot(net, vl, at, o, o_at));
            w.net == Some(net)
                && on_axis.is_some_and(|t| (w.t_ns - t).abs() <= SLOT_SLACK_NS)
                && copy
        }
    }
}

/// Whether `o`, which scope put in the slot at planned time `o_at` (`None` for none), is the
/// copy of the empty slot of VL `vl` at planned time `at` on network `net`: of that VL, on the
/// other network, planned at that time and put in the slot of that time.
fn fills_slot(net: Net, vl: u16, at: i64, o: &Planned, o_at: Option<i64>) -> bool {
    o.net != net && o.vl == vl && o.t_ns == at && o_at == Some(at)
}

/// Whether `copy_skew` warning `w`, on planned frame `p`, names as the other copy `o` the one
/// scope pairs `p` with, earlier than `p` on the run's axis: on the other network, with `p`'s
/// [`copy_key`], each the other's nearest copy in planned time ([`copy_shift`]); or, for copies
/// without a copy by SN, paired by identification ([`copy_sn::id_paired`]).
fn paired(run: &Run, sent: &Sent<'_>, w: &Warning, p: &Planned, o: &Planned) -> bool {
    let at = |(c, i): (usize, u32)| run.channels[c].frames[i as usize].t_ns;
    let earlier = w
        .other
        .zip(w.channel.zip(w.frame))
        .is_some_and(|(o_at, p_at)| at(o_at) < at(p_at));
    let by_sn = o.net != p.net
        && copy_key(o) == copy_key(p)
        && copy_shift(&sent.frames, p) == Some(o.t_ns - p.t_ns)
        && copy_shift(&sent.frames, o) == Some(p.t_ns - o.t_ns);
    (by_sn || copy_sn::id_paired(sent, p, o)) && earlier
}

/// The planned times a touched frame stands for: where it is, and where it was if moved; none
/// for a frame only renumbered.
fn touched_at(t: &Touched) -> [Option<i64>; 2] {
    match t.change {
        Change::Moved { from_ns } => [Some(t.t_ns), Some(from_ns)],
        Change::Changed | Change::Added | Change::Removed => [Some(t.t_ns), None],
        Change::Renumbered => [None, None],
    }
}

/// Whether `t` stands for planned frame `p` as it is sent: same network, VL and planned time.
fn is_frame(t: &Touched, p: &Planned) -> bool {
    t.net == p.net && t.vl == p.vl && t.t_ns == p.t_ns
}

/// Whether touched frame `t` is another fragment of the IPv4 message of planned frame `p`: same
/// network, VL and identification, and every frame of that VL sent between them carries that
/// identification too (the identification wraps, so alone it names no message).
fn same_message(sent: &[&Planned], t: &Touched, p: &Planned) -> bool {
    let (lo, hi) = (t.t_ns.min(p.t_ns), t.t_ns.max(p.t_ns));
    let mut between = sent
        .iter()
        .filter(|q| q.net == p.net && q.vl == p.vl && (lo..=hi).contains(&q.t_ns));
    (t.net, t.vl, t.ip_id) == (p.net, p.vl, p.ip_id()) && between.all(|q| q.ip_id() == p.ip_id())
}

/// Whether a touched frame of `touched` explains warning `w`, which names `target`; `sent` are
/// the planned frames of the run.
fn explained(w: &Warning, target: Target<'_>, sent: &[&Planned], touched: &[Touched]) -> bool {
    match target {
        Target::None => true,
        Target::Unnamed => false,
        Target::Frame { p, other, .. } if names_copy(w.kind) => [Some(p), other]
            .iter()
            .flatten()
            .any(|q| touched.iter().any(|t| is_frame(t, q))),
        Target::Frame { p, prev, .. } if sn::is_sn(w.kind) => sn::explained(p, prev, touched),
        Target::Frame { p, .. } if checks::is_check(w.kind) => checks::explained(p, touched),
        Target::Frame { p, stray, .. } => touched.iter().any(|t| {
            let here = t.net == p.net && t.vl == p.vl;
            let renumbered = t.change == Change::Renumbered;
            let slot = here && touched_at(t).contains(&Some(p.t_ns));
            let incomplete = w.kind == WarningKind::IncompleteMessage;
            let message = incomplete && !renumbered && same_message(sent, t, p);
            let matched_away = renumbered && stray && is_frame(t, p);
            slot || message || matched_away
        }),
        Target::Slot { net, vl, at, .. } => touched
            .iter()
            .any(|t| t.net == net && t.vl == vl && touched_at(t).contains(&Some(at))),
    }
}

/// Whether a warning of `kind` is about the two copies of a frame, a pair scope makes.
fn names_copy(kind: WarningKind) -> bool {
    matches!(kind, WarningKind::CopySkew | WarningKind::CopySnDiffers)
}

/// One line on `w`: its key, where it is and, when it is not traced, why (`fault`).
pub(super) fn describe(w: &Warning, target: Target<'_>, fault: Option<&str>) -> String {
    let net = w.net.map_or("-", Net::name);
    let at = match target {
        Target::Frame { p, .. } => format!(
            "frame VL {} SN {} planned {} ns ({})",
            p.vl,
            p.sn(),
            p.t_ns,
            p.nth
                .map_or_else(|| "added".to_owned(), |n| format!("nth {n}"))
        ),
        Target::Slot { vl, at, .. } => format!("slot VL {vl} planned {at} ns"),
        Target::None => "run or channel".to_owned(),
        Target::Unnamed => "no frame or slot of its kind".to_owned(),
    };
    let mark = fault.map_or_else(String::new, |f| format!("  <- {f}"));
    format!("{} net {net} at {} ns: {at}{mark}", w.kind.key(), w.t_ns)
}

/// What the oracle found on one scenario.
pub(super) struct Outcome {
    /// Warning counts by key.
    pub(super) counts: BTreeMap<String, u32>,
    /// One line per warning, and per warning scope should have given ([`describe`]).
    pub(super) lines: Vec<String>,
    /// Warnings the touched frames do not explain, second warnings of a kind on one frame or slot,
    /// and `late` warnings and ones on a length or header field that a frame should have and has
    /// not ([`late::missing`], [`checks::missing`]), frames whose lateness is wrong
    /// ([`late::wrong_values`]), and 1 when the warnings that a check was not done are not those
    /// due ([`unchecked::faults`]).
    pub(super) stray: usize,
}

/// Traces the warnings of `run`, the capture of frames `f`, to the frames `touched` names; a
/// second warning of a kind on one frame or slot is not traced.
pub(super) fn trace(run: &Run, f: &scenario::Frames, touched: &[Touched]) -> Outcome {
    let lined = line_up(run, &f.planned);
    let sent = Sent::new(lined.planned.iter().flatten().copied().collect(), &f.table);
    // the table rules hold only when scope read the table
    let table = run.table.as_ref();
    let rules = table.map(|_| TableRules::new(&f.table, &lined.planned));
    let rules = rules.as_ref();
    let starts = Starts::new(&lined.planned, table);
    let mut seen = BTreeSet::new();
    let mut lines = Vec::new();
    let mut stray = 0;
    for w in &run.warnings {
        let t = target(run, &lined.planned, &sent.frames, &starts, w);
        let named = !matches!(t, Target::None | Target::Unnamed);
        let first = !named || seen.insert((w.kind.key(), w.channel, w.frame, w.slot));
        let fault = if !first {
            Some("a second one on its frame or slot")
        } else if !(placed(run, &lined, &sent, rules, w, t)
            && explained(w, t, &sent.frames, touched))
        {
            Some("not explained")
        } else {
            None
        };
        stray += usize::from(fault.is_some());
        lines.push(describe(w, t, fault));
    }
    let missing = checks::missing(run, &lined.planned, rules.map(|r| &r.vls));
    let late = late::missing(run, &lined.planned, rules.map(|r| &r.late));
    for w in missing.into_iter().chain(late) {
        let t = target(run, &lined.planned, &sent.frames, &starts, &w);
        lines.push(describe(&w, t, Some("missing")));
        stray += 1;
    }
    let values = late::wrong_values(run, &lined.planned, &starts, rules.map(|r| &r.late));
    let slots = rules.map_or_else(Vec::new, |_| slots::wrong(run, &lined.planned, &starts));
    stray += values.len() + slots.len();
    lines.extend(values.into_iter().chain(slots));
    let table = run.table.as_ref().map(|_| &f.table[..]);
    let unchecked = unchecked::faults(run, &sent.frames, table);
    stray += unchecked.len();
    lines.extend(unchecked);
    Outcome {
        counts: counts(run),
        lines,
        stray,
    }
}

#[test]
fn the_oracle_names_a_frame_or_slot_for_the_kinds_scope_does() {
    for k in WarningKind::ALL {
        assert_eq!(names(k) != Names::Nothing, k.names_target(), "{}", k.key());
    }
}
