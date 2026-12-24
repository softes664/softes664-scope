// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The warnings that a check was not done, `drops_unknown` and `copy_skew_unchecked`, by a rule of
//! this file: what the file says of its ports, the frames planned and the scenario's table decide
//! which of them a run must have. The trace holds every run to it; the tests here take the counts
//! and the clocks out of the scenarios' captures.

use super::*;
use scope_core::model::CopySkew;
use scope_core::table;

/// What a capture file says of the clocks of its ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clocks {
    /// Offsets that can be used.
    Good,
    /// Offsets with too large an error, reported by a warning of its own.
    Bad,
    /// No offsets.
    Absent,
}

/// A warning by its key, and the network it names.
type Item = (&'static str, Option<Net>);

/// The unchecked warnings due, in order: `counts` has the network of each port and whether the
/// file holds its count of lost frames, `sent` are the frames captured.
fn due(
    counts: &[(Option<Net>, bool)],
    clocks: Clocks,
    sent: &[&Planned],
    table: Option<&[u8]>,
) -> Vec<Item> {
    let lacking = counts.iter().filter(|(_, known)| !known);
    let mut out: Vec<Item> = if counts.iter().any(|(_, known)| *known) {
        lacking.map(|(net, _)| ("drops_unknown", *net)).collect()
    } else {
        vec![("drops_unknown", None)]
    };
    let on = |net: Net| sent.iter().any(|p| p.net == net);
    let on_both = table.is_some_and(|bytes| {
        let t = table::parse(bytes).expect("the scenario's table");
        let mut sends = t.entries.iter().filter(|e| e.is_tx());
        sends.any(|e| t.vls[usize::from(e.vl)].networks & 0b11 == 0b11)
    });
    if clocks == Clocks::Absent && on(Net::A) && on(Net::B) && on_both {
        out.push(("copy_skew_unchecked", None));
    }
    out
}

/// The unchecked warnings `run` has, in order.
fn found(run: &Run) -> Vec<Item> {
    let items = run.warnings.iter().map(|w| (w.kind.key(), w.net));
    items.filter(|(key, _)| is_unchecked(key)).collect()
}

fn is_unchecked(key: &str) -> bool {
    ["drops_unknown", "copy_skew_unchecked"].contains(&key)
}

/// Lines on the unchecked warnings that `run`, of a capture of the frames `sent`, has and should
/// not have, or lacks. `table` is the scenario's, `None` when scope read none. What the file says
/// is taken from the run: its statistics, and whether the skew was measured.
pub(super) fn faults(run: &Run, sent: &[&Planned], table: Option<&[u8]>) -> Vec<String> {
    let ifaces = run.stats.iter().flat_map(|s| &s.ifaces);
    let counts: Vec<_> = ifaces.map(|i| (i.net, i.drops.is_some())).collect();
    let refused = |w: &Warning| w.kind.key() == "clock_offset_unusable";
    let clocks = if matches!(run.copy_skew, CopySkew::Measured { .. }) {
        Clocks::Good
    } else if run.warnings.iter().any(refused) {
        Clocks::Bad
    } else {
        Clocks::Absent
    };
    let (want, got) = (due(&counts, clocks, sent, table), found(run));
    if want == got {
        return Vec::new();
    }
    vec![format!("checks not done: {got:?}  <- should be {want:?}")]
}

#[cfg(test)]
mod tests {
    use super::*;
    use scope_file::blocks::Stats;
    use scope_file::pcapng::{self, Writer};
    use trace::sent_on;

    /// Writes the capture of `e` (frames `f`) into `dir` again with `stats`, never closed without
    /// them, and opens it.
    fn rewritten(dir: &Path, e: &Entry, f: &scenario::Frames, stats: Option<&Stats>) -> Run {
        let bytes = scenario::write_capture(Vec::new(), e, f).unwrap();
        let cap = pcapng::read(&bytes).unwrap();
        let nets: Vec<Option<Net>> = cap.channels.iter().map(|c| c.net).collect();
        let path = dir.join("again.scope.pcapng");
        let meta = cap.meta.unwrap();
        let mut w = Writer::create(&path, &meta, &nets, cap.table.as_deref()).unwrap();
        for c in &cap.channels {
            w.add_interface(&c.iface).unwrap();
        }
        for (i, c) in (0u32..).zip(&cap.channels) {
            for (&stamp, r) in c.stamps.iter().zip(&c.ranges) {
                w.write_frame(i, stamp, &c.data[r.clone()]).unwrap();
            }
        }
        match stats {
            Some(s) => {
                w.finish(s).unwrap();
            }
            None => drop(w),
        }
        scope_file::open(&path).unwrap()
    }

    /// The statistics a capture of a scenario holds.
    fn whole(e: &Entry, f: &scenario::Frames) -> Stats {
        let bytes = scenario::write_capture(Vec::new(), e, f).unwrap();
        pcapng::read(&bytes).unwrap().stats.unwrap()
    }

    /// The warnings of `run` but the unchecked ones.
    fn others(run: &Run) -> Vec<Warning> {
        let keep = |w: &&Warning| !is_unchecked(w.kind.key());
        run.warnings.iter().filter(keep).copied().collect()
    }

    /// The frames of `f` that a capture holds.
    fn captured(f: &scenario::Frames) -> Vec<&Planned> {
        [Net::A, Net::B]
            .into_iter()
            .flat_map(|net| sent_on(&f.planned, net))
            .collect()
    }

    #[test]
    fn a_scenario_without_counts_or_clocks_shows_just_that_besides_its_own() {
        let dir = tempfile::tempdir().unwrap();
        for e in catalogue().into_iter().filter(|e| e.scope.is_some()) {
            let f = e.scenario.frames().unwrap();
            let sent = captured(&f);
            let full = whole(&e, &f);
            let run = rewritten(dir.path(), &e, &f, Some(&full));
            assert_eq!(found(&run), [], "{}", e.id);
            let own = others(&run);
            let nets: Vec<Option<Net>> = {
                let ifaces = &run.stats.as_ref().unwrap().ifaces;
                ifaces.iter().map(|i| i.net).collect()
            };
            let check = |what: &str, stats: Option<&Stats>, known: [bool; 2], clocks: Clocks| {
                let run = rewritten(dir.path(), &e, &f, stats);
                let counts: Vec<_> = nets.iter().copied().zip(known).collect();
                let want = due(&counts, clocks, &sent, Some(&f.table));
                assert_eq!(found(&run), want, "{} {what}", e.id);
                if clocks == Clocks::Good {
                    assert_eq!(others(&run), own, "{} {what}", e.id);
                }
            };
            let mut s = full.clone();
            s.drops.clear();
            check("no counts", Some(&s), [false; 2], Clocks::Good);
            s.drops = vec![0];
            check("one count", Some(&s), [true, false], Clocks::Good);
            s.clocks = None;
            check("one count alone", Some(&s), [true, false], Clocks::Absent);
            let mut s = full.clone();
            s.clocks = None;
            check("no clocks", Some(&s), [true; 2], Clocks::Absent);
            let mut s = full.clone();
            s.clocks.as_mut().unwrap().error_ns = 10_001;
            check("bad clocks", Some(&s), [true; 2], Clocks::Bad);
            check("never closed", None, [false; 2], Clocks::Absent);
        }
    }

    #[test]
    fn a_scenario_of_one_network_has_no_skew_to_check() {
        let e = by_id("FS-01");
        let all = e.scenario.frames().unwrap();
        let dir = tempfile::tempdir().unwrap();
        for net in [Net::A, Net::B] {
            let mut f = all.clone();
            f.planned.retain(|p| p.net == net);
            let run = rewritten(dir.path(), &e, &f, None);
            assert_eq!(found(&run), [("drops_unknown", None)], "{net:?}");
            assert_eq!(faults(&run, &captured(&f), Some(&f.table)), [""; 0]);
        }
    }

    #[test]
    fn the_rule_finds_a_warning_too_many_and_one_too_few() {
        let e = by_id("FS-01");
        let f = e.scenario.frames().unwrap();
        let sent = captured(&f);
        let dir = tempfile::tempdir().unwrap();
        let good = open_capture(dir.path(), &e, &f);
        assert_eq!(faults(&good, &sent, Some(&f.table)), [""; 0]);
        for kind in [
            WarningKind::DropsUnknown { partly: false },
            WarningKind::CopySkewUnchecked,
        ] {
            let mut run = good.clone();
            run.warnings.push(Warning::run(kind));
            assert_eq!(faults(&run, &sent, Some(&f.table)).len(), 1, "{kind:?}");
            let mut run = rewritten(dir.path(), &e, &f, None);
            assert_eq!(faults(&run, &sent, Some(&f.table)), [""; 0]);
            run.warnings.retain(|w| w.kind != kind);
            assert_eq!(faults(&run, &sent, Some(&f.table)).len(), 1, "{kind:?}");
        }
    }
}
