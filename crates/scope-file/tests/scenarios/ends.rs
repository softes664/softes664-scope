// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a capture: the scenarios' captures again without their number of periods, whole and
//! with each network recorded for a part of the time, as ports that start and stop at different
//! moments record it.
//!
//! What must be reported then is stated here once more from the planned frames, apart from
//! `scope_core`'s own rule: a missing copy only between the first and the last frame captured on
//! its network, where the copies are planned at the same time; an incomplete message unless each
//! fragment it lacks lies beyond one of those two. A lost fragment that the other network holds
//! lies at its planned time; one that neither holds may start up to the allowed jitter later
//! ([`late::limits`]), so it is missing only when all of that time is over. The same holds for a
//! slot empty on every network of its VL: one of them must have gone on until that time was over.

use super::*;
use late::limits;
use scope_core::table;
use trace::{line_up, sent_on};

const MS: i64 = 1_000_000;

/// The planned times in which the ports of A and B record: from, up to (not included), ns.
type Cut = [(i64, i64); 2];

/// Cut that leaves everything in.
const WHOLE: Cut = [(0, i64::MAX); 2];

/// A warning by its key, the network and VL it is on and the planned time of its frame, of the copy
/// it misses or of its slot (`None` for one about a channel or the run).
type Item = (&'static str, Option<(Net, u16, i64)>);

/// The frames of `f` that the ports record in `cut`.
fn recorded(f: &scenario::Frames, cut: Cut) -> scenario::Frames {
    let mut f = f.clone();
    f.planned.retain(|p| {
        let (from, to) = cut[usize::from(p.net == Net::B)];
        (from..to).contains(&p.t_ns)
    });
    f
}

/// The warnings on the capture of `e` with only the frames `f` and no number of periods, in order.
fn warned(dir: &Path, e: &Entry, f: &scenario::Frames) -> Vec<Item> {
    let path = dir.join("ends.scope.pcapng");
    let out = BufWriter::new(File::create(&path).unwrap());
    scenario::write_capture(out, e, f).unwrap();
    let mut src = scope_file::read(&path).unwrap();
    src.meta.periods = None;
    let run = src.into_run();
    let lined = line_up(&run, &f.planned);
    let items = run.warnings.iter().map(|w| {
        let of = |(c, i): (usize, u32)| lined.planned[c][i as usize];
        let place = w.channel.and_then(|c| {
            if let Some(i) = w.frame {
                let p = of((c, i));
                return Some((p.net, p.vl, p.t_ns));
            }
            let (row, _) = w.slot?;
            let t_ns = match w.other {
                Some(copy) => of(copy).t_ns,
                // the slots are planned at whole us
                None => (w.t_ns - lined.offset[c]? + 500).div_euclid(1_000) * 1_000,
            };
            let ch = &run.channels[c];
            Some((ch.net, ch.vls[usize::from(row)].vl_id, t_ns))
        });
        (w.kind.key(), place)
    });
    let mut items: Vec<Item> = items.collect();
    items.sort_unstable();
    items
}

/// The planned times of the first and the last frame captured on `net`.
fn span(f: &scenario::Frames, net: Net) -> Option<(i64, i64)> {
    let sent = sent_on(&f.planned, net);
    Some((sent.first()?.t_ns, sent.last()?.t_ns))
}

/// The planned times of the fragments that `f`'s messages are planned to have, with those a fault
/// removed, by network, VL, run of the End System and identification.
type Messages = BTreeMap<(Net, u16, u32, u16), BTreeSet<i64>>;

fn messages(f: &scenario::Frames) -> Messages {
    let mut out = Messages::new();
    let lost = f.touched.iter().filter(|t| t.change == Change::Removed);
    let sent = f.planned.iter();
    let sent = sent.map(|p| ((p.net, p.vl, p.run, p.ip_id()), p.t_ns));
    let lost = lost.map(|t| ((t.net, t.vl, t.run, t.ip_id), t.t_ns));
    for (message, t) in sent.chain(lost) {
        out.entry(message).or_default().insert(t);
    }
    out
}

/// The incomplete messages that the capture `part` of the scenario's frames `all` must show.
fn incomplete(all: &scenario::Frames, part: &scenario::Frames) -> Vec<Item> {
    let allowed = limits(&table::parse(&part.table).unwrap());
    let here: BTreeSet<(Net, u16, i64)> = part
        .planned
        .iter()
        .filter(|p| !p.bad_fcs)
        .map(|p| (p.net, p.vl, p.t_ns))
        .collect();
    let mut out = Vec::new();
    for ((net, vl, ..), times) in messages(all) {
        let Some((first, last)) = span(part, net) else {
            continue;
        };
        let captured = |t: &&i64| here.contains(&(net, vl, **t));
        let Some(&begin) = times.iter().find(captured) else {
            continue;
        };
        let (other, limit) = match net {
            Net::A => (Net::B, allowed[0]),
            Net::B => (Net::A, allowed[1]),
        };
        let was_due = |t: &&i64| {
            let after = i64::try_from(limit.unwrap()).unwrap();
            let latest = if here.contains(&(other, vl, **t)) {
                **t
            } else {
                **t + after
            };
            **t >= first && latest <= last
        };
        let mut lacking = times.iter().filter(|t| !captured(t));
        if lacking.any(|t| was_due(&t)) {
            out.push(("incomplete_message", Some((net, vl, begin))));
        }
    }
    out
}

/// Whether the frame of VL `vl` planned at `t`, which no network captured, was due on `net` for
/// certain: the allowed jitter of `net` after `t` was over at the last frame captured on `net`, or
/// on the other network when the VL is sent there too.
fn slot_over(part: &scenario::Frames, net: Net, vl: u16, t: i64) -> bool {
    let table = table::parse(&part.table).unwrap();
    let after = limits(&table)[usize::from(net == Net::B)].unwrap();
    let until = t + i64::try_from(after).unwrap();
    let networks = table.vl_by_id(vl).unwrap().networks;
    [Net::A, Net::B].into_iter().any(|n| {
        let sends = networks >> usize::from(n == Net::B) & 1 == 1;
        sends && span(part, n).is_some_and(|(_, last)| until <= last)
    })
}

/// The warnings, in order, that the capture `part` of the scenario's frames `all` must show,
/// `whole` being those of the capture of all: each on a frame or a lost copy stays when its frame
/// is captured or its copy lies between the ends of its network.
fn expected(all: &scenario::Frames, part: &scenario::Frames, whole: &[Item]) -> Vec<Item> {
    let captured = |net, vl, t| {
        let mut sent = part.planned.iter();
        sent.any(|p| (p.net, p.vl, p.t_ns) == (net, vl, t))
    };
    let within = |net, t| span(part, net).is_some_and(|(first, last)| first <= t && t <= last);
    let mut out = incomplete(all, part);
    out.extend(whole.iter().filter(|(key, place)| {
        let Some((net, vl, t)) = *place else {
            return true;
        };
        let other = if net == Net::A { Net::B } else { Net::A };
        match *key {
            "incomplete_message" => false,
            "copy_missing" => within(net, t) && captured(other, vl, t),
            "missing" => within(net, t) && slot_over(part, net, vl, t),
            _ => captured(net, vl, t),
        }
    }));
    // a copy lost within the ends, with its other copy not recorded either
    for &(key, place) in whole {
        let lost = place.filter(|_| key == "copy_missing");
        let lost = lost.filter(|&(net, vl, t)| {
            let other = if net == Net::A { Net::B } else { Net::A };
            within(net, t) && !captured(other, vl, t) && slot_over(part, net, vl, t)
        });
        out.extend(lost.map(|_| ("missing", place)));
    }
    out.sort_unstable();
    out
}

/// The scenarios with a `scope`.
fn scoped() -> impl Iterator<Item = Entry> {
    catalogue().into_iter().filter(|e| e.scope.is_some())
}

/// Checks scenario `e` in each of `cuts`.
fn check(e: &Entry, cuts: &[Cut]) {
    let dir = tempfile::tempdir().unwrap();
    let all = e.scenario.frames().unwrap();
    let whole = warned(dir.path(), e, &all);
    for &cut in cuts {
        let part = recorded(&all, cut);
        let got = warned(dir.path(), e, &part);
        assert_eq!(got, expected(&all, &part, &whole), "{} {cut:?}", e.id);
    }
}

/// [`check`] for each of `entries` with its cuts, on a few threads.
fn check_all(entries: Vec<(Entry, Vec<Cut>)>) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let entries = std::sync::Mutex::new(entries.into_iter());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let next = entries.lock().unwrap().next();
                    let Some((e, cuts)) = next else { break };
                    check(&e, &cuts);
                }
            });
        }
    });
}

#[test]
fn without_the_period_count_every_scenario_shows_the_same() {
    for e in scoped() {
        let dir = tempfile::tempdir().unwrap();
        let f = e.scenario.frames().unwrap();
        let mut got = BTreeMap::new();
        for (key, _) in warned(dir.path(), &e, &recorded(&f, WHOLE)) {
            *got.entry(key.to_owned()).or_insert(0) += 1;
        }
        assert_eq!(Some(got), e.scope, "{}", e.id);
    }
}

/// Parts of a capture whose ports start at `from` and stop at `to`, or one of them `by` ns later
/// or earlier than the other.
fn apart(from: i64, to: i64, by: i64) -> [Cut; 5] {
    [
        [(from, to), (from, to)],
        [(from + by, to), (from, to)],
        [(from, to), (from + by, to)],
        [(from, to - by), (from, to)],
        [(from, to), (from, to - by)],
    ]
}

#[test]
fn a_cut_away_from_the_faults_loses_none_of_their_warnings() {
    // the cuts walk over a whole message of VL 19 at each end
    let entries = scoped().map(|e| {
        let end = i64::from(e.scenario.periods) * PERIOD_NS;
        let cuts = (0..4).flat_map(|k| {
            let at = k * 2 * MS + MS / 2;
            let mut cuts = apart(at, end - at - 30 * MS, 10 * MS).to_vec();
            // VL 17's SNs begin again soon after the first period, or run on in it: the frames that
            // only one port has at the start pair with later ones, and scope finds no phase
            if ["FS-21", "FS-22", "FS-38"].contains(&e.id.as_str()) {
                cuts.drain(1..3);
            }
            cuts
        });
        let cuts = cuts.collect();
        (e, cuts)
    });
    check_all(entries.collect());
}

#[test]
fn a_cut_through_a_fault_leaves_what_is_between_the_ends() {
    // the faults of these lose a frame of VL 17 at 160 ms or a last fragment at 164 ms
    let ids = ["FS-02", "FS-03", "FS-04", "FS-16", "FS-32", "FS-33"];
    let entries = ids.map(|id| {
        let cuts = (0..24).flat_map(|k| {
            let to = 150 * MS + k * MS + MS / 2;
            let by = 5 * MS;
            [
                [(0, to), (0, to)],
                [(0, to), (0, to + by)],
                [(0, to + by), (0, to)],
            ]
        });
        (by_id(id), cuts.collect())
    });
    check_all(entries.into());
}

#[test]
fn a_good_capture_cut_anywhere_shows_nothing() {
    let e = by_id("FS-01");
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let end = i64::from(e.scenario.periods) * PERIOD_NS;
    for k in 0..64 {
        let at = k * MS / 2 + MS / 4;
        for by in [2 * MS, 20 * MS] {
            for cut in apart(at, end - at, by) {
                let got = warned(dir.path(), &e, &recorded(&f, cut));
                assert_eq!(got, [], "{cut:?}");
            }
        }
    }
}

#[test]
fn the_rule_says_what_a_cut_message_lacks() {
    // FS-32 lost the last fragment of VL 19's message 20 on A, FS-33 on both
    let due = {
        let f = by_id("FS-32").scenario.frames().unwrap();
        f.touched[0].t_ns
    };
    let found = |id: &str, to: i64| {
        let all = by_id(id).scenario.frames().unwrap();
        incomplete(&all, &recorded(&all, [(0, to); 2])).len()
    };
    // nothing was captured after the fragment was due, then frames were
    assert_eq!((found("FS-32", due), found("FS-33", due)), (0, 0));
    let later = due + 5 * MS;
    assert_eq!((found("FS-32", later), found("FS-33", later)), (1, 2));
}

#[test]
fn a_lost_frame_is_missed_once_its_allowed_jitter_is_over() {
    // VL 18 lost a frame on both networks, and the frame sent before it is late instead, so that it
    // is the last one of the capture, near the end of the allowed jitter after the empty slot
    let drop = Fault::Drop {
        net: Nets::Both,
        vl: 18,
        nth: 20,
        count: 1,
    };
    let f = with_faults("FS-01", vec![drop]).scenario.frames().unwrap();
    let due = f.touched[0].t_ns;
    let before = f.planned.iter().filter(|p| p.t_ns < due);
    let before = before.max_by_key(|p| p.t_ns).unwrap();
    let after = limits(&table::parse(&f.table).unwrap())[0].unwrap();
    let after = i64::try_from(after).unwrap();
    // scope places the slots by its clock fit, well within 2 us
    for (end, want) in [(due + after - 2_000, 0), (due + after + 2_000, 2)] {
        let shift = Fault::Shift {
            net: Nets::Both,
            vl: before.vl,
            nth: before.nth.unwrap(),
            ns: end - before.t_ns,
        };
        let e = with_faults("FS-01", vec![drop, shift]);
        let all = e.scenario.frames().unwrap();
        let (a, b) = ((0, end + 1), (0, due + 5 * MS));
        // both networks end there, or one goes on and tells that the frame was not sent
        for (cut, want) in [([a, a], want), ([a, b], 2), ([b, a], 2)] {
            let dir = tempfile::tempdir().unwrap();
            let part = recorded(&all, cut);
            let got = warned(dir.path(), &e, &part);
            let missed = got.iter().filter(|w| w.0 == "missing").count();
            assert_eq!(missed, want, "{cut:?} {got:?}");
            // the rule of this file says the same
            let over = [Net::A, Net::B].map(|net| slot_over(&part, net, 18, due));
            assert_eq!(over, [want == 2; 2], "{cut:?}");
        }
    }
}
